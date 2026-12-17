//! Relay between the Alexa skill and the bridge running next to ytm-rs.
//!
//! Adapted from ytm-rs `server/src/lib.rs` (GPL-3.0): the same Worker plus
//! SQLite-backed Durable Object layout, keepalive handling and WebSocket hibernation.
//!
//! Every deployment serves one person, so there is one Durable Object, `Home`. The bridge
//! connects to `/bridge` and keeps the socket open; the skill's requests are forwarded
//! down that socket (not built yet). Every route but `/` needs the shared token.

mod auth;

use serde_json::json;
use worker::*;
use ytm_alexa_protocol::{decode, FromBridge, NowPlaying, PROTOCOL_VERSION};

/// WebSocket close codes in the 4000s are ours.
const CLOSE_REPLACED: u16 = 4000;
const CLOSE_BAD_VERSION: u16 = 4001;

#[event(fetch)]
async fn fetch(req: Request, env: Env, _ctx: Context) -> Result<Response> {
    match req.url()?.path() {
        "/" => Response::ok("ytm-rs-alexa relay"),
        "/bridge" => {
            if let Some(refused) = authorize(&req, &env)? {
                return Ok(refused);
            }
            let upgrade = req.headers().get("Upgrade")?.unwrap_or_default();
            if !upgrade.eq_ignore_ascii_case("websocket") {
                return Response::error("expected a websocket upgrade", 426);
            }
            home(&env)?.fetch_with_request(req).await
        }
        "/status" => {
            if let Some(refused) = authorize(&req, &env)? {
                return Ok(refused);
            }
            home(&env)?.fetch_with_request(req).await
        }
        _ => Response::error("not found", 404),
    }
}

/// `Some(response)` when the request must not go on. The token is the `TOKEN` secret
/// (`wrangler secret put TOKEN`, or `.dev.vars` locally). Without a good one the relay
/// refuses everything instead of running open.
fn authorize(req: &Request, env: &Env) -> Result<Option<Response>> {
    let expected = env
        .secret("TOKEN")
        .map(|s| s.to_string())
        .or_else(|_| env.var("TOKEN").map(|v| v.to_string()))
        .unwrap_or_default();
    if expected.len() < auth::MIN_TOKEN_LEN {
        return Response::error(
            "relay is not configured: set a TOKEN of at least 32 characters",
            500,
        )
        .map(Some);
    }
    if auth::token_matches(&expected, req.headers().get("Authorization")?.as_deref()) {
        return Ok(None);
    }
    let mut refused = Response::error("unauthorized", 401)?;
    refused.headers_mut().set("WWW-Authenticate", "Bearer")?;
    Ok(Some(refused))
}

fn home(env: &Env) -> Result<Stub> {
    env.durable_object("HOME")?.id_from_name("home")?.get_stub()
}

#[durable_object]
pub struct Home {
    state: State,
}

impl DurableObject for Home {
    fn new(state: State, _env: Env) -> Self {
        // Keepalives are answered by the runtime without waking us up.
        if let Ok(pair) = WebSocketRequestResponsePair::new("ping", "pong") {
            state.set_websocket_auto_response(&pair);
        }
        Self { state }
    }

    async fn fetch(&self, req: Request) -> Result<Response> {
        if req.path() == "/status" {
            let connected = !self.state.get_websockets().is_empty();
            return Response::from_json(&json!({ "bridge_connected": connected }));
        }
        // One bridge at a time: a newer connection replaces the old one.
        for old in self.state.get_websockets() {
            let _ = old.close(Some(CLOSE_REPLACED), Some("replaced by a newer bridge"));
        }
        let pair = WebSocketPair::new()?;
        self.state.accept_web_socket(&pair.server);
        Response::from_websocket(pair.client)
    }

    async fn websocket_message(&self, ws: WebSocket, msg: WebSocketIncomingMessage) -> Result<()> {
        let WebSocketIncomingMessage::String(text) = msg else {
            return ws.close(Some(1003), Some("text frames only"));
        };
        match decode::<FromBridge>(&text) {
            Ok(FromBridge::Hello { version }) if version != PROTOCOL_VERSION => ws.close(
                Some(CLOSE_BAD_VERSION),
                Some("unsupported protocol version"),
            ),
            Ok(FromBridge::Hello { .. }) => Ok(()),
            Ok(FromBridge::State { now }) => self.remember(now).await,
            // Answers to forwarded requests: handled once forwarding exists.
            Ok(FromBridge::Response(_)) => Ok(()),
            Err(_) => ws.close(Some(1007), Some("unreadable message")),
        }
    }

    async fn websocket_close(
        &self,
        ws: WebSocket,
        _code: usize,
        _reason: String,
        _clean: bool,
    ) -> Result<()> {
        let _ = ws.close(Some(1000), Some("bye"));
        Ok(())
    }

    async fn websocket_error(&self, ws: WebSocket, _error: Error) -> Result<()> {
        let _ = ws.close(Some(1011), Some("error"));
        Ok(())
    }
}

impl Home {
    /// Keep the last state, so "what's playing" has an answer without asking the bridge.
    async fn remember(&self, now: Option<NowPlaying>) -> Result<()> {
        let storage = self.state.storage();
        match now {
            Some(now) => storage.put("now", &now).await,
            None => storage.delete("now").await.map(|_| ()),
        }
    }
}

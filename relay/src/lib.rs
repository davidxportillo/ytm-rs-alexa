//! Relay between the Alexa skill and the bridge running next to ytm-rs.
//!
//! Adapted from ytm-rs `server/src/lib.rs` (GPL-3.0): the same Worker plus
//! SQLite-backed Durable Object layout, keepalive handling and WebSocket hibernation.
//!
//! Every deployment serves one person, so there is one Durable Object, `Home`. The bridge
//! connects to `/bridge` and keeps the socket open. The skill POSTs a command to `/command`
//! and gets the bridge's answer back as JSON. Every route but `/` needs the shared token.

mod auth;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::time::Duration;

use futures_channel::oneshot;
use futures_util::future::{select, Either};
use serde_json::json;
use worker::*;
use ytm_alexa_protocol::{
    decode, encode, Command, ErrorKind, FromBridge, NowPlaying, Outcome, Request as BridgeRequest,
    PROTOCOL_VERSION,
};

/// Alexa gives a skill about eight seconds to answer, so there is little point in waiting
/// longer than this for the bridge.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(6);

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
        "/command" => {
            if let Some(refused) = authorize(&req, &env)? {
                return Ok(refused);
            }
            if req.method() != Method::Post {
                return Response::error("use POST", 405);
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
    /// Requests sent to the bridge that haven't been answered. They live in memory: the
    /// object stays awake while one is waiting.
    pending: RefCell<HashMap<u64, oneshot::Sender<Outcome>>>,
    last_id: Cell<u64>,
}

impl DurableObject for Home {
    fn new(state: State, _env: Env) -> Self {
        // Keepalives are answered by the runtime without waking us up.
        if let Ok(pair) = WebSocketRequestResponsePair::new("ping", "pong") {
            state.set_websocket_auto_response(&pair);
        }
        Self {
            state,
            pending: RefCell::default(),
            last_id: Cell::new(0),
        }
    }

    async fn fetch(&self, mut req: Request) -> Result<Response> {
        match req.path().as_str() {
            "/status" => {
                let connected = !self.state.get_websockets().is_empty();
                Response::from_json(&json!({ "bridge_connected": connected }))
            }
            "/command" => {
                let body = req.text().await?;
                self.command(&body).await
            }
            _ => self.accept_bridge(),
        }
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
            Ok(FromBridge::Response(response)) => {
                // Nobody waits for it any more if it came too late.
                if let Some(waiting) = self.pending.borrow_mut().remove(&response.id) {
                    let _ = waiting.send(response.outcome);
                }
                Ok(())
            }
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
        self.bridge_gone(&ws).await
    }

    async fn websocket_error(&self, ws: WebSocket, _error: Error) -> Result<()> {
        let _ = ws.close(Some(1011), Some("error"));
        self.bridge_gone(&ws).await
    }
}

impl Home {
    /// One bridge at a time: a newer connection replaces the old one.
    fn accept_bridge(&self) -> Result<Response> {
        for old in self.state.get_websockets() {
            let _ = old.close(Some(CLOSE_REPLACED), Some("replaced by a newer bridge"));
        }
        let pair = WebSocketPair::new()?;
        self.state.accept_web_socket(&pair.server);
        // Tells this socket from the one it replaces when the old one's close arrives.
        pair.server.serialize_attachment(Date::now().as_millis())?;
        Response::from_websocket(pair.client)
    }

    /// `ws` is gone. If it was the bridge in use, what it was keeping is no longer true:
    /// the state, and the answers requests were waiting for.
    async fn bridge_gone(&self, ws: &WebSocket) -> Result<()> {
        let mine = ws.deserialize_attachment::<u64>().ok().flatten();
        let replaced = self
            .state
            .get_websockets()
            .iter()
            .any(|other| other.deserialize_attachment::<u64>().ok().flatten() != mine);
        if replaced {
            return Ok(());
        }
        // Dropping the senders makes every waiting request answer "bridge offline".
        self.pending.borrow_mut().clear();
        self.remember(None).await
    }

    /// Send the skill's command to the bridge and wait for its answer.
    async fn command(&self, body: &str) -> Result<Response> {
        let command = match decode::<Command>(body) {
            Ok(command) => command,
            Err(_) => {
                return outcome(
                    Outcome::Error {
                        kind: ErrorKind::Invalid,
                    },
                    400,
                )
            }
        };
        let Some(bridge) = self.state.get_websockets().into_iter().next() else {
            return outcome(
                Outcome::Error {
                    kind: ErrorKind::BridgeOffline,
                },
                503,
            );
        };
        // The bridge keeps us told, so this needs no round trip.
        if command == Command::WhatsPlaying {
            let now = self
                .state
                .storage()
                .get::<NowPlaying>("now")
                .await
                .ok()
                .flatten();
            return outcome(Outcome::NowPlaying { now }, 200);
        }

        let id = self.last_id.get() + 1;
        self.last_id.set(id);
        let (tx, rx) = oneshot::channel();
        self.pending.borrow_mut().insert(id, tx);
        let sent = encode(&BridgeRequest { id, command })
            .map_err(|e| Error::RustError(e.to_string()))
            .and_then(|text| bridge.send_with_str(text));
        if sent.is_err() {
            self.pending.borrow_mut().remove(&id);
            return outcome(
                Outcome::Error {
                    kind: ErrorKind::BridgeOffline,
                },
                503,
            );
        }

        match select(rx, Delay::from(REQUEST_TIMEOUT)).await {
            Either::Left((Ok(answer), _)) => outcome(answer, 200),
            Either::Left((Err(_), _)) => outcome(
                Outcome::Error {
                    kind: ErrorKind::BridgeOffline,
                },
                503,
            ),
            Either::Right(_) => {
                self.pending.borrow_mut().remove(&id);
                outcome(
                    Outcome::Error {
                        kind: ErrorKind::Timeout,
                    },
                    504,
                )
            }
        }
    }

    /// Keep the last state, so "what's playing" has an answer without asking the bridge.
    async fn remember(&self, now: Option<NowPlaying>) -> Result<()> {
        let storage = self.state.storage();
        match now {
            Some(now) => storage.put("now", &now).await,
            None => storage.delete("now").await.map(|_| ()),
        }
    }
}

/// The reply to the skill: always an [`Outcome`] as JSON, with a status that says how it went.
fn outcome(outcome: Outcome, status: u16) -> Result<Response> {
    Ok(Response::from_json(&outcome)?.with_status(status))
}

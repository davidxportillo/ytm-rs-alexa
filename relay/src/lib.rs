//! Relay between the Alexa skill and the bridge running next to ytm-rs.
//!
//! Adapted from ytm-rs `server/src/lib.rs` (GPL-3.0): the same Worker plus
//! SQLite-backed Durable Object layout, keepalive handling and WebSocket hibernation.
//!
//! Every deployment serves one person, so there is one Durable Object, `Home`. The bridge
//! connects to `/bridge` and keeps the socket open. A command POSTed to `/command` goes down
//! that socket and the bridge's answer comes back as JSON; both need the shared token.
//!
//! `/alexa` is the skill's own endpoint. Alexa can't send the token, so it is checked another
//! way: the request must carry Amazon's signature (`verify`) and name this skill's ID.
//! It lives here, not in a Worker of its own, so there is one thing to deploy and the
//! skill reaches the bridge without a token passing between two Workers.

mod alexa;
mod auth;
mod speech;
mod verify;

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

use alexa::{Envelope, Step};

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
        "/alexa" => alexa_endpoint(req, &env).await,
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

/// A setting: a secret (`wrangler secret put NAME`), or a plain variable, or a line of
/// `.dev.vars` locally. Empty when it isn't set.
fn setting(env: &Env, name: &str) -> String {
    env.secret(name)
        .map(|s| s.to_string())
        .or_else(|_| env.var(name).map(|v| v.to_string()))
        .unwrap_or_default()
}

/// `Some(response)` when the request must not go on. The token is the `TOKEN` secret
/// (`wrangler secret put TOKEN`, or `.dev.vars` locally). Without a good one the relay
/// refuses everything instead of running open.
fn authorize(req: &Request, env: &Env) -> Result<Option<Response>> {
    let expected = setting(env, "TOKEN");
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

/// Amazon's requests are small; anything bigger isn't one.
const MAX_ALEXA_BODY: usize = 128 * 1024;
/// A certificate chain is a few kilobytes.
const MAX_CERT_CHAIN: usize = 64 * 1024;
/// How long a verified signing key is reused before the chain is fetched again.
const KEY_TTL_SECS: i64 = 6 * 3600;

thread_local! {
    /// Signing keys whose chain checked out, by the URL they came from, and when.
    static KEYS: RefCell<HashMap<String, (i64, std::rc::Rc<verify::SigningKey>)>> =
        RefCell::default();
}

fn now_unix() -> i64 {
    i64::try_from(Date::now().as_millis() / 1000).unwrap_or(i64::MAX)
}

fn refused(why: impl std::fmt::Display) -> Result<Response> {
    // Which check failed goes to the log, not to whoever sent the request.
    console_log!("alexa request refused: {why}");
    Response::error("bad request", 400)
}

/// Whether this is `wrangler dev` on this machine, the only place checks may be skipped.
fn is_local(req: &Request) -> bool {
    req.url()
        .ok()
        .and_then(|u| u.host_str().map(|h| matches!(h, "127.0.0.1" | "localhost")))
        .unwrap_or(false)
}

async fn alexa_endpoint(mut req: Request, env: &Env) -> Result<Response> {
    if req.method() != Method::Post {
        return Response::error("use POST", 405);
    }
    let skill_id = setting(env, "ALEXA_SKILL_ID");
    if skill_id.is_empty() {
        return Response::error("relay is not configured: set ALEXA_SKILL_ID", 500);
    }
    let body = req.bytes().await?;
    if body.len() > MAX_ALEXA_BODY {
        return Response::error("too large", 413);
    }
    let Ok(envelope) = serde_json::from_slice::<Envelope>(&body) else {
        return refused("unreadable request");
    };

    // For trying the skill's wording with curl, never on a deployed Worker.
    let skip = is_local(&req) && setting(env, "ALEXA_SKIP_VERIFICATION") == "true";
    if !skip {
        if let Err(why) = verify_alexa(&req, &body, envelope.timestamp()).await {
            return refused(why);
        }
    }
    if envelope.application_id() != Some(skill_id.as_str()) {
        return refused("another skill's request");
    }

    let lang = envelope.lang();
    // A command leaves the skill open for the next one, so "pause" or "next" don't each need
    // the skill's name again; Alexa closes it itself when nobody speaks.
    let (text, reprompt) = match envelope.step() {
        Step::Speak { text, end } => {
            let reprompt = (!end).then(|| text.clone());
            (Some(text), reprompt)
        }
        Step::Silent => (None, None),
        Step::Run(command) => {
            let outcome = ask_home(env, &command).await;
            let reprompt = speech::keeps_listening(&outcome).then(|| speech::anything_else(lang));
            (Some(speech::reply(lang, &command, &outcome)), reprompt)
        }
    };
    Response::from_json(&alexa::response(text.as_deref(), reprompt.as_deref()))
}

/// Everything Alexa's docs ask an HTTPS endpoint to check about a request, apart from
/// the skill ID.
async fn verify_alexa(
    req: &Request,
    body: &[u8],
    timestamp: &str,
) -> std::result::Result<(), String> {
    let header = |name: &str| req.headers().get(name).ok().flatten();
    let (Some(chain_url), Some(signature)) =
        (header("SignatureCertChainUrl"), header("Signature-256"))
    else {
        return Err("missing signature headers".into());
    };
    let now = now_unix();
    if !verify::timestamp_fresh(timestamp, now) {
        return Err(verify::Refused::Timestamp.to_string());
    }
    if !verify::cert_chain_url_ok(&chain_url) {
        return Err(verify::Refused::CertUrl.to_string());
    }
    let key = signing_key(&chain_url, now).await?;
    verify::verify_body(&key, &signature, body).map_err(|e| e.to_string())
}

/// The key of the chain at `url`, from memory if it was checked lately.
async fn signing_key(
    url: &str,
    now: i64,
) -> std::result::Result<std::rc::Rc<verify::SigningKey>, String> {
    let known = KEYS.with(|keys| {
        keys.borrow()
            .get(url)
            .filter(|(at, key)| now - at < KEY_TTL_SECS && now < key.valid_until)
            .map(|(_, key)| key.clone())
    });
    if let Some(key) = known {
        return Ok(key);
    }
    let mut response = Fetch::Url(Url::parse(url).map_err(|e| e.to_string())?)
        .send()
        .await
        .map_err(|e| format!("couldn't fetch the certificate chain: {e}"))?;
    if response.status_code() != 200 {
        return Err(format!(
            "certificate chain answered {}",
            response.status_code()
        ));
    }
    let pem = response.bytes().await.map_err(|e| e.to_string())?;
    if pem.len() > MAX_CERT_CHAIN {
        return Err("certificate chain is too large".into());
    }
    let key = std::rc::Rc::new(
        verify::verify_chain(&pem, now, &verify::mozilla_roots()).map_err(|e| e.to_string())?,
    );
    KEYS.with(|keys| {
        let mut keys = keys.borrow_mut();
        // Only the URLs Amazon uses are accepted, so this stays tiny; keep it so.
        if keys.len() >= 8 {
            keys.clear();
        }
        keys.insert(url.to_owned(), (now, key.clone()));
    });
    Ok(key)
}

/// Run a command through the Durable Object, which asks the bridge.
async fn ask_home(env: &Env, command: &Command) -> Outcome {
    let failed = || Outcome::Error {
        kind: ErrorKind::Internal,
    };
    let Ok(body) = encode(command) else {
        return failed();
    };
    let mut init = RequestInit::new();
    init.with_method(Method::Post).with_body(Some(body.into()));
    let Ok(request) = Request::new_with_init("https://home/command", &init) else {
        return failed();
    };
    let Ok(stub) = home(env) else {
        return failed();
    };
    let Ok(mut response) = stub.fetch_with_request(request).await else {
        return failed();
    };
    match response.text().await {
        Ok(text) => decode::<Outcome>(&text).unwrap_or_else(|_| failed()),
        Err(_) => failed(),
    }
}

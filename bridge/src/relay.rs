//! The connection to the relay: opened from here, so nothing at home has to be reachable.

use std::time::Duration;

use anyhow::{Context, Result, bail};
use futures_util::{SinkExt, StreamExt};
use tokio::sync::watch;
use tokio::time::{Instant, MissedTickBehavior};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::{HeaderValue, header::AUTHORIZATION};
use tokio_tungstenite::tungstenite::protocol::{CloseFrame, WebSocketConfig};
use ytm_alexa_protocol::{
    FromBridge, MAX_MESSAGE, NowPlaying, Outcome, PROTOCOL_VERSION, Request, Response, decode,
    encode,
};

use crate::config::Config;
use crate::control;
use crate::player::Handle;
use crate::retry::Backoff;
use crate::search::Searcher;

/// The relay answers the text `ping` with `pong` without waking up.
const KEEPALIVE: Duration = Duration::from_secs(30);
/// Hearing nothing for this long means the connection is dead even if it looks open.
const SILENCE_LIMIT: Duration = Duration::from_secs(KEEPALIVE.as_secs() * 2 + 15);

/// Close codes the relay uses (see relay/src/lib.rs).
const CLOSE_REPLACED: u16 = 4000;
const CLOSE_BAD_VERSION: u16 = 4001;

/// Stay connected to the relay. It only returns for a reason retrying can't fix.
pub async fn run<S: Searcher>(config: &Config, mut handle: Handle, search: &S) -> Result<()> {
    let mut backoff = Backoff::new();
    loop {
        match session(config, &mut handle, search, &mut backoff).await {
            Ok(Ended::Dropped) => eprintln!("relay: connection closed"),
            Ok(Ended::Fatal(why)) => bail!("{why}"),
            Err(e) => eprintln!("relay: {e:#}"),
        }
        let wait = backoff.next_wait();
        eprintln!("relay: reconnecting in {:.1}s", wait.as_secs_f32());
        tokio::time::sleep(wait).await;
    }
}

enum Ended {
    /// Worth connecting again.
    Dropped,
    /// Connecting again would not help.
    Fatal(String),
}

async fn session<S: Searcher>(
    config: &Config,
    handle: &mut Handle,
    search: &S,
    backoff: &mut Backoff,
) -> Result<Ended> {
    let mut request = config.relay_url.as_str().into_client_request()?;
    let mut auth = HeaderValue::from_str(&format!("Bearer {}", config.token))
        .context("the token has characters a header can't hold")?;
    auth.set_sensitive(true);
    request.headers_mut().insert(AUTHORIZATION, auth);

    let ws_config = WebSocketConfig::default()
        .max_message_size(Some(MAX_MESSAGE))
        .max_frame_size(Some(MAX_MESSAGE));
    let (ws, _) = tokio_tungstenite::connect_async_with_config(request, Some(ws_config), false)
        .await
        .map_err(|e| match e {
            tokio_tungstenite::tungstenite::Error::Http(r) if r.status() == 401 => anyhow::anyhow!(
                "the relay refused the token (401); it must match the relay's TOKEN secret"
            ),
            e => anyhow::Error::new(e).context(format!("can't connect to {}", config.relay_url)),
        })?;
    eprintln!("connected to the relay at {}", config.relay_url);
    backoff.reset();

    let (mut write, mut read) = ws.split();
    send(
        &mut write,
        &FromBridge::Hello {
            version: PROTOCOL_VERSION,
        },
    )
    .await?;
    let state = |now: &watch::Receiver<Option<NowPlaying>>| FromBridge::State {
        now: now.borrow().clone(),
    };
    send(&mut write, &state(&handle.now)).await?;

    let mut ticker = tokio::time::interval(KEEPALIVE);
    ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut last_heard = Instant::now();
    loop {
        tokio::select! {
            msg = read.next() => {
                last_heard = Instant::now();
                match msg {
                    Some(Ok(Message::Text(text))) if text.as_str() == "pong" => {}
                    Some(Ok(Message::Text(text))) => match decode::<Request>(text.as_str()) {
                        Ok(request) => {
                            let answer = answer(handle, search, request).await;
                            send(&mut write, &answer).await?;
                        }
                        Err(e) => eprintln!("relay: unreadable message: {e}"),
                    },
                    Some(Ok(Message::Close(frame))) => return Ok(closed(frame)),
                    None => return Ok(Ended::Dropped),
                    Some(Ok(_)) => {}
                    Some(Err(e)) => return Err(e).context("connection lost"),
                }
            }
            changed = handle.now.changed() => {
                if changed.is_err() {
                    return Ok(Ended::Fatal("lost the connection to ytm-rs for good".into()));
                }
                send(&mut write, &state(&handle.now)).await?;
            }
            _ = ticker.tick() => {
                if last_heard.elapsed() > SILENCE_LIMIT {
                    bail!("the relay stopped answering");
                }
                write.send(Message::text("ping")).await.context("can't send the keepalive")?;
            }
        }
    }
}

async fn send<S>(write: &mut S, msg: &FromBridge) -> Result<()>
where
    S: futures_util::Sink<Message, Error = tokio_tungstenite::tungstenite::Error> + Unpin,
{
    let text = encode(msg).context("can't encode the message")?;
    write
        .send(Message::text(text))
        .await
        .context("can't send to the relay")
}

/// Do what the relay asked, and tell it how it went.
async fn answer<S: Searcher>(handle: &mut Handle, search: &S, request: Request) -> FromBridge {
    let outcome = control::execute(handle, search, &request.command).await;
    if let Outcome::Error { kind } = &outcome {
        eprintln!("relay: {:?} failed: {kind:?}", request.command);
    }
    FromBridge::Response(Response {
        id: request.id,
        outcome,
    })
}

fn closed(frame: Option<CloseFrame>) -> Ended {
    match frame.map(|f| u16::from(f.code)) {
        Some(CLOSE_REPLACED) => Ended::Fatal(
            "another bridge connected to this relay and replaced this one; only one can run".into(),
        ),
        Some(CLOSE_BAD_VERSION) => Ended::Fatal(format!(
            "the relay doesn't speak protocol version {PROTOCOL_VERSION}; update the bridge or the relay"
        )),
        _ => Ended::Dropped,
    }
}

//! The connection to ytm-rs.

use anyhow::{Context, Result};
use futures_util::{SinkExt, StreamExt};
use tokio::sync::{mpsc, watch};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use ytm_alexa_protocol::NowPlaying;

use crate::retry::Backoff;
use crate::ytm::{Command, Snapshot};

/// ytm-rs only accepts 4096 byte messages, but its snapshots can be much bigger
/// (up to 50 songs in `up_next`), so what we accept is generous.
const MAX_INCOMING: usize = 4 * 1024 * 1024;

/// Typed commands, in `--debug` mode.
pub type Lines = mpsc::UnboundedReceiver<String>;

/// Stay connected to ytm-rs for as long as the program runs. `now` always holds what
/// the last snapshot said is playing.
pub async fn run(
    url: &str,
    mut lines: Option<Lines>,
    debug: bool,
    now: watch::Sender<Option<NowPlaying>>,
) {
    let mut backoff = Backoff::new();
    loop {
        match session(url, &mut lines, debug, &now, &mut backoff).await {
            Ok(()) => eprintln!("ytm-rs closed the connection"),
            Err(e) => eprintln!("{e:#}"),
        }
        // Whatever was playing is not known to be playing now.
        now.send_if_modified(|n| n.take().is_some());
        let wait = backoff.next_wait();
        eprintln!("ytm-rs: reconnecting in {:.1}s", wait.as_secs_f32());
        tokio::time::sleep(wait).await;
    }
}

async fn next_line(lines: &mut Option<Lines>) -> Option<String> {
    match lines {
        Some(rx) => rx.recv().await,
        None => std::future::pending().await,
    }
}

async fn session(
    url: &str,
    lines: &mut Option<Lines>,
    debug: bool,
    now: &watch::Sender<Option<NowPlaying>>,
    backoff: &mut Backoff,
) -> Result<()> {
    let config = WebSocketConfig::default()
        .max_message_size(Some(MAX_INCOMING))
        .max_frame_size(Some(MAX_INCOMING));
    // A plain URL sends no `Origin` header, which ytm-rs would refuse.
    let (ws, _) = tokio_tungstenite::connect_async_with_config(url, Some(config), false)
        .await
        .with_context(|| {
            format!(
                "can't connect to ytm-rs at {url}; is remote control on (Settings > Connections)?"
            )
        })?;
    eprintln!("connected to ytm-rs at {url}");
    backoff.reset();

    let (mut write, mut read) = ws.split();
    loop {
        tokio::select! {
            msg = read.next() => match msg {
                Some(Ok(Message::Text(text))) => match Snapshot::parse(text.as_str()) {
                    Ok(snapshot) => {
                        if debug {
                            println!("{snapshot}");
                        }
                        let playing = snapshot.now_playing();
                        now.send_if_modified(|n| {
                            let changed = *n != playing;
                            *n = playing;
                            changed
                        });
                    }
                    Err(e) => eprintln!("unreadable snapshot: {e}"),
                },
                Some(Ok(Message::Close(_))) | None => return Ok(()),
                // Pings are answered by the library.
                Some(Ok(_)) => {}
                Some(Err(e)) => return Err(e).context("connection to ytm-rs lost"),
            },
            line = next_line(lines) => match line {
                None => *lines = None,
                Some(line) if line.trim().is_empty() => {}
                Some(line) => match line.parse::<Command>() {
                    Ok(cmd) => write
                        .send(Message::text(cmd.to_json()))
                        .await
                        .context("can't send the command to ytm-rs")?,
                    Err(e) => eprintln!("{e}"),
                },
            },
        }
    }
}

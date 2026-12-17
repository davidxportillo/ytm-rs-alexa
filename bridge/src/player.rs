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

/// What the rest of the bridge sees of ytm-rs.
pub struct Handle {
    /// The latest snapshot, or `None` while not connected.
    pub snapshot: watch::Receiver<Option<Snapshot>>,
    /// What is playing, which only changes when the song or its pause does.
    pub now: watch::Receiver<Option<NowPlaying>>,
    commands: mpsc::UnboundedSender<Command>,
}

impl Handle {
    /// Queue a command for ytm-rs. `false` if the connection is gone for good.
    pub fn send(&self, command: Command) -> bool {
        self.commands.send(command).is_ok()
    }
}

/// The side of [`Handle`] that [`run`] drives.
pub struct Link {
    pub(crate) snapshot: watch::Sender<Option<Snapshot>>,
    pub(crate) now: watch::Sender<Option<NowPlaying>>,
    pub(crate) commands: mpsc::UnboundedReceiver<Command>,
    // Keeps `commands` open while no one holds a `Handle`.
    _keepalive: mpsc::UnboundedSender<Command>,
}

pub fn channels() -> (Handle, Link) {
    let (snapshot_tx, snapshot) = watch::channel(None);
    let (now_tx, now) = watch::channel(None);
    let (commands_tx, commands) = mpsc::unbounded_channel();
    (
        Handle {
            snapshot,
            now,
            commands: commands_tx.clone(),
        },
        Link {
            snapshot: snapshot_tx,
            now: now_tx,
            commands,
            _keepalive: commands_tx,
        },
    )
}

/// Stay connected to ytm-rs for as long as the program runs.
pub async fn run(url: &str, mut lines: Option<Lines>, debug: bool, mut link: Link) {
    let mut backoff = Backoff::new();
    loop {
        match session(url, &mut lines, debug, &mut link, &mut backoff).await {
            Ok(()) => eprintln!("ytm-rs closed the connection"),
            Err(e) => eprintln!("{e:#}"),
        }
        // Whatever was playing is not known to be playing now.
        link.snapshot.send_replace(None);
        link.now.send_if_modified(|n| n.take().is_some());
        // Commands queued for the connection that just ended are stale.
        while link.commands.try_recv().is_ok() {}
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
    link: &mut Link,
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
                        link.now.send_if_modified(|n| {
                            let changed = *n != playing;
                            *n = playing;
                            changed
                        });
                        link.snapshot.send_replace(Some(snapshot));
                    }
                    Err(e) => eprintln!("unreadable snapshot: {e}"),
                },
                Some(Ok(Message::Close(_))) | None => return Ok(()),
                // Pings are answered by the library.
                Some(Ok(_)) => {}
                Some(Err(e)) => return Err(e).context("connection to ytm-rs lost"),
            },
            Some(cmd) = link.commands.recv() => write
                .send(Message::text(cmd.to_json()))
                .await
                .context("can't send the command to ytm-rs")?,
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

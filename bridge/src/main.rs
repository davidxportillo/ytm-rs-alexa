//! Bridge between the relay and ytm-rs.
//!
//! For now it is a terminal client for the ytm-rs remote control: it prints every
//! snapshot and sends the commands you type. The relay side arrives later in phase 1.

mod ytm;

use std::time::Duration;

use anyhow::{Context, Result};
use futures_util::{SinkExt, StreamExt};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;

use ytm::{Command, DEFAULT_URL, Snapshot};

/// ytm-rs only accepts 4096 byte messages, but its snapshots can be much bigger
/// (up to 50 songs in `up_next`), so what we accept is generous.
const MAX_INCOMING: usize = 4 * 1024 * 1024;

const FIRST_RETRY: Duration = Duration::from_millis(500);
const LONGEST_RETRY: Duration = Duration::from_secs(10);

const HELP: &str = "\
commands: toggle, next, prev, volume_up, volume_down, shuffle,
          set_volume <0.0-1.0>, seek <seconds>, like [on|off], dislike [on|off],
          repeat [off|all|one], jump <index> [id], remove <index> [id],
          move <from> <to> [id], enqueue <video id> [next]
Ctrl+C quits.";

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let url = match args.next().as_deref() {
        Some("-h" | "--help") => {
            println!("usage: ytm-alexa-bridge [ws://127.0.0.1:26540]\n{HELP}");
            return Ok(());
        }
        Some(url) => url.to_owned(),
        None => DEFAULT_URL.to_owned(),
    };

    let (lines_tx, mut lines_rx) = mpsc::unbounded_channel();
    tokio::spawn(read_stdin(lines_tx));

    println!("{HELP}");
    tokio::select! {
        result = run(&url, &mut lines_rx) => result,
        _ = tokio::signal::ctrl_c() => Ok(()),
    }
}

/// Typed lines go to a channel, so they survive a reconnect.
async fn read_stdin(tx: mpsc::UnboundedSender<String>) {
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        if tx.send(line).is_err() {
            return;
        }
    }
}

/// Connect, and connect again with a growing wait whenever the connection ends.
async fn run(url: &str, lines: &mut mpsc::UnboundedReceiver<String>) -> Result<()> {
    let mut wait = FIRST_RETRY;
    loop {
        match session(url, lines, &mut wait).await {
            Ok(()) => eprintln!("connection closed by ytm-rs"),
            Err(e) => eprintln!("{e:#}"),
        }
        eprintln!("reconnecting in {:.1}s", wait.as_secs_f32());
        tokio::time::sleep(wait).await;
        wait = (wait * 2).min(LONGEST_RETRY);
    }
}

/// One connection. `wait` goes back to its start once connected.
async fn session(
    url: &str,
    lines: &mut mpsc::UnboundedReceiver<String>,
    wait: &mut Duration,
) -> Result<()> {
    let config = WebSocketConfig::default()
        .max_message_size(Some(MAX_INCOMING))
        .max_frame_size(Some(MAX_INCOMING));
    // A plain URL sends no `Origin` header, which ytm-rs would refuse.
    let (ws, _) = tokio_tungstenite::connect_async_with_config(url, Some(config), false)
        .await
        .with_context(|| {
            format!(
                "can't connect to {url}; is remote control on in ytm-rs (Settings > Connections)?"
            )
        })?;
    eprintln!("connected to {url}");
    *wait = FIRST_RETRY;

    let (mut write, mut read) = ws.split();
    let mut stdin_open = true;
    loop {
        tokio::select! {
            msg = read.next() => match msg {
                Some(Ok(Message::Text(text))) => match Snapshot::parse(text.as_str()) {
                    Ok(snapshot) => println!("{snapshot}"),
                    Err(e) => eprintln!("unreadable snapshot: {e}"),
                },
                Some(Ok(Message::Close(_))) | None => return Ok(()),
                // Pings are answered by the library.
                Some(Ok(_)) => {}
                Some(Err(e)) => return Err(e).context("connection lost"),
            },
            line = lines.recv(), if stdin_open => match line {
                None => stdin_open = false,
                Some(line) if line.trim().is_empty() => {}
                Some(line) => match line.parse::<Command>() {
                    Ok(cmd) => write
                        .send(Message::text(cmd.to_json()))
                        .await
                        .context("can't send the command")?,
                    Err(e) => eprintln!("{e}"),
                },
            },
        }
    }
}

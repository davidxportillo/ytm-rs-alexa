//! Bridge between the relay and ytm-rs: it connects out to the relay (no open ports) and
//! talks to ytm-rs on this computer.
//!
//! Phase 1, in progress: it keeps both connections up, tells the relay what is playing and
//! runs its commands, including searching YouTube Music for songs to play.

mod config;
mod control;
mod player;
mod relay;
mod retry;
mod search;
mod ytm;

use std::path::PathBuf;

use anyhow::{Context, Result};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::sync::mpsc;

use config::Config;
use search::{Search, Searcher};

const HELP: &str = "\
usage: ytm-alexa-bridge [--config <path>] [--debug]
       ytm-alexa-bridge --search <words>
       ytm-alexa-bridge --version

  --config <path>  settings file (default: ./bridge.toml if it exists)
  --search <words> look the words up on YouTube Music, print what it finds and quit
                   (a way to check this computer can search)
  --debug          print every ytm-rs snapshot and send the commands you type:
                   toggle, next, prev, volume_up, volume_down, shuffle,
                   set_volume <0.0-1.0>, seek <seconds>, like [on|off], dislike [on|off],
                   repeat [off|all|one], jump <index> [id], remove <index> [id],
                   move <from> <to> [id], enqueue <video id> [next]

Settings can also come from YTM_ALEXA_RELAY_URL, YTM_ALEXA_TOKEN and YTM_ALEXA_YTM_URL.
See bridge.example.toml.";

struct Args {
    config: Option<PathBuf>,
    debug: bool,
    search: Option<String>,
    version: bool,
}

fn parse_args(mut args: impl Iterator<Item = String>) -> Result<Option<Args>> {
    let mut parsed = Args {
        config: None,
        debug: false,
        search: None,
        version: false,
    };
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(None),
            "--debug" => parsed.debug = true,
            "-V" | "--version" => parsed.version = true,
            "--search" => {
                let words: Vec<String> = args.by_ref().collect();
                anyhow::ensure!(!words.is_empty(), "--search needs some words");
                parsed.search = Some(words.join(" "));
            }
            "--config" => {
                parsed.config = Some(args.next().context("--config needs a path")?.into());
            }
            other => anyhow::bail!("unknown argument {other:?}; see --help"),
        }
    }
    Ok(Some(parsed))
}

fn load_config(path: Option<PathBuf>) -> Result<Config> {
    // An explicit path must exist; the default one is optional.
    let (path, required) = match path {
        Some(p) => (p, true),
        None => (PathBuf::from("bridge.toml"), false),
    };
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => Some(text),
        Err(e) if !required && e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e).with_context(|| format!("can't read {}", path.display())),
    };
    Config::load(text.as_deref(), |name| std::env::var(name).ok())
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

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let Some(args) = parse_args(std::env::args().skip(1))? else {
        println!("{HELP}");
        return Ok(());
    };
    if args.version {
        println!("ytm-alexa-bridge {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    // Several crates ask for TLS and none should have to pick the crypto for the others.
    // ring has no post-quantum key exchange; that only matters for what a server insists on.
    #[allow(deprecated)]
    rustls::crypto::ring::default_provider()
        .install_default()
        .map_err(|_| anyhow::anyhow!("a TLS provider was already installed"))?;

    if let Some(words) = args.search {
        let songs = Search::new()?.songs(&words).await?;
        if songs.is_empty() {
            println!("nothing found for {words:?}");
        }
        for song in songs {
            println!("{}  {} - {}", song.id, song.title, song.artist);
        }
        return Ok(());
    }
    let config = load_config(args.config)?;
    let search = Search::new()?;

    let lines = args.debug.then(|| {
        let (tx, rx) = mpsc::unbounded_channel();
        tokio::spawn(read_stdin(tx));
        rx
    });
    let (handle, link) = player::channels();

    tokio::select! {
        // Read what the first search needs now, while nobody is waiting for it.
        () = async { search.warm_up().await; std::future::pending().await } => Ok(()),
        _ = player::run(&config.ytm_url, lines, args.debug, link) => Ok(()),
        result = relay::run(&config, handle, &search) => result,
        _ = tokio::signal::ctrl_c() => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(words: &[&str]) -> Result<Option<Args>> {
        parse_args(words.iter().map(|w| w.to_string()))
    }

    #[test]
    fn version_and_help_flags() {
        assert!(parse(&["--version"]).unwrap().unwrap().version);
        assert!(parse(&["-V"]).unwrap().unwrap().version);
        assert!(!parse(&[]).unwrap().unwrap().version);
        assert!(parse(&["--help"]).unwrap().is_none());
        assert!(parse(&["--nope"]).is_err());
    }
}

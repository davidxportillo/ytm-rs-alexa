//! Messages exchanged between the bridge and the relay.
//!
//! They travel as JSON text frames over the WebSocket the bridge opens to the relay.
//! This crate must compile for both the host and `wasm32-unknown-unknown`, and it knows
//! nothing about ytm-rs: translating a [`Command`] into ytm-rs commands is the bridge's job.
//!
//! ```text
//! relay  -> bridge   Request { id, command }
//! bridge -> relay    Response { id, outcome }
//! bridge -> relay    State(NowPlaying)   (whenever it changes, and once on connect)
//! bridge -> relay    Hello { version }   (first frame)
//! ```

use serde::{Deserialize, Serialize};

/// Bumped on any change a peer running the previous version would misread.
pub const PROTOCOL_VERSION: u32 = 1;

/// The most bytes a frame may have, on either side.
pub const MAX_MESSAGE: usize = 16 * 1024;

/// What the skill can ask for, in terms of the user's intent. A command like
/// [`Command::Pause`] means "be paused", so asking twice is harmless.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Command {
    /// Search for `query` and play the best match now.
    Play {
        query: String,
        kind: PlayKind,
    },
    Pause,
    Resume,
    Next,
    Previous,
    VolumeUp,
    VolumeDown,
    /// 0 to 100.
    SetVolume {
        percent: u8,
    },
    /// Like what's playing.
    Like,
    /// Turn shuffle on or off.
    Shuffle {
        on: bool,
    },
    Repeat {
        mode: RepeatMode,
    },
    /// Ask what's playing. Answered with [`Outcome::NowPlaying`].
    WhatsPlaying,
}

/// What a [`Command::Play`] query names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlayKind {
    /// The user said a song, or didn't say which.
    Song,
    Artist,
    Playlist,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RepeatMode {
    Off,
    All,
    One,
}

/// What's playing, as far as a spoken answer or a screen needs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NowPlaying {
    pub title: String,
    pub artist: String,
    pub playing: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    /// Search found nothing to play.
    NotFound,
    /// The bridge can't reach ytm-rs: not running, or remote control is off.
    PlayerUnavailable,
    /// Nothing is playing, so the command makes no sense.
    NothingPlaying,
    /// The bridge doesn't understand the command, or it's out of range.
    Invalid,
    /// The bridge failed in a way the user can't act on.
    Internal,
    /// Said by the relay: no bridge is connected, so the computer is off or offline.
    BridgeOffline,
    /// Said by the relay: the bridge didn't answer in time.
    Timeout,
}

/// How the bridge answers a [`Request`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Outcome {
    /// Done. `playing` is the song that now plays, for a [`Command::Play`].
    Done {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        playing: Option<NowPlaying>,
    },
    NowPlaying {
        now: Option<NowPlaying>,
    },
    Error {
        kind: ErrorKind,
    },
}

/// Relay to bridge.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    /// Chosen by the relay; the [`Response`] repeats it.
    pub id: u64,
    pub command: Command,
}

/// Bridge to relay, answering the [`Request`] with the same `id`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Response {
    pub id: u64,
    pub outcome: Outcome,
}

/// Everything the bridge sends.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum FromBridge {
    Hello {
        version: u32,
    },
    Response(Response),
    /// `None` when nothing is loaded.
    State {
        now: Option<NowPlaying>,
    },
}

#[derive(Debug)]
pub enum Error {
    TooLarge(usize),
    Json(serde_json::Error),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooLarge(n) => write!(f, "message of {n} bytes is over {MAX_MESSAGE}"),
            Self::Json(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for Error {}

/// A message as a JSON text frame. Fails if it would be over [`MAX_MESSAGE`].
pub fn encode<T: Serialize>(msg: &T) -> Result<String, Error> {
    let text = serde_json::to_string(msg).map_err(Error::Json)?;
    if text.len() > MAX_MESSAGE {
        return Err(Error::TooLarge(text.len()));
    }
    Ok(text)
}

/// A message from a JSON text frame. Checks the size before parsing.
pub fn decode<'a, T: Deserialize<'a>>(text: &'a str) -> Result<T, Error> {
    if text.len() > MAX_MESSAGE {
        return Err(Error::TooLarge(text.len()));
    }
    serde_json::from_str(text).map_err(Error::Json)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip<T>(msg: T)
    where
        T: Serialize + for<'a> Deserialize<'a> + PartialEq + std::fmt::Debug,
    {
        let text = encode(&msg).unwrap();
        assert_eq!(decode::<T>(&text).unwrap(), msg, "{text}");
    }

    fn song() -> NowPlaying {
        NowPlaying {
            title: "Song".into(),
            artist: "Artist".into(),
            playing: true,
        }
    }

    #[test]
    fn every_command_round_trips() {
        for command in [
            Command::Play {
                query: "bad bunny".into(),
                kind: PlayKind::Artist,
            },
            Command::Pause,
            Command::Resume,
            Command::Next,
            Command::Previous,
            Command::VolumeUp,
            Command::VolumeDown,
            Command::SetVolume { percent: 40 },
            Command::Like,
            Command::Shuffle { on: true },
            Command::Repeat {
                mode: RepeatMode::One,
            },
            Command::WhatsPlaying,
        ] {
            round_trip(Request { id: 7, command });
        }
    }

    #[test]
    fn bridge_messages_round_trip() {
        round_trip(FromBridge::Hello {
            version: PROTOCOL_VERSION,
        });
        round_trip(FromBridge::State { now: Some(song()) });
        round_trip(FromBridge::State { now: None });
        for outcome in [
            Outcome::Done { playing: None },
            Outcome::Done {
                playing: Some(song()),
            },
            Outcome::NowPlaying { now: None },
            Outcome::NowPlaying { now: Some(song()) },
            Outcome::Error {
                kind: ErrorKind::NotFound,
            },
            Outcome::Error {
                kind: ErrorKind::BridgeOffline,
            },
            Outcome::Error {
                kind: ErrorKind::Timeout,
            },
        ] {
            round_trip(FromBridge::Response(Response { id: 1, outcome }));
        }
    }

    /// The wire format is part of the contract: a rename would break older peers.
    #[test]
    fn wire_format_is_stable() {
        assert_eq!(
            encode(&Request {
                id: 3,
                command: Command::Play {
                    query: "x".into(),
                    kind: PlayKind::Song
                }
            })
            .unwrap(),
            r#"{"id":3,"command":{"type":"play","query":"x","kind":"song"}}"#
        );
        assert_eq!(
            encode(&Request {
                id: 1,
                command: Command::VolumeUp
            })
            .unwrap(),
            r#"{"id":1,"command":{"type":"volume_up"}}"#
        );
        assert_eq!(
            encode(&FromBridge::Response(Response {
                id: 2,
                outcome: Outcome::Done { playing: None }
            }))
            .unwrap(),
            r#"{"type":"response","id":2,"outcome":{"type":"done"}}"#
        );
        assert_eq!(
            encode(&Outcome::Error {
                kind: ErrorKind::BridgeOffline
            })
            .unwrap(),
            r#"{"type":"error","kind":"bridge_offline"}"#
        );
        assert_eq!(
            encode(&FromBridge::Hello { version: 1 }).unwrap(),
            r#"{"type":"hello","version":1}"#
        );
    }

    #[test]
    fn junk_is_an_error() {
        assert!(decode::<Request>("").is_err());
        assert!(decode::<Request>("{}").is_err());
        assert!(decode::<Request>(r#"{"id":1,"command":{"type":"dance"}}"#).is_err());
        assert!(decode::<Request>(r#"{"id":-1,"command":{"type":"pause"}}"#).is_err());
        assert!(
            decode::<Request>(r#"{"id":1,"command":{"type":"set_volume","percent":300}}"#).is_err()
        );
    }

    #[test]
    fn size_limit_applies_both_ways() {
        let big = Request {
            id: 1,
            command: Command::Play {
                query: "a".repeat(MAX_MESSAGE),
                kind: PlayKind::Song,
            },
        };
        assert!(matches!(encode(&big), Err(Error::TooLarge(_))));
        let text = serde_json::to_string(&big).unwrap();
        assert!(matches!(decode::<Request>(&text), Err(Error::TooLarge(_))));
    }
}

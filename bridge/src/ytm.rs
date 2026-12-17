//! The ytm-rs remote control protocol, seen from the client side.
//!
//! Adapted from ytm-rs `src/remote.rs` (GPL-3.0), which is the source of truth. There the
//! types are what the server sends and parses; here they are what we parse and send.

use std::fmt;
use std::str::FromStr;

use serde::Deserialize;
use serde_json::{Value, json};
use ytm_alexa_protocol::NowPlaying;

/// `ws://127.0.0.1:26540`. Not `localhost`: that can resolve to IPv6, which isn't bound.
pub const DEFAULT_URL: &str = "ws://127.0.0.1:26540";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RepeatMode {
    Off,
    All,
    One,
}

impl RepeatMode {
    fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::All => "all",
            Self::One => "one",
        }
    }
}

impl FromStr for RepeatMode {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        match s {
            "off" => Ok(Self::Off),
            "all" => Ok(Self::All),
            "one" => Ok(Self::One),
            _ => Err(format!("repeat mode must be off, all or one, not {s:?}")),
        }
    }
}

/// An upcoming song. `index` is its place in the queue when sent.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct QueueItem {
    pub index: usize,
    pub id: String,
    pub title: String,
    pub artist: String,
    pub cover_url: Option<String>,
    /// Seconds, when known.
    pub duration: Option<u32>,
}

/// What ytm-rs tells a client on connect and whenever something changes.
///
/// Fields we don't know about are ignored, so a newer ytm-rs doesn't break us.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Snapshot {
    /// The playing song's video id.
    pub id: Option<String>,
    /// Where the playing song sits in the queue.
    pub index: Option<usize>,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub cover_url: Option<String>,
    pub playing: bool,
    pub liked: bool,
    pub disliked: bool,
    pub repeat: RepeatMode,
    pub shuffle: bool,
    /// 0.0–1.0.
    pub volume: f32,
    /// Whole seconds.
    pub position: u64,
    /// Whole seconds.
    pub duration: u64,
    #[serde(default)]
    pub up_next: Vec<QueueItem>,
}

impl Snapshot {
    pub fn parse(text: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(text)
    }

    /// What the relay needs to know, or `None` when nothing is loaded.
    pub fn now_playing(&self) -> Option<NowPlaying> {
        // A restored session can have a song loaded and no queue, and so no id.
        if self.id.is_none() && self.title.is_empty() {
            return None;
        }
        Some(NowPlaying {
            title: self.title.clone(),
            artist: self.artist.clone(),
            playing: self.playing,
        })
    }
}

impl fmt::Display for Snapshot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let state = if self.playing { "playing" } else { "paused" };
        let title = if self.title.is_empty() {
            "(nothing)"
        } else {
            &self.title
        };
        write!(
            f,
            "[{state}] {title} - {} | {}s/{}s | vol {:.0}% | repeat {} | shuffle {} | liked {} | {} up next",
            self.artist,
            self.position,
            self.duration,
            self.volume * 100.0,
            self.repeat.as_str(),
            if self.shuffle { "on" } else { "off" },
            if self.liked { "yes" } else { "no" },
            self.up_next.len(),
        )
    }
}

/// A command ytm-rs accepts, as `{"cmd": ..., "value": ...}`.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Toggle,
    Next,
    Prev,
    VolumeUp,
    VolumeDown,
    SetVolume(f64),
    /// `None` toggles.
    Like(Option<bool>),
    /// `None` toggles.
    Dislike(Option<bool>),
    Shuffle,
    /// `None` cycles off, all, one.
    Repeat(Option<RepeatMode>),
    Jump {
        index: usize,
        id: Option<String>,
    },
    /// Seconds, fractions allowed.
    Seek(f64),
    Enqueue {
        id: String,
        next: bool,
    },
    Remove {
        index: usize,
        id: Option<String>,
    },
    Move {
        from: usize,
        to: usize,
        id: Option<String>,
    },
}

impl Command {
    pub fn to_json(&self) -> String {
        let v = match self {
            Self::Toggle => json!({"cmd": "toggle"}),
            Self::Next => json!({"cmd": "next"}),
            Self::Prev => json!({"cmd": "prev"}),
            Self::VolumeUp => json!({"cmd": "volume_up"}),
            Self::VolumeDown => json!({"cmd": "volume_down"}),
            Self::SetVolume(v) => json!({"cmd": "set_volume", "value": v}),
            Self::Like(None) => json!({"cmd": "like"}),
            Self::Like(Some(b)) => json!({"cmd": "like", "value": b}),
            Self::Dislike(None) => json!({"cmd": "dislike"}),
            Self::Dislike(Some(b)) => json!({"cmd": "dislike", "value": b}),
            Self::Shuffle => json!({"cmd": "shuffle"}),
            Self::Repeat(None) => json!({"cmd": "repeat"}),
            Self::Repeat(Some(m)) => json!({"cmd": "repeat", "value": m.as_str()}),
            Self::Jump { index, id } => with_id(json!({"cmd": "jump", "value": index}), id),
            Self::Seek(s) => json!({"cmd": "seek", "value": s}),
            Self::Enqueue { id, next } => {
                let mut v = json!({"cmd": "enqueue", "value": id});
                if *next {
                    v["next"] = Value::Bool(true);
                }
                v
            }
            Self::Remove { index, id } => with_id(json!({"cmd": "remove", "value": index}), id),
            Self::Move { from, to, id } => {
                with_id(json!({"cmd": "move", "value": from, "to": to}), id)
            }
        };
        v.to_string()
    }
}

fn with_id(mut v: Value, id: &Option<String>) -> Value {
    if let Some(id) = id {
        v["id"] = Value::String(id.clone());
    }
    v
}

/// A YouTube video id: 11 of `A-Z a-z 0-9 - _`. ytm-rs ignores anything else.
pub fn is_video_id(id: &str) -> bool {
    id.len() == 11
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn number<T: FromStr>(word: Option<&str>, what: &str) -> Result<T, String> {
    let word = word.ok_or_else(|| format!("missing {what}"))?;
    word.parse()
        .map_err(|_| format!("{what} must be a number, not {word:?}"))
}

fn flag(word: Option<&str>) -> Result<Option<bool>, String> {
    match word {
        None => Ok(None),
        Some("true" | "on") => Ok(Some(true)),
        Some("false" | "off") => Ok(Some(false)),
        Some(w) => Err(format!("expected true or false, not {w:?}")),
    }
}

/// Reads a terminal line such as `seek 30` or `enqueue dQw4w9WgXcQ next`.
impl FromStr for Command {
    type Err = String;

    fn from_str(line: &str) -> Result<Self, String> {
        let mut words = line.split_whitespace();
        let name = words.next().ok_or("empty command")?;
        let arg = words.next();
        let extra = words.next();
        Ok(match name {
            "toggle" => Self::Toggle,
            "next" => Self::Next,
            "prev" => Self::Prev,
            "volume_up" => Self::VolumeUp,
            "volume_down" => Self::VolumeDown,
            "shuffle" => Self::Shuffle,
            "set_volume" => {
                let v: f64 = number(arg, "volume")?;
                if !(0.0..=1.0).contains(&v) {
                    return Err("volume must be between 0.0 and 1.0".into());
                }
                Self::SetVolume(v)
            }
            "seek" => {
                let s: f64 = number(arg, "seconds")?;
                if !s.is_finite() || s < 0.0 {
                    return Err("seconds must be zero or more".into());
                }
                Self::Seek(s)
            }
            "like" => Self::Like(flag(arg)?),
            "dislike" => Self::Dislike(flag(arg)?),
            "repeat" => Self::Repeat(arg.map(str::parse).transpose()?),
            "jump" => Self::Jump {
                index: number(arg, "queue index")?,
                id: extra.map(str::to_owned),
            },
            "remove" => Self::Remove {
                index: number(arg, "queue index")?,
                id: extra.map(str::to_owned),
            },
            "move" => Self::Move {
                from: number(arg, "from index")?,
                to: number(extra, "to index")?,
                id: words.next().map(str::to_owned),
            },
            "enqueue" => {
                let id = arg.ok_or("missing video id")?;
                if !is_video_id(id) {
                    return Err(format!("{id:?} is not an 11 character video id"));
                }
                let next = match extra {
                    None => false,
                    Some("next") => true,
                    Some(w) => return Err(format!("expected `next`, not {w:?}")),
                };
                Self::Enqueue {
                    id: id.to_owned(),
                    next,
                }
            }
            _ => return Err(format!("unknown command {name:?}")),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SNAPSHOT: &str = r#"{
        "id": "dQw4w9WgXcQ", "index": 2, "title": "Song", "artist": "Artist",
        "album": null, "cover_url": "https://example.com/c.jpg",
        "playing": true, "liked": false, "disliked": false,
        "repeat": "all", "shuffle": true, "volume": 0.5,
        "position": 42, "duration": 200,
        "up_next": [{"index": 3, "id": "abcdefghijk", "title": "Next", "artist": "A",
                     "cover_url": null, "duration": 180}],
        "a_future_field": 1
    }"#;

    #[test]
    fn snapshot_parses() {
        let s = Snapshot::parse(SNAPSHOT).unwrap();
        assert_eq!(s.id.as_deref(), Some("dQw4w9WgXcQ"));
        assert_eq!(s.index, Some(2));
        assert!(s.playing && s.shuffle && !s.liked);
        assert_eq!(s.repeat, RepeatMode::All);
        assert_eq!((s.position, s.duration), (42, 200));
        assert_eq!(s.up_next.len(), 1);
        assert_eq!(s.up_next[0].duration, Some(180));
        assert_eq!(
            s.now_playing(),
            Some(NowPlaying {
                title: "Song".into(),
                artist: "Artist".into(),
                playing: true
            })
        );
    }

    #[test]
    fn a_song_without_a_queue_still_counts_as_loaded() {
        // What ytm-rs 0.4.2 sends: no id, index or up_next at all.
        let s = Snapshot::parse(
            r#"{"title":"Song","artist":"Artist","album":"Album","cover_url":null,
                "playing":false,"liked":false,"disliked":false,"repeat":"off","shuffle":false,
                "volume":0.93,"position":44,"duration":171}"#,
        )
        .unwrap();
        assert_eq!(s.id, None);
        let now = s.now_playing().unwrap();
        assert_eq!((now.title.as_str(), now.playing), ("Song", false));
    }

    #[test]
    fn idle_snapshot_parses() {
        let s = Snapshot::parse(
            r#"{"id":null,"index":null,"title":"","artist":"","album":null,"cover_url":null,
                "playing":false,"liked":false,"disliked":false,"repeat":"off","shuffle":false,
                "volume":1.0,"position":0,"duration":0,"up_next":[]}"#,
        )
        .unwrap();
        assert_eq!(s.id, None);
        assert_eq!(s.now_playing(), None);
        assert!(s.up_next.is_empty());
        assert!(s.to_string().contains("(nothing)"));
    }

    #[test]
    fn bad_snapshot_is_an_error() {
        assert!(Snapshot::parse("{}").is_err());
        assert!(Snapshot::parse("nope").is_err());
        assert!(Snapshot::parse(&SNAPSHOT.replace("\"all\"", "\"sometimes\"")).is_err());
    }

    fn json_of(cmd: &Command) -> Value {
        serde_json::from_str(&cmd.to_json()).unwrap()
    }

    #[test]
    fn commands_serialize_like_ytm_rs_expects() {
        assert_eq!(json_of(&Command::Toggle), json!({"cmd": "toggle"}));
        assert_eq!(json_of(&Command::Like(None)), json!({"cmd": "like"}));
        assert_eq!(
            json_of(&Command::Like(Some(false))),
            json!({"cmd": "like", "value": false})
        );
        assert_eq!(
            json_of(&Command::Repeat(Some(RepeatMode::One))),
            json!({"cmd": "repeat", "value": "one"})
        );
        assert_eq!(
            json_of(&Command::Seek(42.5)),
            json!({"cmd": "seek", "value": 42.5})
        );
        assert_eq!(
            json_of(&Command::Jump {
                index: 7,
                id: Some("abc".into())
            }),
            json!({"cmd": "jump", "value": 7, "id": "abc"})
        );
        assert_eq!(
            json_of(&Command::Move {
                from: 5,
                to: 2,
                id: None
            }),
            json!({"cmd": "move", "value": 5, "to": 2})
        );
        assert_eq!(
            json_of(&Command::Enqueue {
                id: "dQw4w9WgXcQ".into(),
                next: true
            }),
            json!({"cmd": "enqueue", "value": "dQw4w9WgXcQ", "next": true})
        );
        // `next` is left out when false, as ytm-rs treats a missing one as false.
        assert_eq!(
            json_of(&Command::Enqueue {
                id: "dQw4w9WgXcQ".into(),
                next: false
            }),
            json!({"cmd": "enqueue", "value": "dQw4w9WgXcQ"})
        );
    }

    #[test]
    fn terminal_lines_parse() {
        assert_eq!("toggle".parse(), Ok(Command::Toggle));
        assert_eq!("  next  ".parse(), Ok(Command::Next));
        assert_eq!("set_volume 0.3".parse(), Ok(Command::SetVolume(0.3)));
        assert_eq!("seek 12.5".parse(), Ok(Command::Seek(12.5)));
        assert_eq!("like".parse(), Ok(Command::Like(None)));
        assert_eq!("like off".parse(), Ok(Command::Like(Some(false))));
        assert_eq!(
            "repeat one".parse(),
            Ok(Command::Repeat(Some(RepeatMode::One)))
        );
        assert_eq!(
            "jump 3 abc".parse(),
            Ok(Command::Jump {
                index: 3,
                id: Some("abc".into())
            })
        );
        assert_eq!(
            "move 5 2".parse(),
            Ok(Command::Move {
                from: 5,
                to: 2,
                id: None
            })
        );
        assert_eq!(
            "enqueue dQw4w9WgXcQ next".parse(),
            Ok(Command::Enqueue {
                id: "dQw4w9WgXcQ".into(),
                next: true
            })
        );
    }

    #[test]
    fn bad_terminal_lines_are_errors() {
        for bad in [
            "",
            "dance",
            "set_volume",
            "set_volume 1.5",
            "set_volume loud",
            "seek -1",
            "seek nan",
            "like maybe",
            "repeat sometimes",
            "jump x",
            "move 1",
            "enqueue",
            "enqueue not-an-id",
            "enqueue dQw4w9WgXcQ soon",
        ] {
            assert!(bad.parse::<Command>().is_err(), "{bad:?} should fail");
        }
    }

    #[test]
    fn video_ids() {
        assert!(is_video_id("dQw4w9WgXcQ"));
        assert!(is_video_id("a-_B1234567"));
        assert!(!is_video_id("dQw4w9WgXc"));
        assert!(!is_video_id("dQw4w9WgXc/"));
        assert!(!is_video_id("dQw4w9WgXcQQ"));
    }
}

//! Turns what the user asked for into ytm-rs commands, and checks that it happened.
//!
//! ytm-rs has toggles (`toggle`, `shuffle`) and says nothing when it ignores a command, so
//! this works from the latest snapshot: it only toggles when the state is not already what
//! was asked, and it waits for a snapshot that shows the change before saying "done".

use std::time::Duration;

use tokio::time::{Instant, timeout_at};
use ytm_alexa_protocol::{Command, ErrorKind, Outcome, RepeatMode};

use crate::player::Handle;
use crate::ytm::{self, Snapshot};

/// How much "louder" and "quieter" change the volume, out of 1.0.
const VOLUME_STEP: f32 = 0.1;
/// Volume comes back as a float; this is close enough to count as equal.
const VOLUME_TOLERANCE: f32 = 0.02;
/// How long ytm-rs has to show the change.
const CONFIRM_WITHIN: Duration = Duration::from_secs(2);

#[derive(Debug, PartialEq)]
pub enum Plan {
    /// Send these to ytm-rs.
    Send(Vec<ytm::Command>),
    /// It is already how the user wants it.
    AlreadyDone,
    Reject(ErrorKind),
}

fn wire_repeat(mode: RepeatMode) -> ytm::RepeatMode {
    match mode {
        RepeatMode::Off => ytm::RepeatMode::Off,
        RepeatMode::All => ytm::RepeatMode::All,
        RepeatMode::One => ytm::RepeatMode::One,
    }
}

/// The volume a command ends at, if it is about volume.
fn target_volume(command: &Command, snap: &Snapshot) -> Option<f32> {
    match command {
        Command::VolumeUp => Some((snap.volume + VOLUME_STEP).min(1.0)),
        Command::VolumeDown => Some((snap.volume - VOLUME_STEP).max(0.0)),
        Command::SetVolume { percent } => Some(f32::from(*percent) / 100.0),
        _ => None,
    }
}

/// Whether `now` looks like `command` was carried out, starting from `before`.
pub fn satisfied(command: &Command, before: &Snapshot, now: &Snapshot) -> bool {
    if let Some(target) = target_volume(command, before) {
        return (now.volume - target).abs() <= VOLUME_TOLERANCE;
    }
    match command {
        Command::Pause => !now.playing,
        Command::Resume => now.playing,
        Command::Next | Command::Previous => now.id != before.id || now.index != before.index,
        Command::Like => now.liked,
        Command::Shuffle { on } => now.shuffle == *on,
        Command::Repeat { mode } => now.repeat == wire_repeat(*mode),
        // Handled elsewhere.
        Command::Play { .. } | Command::WhatsPlaying => false,
        Command::VolumeUp | Command::VolumeDown | Command::SetVolume { .. } => unreachable!(),
    }
}

pub fn plan(command: &Command, snap: &Snapshot) -> Plan {
    let needs_a_song = matches!(
        command,
        Command::Pause | Command::Resume | Command::Next | Command::Previous | Command::Like
    );
    if needs_a_song && snap.id.is_none() {
        return Plan::Reject(ErrorKind::NothingPlaying);
    }
    if matches!(command, Command::SetVolume { percent } if *percent > 100) {
        return Plan::Reject(ErrorKind::Invalid);
    }
    // Whatever play does comes with search, which is not built yet.
    if matches!(command, Command::Play { .. } | Command::WhatsPlaying) {
        return Plan::Reject(ErrorKind::Internal);
    }
    // For next and previous this is never true: they need the song to change.
    if satisfied(command, snap, snap) {
        return Plan::AlreadyDone;
    }
    Plan::Send(match command {
        Command::Pause | Command::Resume => vec![ytm::Command::Toggle],
        Command::Next => vec![ytm::Command::Next],
        Command::Previous => vec![ytm::Command::Prev],
        Command::Like => vec![ytm::Command::Like(Some(true))],
        Command::Shuffle { .. } => vec![ytm::Command::Shuffle],
        Command::Repeat { mode } => vec![ytm::Command::Repeat(Some(wire_repeat(*mode)))],
        Command::VolumeUp | Command::VolumeDown | Command::SetVolume { .. } => {
            let target = target_volume(command, snap).unwrap_or(snap.volume);
            // Whole percents, so ytm-rs isn't sent 0.6000000238.
            vec![ytm::Command::SetVolume(
                f64::from((target * 100.0).round()) / 100.0,
            )]
        }
        Command::Play { .. } | Command::WhatsPlaying => unreachable!(),
    })
}

fn error(kind: ErrorKind) -> Outcome {
    Outcome::Error { kind }
}

/// Do what the relay asked and answer it.
pub async fn execute(handle: &mut Handle, command: &Command) -> Outcome {
    let Some(before) = handle.snapshot.borrow().clone() else {
        return error(ErrorKind::PlayerUnavailable);
    };
    if *command == Command::WhatsPlaying {
        return Outcome::NowPlaying {
            now: before.now_playing(),
        };
    }
    match plan(command, &before) {
        Plan::Reject(kind) => error(kind),
        Plan::AlreadyDone => Outcome::Done { playing: None },
        Plan::Send(sends) => {
            for send in sends {
                if !handle.send(send) {
                    return error(ErrorKind::PlayerUnavailable);
                }
            }
            confirm(handle, command, &before).await
        }
    }
}

/// Wait for a snapshot that shows the change.
async fn confirm(handle: &mut Handle, command: &Command, before: &Snapshot) -> Outcome {
    let deadline = Instant::now() + CONFIRM_WITHIN;
    loop {
        let verdict = match &*handle.snapshot.borrow_and_update() {
            None => Some(error(ErrorKind::PlayerUnavailable)),
            Some(now) if satisfied(command, before, now) => Some(Outcome::Done { playing: None }),
            Some(_) => None,
        };
        if let Some(outcome) = verdict {
            return outcome;
        }
        match timeout_at(deadline, handle.snapshot.changed()).await {
            Ok(Ok(())) => {}
            Ok(Err(_)) => return error(ErrorKind::PlayerUnavailable),
            // ytm-rs ignores what it can't do, and says nothing.
            Err(_) => return error(ErrorKind::Internal),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap() -> Snapshot {
        Snapshot {
            id: Some("dQw4w9WgXcQ".into()),
            index: Some(0),
            title: "Song".into(),
            artist: "Artist".into(),
            album: None,
            cover_url: None,
            playing: true,
            liked: false,
            disliked: false,
            repeat: ytm::RepeatMode::Off,
            shuffle: false,
            volume: 0.5,
            position: 10,
            duration: 200,
            up_next: vec![],
        }
    }

    fn idle() -> Snapshot {
        Snapshot {
            id: None,
            index: None,
            title: String::new(),
            playing: false,
            ..snap()
        }
    }

    fn toggle() -> Plan {
        Plan::Send(vec![ytm::Command::Toggle])
    }

    #[test]
    fn pause_and_resume_only_toggle_when_needed() {
        let playing = snap();
        let paused = Snapshot {
            playing: false,
            ..snap()
        };
        assert_eq!(plan(&Command::Pause, &playing), toggle());
        assert_eq!(plan(&Command::Pause, &paused), Plan::AlreadyDone);
        assert_eq!(plan(&Command::Resume, &paused), toggle());
        assert_eq!(plan(&Command::Resume, &playing), Plan::AlreadyDone);
    }

    #[test]
    fn nothing_loaded_means_nothing_to_do() {
        for c in [
            Command::Pause,
            Command::Resume,
            Command::Next,
            Command::Previous,
            Command::Like,
        ] {
            assert_eq!(plan(&c, &idle()), Plan::Reject(ErrorKind::NothingPlaying));
        }
        // These make sense without a song.
        assert_eq!(
            plan(&Command::Shuffle { on: true }, &idle()),
            Plan::Send(vec![ytm::Command::Shuffle])
        );
        assert!(matches!(
            plan(&Command::SetVolume { percent: 20 }, &idle()),
            Plan::Send(_)
        ));
    }

    #[test]
    fn skipping_always_sends() {
        assert_eq!(
            plan(&Command::Next, &snap()),
            Plan::Send(vec![ytm::Command::Next])
        );
        assert_eq!(
            plan(&Command::Previous, &snap()),
            Plan::Send(vec![ytm::Command::Prev])
        );
    }

    #[test]
    fn skipping_is_done_when_the_song_changes() {
        let before = snap();
        let after = Snapshot {
            id: Some("abcdefghijk".into()),
            index: Some(1),
            ..snap()
        };
        assert!(!satisfied(&Command::Next, &before, &before));
        assert!(satisfied(&Command::Next, &before, &after));
        assert!(satisfied(&Command::Previous, &before, &after));
    }

    #[test]
    fn volume_steps_and_clamps() {
        let at = |v: f32| Snapshot {
            volume: v,
            ..snap()
        };
        assert_eq!(
            plan(&Command::VolumeUp, &at(0.5)),
            Plan::Send(vec![ytm::Command::SetVolume(0.6)])
        );
        assert_eq!(plan(&Command::VolumeUp, &at(1.0)), Plan::AlreadyDone);
        assert_eq!(plan(&Command::VolumeDown, &at(0.0)), Plan::AlreadyDone);
        assert_eq!(plan(&Command::VolumeUp, &at(0.95)), {
            Plan::Send(vec![ytm::Command::SetVolume(1.0)])
        });
        assert_eq!(
            plan(&Command::SetVolume { percent: 30 }, &at(0.5)),
            Plan::Send(vec![ytm::Command::SetVolume(0.3)])
        );
        assert_eq!(
            plan(&Command::SetVolume { percent: 50 }, &at(0.5)),
            Plan::AlreadyDone
        );
        assert_eq!(
            plan(&Command::SetVolume { percent: 101 }, &at(0.5)),
            Plan::Reject(ErrorKind::Invalid)
        );
    }

    #[test]
    fn volume_is_confirmed_within_tolerance() {
        let before = snap();
        let near = Snapshot {
            volume: 0.61,
            ..snap()
        };
        let far = Snapshot {
            volume: 0.5,
            ..snap()
        };
        assert!(satisfied(&Command::VolumeUp, &before, &near));
        assert!(!satisfied(&Command::VolumeUp, &before, &far));
    }

    #[test]
    fn shuffle_repeat_and_like_use_explicit_values() {
        let s = snap();
        assert_eq!(
            plan(&Command::Shuffle { on: true }, &s),
            Plan::Send(vec![ytm::Command::Shuffle])
        );
        assert_eq!(plan(&Command::Shuffle { on: false }, &s), Plan::AlreadyDone);
        assert_eq!(
            plan(
                &Command::Repeat {
                    mode: RepeatMode::One
                },
                &s
            ),
            Plan::Send(vec![ytm::Command::Repeat(Some(ytm::RepeatMode::One))])
        );
        assert_eq!(
            plan(
                &Command::Repeat {
                    mode: RepeatMode::Off
                },
                &s
            ),
            Plan::AlreadyDone
        );
        assert_eq!(
            plan(&Command::Like, &s),
            Plan::Send(vec![ytm::Command::Like(Some(true))])
        );
        let liked = Snapshot {
            liked: true,
            ..snap()
        };
        assert_eq!(plan(&Command::Like, &liked), Plan::AlreadyDone);
    }

    #[test]
    fn search_is_not_built_yet() {
        let play = Command::Play {
            query: "x".into(),
            kind: ytm_alexa_protocol::PlayKind::Song,
        };
        assert_eq!(plan(&play, &snap()), Plan::Reject(ErrorKind::Internal));
    }
}

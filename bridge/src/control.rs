//! Turns what the user asked for into ytm-rs commands, and checks that it happened.
//!
//! ytm-rs has toggles (`toggle`, `shuffle`) and says nothing when it ignores a command, so
//! this works from the latest snapshot: it only toggles when the state is not already what
//! was asked, and it waits for a snapshot that shows the change before saying "done".

use std::time::Duration;

use tokio::time::{Instant, timeout_at};
use ytm_alexa_protocol::{Command, ErrorKind, NowPlaying, Outcome, PlayKind, RepeatMode};

use crate::player::Handle;
use crate::search::{Searcher, Song};
use crate::ytm::{self, Snapshot};

/// How much "louder" and "quieter" change the volume, out of 1.0.
const VOLUME_STEP: f32 = 0.1;
/// Volume comes back as a float; this is close enough to count as equal.
const VOLUME_TOLERANCE: f32 = 0.02;
/// How long ytm-rs has to show the change.
const CONFIRM_WITHIN: Duration = Duration::from_secs(2);
/// Adding a song makes ytm-rs look it up first, which takes longer.
const ENQUEUE_WITHIN: Duration = Duration::from_secs(3);
/// "Play <artist>" queues this many of the artist's top songs. Each takes about half a second
/// to queue, one after the other, and the relay gives the whole request about six seconds.
const ARTIST_SONGS: usize = 5;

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

fn changed_song(before: &Snapshot, now: &Snapshot) -> bool {
    now.id != before.id || now.index != before.index
}

/// Whether `now` looks like `command` was carried out, starting from `before`.
pub fn satisfied(command: &Command, before: &Snapshot, now: &Snapshot) -> bool {
    if let Some(target) = target_volume(command, before) {
        return (now.volume - target).abs() <= VOLUME_TOLERANCE;
    }
    match command {
        Command::Pause => !now.playing,
        Command::Resume => now.playing,
        Command::Next => changed_song(before, now),
        // Past the first few seconds, ytm-rs restarts the song instead of going back.
        Command::Previous => changed_song(before, now) || now.position < before.position,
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
    // Play needs a search, so `play` handles it; WhatsPlaying is answered from the snapshot.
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
pub async fn execute<S: Searcher>(handle: &mut Handle, search: &S, command: &Command) -> Outcome {
    let Some(before) = handle.snapshot.borrow().clone() else {
        return error(ErrorKind::PlayerUnavailable);
    };
    if *command == Command::WhatsPlaying {
        return Outcome::NowPlaying {
            now: before.now_playing(),
        };
    }
    if let Command::Play { query, kind } = command {
        return play(handle, search, &before, query, *kind).await;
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
            match wait_for(handle, CONFIRM_WITHIN, |now| {
                satisfied(command, &before, now)
            })
            .await
            {
                Ok(()) => Outcome::Done { playing: None },
                Err(kind) => error(kind),
            }
        }
    }
}

/// Wait for a snapshot that `shown` accepts. ytm-rs ignores what it can't do and says
/// nothing, so running out of time is an `Internal` error, and losing it is `PlayerUnavailable`.
async fn wait_for(
    handle: &mut Handle,
    within: Duration,
    shown: impl Fn(&Snapshot) -> bool,
) -> Result<(), ErrorKind> {
    let deadline = Instant::now() + within;
    loop {
        let verdict = match &*handle.snapshot.borrow_and_update() {
            None => Some(Err(ErrorKind::PlayerUnavailable)),
            Some(now) if shown(now) => Some(Ok(())),
            Some(_) => None,
        };
        if let Some(verdict) = verdict {
            return verdict;
        }
        match timeout_at(deadline, handle.snapshot.changed()).await {
            Ok(Ok(())) => {}
            Ok(Err(_)) => return Err(ErrorKind::PlayerUnavailable),
            Err(_) => return Err(ErrorKind::Internal),
        }
    }
}

/// Search, put the song (or an artist's top songs) next in the queue, and jump to it.
///
/// ytm-rs has no search command. `enqueue` with `next` and then `jump` to where it landed
/// plays exactly that song, which `next` wouldn't if shuffle is on.
async fn play<S: Searcher>(
    handle: &mut Handle,
    search: &S,
    before: &Snapshot,
    query: &str,
    kind: PlayKind,
) -> Outcome {
    let wanted = match kind {
        PlayKind::Song => 1,
        PlayKind::Artist => ARTIST_SONGS,
        // Playlists need their tracks listed, which is a separate piece of work.
        PlayKind::Playlist => return error(ErrorKind::NotFound),
    };
    let found = match search.songs(query).await {
        Ok(found) => found,
        Err(e) => {
            eprintln!("search for {query:?} failed: {e:#}");
            return error(ErrorKind::Internal);
        }
    };
    let mut songs: Vec<Song> = Vec::new();
    for song in found {
        if songs.len() < wanted && !songs.iter().any(|s| s.id == song.id) {
            songs.push(song);
        }
    }
    let Some(first) = songs.first().cloned() else {
        return error(ErrorKind::NotFound);
    };
    let now_playing = NowPlaying {
        title: first.title.clone(),
        artist: first.artist.clone(),
        playing: true,
    };
    let done = Outcome::Done {
        playing: Some(now_playing),
    };

    // Already on it: don't queue it a second time.
    if before.id.as_deref() == Some(first.id.as_str()) {
        if before.playing {
            return done;
        }
        return match resume(handle).await {
            Ok(()) => done,
            Err(kind) => error(kind),
        };
    }

    // With nothing loaded, ytm-rs starts the first song it is given by itself, so the rest
    // follow it at the end of the queue, in order. Otherwise the last goes first, so each one
    // lands right after the playing song and they end up in order.
    let empty = before.id.is_none();
    let steps: Vec<(&Song, bool)> = if empty {
        songs.iter().zip((0..).map(|n| n == 0)).collect()
    } else {
        songs.iter().rev().map(|song| (song, true)).collect()
    };
    // One at a time: ytm-rs looks each song up online before it queues it, so several sent
    // together would land in whatever order the answers come back.
    for (song, next) in steps {
        let queued = ytm::Command::Enqueue {
            id: song.id.clone(),
            next,
        };
        if !handle.send(queued) {
            return error(ErrorKind::PlayerUnavailable);
        }
        let want = song.id.as_str();
        let arrived = |now: &Snapshot| {
            now.id.as_deref() == Some(want)
                || if next {
                    now.up_next.first().is_some_and(|item| item.id == want)
                } else {
                    now.up_next.iter().any(|item| item.id == want)
                }
        };
        if let Err(kind) = wait_for(handle, ENQUEUE_WITHIN, arrived).await {
            return error(kind);
        }
    }
    let id = first.id.clone();
    let is_current = |now: &Snapshot| now.id.as_deref() == Some(id.as_str());
    let waiting_at = handle.snapshot.borrow().as_ref().and_then(|now| {
        if is_current(now) {
            None
        } else {
            now.up_next.first().map(|item| item.index)
        }
    });
    // Already current when ytm-rs started it by itself; otherwise it is first in line.
    if let Some(index) = waiting_at {
        let jump = ytm::Command::Jump {
            index,
            id: Some(first.id.clone()),
        };
        if !handle.send(jump) {
            return error(ErrorKind::PlayerUnavailable);
        }
        if let Err(kind) = wait_for(handle, CONFIRM_WITHIN, is_current).await {
            return error(kind);
        }
    }
    match resume(handle).await {
        Ok(()) => done,
        Err(kind) => error(kind),
    }
}

/// Make sure it is playing, not just selected.
async fn resume(handle: &mut Handle) -> Result<(), ErrorKind> {
    let paused = handle
        .snapshot
        .borrow()
        .as_ref()
        .is_some_and(|now| !now.playing);
    if paused {
        if !handle.send(ytm::Command::Toggle) {
            return Err(ErrorKind::PlayerUnavailable);
        }
        wait_for(handle, CONFIRM_WITHIN, |now| now.playing).await?;
    }
    Ok(())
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
    fn previous_also_counts_when_the_song_restarts() {
        let before = Snapshot {
            position: 40,
            ..snap()
        };
        let restarted = Snapshot {
            position: 0,
            ..snap()
        };
        assert!(satisfied(&Command::Previous, &before, &restarted));
        // Playing on is not going back, and a restart is not skipping ahead.
        assert!(!satisfied(&Command::Previous, &restarted, &before));
        assert!(!satisfied(&Command::Next, &before, &restarted));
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
    fn play_is_not_planned_here() {
        let play = Command::Play {
            query: "x".into(),
            kind: ytm_alexa_protocol::PlayKind::Song,
        };
        assert_eq!(plan(&play, &snap()), Plan::Reject(ErrorKind::Internal));
    }

    // ---- play: a search, then enqueue and jump, against a simulated ytm-rs ----

    use std::cell::RefCell;
    use std::rc::Rc;

    use crate::player::{self, Link};
    use ytm_alexa_protocol::PlayKind;

    struct FakeSearch(anyhow::Result<Vec<Song>>);

    impl Searcher for FakeSearch {
        async fn songs(&self, _query: &str) -> anyhow::Result<Vec<Song>> {
            match &self.0 {
                Ok(songs) => Ok(songs.clone()),
                Err(e) => Err(anyhow::anyhow!("{e}")),
            }
        }
    }

    fn found(ids: &[&str]) -> FakeSearch {
        FakeSearch(Ok(ids
            .iter()
            .map(|id| Song {
                id: (*id).into(),
                title: format!("Title {id}"),
                artist: "Someone".into(),
            })
            .collect()))
    }

    /// Enough of ytm-rs to play against: a queue, a current song, and `enqueue`, `jump` and `toggle`.
    struct Sim {
        queue: Vec<String>,
        index: Option<usize>,
        playing: bool,
        ignores_enqueue: bool,
        log: Rc<RefCell<Vec<ytm::Command>>>,
    }

    impl Sim {
        fn snapshot(&self) -> Snapshot {
            let first = self.index.map_or(0, |i| i + 1);
            let up_next = self.queue[first.min(self.queue.len())..]
                .iter()
                .enumerate()
                .map(|(n, id)| ytm::QueueItem {
                    index: first + n,
                    id: id.clone(),
                    title: id.clone(),
                    artist: String::new(),
                    cover_url: None,
                    duration: None,
                })
                .collect();
            Snapshot {
                id: self.index.map(|i| self.queue[i].clone()),
                index: self.index,
                playing: self.playing,
                up_next,
                ..snap()
            }
        }

        async fn run(mut self, mut link: Link) {
            link.snapshot.send_replace(Some(self.snapshot()));
            while let Some(cmd) = link.commands.recv().await {
                self.log.borrow_mut().push(cmd.clone());
                match cmd {
                    ytm::Command::Enqueue { id, next } if !self.ignores_enqueue => {
                        let at = if next {
                            self.index.map_or(0, |i| i + 1)
                        } else {
                            self.queue.len()
                        };
                        self.queue.insert(at, id);
                        // Like ytm-rs: with nothing loaded, the first song added just starts.
                        if self.index.is_none() {
                            self.index = Some(0);
                            self.playing = true;
                        }
                    }
                    ytm::Command::Jump { index, id } => {
                        if id.is_none_or(|id| self.queue.get(index) == Some(&id)) {
                            self.index = Some(index);
                            self.playing = true;
                        }
                    }
                    ytm::Command::Toggle => self.playing = !self.playing,
                    _ => {}
                }
                link.snapshot.send_replace(Some(self.snapshot()));
            }
        }
    }

    /// A handle to a simulated ytm-rs playing `queue[index]`, and what it was sent.
    fn simulated(
        queue: &[&str],
        index: Option<usize>,
        playing: bool,
        ignores_enqueue: bool,
    ) -> (Handle, Rc<RefCell<Vec<ytm::Command>>>) {
        let (handle, link) = player::channels();
        let log = Rc::new(RefCell::new(Vec::new()));
        let sim = Sim {
            queue: queue.iter().map(|s| (*s).to_owned()).collect(),
            index,
            playing,
            ignores_enqueue,
            log: log.clone(),
        };
        tokio::task::spawn_local(sim.run(link));
        (handle, log)
    }

    fn play_song(query: &str) -> Command {
        Command::Play {
            query: query.into(),
            kind: PlayKind::Song,
        }
    }

    /// The current song's id after the simulation settles.
    fn current(handle: &Handle) -> Option<String> {
        handle.snapshot.borrow().as_ref().and_then(|s| s.id.clone())
    }

    fn local() -> tokio::task::LocalSet {
        tokio::task::LocalSet::new()
    }

    #[tokio::test(start_paused = true)]
    async fn play_a_song_while_another_plays() {
        local()
            .run_until(async {
                let (mut handle, log) =
                    simulated(&["oldoldold01", "after000001"], Some(0), true, false);
                tokio::task::yield_now().await;
                let search = found(&["newnewnew01"]);
                let out = execute(&mut handle, &search, &play_song("x")).await;
                assert_eq!(
                    out,
                    Outcome::Done {
                        playing: Some(NowPlaying {
                            title: "Title newnewnew01".into(),
                            artist: "Someone".into(),
                            playing: true
                        })
                    }
                );
                assert_eq!(current(&handle).as_deref(), Some("newnewnew01"));
                // It went in right after the playing song, and jumped to by position, not `next`.
                assert_eq!(
                    *log.borrow(),
                    [
                        ytm::Command::Enqueue {
                            id: "newnewnew01".into(),
                            next: true
                        },
                        ytm::Command::Jump {
                            index: 1,
                            id: Some("newnewnew01".into())
                        },
                    ]
                );
            })
            .await;
    }

    #[tokio::test(start_paused = true)]
    async fn play_with_nothing_loaded() {
        local()
            .run_until(async {
                let (mut handle, log) = simulated(&[], None, false, false);
                tokio::task::yield_now().await;
                let out = execute(&mut handle, &found(&["newnewnew01"]), &play_song("x")).await;
                assert!(matches!(out, Outcome::Done { playing: Some(_) }), "{out:?}");
                assert_eq!(current(&handle).as_deref(), Some("newnewnew01"));
                assert!(handle.snapshot.borrow().as_ref().unwrap().playing);
                // ytm-rs started it by itself, so there was nothing to jump to.
                assert_eq!(
                    *log.borrow(),
                    [ytm::Command::Enqueue {
                        id: "newnewnew01".into(),
                        next: true
                    }]
                );
            })
            .await;
    }

    #[tokio::test(start_paused = true)]
    async fn an_artist_with_nothing_loaded_starts_with_the_first_and_queues_the_rest() {
        local()
            .run_until(async {
                let (mut handle, log) = simulated(&[], None, false, false);
                tokio::task::yield_now().await;
                let command = Command::Play {
                    query: "a".into(),
                    kind: PlayKind::Artist,
                };
                let ids = ["song0000001", "song0000002", "song0000003"];
                let out = execute(&mut handle, &found(&ids), &command).await;
                assert!(matches!(out, Outcome::Done { .. }), "{out:?}");
                let snapshot = handle.snapshot.borrow().clone().unwrap();
                assert_eq!(snapshot.id.as_deref(), Some("song0000001"));
                let next: Vec<_> = snapshot.up_next.iter().map(|i| i.id.as_str()).collect();
                assert_eq!(next, ["song0000002", "song0000003"]);
                assert!(
                    !log.borrow()
                        .iter()
                        .any(|c| matches!(c, ytm::Command::Jump { .. }))
                );
            })
            .await;
    }

    #[tokio::test(start_paused = true)]
    async fn an_artist_queues_their_songs_in_order() {
        local()
            .run_until(async {
                let (mut handle, _log) = simulated(&["oldoldold01"], Some(0), true, false);
                tokio::task::yield_now().await;
                let ids = ["song0000001", "song0000002", "song0000003", "song0000001"];
                let command = Command::Play {
                    query: "a".into(),
                    kind: PlayKind::Artist,
                };
                let out = execute(&mut handle, &found(&ids), &command).await;
                assert!(matches!(out, Outcome::Done { .. }), "{out:?}");
                let snapshot = handle.snapshot.borrow().clone().unwrap();
                assert_eq!(snapshot.id.as_deref(), Some("song0000001"));
                // The duplicate is gone and the rest follow in order.
                let next: Vec<_> = snapshot.up_next.iter().map(|i| i.id.as_str()).collect();
                assert_eq!(next, ["song0000002", "song0000003"]);
            })
            .await;
    }

    #[tokio::test(start_paused = true)]
    async fn the_song_already_playing_is_not_queued_again() {
        local()
            .run_until(async {
                let (mut handle, log) = simulated(&["thesongsong1"], Some(0), true, false);
                tokio::task::yield_now().await;
                let out = execute(&mut handle, &found(&["thesongsong1"]), &play_song("x")).await;
                assert!(matches!(out, Outcome::Done { .. }));
                assert!(log.borrow().is_empty());
            })
            .await;
    }

    #[tokio::test(start_paused = true)]
    async fn the_song_already_selected_but_paused_is_resumed() {
        local()
            .run_until(async {
                let (mut handle, log) = simulated(&["thesongsong1"], Some(0), false, false);
                tokio::task::yield_now().await;
                let out = execute(&mut handle, &found(&["thesongsong1"]), &play_song("x")).await;
                assert!(matches!(out, Outcome::Done { .. }));
                assert_eq!(*log.borrow(), [ytm::Command::Toggle]);
            })
            .await;
    }

    #[tokio::test(start_paused = true)]
    async fn nothing_found_and_search_failures_and_playlists() {
        local()
            .run_until(async {
                let (mut handle, log) = simulated(&["oldoldold01"], Some(0), true, false);
                tokio::task::yield_now().await;
                let nothing = execute(&mut handle, &found(&[]), &play_song("x")).await;
                assert_eq!(nothing, error(ErrorKind::NotFound));
                let broken = FakeSearch(Err(anyhow::anyhow!("offline")));
                assert_eq!(
                    execute(&mut handle, &broken, &play_song("x")).await,
                    error(ErrorKind::Internal)
                );
                let playlist = Command::Play {
                    query: "x".into(),
                    kind: PlayKind::Playlist,
                };
                assert_eq!(
                    execute(&mut handle, &found(&["newnewnew01"]), &playlist).await,
                    error(ErrorKind::NotFound)
                );
                assert!(log.borrow().is_empty(), "nothing should have been sent");
            })
            .await;
    }

    #[tokio::test(start_paused = true)]
    async fn ytm_ignoring_the_enqueue_is_reported() {
        local()
            .run_until(async {
                let (mut handle, log) = simulated(&["oldoldold01"], Some(0), true, true);
                tokio::task::yield_now().await;
                let out = execute(&mut handle, &found(&["newnewnew01"]), &play_song("x")).await;
                assert_eq!(out, error(ErrorKind::Internal));
                // It never jumped to something that isn't there.
                assert!(
                    !log.borrow()
                        .iter()
                        .any(|c| matches!(c, ytm::Command::Jump { .. }))
                );
            })
            .await;
    }

    #[tokio::test(start_paused = true)]
    async fn play_without_ytm_connected() {
        let (mut handle, _link) = player::channels();
        let out = execute(&mut handle, &found(&["newnewnew01"]), &play_song("x")).await;
        assert_eq!(out, error(ErrorKind::PlayerUnavailable));
    }
}

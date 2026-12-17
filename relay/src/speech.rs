//! What the skill says out loud, in the language of the request.

use ytm_alexa_protocol::{Command, ErrorKind, NowPlaying, Outcome, PlayKind, RepeatMode};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    En,
    Es,
}

impl Lang {
    /// From an Alexa locale such as `es-MX`. Anything that isn't Spanish is English.
    pub fn from_locale(locale: &str) -> Self {
        if locale.to_ascii_lowercase().starts_with("es") {
            Self::Es
        } else {
            Self::En
        }
    }

    fn pick(self, en: &str, es: &str) -> String {
        match self {
            Self::En => en,
            Self::Es => es,
        }
        .to_owned()
    }
}

/// The longest a title or name gets, so a long one doesn't become a speech.
const MAX_NAME_CHARS: usize = 80;

/// A title or name made safe to say: no control characters or markup, and not too long.
fn say(text: &str) -> String {
    let cleaned: String = text
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '<' | '>' | '&'))
        .collect();
    let cleaned = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    if cleaned.chars().count() > MAX_NAME_CHARS {
        let cut: String = cleaned.chars().take(MAX_NAME_CHARS).collect();
        format!("{}…", cut.trim_end())
    } else {
        cleaned
    }
}

fn song(lang: Lang, now: &NowPlaying) -> String {
    let (title, artist) = (say(&now.title), say(&now.artist));
    match (artist.is_empty(), lang) {
        (true, _) => title,
        (false, Lang::En) => format!("{title} by {artist}"),
        (false, Lang::Es) => format!("{title} de {artist}"),
    }
}

pub fn launch(lang: Lang) -> String {
    lang.pick(
        "Hi. Tell me what to play, for example: play Bad Bunny.",
        "Hola. Dime qué quieres escuchar, por ejemplo: pon Bad Bunny.",
    )
}

pub fn help(lang: Lang) -> String {
    lang.pick(
        "You can say: play a song, pause, next, volume up, or what's playing.",
        "Puedes decirme: pon una canción, pausa, siguiente, sube el volumen, o qué está sonando.",
    )
}

/// What Alexa says if nobody speaks after a command, before it closes the skill.
pub fn anything_else(lang: Lang) -> String {
    lang.pick("Anything else?", "¿Algo más?")
}

/// Whether the session should stay open for another command after this outcome. It
/// shouldn't when nothing more can work right now: the computer is off or ytm-rs is gone.
pub fn keeps_listening(outcome: &Outcome) -> bool {
    !matches!(
        outcome,
        Outcome::Error {
            kind: ErrorKind::BridgeOffline | ErrorKind::PlayerUnavailable | ErrorKind::Timeout
        }
    )
}

pub fn goodbye(lang: Lang) -> String {
    lang.pick("Goodbye.", "Hasta luego.")
}

pub fn not_understood(lang: Lang) -> String {
    lang.pick(
        "Sorry, I didn't get that. Try: play a song, pause, or next.",
        "No te entendí. Prueba con: pon una canción, pausa o siguiente.",
    )
}

pub fn invalid(lang: Lang) -> String {
    lang.pick("I didn't understand that.", "No entendí eso.")
}

pub fn ask_what_to_play(lang: Lang) -> String {
    lang.pick(
        "Tell me what to play, for example: play Bad Bunny.",
        "Dime qué quieres escuchar, por ejemplo: pon Bad Bunny.",
    )
}

/// The reply to `command` once the bridge gave `outcome`.
pub fn reply(lang: Lang, command: &Command, outcome: &Outcome) -> String {
    match outcome {
        Outcome::Error { kind } => failure(lang, command, *kind),
        Outcome::NowPlaying { now } => match now {
            Some(now) if now.playing => lang.pick(
                &format!("Now playing {}.", song(lang, now)),
                &format!("Suena {}.", song(lang, now)),
            ),
            Some(now) => lang.pick(
                &format!("Paused on {}.", song(lang, now)),
                &format!("En pausa: {}.", song(lang, now)),
            ),
            None => nothing_playing(lang),
        },
        Outcome::Done { playing } => done(lang, command, playing.as_ref()),
    }
}

fn nothing_playing(lang: Lang) -> String {
    lang.pick("Nothing is playing.", "No hay nada sonando.")
}

fn done(lang: Lang, command: &Command, playing: Option<&NowPlaying>) -> String {
    match command {
        Command::Play { query, kind } => match (kind, playing) {
            (PlayKind::Artist, _) => lang.pick(
                &format!("Playing music by {}.", say(query)),
                &format!("Poniendo música de {}.", say(query)),
            ),
            (_, Some(now)) => lang.pick(
                &format!("Playing {}.", song(lang, now)),
                &format!("Poniendo {}.", song(lang, now)),
            ),
            (_, None) => lang.pick("Playing.", "Listo."),
        },
        Command::Pause => lang.pick("Paused.", "Pausado."),
        Command::Resume => lang.pick("Resuming.", "Reanudando."),
        Command::Next => lang.pick("Next.", "Siguiente."),
        Command::Previous => lang.pick("Going back.", "Anterior."),
        Command::VolumeUp => lang.pick("Volume up.", "Más volumen."),
        Command::VolumeDown => lang.pick("Volume down.", "Menos volumen."),
        Command::SetVolume { percent } => lang.pick(
            &format!("Volume set to {percent} percent."),
            &format!("Volumen al {percent} por ciento."),
        ),
        Command::Like => lang.pick("Done, you like this song.", "Listo, te gusta esta canción."),
        Command::Shuffle { on: true } => lang.pick("Shuffle on.", "Aleatorio activado."),
        Command::Shuffle { on: false } => lang.pick("Shuffle off.", "Aleatorio desactivado."),
        Command::Repeat { mode } => match mode {
            RepeatMode::Off => lang.pick("Repeat off.", "Repetición desactivada."),
            RepeatMode::All => lang.pick("Repeating everything.", "Repitiendo todo."),
            RepeatMode::One => lang.pick("Repeating this song.", "Repitiendo esta canción."),
        },
        Command::WhatsPlaying => lang.pick("Done.", "Listo."),
    }
}

fn failure(lang: Lang, command: &Command, kind: ErrorKind) -> String {
    match kind {
        ErrorKind::NotFound => match command {
            Command::Play {
                kind: PlayKind::Playlist,
                ..
            } => lang.pick(
                "I can't play playlists yet.",
                "Todavía no puedo poner playlists.",
            ),
            _ => lang.pick("I couldn't find that.", "No encontré eso."),
        },
        ErrorKind::PlayerUnavailable => lang.pick(
            "I can't reach ytm-rs. Check that it is open and that remote control is on.",
            "No puedo hablar con ytm-rs. Revisa que esté abierto y con el control remoto activado.",
        ),
        ErrorKind::NothingPlaying => nothing_playing(lang),
        ErrorKind::Invalid => lang.pick("I didn't understand that.", "No entendí eso."),
        ErrorKind::Internal => lang.pick("Something went wrong.", "Algo salió mal."),
        ErrorKind::BridgeOffline => lang.pick(
            "Your computer isn't connected. Start the bridge and try again.",
            "Tu computadora no está conectada. Abre el puente y vuelve a intentar.",
        ),
        ErrorKind::Timeout => lang.pick(
            "ytm-rs didn't answer in time.",
            "ytm-rs no respondió a tiempo.",
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song_now(playing: bool) -> NowPlaying {
        NowPlaying {
            title: "Yonaguni".into(),
            artist: "Bad Bunny".into(),
            playing,
        }
    }

    #[test]
    fn the_session_stays_open_unless_nothing_can_work() {
        let error = |kind| Outcome::Error { kind };
        assert!(keeps_listening(&Outcome::Done { playing: None }));
        assert!(keeps_listening(&Outcome::NowPlaying { now: None }));
        assert!(keeps_listening(&error(ErrorKind::NotFound)));
        assert!(keeps_listening(&error(ErrorKind::NothingPlaying)));
        assert!(!keeps_listening(&error(ErrorKind::BridgeOffline)));
        assert!(!keeps_listening(&error(ErrorKind::PlayerUnavailable)));
        assert!(!keeps_listening(&error(ErrorKind::Timeout)));
        assert_ne!(anything_else(Lang::En), anything_else(Lang::Es));
    }

    #[test]
    fn locale_picks_the_language() {
        assert_eq!(Lang::from_locale("es-MX"), Lang::Es);
        assert_eq!(Lang::from_locale("ES-es"), Lang::Es);
        assert_eq!(Lang::from_locale("en-US"), Lang::En);
        assert_eq!(Lang::from_locale("de-DE"), Lang::En);
        assert_eq!(Lang::from_locale(""), Lang::En);
    }

    #[test]
    fn a_played_song_is_named_in_both_languages() {
        let play = Command::Play {
            query: "yonaguni".into(),
            kind: PlayKind::Song,
        };
        let out = Outcome::Done {
            playing: Some(song_now(true)),
        };
        assert_eq!(
            reply(Lang::En, &play, &out),
            "Playing Yonaguni by Bad Bunny."
        );
        assert_eq!(
            reply(Lang::Es, &play, &out),
            "Poniendo Yonaguni de Bad Bunny."
        );
        let artist = Command::Play {
            query: "Bad Bunny".into(),
            kind: PlayKind::Artist,
        };
        assert_eq!(
            reply(Lang::Es, &artist, &out),
            "Poniendo música de Bad Bunny."
        );
        assert_eq!(
            reply(Lang::En, &artist, &out),
            "Playing music by Bad Bunny."
        );
    }

    #[test]
    fn whats_playing_covers_playing_paused_and_nothing() {
        let ask = Command::WhatsPlaying;
        let now = |n| Outcome::NowPlaying { now: n };
        assert_eq!(
            reply(Lang::En, &ask, &now(Some(song_now(true)))),
            "Now playing Yonaguni by Bad Bunny."
        );
        assert_eq!(
            reply(Lang::Es, &ask, &now(Some(song_now(false)))),
            "En pausa: Yonaguni de Bad Bunny."
        );
        assert_eq!(reply(Lang::Es, &ask, &now(None)), "No hay nada sonando.");
    }

    #[test]
    fn every_error_has_words_in_both_languages() {
        let kinds = [
            ErrorKind::NotFound,
            ErrorKind::PlayerUnavailable,
            ErrorKind::NothingPlaying,
            ErrorKind::Invalid,
            ErrorKind::Internal,
            ErrorKind::BridgeOffline,
            ErrorKind::Timeout,
        ];
        for kind in kinds {
            for lang in [Lang::En, Lang::Es] {
                let text = reply(lang, &Command::Next, &Outcome::Error { kind });
                assert!(text.len() > 8, "{kind:?} {lang:?}: {text:?}");
            }
        }
        let playlist = Command::Play {
            query: "x".into(),
            kind: PlayKind::Playlist,
        };
        let out = Outcome::Error {
            kind: ErrorKind::NotFound,
        };
        assert_eq!(
            reply(Lang::Es, &playlist, &out),
            "Todavía no puedo poner playlists."
        );
    }

    #[test]
    fn every_command_has_a_done_reply_in_both_languages() {
        let commands = [
            Command::Pause,
            Command::Resume,
            Command::Next,
            Command::Previous,
            Command::VolumeUp,
            Command::VolumeDown,
            Command::SetVolume { percent: 40 },
            Command::Like,
            Command::Shuffle { on: true },
            Command::Shuffle { on: false },
            Command::Repeat {
                mode: RepeatMode::Off,
            },
            Command::Repeat {
                mode: RepeatMode::All,
            },
            Command::Repeat {
                mode: RepeatMode::One,
            },
        ];
        for command in &commands {
            for lang in [Lang::En, Lang::Es] {
                let text = reply(lang, command, &Outcome::Done { playing: None });
                assert!(
                    text.ends_with('.') && text.len() > 3,
                    "{command:?}: {text:?}"
                );
            }
        }
        assert_eq!(
            reply(
                Lang::Es,
                &Command::SetVolume { percent: 40 },
                &Outcome::Done { playing: None }
            ),
            "Volumen al 40 por ciento."
        );
    }

    #[test]
    fn names_are_made_safe_to_say() {
        assert_eq!(say("a <b>&\u{7}  c"), "a b c");
        assert_eq!(say("  spaced   out  "), "spaced out");
        let long = say(&"x".repeat(500));
        assert_eq!(long.chars().count(), MAX_NAME_CHARS + 1);
        assert!(long.ends_with('…'));
        let tricky = NowPlaying {
            title: "<speak>hi</speak>".into(),
            artist: String::new(),
            playing: true,
        };
        assert_eq!(song(Lang::En, &tricky), "speakhi/speak");
    }
}

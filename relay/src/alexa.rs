//! Alexa's request and response JSON, and what each request means for this skill.

use std::collections::HashMap;

use serde::Deserialize;
use serde_json::{json, Value};
use ytm_alexa_protocol::{Command, PlayKind, RepeatMode};

use crate::speech::{self, Lang};

#[derive(Deserialize)]
pub struct Envelope {
    #[serde(default)]
    session: Option<Session>,
    #[serde(default)]
    context: Option<Context>,
    request: Request,
}

#[derive(Deserialize)]
struct Session {
    application: Application,
}

#[derive(Deserialize)]
struct Context {
    #[serde(rename = "System")]
    system: System,
}

#[derive(Deserialize)]
struct System {
    application: Application,
}

#[derive(Deserialize)]
struct Application {
    #[serde(rename = "applicationId")]
    id: String,
}

#[derive(Deserialize)]
struct Request {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    timestamp: String,
    #[serde(default)]
    locale: String,
    #[serde(default)]
    intent: Option<Intent>,
}

#[derive(Deserialize)]
struct Intent {
    name: String,
    #[serde(default)]
    slots: HashMap<String, Slot>,
}

#[derive(Deserialize, Default)]
struct Slot {
    #[serde(default)]
    value: Option<String>,
    #[serde(default)]
    resolutions: Option<Resolutions>,
}

#[derive(Deserialize)]
struct Resolutions {
    #[serde(rename = "resolutionsPerAuthority", default)]
    per_authority: Vec<Authority>,
}

#[derive(Deserialize)]
struct Authority {
    status: Status,
    #[serde(default)]
    values: Vec<Resolved>,
}

#[derive(Deserialize)]
struct Status {
    code: String,
}

#[derive(Deserialize)]
struct Resolved {
    value: ResolvedValue,
}

#[derive(Deserialize)]
struct ResolvedValue {
    id: String,
}

/// What to do about a request.
#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    /// Say this. `end` closes the session; otherwise Alexa listens for a reply.
    Speak { text: String, end: bool },
    /// Send this to the bridge, and say what comes back.
    Run(Command),
    /// Alexa is closing the session and wants no speech.
    Silent,
}

impl Envelope {
    /// The skill the request is for, which must be this one's.
    pub fn application_id(&self) -> Option<&str> {
        self.context
            .as_ref()
            .map(|c| c.system.application.id.as_str())
            .or_else(|| self.session.as_ref().map(|s| s.application.id.as_str()))
    }

    pub fn timestamp(&self) -> &str {
        &self.request.timestamp
    }

    pub fn lang(&self) -> Lang {
        Lang::from_locale(&self.request.locale)
    }

    pub fn step(&self) -> Step {
        let lang = self.lang();
        let speak = |text: String, end: bool| Step::Speak { text, end };
        match self.request.kind.as_str() {
            "LaunchRequest" => speak(speech::launch(lang), false),
            "SessionEndedRequest" => Step::Silent,
            "IntentRequest" => match &self.request.intent {
                Some(intent) => intent_step(lang, intent),
                None => speak(speech::not_understood(lang), true),
            },
            _ => speak(speech::not_understood(lang), true),
        }
    }
}

fn intent_step(lang: Lang, intent: &Intent) -> Step {
    let speak = |text: String| Step::Speak { text, end: true };
    let slot = |name: &str| intent.slots.get(name);
    let text = |name: &str| {
        slot(name)
            .and_then(|s| s.value.as_deref())
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_owned)
    };
    let play = |kind: PlayKind| match text("query") {
        Some(query) => Step::Run(Command::Play { query, kind }),
        None => speak(speech::ask_what_to_play(lang)),
    };

    match intent.name.as_str() {
        "PlaySongIntent" => play(PlayKind::Song),
        "PlayArtistIntent" => play(PlayKind::Artist),
        "PlayPlaylistIntent" => play(PlayKind::Playlist),
        "AMAZON.PauseIntent" => Step::Run(Command::Pause),
        "AMAZON.ResumeIntent" => Step::Run(Command::Resume),
        "AMAZON.NextIntent" => Step::Run(Command::Next),
        "AMAZON.PreviousIntent" => Step::Run(Command::Previous),
        "AMAZON.ShuffleOnIntent" => Step::Run(Command::Shuffle { on: true }),
        "AMAZON.ShuffleOffIntent" => Step::Run(Command::Shuffle { on: false }),
        "VolumeUpIntent" => Step::Run(Command::VolumeUp),
        "VolumeDownIntent" => Step::Run(Command::VolumeDown),
        "SetVolumeIntent" => match text("percent").and_then(|p| p.parse::<u8>().ok()) {
            Some(percent) if percent <= 100 => Step::Run(Command::SetVolume { percent }),
            _ => speak(speech::invalid(lang)),
        },
        "LikeIntent" => Step::Run(Command::Like),
        "RepeatModeIntent" => match slot("mode").and_then(resolved_id).as_deref() {
            Some("off") => Step::Run(Command::Repeat {
                mode: RepeatMode::Off,
            }),
            Some("all") => Step::Run(Command::Repeat {
                mode: RepeatMode::All,
            }),
            Some("one") => Step::Run(Command::Repeat {
                mode: RepeatMode::One,
            }),
            _ => speak(speech::invalid(lang)),
        },
        "WhatsPlayingIntent" => Step::Run(Command::WhatsPlaying),
        "AMAZON.HelpIntent" => Step::Speak {
            text: speech::help(lang),
            end: false,
        },
        "AMAZON.StopIntent" | "AMAZON.CancelIntent" | "AMAZON.NavigateHomeIntent" => {
            speak(speech::goodbye(lang))
        }
        _ => speak(speech::not_understood(lang)),
    }
}

/// The id of the value a custom slot matched, if Alexa matched one.
fn resolved_id(slot: &Slot) -> Option<String> {
    slot.resolutions
        .as_ref()?
        .per_authority
        .iter()
        .filter(|a| a.status.code == "ER_SUCCESS_MATCH")
        .find_map(|a| a.values.first())
        .map(|v| v.value.id.clone())
}

/// Alexa's response. With a `reprompt` the session stays open and Alexa listens for the next
/// command, saying that text if nobody speaks; without one the session ends.
pub fn response(text: Option<&str>, reprompt: Option<&str>) -> Value {
    let Some(text) = text else {
        return json!({ "version": "1.0", "response": {} });
    };
    let speech = json!({ "type": "PlainText", "text": text });
    let mut response = json!({ "outputSpeech": speech, "shouldEndSession": reprompt.is_none() });
    if let Some(reprompt) = reprompt {
        response["reprompt"] = json!({ "outputSpeech": { "type": "PlainText", "text": reprompt } });
    }
    json!({ "version": "1.0", "response": response })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SKILL: &str = "amzn1.ask.skill.test";

    fn envelope(kind: &str, locale: &str, intent: Option<Value>) -> Envelope {
        let mut request =
            json!({ "type": kind, "timestamp": "2026-12-16T12:00:00Z", "locale": locale });
        if let Some(intent) = intent {
            request["intent"] = intent;
        }
        serde_json::from_value(json!({
            "version": "1.0",
            "session": { "application": { "applicationId": SKILL } },
            "context": { "System": { "application": { "applicationId": SKILL } } },
            "request": request,
        }))
        .unwrap()
    }

    fn intent(name: &str, slots: Value) -> Envelope {
        envelope(
            "IntentRequest",
            "es-MX",
            Some(json!({ "name": name, "slots": slots })),
        )
    }

    fn query(value: &str) -> Value {
        json!({ "query": { "name": "query", "value": value } })
    }

    #[test]
    fn envelope_exposes_the_skill_time_and_language() {
        let e = envelope("LaunchRequest", "en-US", None);
        assert_eq!(e.application_id(), Some(SKILL));
        assert_eq!(e.timestamp(), "2026-12-16T12:00:00Z");
        assert_eq!(e.lang(), Lang::En);
        // Only the session carries it, as in some older requests.
        let e: Envelope = serde_json::from_value(json!({
            "session": { "application": { "applicationId": "from-session" } },
            "request": { "type": "LaunchRequest" },
        }))
        .unwrap();
        assert_eq!(e.application_id(), Some("from-session"));
        let e: Envelope =
            serde_json::from_value(json!({ "request": { "type": "LaunchRequest" } })).unwrap();
        assert_eq!(e.application_id(), None);
    }

    #[test]
    fn playing_takes_the_query_as_said() {
        for (name, kind) in [
            ("PlaySongIntent", PlayKind::Song),
            ("PlayArtistIntent", PlayKind::Artist),
            ("PlayPlaylistIntent", PlayKind::Playlist),
        ] {
            assert_eq!(
                intent(name, query("  bad bunny ")).step(),
                Step::Run(Command::Play {
                    query: "bad bunny".into(),
                    kind
                })
            );
        }
        for empty in [
            json!({}),
            query(""),
            query("   "),
            json!({ "query": { "name": "query" } }),
        ] {
            assert!(matches!(
                intent("PlaySongIntent", empty).step(),
                Step::Speak { end: true, .. }
            ));
        }
    }

    #[test]
    fn simple_intents_map_to_their_commands() {
        let run = |name: &str| intent(name, json!({})).step();
        assert_eq!(run("AMAZON.PauseIntent"), Step::Run(Command::Pause));
        assert_eq!(run("AMAZON.ResumeIntent"), Step::Run(Command::Resume));
        assert_eq!(run("AMAZON.NextIntent"), Step::Run(Command::Next));
        assert_eq!(run("AMAZON.PreviousIntent"), Step::Run(Command::Previous));
        assert_eq!(
            run("AMAZON.ShuffleOnIntent"),
            Step::Run(Command::Shuffle { on: true })
        );
        assert_eq!(
            run("AMAZON.ShuffleOffIntent"),
            Step::Run(Command::Shuffle { on: false })
        );
        assert_eq!(run("VolumeUpIntent"), Step::Run(Command::VolumeUp));
        assert_eq!(run("VolumeDownIntent"), Step::Run(Command::VolumeDown));
        assert_eq!(run("LikeIntent"), Step::Run(Command::Like));
        assert_eq!(run("WhatsPlayingIntent"), Step::Run(Command::WhatsPlaying));
    }

    #[test]
    fn volume_percent_must_be_a_number_up_to_100() {
        let set = |v: &str| {
            intent(
                "SetVolumeIntent",
                json!({ "percent": { "name": "percent", "value": v } }),
            )
            .step()
        };
        assert_eq!(set("40"), Step::Run(Command::SetVolume { percent: 40 }));
        assert_eq!(set("0"), Step::Run(Command::SetVolume { percent: 0 }));
        assert_eq!(set("100"), Step::Run(Command::SetVolume { percent: 100 }));
        for bad in ["101", "300", "-5", "loud", "", "4.5", "?"] {
            assert!(matches!(set(bad), Step::Speak { end: true, .. }), "{bad:?}");
        }
        assert!(matches!(
            intent("SetVolumeIntent", json!({})).step(),
            Step::Speak { .. }
        ));
    }

    fn repeat_slot(code: &str, id: &str) -> Value {
        json!({ "mode": { "name": "mode", "value": "esta canción", "resolutions": { "resolutionsPerAuthority": [
            { "status": { "code": code }, "values": [{ "value": { "name": "esta canción", "id": id } }] }
        ] } } })
    }

    #[test]
    fn repeat_uses_the_id_alexa_resolved() {
        let step = |slots| intent("RepeatModeIntent", slots).step();
        assert_eq!(
            step(repeat_slot("ER_SUCCESS_MATCH", "one")),
            Step::Run(Command::Repeat {
                mode: RepeatMode::One
            })
        );
        assert_eq!(
            step(repeat_slot("ER_SUCCESS_MATCH", "all")),
            Step::Run(Command::Repeat {
                mode: RepeatMode::All
            })
        );
        assert_eq!(
            step(repeat_slot("ER_SUCCESS_MATCH", "off")),
            Step::Run(Command::Repeat {
                mode: RepeatMode::Off
            })
        );
        // No match, an id we don't know, or no resolution at all.
        assert!(matches!(
            step(repeat_slot("ER_SUCCESS_NO_MATCH", "one")),
            Step::Speak { .. }
        ));
        assert!(matches!(
            step(repeat_slot("ER_SUCCESS_MATCH", "twice")),
            Step::Speak { .. }
        ));
        assert!(matches!(
            step(json!({ "mode": { "name": "mode", "value": "one" } })),
            Step::Speak { .. }
        ));
        assert!(matches!(step(json!({})), Step::Speak { .. }));
    }

    #[test]
    fn launch_help_stop_and_the_unknown() {
        assert!(matches!(
            envelope("LaunchRequest", "es-MX", None).step(),
            Step::Speak { end: false, .. }
        ));
        assert!(matches!(
            intent("AMAZON.HelpIntent", json!({})).step(),
            Step::Speak { end: false, .. }
        ));
        for name in [
            "AMAZON.StopIntent",
            "AMAZON.CancelIntent",
            "AMAZON.NavigateHomeIntent",
        ] {
            assert!(
                matches!(
                    intent(name, json!({})).step(),
                    Step::Speak { end: true, .. }
                ),
                "{name}"
            );
        }
        for name in ["AMAZON.FallbackIntent", "NoSuchIntent"] {
            assert!(
                matches!(
                    intent(name, json!({})).step(),
                    Step::Speak { end: true, .. }
                ),
                "{name}"
            );
        }
        assert_eq!(
            envelope("SessionEndedRequest", "es-MX", None).step(),
            Step::Silent
        );
        assert!(matches!(
            envelope("Alexa.Presentation.APL.UserEvent", "es-MX", None).step(),
            Step::Speak { .. }
        ));
        assert!(matches!(
            envelope("IntentRequest", "es-MX", None).step(),
            Step::Speak { .. }
        ));
    }

    #[test]
    fn responses_are_what_alexa_expects() {
        let ending = response(Some("Hola."), None);
        assert_eq!(ending["version"], "1.0");
        assert_eq!(
            ending["response"]["outputSpeech"],
            json!({ "type": "PlainText", "text": "Hola." })
        );
        assert_eq!(ending["response"]["shouldEndSession"], true);
        assert!(ending["response"].get("reprompt").is_none());
        let open = response(Some("Pausado."), Some("¿Algo más?"));
        assert_eq!(open["response"]["shouldEndSession"], false);
        assert_eq!(open["response"]["outputSpeech"]["text"], "Pausado.");
        assert_eq!(
            open["response"]["reprompt"]["outputSpeech"]["text"],
            "¿Algo más?"
        );
        assert_eq!(
            response(None, None),
            json!({ "version": "1.0", "response": {} })
        );
    }

    #[test]
    fn envelopes_with_extra_fields_still_parse() {
        let real = json!({
            "version": "1.0",
            "session": { "new": true, "sessionId": "x", "application": { "applicationId": SKILL }, "user": { "userId": "u" } },
            "context": { "System": { "application": { "applicationId": SKILL }, "device": { "deviceId": "d" } } },
            "request": { "type": "IntentRequest", "requestId": "r", "timestamp": "2026-12-16T12:00:00Z", "locale": "en-US",
                         "intent": { "name": "AMAZON.PauseIntent", "confirmationStatus": "NONE" }, "dialogState": "STARTED" },
        });
        let e: Envelope = serde_json::from_value(real).unwrap();
        assert_eq!(e.step(), Step::Run(Command::Pause));
    }
}

//! Checks the skill package (`skill/skill-package`) against the rules Alexa enforces when it
//! builds a model, which the ASK CLI would only report after an upload, and against this
//! project's own: every locale offers the same intents, and the repeat modes spell what the
//! protocol does. It reads the files as plain JSON; the protocol types are not involved.

use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::path::PathBuf;

use serde_json::Value;

const LOCALES: [&str; 2] = ["en-US", "es-MX"];

/// What the skill must understand. Each one becomes a `ytm_alexa_protocol::Command`.
const INTENTS: [&str; 15] = [
    "AMAZON.PauseIntent",
    "AMAZON.ResumeIntent",
    "AMAZON.NextIntent",
    "AMAZON.PreviousIntent",
    "AMAZON.ShuffleOnIntent",
    "AMAZON.ShuffleOffIntent",
    "PlaySongIntent",
    "PlayArtistIntent",
    "PlayPlaylistIntent",
    "VolumeUpIntent",
    "VolumeDownIntent",
    "SetVolumeIntent",
    "LikeIntent",
    "RepeatModeIntent",
    "WhatsPlayingIntent",
];

fn package() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../skill/skill-package")
}

fn read(path: PathBuf) -> Value {
    let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn language_model(locale: &str) -> Value {
    let file = package().join(format!("interactionModels/custom/{locale}.json"));
    read(file)["interactionModel"]["languageModel"].clone()
}

/// The `{slot}` names in a sample utterance.
fn slots_in(sample: &str) -> Vec<&str> {
    sample
        .split('{')
        .skip(1)
        .map(|rest| rest.split('}').next().unwrap_or_default())
        .collect()
}

fn intents(model: &Value) -> &Vec<Value> {
    model["intents"].as_array().expect("intents")
}

#[test]
fn every_locale_has_the_same_intents_and_all_the_needed_ones() {
    let mut sets = Vec::new();
    for locale in LOCALES {
        let model = language_model(locale);
        let names: Vec<&str> = intents(&model)
            .iter()
            .map(|i| i["name"].as_str().unwrap())
            .collect();
        let unique: BTreeSet<_> = names.iter().map(|n| (*n).to_owned()).collect();
        assert_eq!(
            unique.len(),
            names.len(),
            "{locale}: an intent is declared twice"
        );
        for needed in INTENTS {
            assert!(unique.contains(needed), "{locale}: missing {needed}");
        }
        for required in [
            "AMAZON.CancelIntent",
            "AMAZON.HelpIntent",
            "AMAZON.StopIntent",
        ] {
            assert!(unique.contains(required), "{locale}: missing {required}");
        }
        sets.push(unique);
    }
    assert_eq!(sets[0], sets[1], "the locales differ in their intents");
}

#[test]
fn invocation_name_has_two_lowercase_words() {
    for locale in LOCALES {
        let name = language_model(locale)["invocationName"]
            .as_str()
            .unwrap()
            .to_owned();
        assert_eq!(name, "rust music", "{locale}");
        assert!(name.split(' ').count() >= 2);
        assert!(name.chars().all(|c| c.is_lowercase() || c == ' '));
    }
}

#[test]
fn sample_utterances_follow_alexas_rules() {
    for locale in LOCALES {
        let model = language_model(locale);
        let declared_types: HashSet<&str> = model["types"]
            .as_array()
            .map(|t| t.iter().map(|t| t["name"].as_str().unwrap()).collect())
            .unwrap_or_default();
        let mut seen: HashSet<String> = HashSet::new();

        for intent in intents(&model) {
            let name = intent["name"].as_str().unwrap();
            if !name.starts_with("AMAZON.") {
                assert!(
                    name.chars().all(char::is_alphabetic),
                    "{locale}: odd intent name {name}"
                );
            }
            let slots: Vec<(&str, &str)> = intent["slots"]
                .as_array()
                .map(|s| {
                    s.iter()
                        .map(|s| (s["name"].as_str().unwrap(), s["type"].as_str().unwrap()))
                        .collect()
                })
                .unwrap_or_default();
            for (slot, ty) in &slots {
                assert!(
                    ty.starts_with("AMAZON.") || declared_types.contains(ty),
                    "{locale}: {name}.{slot} has an unknown type {ty}"
                );
            }

            let mut used: HashSet<&str> = HashSet::new();
            for sample in intent["samples"].as_array().unwrap() {
                let sample = sample.as_str().unwrap();
                let at = format!("{locale}: {name}: {sample:?}");
                // Letters, spaces, apostrophes and hyphens only: no digits or punctuation.
                assert!(
                    sample
                        .chars()
                        .all(|c| c.is_alphabetic() || matches!(c, ' ' | '\'' | '-' | '{' | '}')),
                    "{at} has characters Alexa refuses"
                );
                assert_eq!(sample, sample.to_lowercase(), "{at} should be lowercase");
                assert!(
                    seen.insert(sample.to_owned()),
                    "{at} is in two intents, or twice"
                );

                let in_sample = slots_in(sample);
                for slot in &in_sample {
                    let Some((_, ty)) = slots.iter().find(|(n, _)| n == slot) else {
                        panic!("{at} uses an undeclared slot {slot}");
                    };
                    used.insert(slot);
                    if *ty == "AMAZON.SearchQuery" {
                        // One phrase slot, with words around it, and no company from other slots.
                        assert_eq!(in_sample.len(), 1, "{at}: a SearchQuery slot must be alone");
                        assert!(
                            sample.replace(&format!("{{{slot}}}"), "").trim().len() > 1,
                            "{at}: a SearchQuery slot needs a carrier phrase"
                        );
                    }
                }
            }
            for (slot, _) in &slots {
                assert!(
                    used.contains(slot),
                    "{locale}: {name}.{slot} is never used in a sample"
                );
            }
        }
    }
}

#[test]
fn repeat_modes_are_the_protocols() {
    for locale in LOCALES {
        let model = language_model(locale);
        let ty = model["types"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == "RepeatMode")
            .unwrap();
        let ids: Vec<&str> = ty["values"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v["id"].as_str().unwrap())
            .collect();
        // These are the `RepeatMode` variants, as `serde` spells them.
        assert_eq!(ids, ["off", "all", "one"], "{locale}");
    }
}

#[test]
fn manifest_is_ready_for_the_ask_cli_without_secrets() {
    let manifest = read(package().join("skill.json"));
    let manifest = &manifest["manifest"];
    for locale in LOCALES {
        let info = &manifest["publishingInformation"]["locales"][locale];
        assert!(info["name"].is_string(), "{locale}: no name");
        let phrases = info["examplePhrases"].as_array().unwrap();
        assert!(!phrases.is_empty());
        for phrase in phrases {
            let phrase = phrase.as_str().unwrap().to_lowercase();
            assert!(phrase.starts_with("alexa, "), "{locale}: {phrase}");
            assert!(phrase.contains("rust music"), "{locale}: {phrase}");
        }
        let description = info["description"].as_str().unwrap();
        assert!(
            description.contains("YouTube"),
            "{locale}: the no-affiliation notice is gone"
        );
    }
    // Amazon refuses a manifest whose category is not on its list (the first deploy did).
    // https://developer.amazon.com/en-US/docs/alexa/smapi/skill-manifest.html, "Category enumeration".
    const CATEGORIES: [&str; 5] = [
        "STREAMING_SERVICE",
        "MUSIC_AND_AUDIO_ACCESSORIES",
        "MUSIC_AND_AUDIO_KNOWLEDGE_AND_TRIVIA",
        "MUSIC_INFO_REVIEWS_AND_RECOGNITION_SERVICE",
        "SMART_HOME",
    ];
    let category = manifest["publishingInformation"]["category"]
        .as_str()
        .unwrap();
    assert!(
        CATEGORIES.contains(&category),
        "{category} is not a category Amazon accepts (see the list in this test)"
    );
    // A placeholder to fill in, never a real address.
    let uri = manifest["apis"]["custom"]["endpoint"]["uri"]
        .as_str()
        .unwrap();
    assert!(
        uri.starts_with("https://YOUR-"),
        "the endpoint must stay a placeholder: {uri}"
    );
}

# Changelog

All notable changes are listed here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[semantic versioning](https://semver.org/). A release's notes are the section of its version.

## [Unreleased]

### Added

- Bridge: connects outward to the relay, talks to ytm-rs, searches YouTube Music and plays
  songs and artists. `--version`, `--debug` and `--search`.
- Relay: a Cloudflare Worker in Rust that forwards commands to the bridge, and `/alexa`, the
  skill's endpoint, which checks Amazon's signature before acting.
- Skill: the voice model and manifest for `es-MX` and `en-US` (invocation name "rust music").
- Install guide in English and Spanish.

### Known limitations

- With Alexa+ on, Alexa may refuse the skill ("not supported on this device"). Leave Alexa+ or say
  "skill" after the name.
- Alexa sometimes opens something else instead of the skill; it is how it recognizes the name.
- "Play X" needs a ytm-rs newer than 0.4.2 (the `enqueue` command).

### Not yet

- Playlists (the bridge answers that it can't).
- Audio on the Echo itself (later phases).
- The whole chain has not been run with a real Echo and a real ytm-rs.

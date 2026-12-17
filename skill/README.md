# Skill

The Alexa side: the voice model and the manifest, as an [ASK CLI](https://developer.amazon.com/en-US/docs/alexa/smapi/quick-start-alexa-skills-kit-command-line-interface.html)
v2 project. The backend that answers Alexa's requests (a Rust Worker) is a separate issue and
will live next to this folder.

```
skill/
  ask-resources.json                         ASK CLI project file
  skill-package/
    skill.json                               manifest (names, examples, endpoint)
    interactionModels/custom/en-US.json      what people say, in English
    interactionModels/custom/es-MX.json      the same, in Mexican Spanish
```

The invocation name is **"rust music"**. It is provisional: it is one field,
`invocationName`, in each model file.

## What each intent becomes

The backend turns an intent into a `Command` of the `protocol/` crate and sends it to the relay.

| Intent | Slots | Command |
| --- | --- | --- |
| `PlaySongIntent` | `query` (search text) | `Play { query, kind: Song }` |
| `PlayArtistIntent` | `query` | `Play { query, kind: Artist }` |
| `PlayPlaylistIntent` | `query` | `Play { query, kind: Playlist }` (not supported by the bridge yet) |
| `AMAZON.PauseIntent` | | `Pause` |
| `AMAZON.ResumeIntent` | | `Resume` |
| `AMAZON.NextIntent` | | `Next` |
| `AMAZON.PreviousIntent` | | `Previous` |
| `VolumeUpIntent` | | `VolumeUp` |
| `VolumeDownIntent` | | `VolumeDown` |
| `SetVolumeIntent` | `percent` (number) | `SetVolume { percent }` |
| `LikeIntent` | | `Like` |
| `AMAZON.ShuffleOnIntent` | | `Shuffle { on: true }` |
| `AMAZON.ShuffleOffIntent` | | `Shuffle { on: false }` |
| `RepeatModeIntent` | `mode` (`off`, `all`, `one`) | `Repeat { mode }` |
| `WhatsPlayingIntent` | | `WhatsPlaying` |

`RepeatModeIntent` resolves `mode` to its id, so "this song", "esta canción" and "one" all arrive
as `one`.

## Before you deploy

- **Endpoint.** `skill-package/skill.json` has a placeholder URL. Put in the address of your
  skill backend before `ask deploy`, and do not commit it. `sslCertificateType` is `Wildcard`,
  which is fine for a skill in development and not for one that is published; if Alexa rejects
  it, try `Trusted`.
- **Never published.** The skill stays in development mode, in your own Amazon developer
  account, so it needs no certification and only your own devices can use it.
- **Utterances.** Free-text slots (`AMAZON.SearchQuery`) take one slot per phrase and a carrier
  phrase, which is why "play {query}" and "pon {query}" are written the way they are.

## Checks

`cargo test -p ytm-alexa-protocol --test skill_package` checks the files against the rules Alexa
enforces when it builds a model (allowed characters, no phrase listed in two intents, one
`SearchQuery` slot per phrase and so on), that both locales offer the same intents, and that
the repeat modes are the ones the protocol knows. It runs in CI. It does not replace trying the
model in the Alexa developer console, which this project has not done yet.

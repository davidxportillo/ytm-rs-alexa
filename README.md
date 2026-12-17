# ytm-rs-alexa

Control [ytm-rs](https://github.com/grapedjuice/ytm-rs) with your voice through Alexa.

> **Unofficial and experimental.** This is an open-source addon for ytm-rs. It is not
> affiliated with, endorsed by, or sponsored by YouTube, Google, Amazon, or the ytm-rs
> project. YouTube Music and Alexa are trademarks of their respective owners.

[Leer en español](README.es.md)

## Status

**Phase 1: voice control, in progress.** The bridge, relay and skill are written and tested
piece by piece; the whole chain has not been run with a real Echo yet. To set it up, read the
[install guide](docs/install.md). See [ROADMAP.md](ROADMAP.md) (in Spanish) for the full plan.

## What it will do

In phase 1 you will say things like:

- "Alexa, ask rust music to play Bad Bunny"
- "Alexa, tell rust music to pause" / "to skip" / "to turn the volume up"
- "Alexa, ask rust music what's playing"

The music keeps playing on your computer, or on the AirPlay speaker you picked in ytm-rs.
The Echo only carries your voice. "rust music" is a provisional invocation name.

Later phases explore playing audio on the Echo itself. They are experimental and may not
all happen.

## How it works

```mermaid
flowchart LR
  E["Echo"] -->|voice| S["Alexa skill"]
  S -->|command| R["Relay<br/>Cloudflare Workers"]
  R -->|WebSocket, opened by the bridge| B["Bridge (Rust)<br/>on your computer"]
  B -->|ws://127.0.0.1:26540| Y["ytm-rs"]
```

- **skill/**: the voice interaction model (`es-MX`, `en-US`) and the skill backend.
- **relay/**: a Cloudflare Worker written in Rust. It forwards commands to your bridge.
- **bridge/**: a Rust program that runs next to ytm-rs. It connects outward to the relay
  (no open ports, works behind CGNAT), searches songs from your home IP, and talks to ytm-rs.
- **protocol/**: the messages shared by the bridge and the relay.

Skill, relay, and bridge share a secret token that you generate. It never goes in the repo.

## Requirements (planned)

- ytm-rs with remote control enabled (Settings › Connections).
- An Amazon developer account and an Alexa device. The skill runs in development mode
  and is never published to the Alexa store.
- A free Cloudflare account for the relay.

## Development

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## Credits and license

Built to work with [ytm-rs](https://github.com/grapedjuice/ytm-rs) by grapedjuice. The relay
is adapted from the ytm-rs "Jam" server, and adapted files say so in a comment.

Licensed under the [GNU GPL v3.0](LICENSE), the same license as ytm-rs.

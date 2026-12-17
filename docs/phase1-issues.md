# Phase 1 issues

Ready to create on GitHub. Suggested labels: `phase-1`, plus `bridge`, `relay`, `skill`,
`docs` or `security`. Order is a suggested build order; each issue is one small PR.

1. **bridge: ytm-rs WebSocket client** (`bridge`)
   Connect to `ws://127.0.0.1:26540` (no `Origin` header), parse snapshots, print them, and
   send commands typed in the terminal. Reconnect with backoff. Tests for snapshot and
   command (de)serialization against the protocol in ytm-rs `src/remote.rs`.

2. **protocol: bridge↔relay message types** (`bridge`, `relay`)
   Shared crate that compiles for the host and `wasm32-unknown-unknown`. Commands, results,
   now-playing state, protocol version, and size limits.

3. **relay: Worker skeleton with one Durable Object per user** (`relay`)
   workers-rs project adapted from ytm-rs `server/` (keep the origin comment), SQLite-backed
   Durable Object, wrangler config, and local `wrangler dev` instructions. Enable the relay CI job.

4. **relay: token auth** (`relay`, `security`)
   Shared secret checked in constant time for the skill request and the bridge WebSocket.
   Reject missing or wrong tokens before waking the Durable Object. Never log the token.

5. **bridge: relay connection** (`bridge`)
   Outbound WebSocket with token, keepalive (`ping`/`pong`), reconnect with backoff, and
   config from env vars or an ignored `bridge.toml` with a documented `bridge.example.toml`.

6. **relay: forward commands and state** (`relay`)
   Skill request → Durable Object → bridge, with a timeout and a clear error when no bridge
   is connected. Keep the last now-playing state for "what's playing".

7. **bridge: playback commands** (`bridge`)
   Map pause/resume (`toggle` only when the state needs it), next, previous, volume,
   like, shuffle, and repeat to ytm-rs commands, using the latest snapshot to avoid
   toggling the wrong way.

8. **bridge: song search** (`bridge`)
   Search from the home IP and return a video ID. Then `enqueue` with `"next": true` and
   `next`. Decide the search source and how to handle no results. Artist and playlist
   requests may split into follow-up issues.

9. **bridge: what's playing** (`bridge`)
   Build a short spoken answer from the snapshot (title and artist), in the requested locale.

10. **skill: interaction model** (`skill`)
    `es-MX` and `en-US` models for the phase 1 commands, invocation name "rust music"
    (provisional), ASK CLI-ready `skill.json`.

11. **skill: Worker backend** (`skill`, `security`)
    Rust Worker that handles Alexa requests, verifies the request signature and timestamp,
    calls the relay, and answers with short spoken replies in both locales.

12. **docs: install guide (EN/ES)** (`docs`)
    Step by step with screenshots: enable ytm-rs remote control, deploy the relay, generate
    the token, create the skill with the ASK CLI, run the bridge. Troubleshooting section.

13. **bridge: release binaries** (`bridge`)
    GitHub Actions release for Windows, macOS, and Linux with changelog.

14. **demo and v0.1 release** (`docs`)
    20 to 30 second demo video at the top of the README, tag v0.1, and mark phase 1 done in
    `ROADMAP.md`.

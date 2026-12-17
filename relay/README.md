# Relay

A Cloudflare Worker written in Rust with [workers-rs](https://github.com/cloudflare/workers-rs),
adapted from the ytm-rs "Jam" server (`server/` in ytm-rs, GPL-3.0). One SQLite-backed Durable
Object (`Home`) holds the bridge's WebSocket, which makes it fit the Workers free plan.

Status: skeleton. The bridge can connect to `/bridge`, and `/status` says whether it is
connected. Authentication and forwarding the skill's commands are separate issues.

## Develop

You need Rust with the `wasm32-unknown-unknown` target and Node 22.19 or newer (for `npx`). Wrangler builds
the Worker through `worker-build`.

```sh
rustup target add wasm32-unknown-unknown
cd relay
npx wrangler dev          # serves http://127.0.0.1:8787, no account needed
cargo clippy --target wasm32-unknown-unknown -- -D warnings
```

This crate is not part of the root Cargo workspace on purpose: it only builds for wasm32.

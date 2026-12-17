# Relay

A Cloudflare Worker written in Rust with [workers-rs](https://github.com/cloudflare/workers-rs),
adapted from the ytm-rs "Jam" server (`server/` in ytm-rs, GPL-3.0). One SQLite-backed Durable
Object (`Home`) holds the bridge's WebSocket, which makes it fit the Workers free plan.

## Routes

All but `/` need the token (see below).

| Route | What it does |
| --- | --- |
| `GET /bridge` (WebSocket) | The bridge connects here. One at a time: a newer one replaces the old one (close code 4000). A protocol version the relay doesn't know is closed with 4001. |
| `POST /command` | The skill sends a `Command` (see `protocol/`) as JSON and gets an `Outcome` back as JSON. |
| `GET /status` | `{"bridge_connected": true|false}` |

`/command` forwards the command to the bridge and waits up to 6 seconds, because Alexa gives a
skill about 8. The body is always an `Outcome`; the status says how it went:

| Status | Outcome | When |
| --- | --- | --- |
| 200 | whatever the bridge answered | the bridge answered |
| 400 | `error` / `invalid` | the body isn't a valid command |
| 503 | `error` / `bridge_offline` | no bridge is connected, or it left while the request waited |
| 504 | `error` / `timeout` | the bridge didn't answer in time |

`whats_playing` is answered from the state the bridge last reported, without asking it. That
state is dropped when the bridge disconnects.

## Token

Every route except `/` needs `Authorization: Bearer <token>`, where the token is the `TOKEN`
secret shared by the skill, the relay and the bridge. The check runs in the Worker, before the
Durable Object wakes up. If `TOKEN` is missing or shorter than 32 characters the relay answers
500 to everything instead of running open.

```sh
openssl rand -hex 32                  # make a token
cp .dev.vars.example .dev.vars        # local: paste it in .dev.vars (git ignores it)
npx wrangler secret put TOKEN         # deployed: paste it when asked
```

Never commit the token or log it.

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

# Install guide

> **Unofficial and experimental.** Not affiliated with YouTube, Google, Amazon or the ytm-rs
> project. [Leer en español](install.es.md)
>
> **Honest status:** every piece has been tested on its own, with fakes standing in for the
> others. The whole chain, with a real Echo and a real ytm-rs, has not been run yet. Expect
> to find rough edges, and please report them.

You will set up three things, each in your own account: a relay on Cloudflare (free), a bridge
on the computer that runs ytm-rs, and an Alexa skill in development mode. The skill is never
published; only the Echo devices signed in to your Amazon account can use it.

You need: [ytm-rs](https://github.com/grapedjuice/ytm-rs), a free
[Cloudflare](https://dash.cloudflare.com/sign-up) account, an
[Amazon developer](https://developer.amazon.com/) account (the same login as your Echo), Rust
(stable) with the `wasm32-unknown-unknown` target, and Node.js 22 or newer.

```sh
git clone https://github.com/davidxportillo/ytm-rs-alexa   # or your fork
cd ytm-rs-alexa
```

## 1. Make a token

One secret shared by the relay and the bridge. Keep it out of git.

```sh
openssl rand -hex 32
```

Without `openssl`, any 32 or more random characters will do (a password manager can make them).

## 2. Turn on remote control in ytm-rs

In ytm-rs, open Settings › Connections and turn on remote control. It is off by default and
listens only on `127.0.0.1:26540` of your own computer.

Voice "play X" needs a recent ytm-rs: the `enqueue` command, which it relies on, is in the
0.4.3 nightly builds and later. Version 0.4.2 answers pause, next, volume and the like, but it
silently ignores `enqueue`, so "play X" fails with "Something went wrong". Check the version of your install (on Windows,
the file properties of ytm-rs.exe).

## 3. Deploy the relay

```sh
cd relay
npx wrangler login
npx wrangler deploy
```

The first build takes a few minutes (it compiles `worker-build`). When it ends it prints the
Worker's address, like `https://ytm-alexa-relay.YOUR-SUBDOMAIN.workers.dev`. Keep it.

If wrangler says it could not register a `workers.dev` subdomain, open the Workers page of the
Cloudflare dashboard, pick a name there (it becomes part of your relay's address), and run
`npx wrangler deploy` again. The first minutes after a new subdomain, the address may fail with
a TLS error until Cloudflare issues its certificate; wait a few minutes.

Give it the token:

```sh
npx wrangler secret put TOKEN
```

Check it. `bridge_connected` is `false` because no bridge is running yet:

```sh
curl -H "Authorization: Bearer YOUR_TOKEN" https://ytm-alexa-relay.YOUR-SUBDOMAIN.workers.dev/status
```

## 4. Run the bridge

```sh
cd ..                                  # back to the repo root
cp bridge.example.toml bridge.toml     # git ignores bridge.toml
```

Edit `bridge.toml`: set `relay_url` to your Worker's address with `wss://` and `/bridge`
(`wss://ytm-alexa-relay.YOUR-SUBDOMAIN.workers.dev/bridge`) and `token` to your token. Then,
with ytm-rs open:

```sh
cargo run --release -p ytm-alexa-bridge
```

Run it again with the same `/status` request as before: `bridge_connected` should now be
`true`. The bridge reconnects by itself if the network drops or the relay restarts. It opens
no ports. `--debug` shows what it sends and receives. To try the search alone:
`cargo run --release -p ytm-alexa-bridge -- --search bad bunny`.

Instead of building, you can download the archive for your system from the project's Releases
page, once there is one (Windows, macOS and Linux x86_64; macOS on Apple silicon too). Check it
against `SHA256SUMS`, unpack it, put your `bridge.toml` next to the program and run
`ytm-alexa-bridge`. `ytm-alexa-bridge --version` says which release it is. The programs are not code-signed, so
Windows SmartScreen ("More info" › "Run anyway") or macOS Gatekeeper (right-click › Open, or
`xattr -d com.apple.quarantine ytm-alexa-bridge`) may stop it the first time. Building it
yourself avoids that.

## 5. Create the skill

Install the [ASK CLI](https://developer.amazon.com/en-US/docs/alexa/smapi/quick-start-alexa-skills-kit-command-line-interface.html)
and link it to your developer account:

```sh
npm install -g ask-cli
ask configure
```

In `skill/skill-package/skill.json`, replace the placeholder endpoint
`https://YOUR-RELAY.YOUR-SUBDOMAIN.workers.dev/alexa` with your relay's address followed by
`/alexa`. Do not commit that change. Then:

```sh
cd skill
ask deploy
```

`ask deploy` creates the skill and prints its ID, which starts with `amzn1.ask.skill.`. (It
is also in the Alexa developer console, and in `skill/.ask/ask-states.json` if your ASK CLI version writes it.) Tell the relay,
so it only accepts requests for your skill:

```sh
cd ../relay
npx wrangler secret put ALEXA_SKILL_ID
```

Until you set it the relay refuses every Alexa request.

If the console says the endpoint's certificate is not accepted, set `sslCertificateType` to
`Trusted` in `skill.json` and deploy again.

## 6. Try it

Say "Alexa, ask rust music to play Bad Bunny" (in Spanish: "Alexa, pídele a rust music que
ponga Bad Bunny"). You can also type the phrase in the Test tab of the Alexa developer console.
The music plays on the computer, not on the Echo. The full list of phrases is in
[`skill/`](../skill/skill-package/interactionModels/custom/en-US.json).

**Alexa+ can block it.** In our tests, with Alexa+ on, Alexa refused the skill with "Sorry, that is
not supported on this device" (in Spanish, "este dispositivo no es compatible"), sometimes and not
others, without ever calling the relay, while the developer console worked. After leaving Alexa+
(say "Alexa, exit Alexa+", or follow Amazon's steps) it worked every time. This is what we saw on
one account, not something Amazon documents, and Alexa+ may be fixed in the future. If you can't
leave it, adding the word "skill" at the end ("Alexa, open rust music skill") made it work in our
tests. Use "ask ..." or "pídele a ...", not only "open", if Alexa treats the name as an app.

The skill stays open after a command, so you can follow with "pause", "next" or "volume up"
without saying its name again. It closes itself after a few seconds of silence.

Every command starts with the skill's name, as in "Alexa, tell rust music to pause", because
Alexa lets a skill act only while you are talking to it.

## When something fails

| What Alexa says | What it means |
| --- | --- |
| "Your computer isn't connected." | The bridge isn't running, or can't reach the relay. Check `/status`, the token and `relay_url`. |
| "I can't reach ytm-rs." | ytm-rs is closed, or remote control is off (step 2). |
| "ytm-rs didn't answer in time." | The relay waits 6 seconds; the song search or ytm-rs was too slow. Try again. |
| "I couldn't find that." | The search found nothing. Say it differently. |
| "I can't play playlists yet." | Playlists are not supported by the bridge yet. |
| "There was a problem with the requested skill's response" (Alexa's own words) | The relay refused or failed. Run `npx wrangler tail` in `relay/` and look for `alexa request refused`; it names the check that failed. Usual causes are a wrong `ALEXA_SKILL_ID` or an endpoint that doesn't end in `/alexa`. |

To change the invocation name, edit `invocationName` in both files of
`skill/skill-package/interactionModels/custom/` and deploy again. No code changes.

## Privacy

The relay sees your commands and the title and artist of the current song (to answer "what's
playing"). It keeps nothing on disk. The song search runs on your computer, from your own IP.
The token and `bridge.toml` never leave your machines.

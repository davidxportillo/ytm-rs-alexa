//! Settings: a `bridge.toml` file, with environment variables taking precedence.

use std::fmt;

use anyhow::{Result, bail};
use serde::Deserialize;

use crate::ytm::DEFAULT_URL;

/// The relay refuses shorter tokens, so there is no point in sending one.
const MIN_TOKEN_LEN: usize = 32;

pub const ENV_RELAY_URL: &str = "YTM_ALEXA_RELAY_URL";
pub const ENV_TOKEN: &str = "YTM_ALEXA_TOKEN";
pub const ENV_YTM_URL: &str = "YTM_ALEXA_YTM_URL";

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct File {
    relay_url: Option<String>,
    token: Option<String>,
    ytm_url: Option<String>,
}

pub struct Config {
    /// `wss://<your relay>/bridge`
    pub relay_url: String,
    pub token: String,
    /// ytm-rs's remote control.
    pub ytm_url: String,
}

// Never print the token, even by accident in a `{:?}`.
impl fmt::Debug for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Config")
            .field("relay_url", &self.relay_url)
            .field("token", &"<hidden>")
            .field("ytm_url", &self.ytm_url)
            .finish()
    }
}

impl Config {
    /// `file` is the text of `bridge.toml`, if there is one. `env` looks up a variable.
    pub fn load(file: Option<&str>, env: impl Fn(&str) -> Option<String>) -> Result<Self> {
        let file: File = match file {
            Some(text) => toml::from_str(text).map_err(|e| anyhow::anyhow!("bridge.toml: {e}"))?,
            None => File::default(),
        };
        let pick = |name: &str, from_file: Option<String>| {
            env(name).filter(|v| !v.is_empty()).or(from_file)
        };

        let Some(relay_url) = pick(ENV_RELAY_URL, file.relay_url) else {
            bail!("no relay URL: set relay_url in bridge.toml or {ENV_RELAY_URL}");
        };
        let Some(token) = pick(ENV_TOKEN, file.token) else {
            bail!("no token: set token in bridge.toml or {ENV_TOKEN}");
        };
        let ytm_url = pick(ENV_YTM_URL, file.ytm_url).unwrap_or_else(|| DEFAULT_URL.to_owned());

        check_relay_url(&relay_url)?;
        if token.len() < MIN_TOKEN_LEN {
            bail!(
                "the token must have at least {MIN_TOKEN_LEN} characters (try `openssl rand -hex 32`)"
            );
        }
        if !ytm_url.starts_with("ws://") {
            bail!("ytm_url must start with ws:// (ytm-rs listens without TLS)");
        }
        Ok(Self {
            relay_url,
            token,
            ytm_url,
        })
    }
}

/// The token travels in a header, so a URL that isn't encrypted is only fine on this machine.
fn check_relay_url(url: &str) -> Result<()> {
    if !url.ends_with("/bridge") {
        bail!("relay_url must end in /bridge, like wss://your-relay.workers.dev/bridge");
    }
    if url.starts_with("wss://") {
        return Ok(());
    }
    if let Some(rest) = url.strip_prefix("ws://") {
        let host = match rest.strip_prefix('[') {
            // An IPv6 address has colons of its own: `[::1]:8787`.
            Some(inner) => rest
                .get(..inner.find(']').map_or(0, |i| i + 2))
                .unwrap_or_default(),
            None => rest.split(['/', ':']).next().unwrap_or_default(),
        };
        if matches!(host, "127.0.0.1" | "localhost" | "[::1]") {
            return Ok(());
        }
        bail!("relay_url uses ws:// to {host}, which would send the token unencrypted; use wss://");
    }
    bail!("relay_url must start with wss:// (or ws:// for 127.0.0.1)");
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN: &str = "0123456789abcdef0123456789abcdef";

    fn no_env(_: &str) -> Option<String> {
        None
    }

    fn file(extra: &str) -> String {
        format!(
            "relay_url = \"wss://relay.example.workers.dev/bridge\"\ntoken = \"{TOKEN}\"\n{extra}"
        )
    }

    #[test]
    fn file_alone_is_enough() {
        let c = Config::load(Some(&file("")), no_env).unwrap();
        assert_eq!(c.relay_url, "wss://relay.example.workers.dev/bridge");
        assert_eq!(c.token, TOKEN);
        assert_eq!(c.ytm_url, DEFAULT_URL);
    }

    #[test]
    fn env_beats_file_and_works_alone() {
        let env = |k: &str| match k {
            ENV_RELAY_URL => Some("ws://127.0.0.1:8787/bridge".to_owned()),
            ENV_TOKEN => Some(TOKEN.to_owned()),
            ENV_YTM_URL => Some("ws://127.0.0.1:1234".to_owned()),
            _ => None,
        };
        let c = Config::load(Some(&file("")), env).unwrap();
        assert_eq!(c.relay_url, "ws://127.0.0.1:8787/bridge");
        assert_eq!(c.ytm_url, "ws://127.0.0.1:1234");
        assert!(Config::load(None, env).is_ok());
    }

    #[test]
    fn empty_env_values_are_ignored() {
        let env = |k: &str| (k == ENV_TOKEN).then(String::new);
        assert!(Config::load(Some(&file("")), env).is_ok());
    }

    #[test]
    fn missing_pieces_are_errors() {
        assert!(Config::load(None, no_env).is_err());
        assert!(Config::load(Some(&format!("token = \"{TOKEN}\"")), no_env).is_err());
        assert!(Config::load(Some("relay_url = \"wss://r.dev/bridge\""), no_env).is_err());
    }

    #[test]
    fn bad_values_are_errors() {
        let with = |url: &str, token: &str, ytm: &str| {
            Config::load(
                Some(&format!(
                    "relay_url = \"{url}\"\ntoken = \"{token}\"\nytm_url = \"{ytm}\""
                )),
                no_env,
            )
        };
        assert!(with("wss://r.dev/bridge", TOKEN, DEFAULT_URL).is_ok());
        assert!(with("wss://r.dev/bridge", "short", DEFAULT_URL).is_err());
        assert!(with("wss://r.dev", TOKEN, DEFAULT_URL).is_err());
        assert!(with("https://r.dev/bridge", TOKEN, DEFAULT_URL).is_err());
        assert!(with("wss://r.dev/bridge", TOKEN, "wss://x").is_err());
    }

    #[test]
    fn cleartext_only_for_this_machine() {
        let ok = |url: &str| check_relay_url(url).is_ok();
        assert!(ok("ws://127.0.0.1:8787/bridge"));
        assert!(ok("ws://localhost:8787/bridge"));
        assert!(ok("ws://[::1]:8787/bridge"));
        assert!(!ok("ws://relay.example.com/bridge"));
        assert!(!ok("ws://127.0.0.1.evil.com/bridge"));
    }

    #[test]
    fn unknown_keys_are_errors() {
        assert!(Config::load(Some(&file("tokn = \"x\"")), no_env).is_err());
    }

    #[test]
    fn debug_hides_the_token() {
        let c = Config::load(Some(&file("")), no_env).unwrap();
        assert!(!format!("{c:?}").contains(TOKEN));
    }
}

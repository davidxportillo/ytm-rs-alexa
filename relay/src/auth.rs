//! Bearer token check for everything except the landing page.
//!
//! Skill, relay and bridge share one secret. The relay compares it before it wakes the
//! Durable Object, so a stranger can't use up requests on it.

/// A shorter secret is refused at startup rather than trusted: `openssl rand -hex 32`
/// makes 64 characters.
pub const MIN_TOKEN_LEN: usize = 32;

/// The token in an `Authorization: Bearer <token>` header.
pub fn bearer(header: &str) -> Option<&str> {
    let (scheme, token) = header.split_once(' ')?;
    scheme
        .eq_ignore_ascii_case("bearer")
        .then(|| token.trim())
        .filter(|t| !t.is_empty())
}

/// Whether the header carries `expected`. The time it takes depends on the length of
/// `expected` and not on how much of the guess is right.
pub fn token_matches(expected: &str, header: Option<&str>) -> bool {
    let Some(given) = header.and_then(bearer) else {
        return false;
    };
    let (expected, given) = (expected.as_bytes(), given.as_bytes());
    let mut diff = expected.len() ^ given.len();
    for (i, &e) in expected.iter().enumerate() {
        diff |= usize::from(e ^ given.get(i).copied().unwrap_or(0));
    }
    diff == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN: &str = "0123456789abcdef0123456789abcdef";

    #[test]
    fn bearer_is_parsed() {
        assert_eq!(bearer("Bearer abc"), Some("abc"));
        assert_eq!(bearer("bearer abc"), Some("abc"));
        assert_eq!(bearer("BEARER  abc "), Some("abc"));
        assert_eq!(bearer("Basic abc"), None);
        assert_eq!(bearer("Bearer"), None);
        assert_eq!(bearer("Bearer  "), None);
        assert_eq!(bearer(""), None);
    }

    #[test]
    fn right_token_passes() {
        assert!(token_matches(TOKEN, Some(&format!("Bearer {TOKEN}"))));
    }

    #[test]
    fn everything_else_fails() {
        assert!(!token_matches(TOKEN, None));
        assert!(!token_matches(TOKEN, Some("")));
        assert!(!token_matches(TOKEN, Some(TOKEN)));
        assert!(!token_matches(TOKEN, Some("Bearer ")));
        assert!(!token_matches(TOKEN, Some(&format!("Bearer {TOKEN}x"))));
        assert!(!token_matches(
            TOKEN,
            Some(&format!("Bearer {}", &TOKEN[1..]))
        ));
        assert!(!token_matches(
            TOKEN,
            Some(&format!("Bearer {}", TOKEN.replace('f', "e")))
        ));
        // A token that only starts like the real one.
        assert!(!token_matches(TOKEN, Some("Bearer 0123456789abcdef")));
    }
}

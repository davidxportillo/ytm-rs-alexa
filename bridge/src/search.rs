//! Song search on YouTube Music, from this computer's own address.
//!
//! Adapted from ytm-rs `src/ytmapi.rs` (the anonymous `WEB_REMIX` request: client version,
//! visitor ID, consent cookie) and `src/ytm.rs` (the songs filter and reading result rows)
//! (GPL-3.0). Only the signed-out, songs-only part is here. It needs no account.

use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use tokio::sync::Mutex;

const ORIGIN: &str = "https://music.youtube.com";
/// Used when the live version can't be read from music.youtube.com.
const FALLBACK_VERSION: &str = "1.20261006.10.00";
/// Accepts YouTube's cookie consent, so anonymous requests get content, not a consent page.
const CONSENT: &str = "SOCS=CAISAiAD";
const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36";
/// The "Songs" chip of a search, as music.youtube.com sets it.
const SONGS_FILTER: &str = "EgWKAQIIAWoQEAMQBBAJEAoQBRAREBAQFQ%3D%3D";
/// How long a client version and visitor ID are trusted before reading them again.
const REFRESH: Duration = Duration::from_secs(24 * 3600);
/// The relay waits six seconds for the whole request, so each step is short.
const STEP_TIMEOUT: Duration = Duration::from_secs(3);
/// Nobody speaks a query this long, and it keeps a stray transcript out of the request.
const MAX_QUERY_CHARS: usize = 200;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Song {
    /// The YouTube video ID, which is what ytm-rs enqueues.
    pub id: String,
    pub title: String,
    pub artist: String,
}

/// Where songs come from. A trait so the playing logic can be tested without the network.
#[allow(async_fn_in_trait)]
pub trait Searcher {
    /// Songs matching `query`, best first.
    async fn songs(&self, query: &str) -> Result<Vec<Song>>;
}

struct Web {
    version: String,
    visitor_data: String,
    read_at: Instant,
}

pub struct Search {
    http: reqwest::Client,
    web: Mutex<Option<Web>>,
}

impl Search {
    pub fn new() -> Result<Self> {
        let http = reqwest::Client::builder()
            .user_agent(UA)
            .timeout(STEP_TIMEOUT)
            .build()
            .context("can't set up the HTTP client")?;
        Ok(Self {
            http,
            web: Mutex::new(None),
        })
    }

    /// Read the client version and visitor ID ahead of the first search, which is spoken
    /// to a user who is waiting.
    pub async fn warm_up(&self) {
        if let Err(e) = self.web(false).await {
            eprintln!("search: couldn't reach music.youtube.com yet: {e:#}");
        }
    }

    /// The cached client version and visitor ID, read again when old or when `fresh`.
    async fn web(&self, fresh: bool) -> Result<(String, String)> {
        let mut slot = self.web.lock().await;
        if let Some(w) = slot
            .as_ref()
            .filter(|w| !fresh && w.read_at.elapsed() < REFRESH)
        {
            return Ok((w.version.clone(), w.visitor_data.clone()));
        }
        let web = self.read_web().await?;
        let pair = (web.version.clone(), web.visitor_data.clone());
        *slot = Some(web);
        Ok(pair)
    }

    async fn read_web(&self) -> Result<Web> {
        let resp = self
            .http
            .get(ORIGIN)
            .header("Cookie", CONSENT)
            .send()
            .await?
            .error_for_status()?;
        // The visitor ID also arrives as a cookie; the page's config has it too.
        let cookie = resp.headers().get_all("set-cookie").iter().find_map(|c| {
            let v = c
                .to_str()
                .ok()?
                .strip_prefix("__Secure-YEC=")?
                .split(';')
                .next()?;
            (!v.is_empty()).then(|| v.to_owned())
        });
        let html = resp.text().await?;
        // The full page carries its region; the "not available" one is a short stub.
        if !html.contains("\"INNERTUBE_CONTEXT_GL\"") && html.len() < 100_000 {
            bail!("YouTube Music isn't available from this address");
        }
        let visitor_data = cookie
            .or_else(|| between(&html, "\"VISITOR_DATA\":\"", "\"").map(str::to_owned))
            .context("no visitor data on the page")?;
        let version = between(&html, "\"INNERTUBE_CLIENT_VERSION\":\"", "\"")
            .or_else(|| between(&html, "\"INNERTUBE_CONTEXT_CLIENT_VERSION\":\"", "\""))
            .unwrap_or(FALLBACK_VERSION)
            .to_owned();
        Ok(Web {
            version,
            visitor_data,
            read_at: Instant::now(),
        })
    }

    async fn search_once(&self, query: &str, fresh: bool) -> Result<Value> {
        let (version, visitor_data) = self.web(fresh).await?;
        let body = json!({
            "query": query,
            "params": SONGS_FILTER,
            "context": {
                "client": {
                    "clientName": "WEB_REMIX",
                    "clientVersion": version,
                    "platform": "DESKTOP",
                    "originalUrl": ORIGIN,
                    "visitorData": visitor_data,
                    "hl": "en",
                    "gl": "US",
                },
                "request": { "useSsl": true },
                "user": { "lockedSafetyMode": false },
            },
        });
        let resp = self
            .http
            .post(format!("{ORIGIN}/youtubei/v1/search?prettyPrint=false"))
            .header("Origin", ORIGIN)
            .header("X-Origin", ORIGIN)
            .header("Referer", ORIGIN)
            .header("X-YouTube-Client-Name", "67")
            .header("X-YouTube-Client-Version", &version)
            .header("X-Goog-Visitor-Id", &visitor_data)
            .header("Cookie", CONSENT)
            .json(&body)
            .send()
            .await?;
        let status = resp.status();
        if !status.is_success() {
            bail!("YouTube Music answered {status}");
        }
        Ok(resp.json().await?)
    }
}

impl Searcher for Search {
    async fn songs(&self, query: &str) -> Result<Vec<Song>> {
        let query: String = query.trim().chars().take(MAX_QUERY_CHARS).collect();
        if query.is_empty() {
            bail!("empty search");
        }
        // A stale version or visitor ID is refused now and then: once more with fresh ones.
        let answer = match self.search_once(&query, false).await {
            Ok(v) => v,
            Err(first) => self
                .search_once(&query, true)
                .await
                .with_context(|| format!("search failed ({first:#}), and again"))?,
        };
        Ok(parse_songs(&answer))
    }
}

fn between<'a>(text: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let from = text.find(start)? + start.len();
    let len = text[from..].find(end)?;
    Some(&text[from..from + len])
}

fn arr(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

/// A YouTube video ID: 11 of `A-Z a-z 0-9 - _`.
fn is_video_id(id: &str) -> bool {
    id.len() == 11
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// The songs in a filtered search answer, in the order YouTube ranks them.
fn parse_songs(v: &Value) -> Vec<Song> {
    let sections = arr(
        &v["contents"]["tabbedSearchResultsRenderer"]["tabs"][0]["tabRenderer"]["content"]["sectionListRenderer"]
            ["contents"],
    );
    sections
        .iter()
        .flat_map(|s| arr(&s["musicShelfRenderer"]["contents"]))
        .filter_map(|row| song(&row["musicResponsiveListItemRenderer"]))
        .collect()
}

/// A result row: the title in the first column, "Artist • Album • 3:22" in the second.
fn song(row: &Value) -> Option<Song> {
    let columns = arr(&row["flexColumns"]);
    let runs = |i: usize| -> &[Value] {
        columns.get(i).map_or(&[], |c| {
            arr(&c["musicResponsiveListItemFlexColumnRenderer"]["text"]["runs"])
        })
    };
    let title: String = runs(0).iter().filter_map(|r| r["text"].as_str()).collect();
    let id = row["playlistItemData"]["videoId"].as_str().or_else(|| {
        runs(0)
            .iter()
            .find_map(|r| r["navigationEndpoint"]["watchEndpoint"]["videoId"].as_str())
    })?;
    if title.is_empty() || !is_video_id(id) {
        return None;
    }
    // The artists come first ("A & B", linked or not), up to the first bullet.
    let mut artist = String::new();
    for run in runs(1) {
        let text = run["text"].as_str().unwrap_or_default();
        if text.trim() == "•" {
            break;
        }
        artist.push_str(text);
    }
    Some(Song {
        id: id.to_owned(),
        title,
        artist: artist.trim().to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str, title: &str, second: &[&str]) -> Value {
        let runs: Vec<Value> = second.iter().map(|t| json!({ "text": t })).collect();
        json!({ "musicResponsiveListItemRenderer": {
            "playlistItemData": { "videoId": id },
            "flexColumns": [
                { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{ "text": title }] } } },
                { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": runs } } },
            ],
        } })
    }

    fn answer(rows: Vec<Value>) -> Value {
        json!({ "contents": { "tabbedSearchResultsRenderer": { "tabs": [{ "tabRenderer": { "content": {
            "sectionListRenderer": { "contents": [{ "musicShelfRenderer": { "contents": rows } }] }
        } } }] } } })
    }

    #[test]
    fn songs_are_read_in_order() {
        let v = answer(vec![
            row(
                "dQw4w9WgXcQ",
                "Never Gonna Give You Up",
                &[
                    "Rick Astley",
                    " • ",
                    "Whenever You Need Somebody",
                    " • ",
                    "3:33",
                ],
            ),
            row("abcdefghijk", "Other", &["A", " & ", "B", " • ", "2:00"]),
        ]);
        assert_eq!(
            parse_songs(&v),
            [
                Song {
                    id: "dQw4w9WgXcQ".into(),
                    title: "Never Gonna Give You Up".into(),
                    artist: "Rick Astley".into()
                },
                Song {
                    id: "abcdefghijk".into(),
                    title: "Other".into(),
                    artist: "A & B".into()
                },
            ]
        );
    }

    #[test]
    fn rows_without_a_usable_id_or_title_are_skipped() {
        let v = answer(vec![
            row("short", "Bad id", &["A"]),
            row("dQw4w9WgXc/", "Bad char", &["A"]),
            row("dQw4w9WgXcQ", "", &["A"]),
            row("dQw4w9WgXcQ", "Good", &["A"]),
        ]);
        let songs = parse_songs(&v);
        assert_eq!(songs.len(), 1);
        assert_eq!(songs[0].title, "Good");
    }

    #[test]
    fn the_id_can_come_from_the_title_link() {
        let v = answer(vec![json!({ "musicResponsiveListItemRenderer": {
            "flexColumns": [{ "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [
                { "text": "Linked", "navigationEndpoint": { "watchEndpoint": { "videoId": "dQw4w9WgXcQ" } } }
            ] } } }],
        } })]);
        assert_eq!(parse_songs(&v)[0].id, "dQw4w9WgXcQ");
    }

    #[test]
    fn odd_answers_give_no_songs() {
        assert!(parse_songs(&json!({})).is_empty());
        assert!(parse_songs(&json!({ "contents": 3 })).is_empty());
        assert!(parse_songs(&answer(vec![])).is_empty());
    }

    #[test]
    fn page_values_are_found() {
        let page = r#"..."INNERTUBE_CLIENT_VERSION":"1.2026.1","VISITOR_DATA":"abc%3D",..."#;
        assert_eq!(
            between(page, "\"INNERTUBE_CLIENT_VERSION\":\"", "\""),
            Some("1.2026.1")
        );
        assert_eq!(between(page, "\"VISITOR_DATA\":\"", "\""), Some("abc%3D"));
        assert_eq!(between(page, "\"MISSING\":\"", "\""), None);
    }
}

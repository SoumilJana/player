//! Spotify through the listener's own sign-in (Phase 3e.2): their liked songs and every playlist, read the way
//! Spotify's own web player reads them. Port of Prism's `SpotifySession.kt`, `SpotifyWeb.kt`, `SpotifyWebParse.kt` and
//! `WebLibrary` (the part of `SpotifyLibrary.kt`).
//!
//! **Unofficial and against Spotify's terms** (Prism says so before the sign-in, and so does Mote). It is the
//! listener's own account and their own library, read-only: [`SpotifyWeb::read`] sends nothing but the operations in
//! [`READS`]. Nothing here writes to Spotify, plays anything, or touches anyone else's data.
//!
//! This file has no window in it: it knows which requests are Spotify's, what a token answer means, and how to read
//! the library once there is a token. The window that signs in and catches the token is `app/src/webview.rs`.
//!
//! Spotify names each read by a hash that it changes every few months (Prism: "persisted queries"). The ones below
//! are Prism's, which credits Meld (GPL-3.0, github.com/FrancescoGrazioso/Meld) for them. When Spotify changes one,
//! that read stops with [`WebError::CodesChanged`] until Mote is updated.

use std::time::{Duration, Instant};

use reqwest::blocking::Client;
use serde_json::{Value, json};

use super::links::{Playlist, Service};
use super::matcher::Track;

pub const PLAYER_URL: &str = "https://open.spotify.com/";
pub const SIGN_IN_URL: &str =
    "https://accounts.spotify.com/login?continue=https%3A%2F%2Fopen.spotify.com%2F";
const GRAPHQL: &str = "https://api-partner.spotify.com/pathfinder/v2/query";
/// The least time between two requests (Prism's `GAP_MS`).
const GAP: Duration = Duration::from_millis(350);
const PAGE: usize = 50;
/// A page limit per read so a surprise can't loop for ever: 20,000 liked songs, 10,000 in a playlist.
const MAX_PAGES: usize = 400;

/// Everything [`SpotifyWeb::read`] can ask. All of them only read.
pub const READS: [&str; 4] = [
    "profileAttributes",
    "libraryV3",
    "fetchLibraryTracks",
    "fetchPlaylist",
];

/// The codes to try for each read, newest first.
fn codes(op: &str) -> &'static [&'static str] {
    match op {
        "profileAttributes" => &[
            "08ffb4730af3746e04a8301396f20875dbbce10c75243803091a9274eacc8ac0",
            "b197b5adb4b761690f76ad9d9fb278c14c14e7331f357c04a56e7001af7106e0",
        ],
        "libraryV3" => &[
            "390c78e5b951029bad359785e69b07b536a509c581cbcd0aded5e5067f187455",
            "973e511ca44261fda7eebac8b653155e7caee3675abb4fb110cc1b8c78b091c3",
        ],
        "fetchPlaylist" => &[
            "21ea11a6ac75a5f3e01fd365d29c18e0a4a8b7dc09f89bbb5d73910190c6acaf",
            "8964e8eafb21aa992a7d951d256d83285c04be2105d209262901de70cb97584a",
        ],
        "fetchLibraryTracks" => {
            &["087278b20b743578a6262c2b0b4bcd20d879c503cc359a2285baf083ef944240"]
        }
        _ => &[],
    }
}

// ---- The token

/// A web-player access token: about an hour long, and nothing to renew it but asking the page again.
#[derive(Clone, PartialEq, Eq)]
pub struct Token {
    pub access: String,
    /// When it runs out, in milliseconds since 1970.
    pub expires_at_ms: u64,
}

/// Never shows the token (it's a password for an hour).
impl std::fmt::Debug for Token {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Token(length={})", self.access.len())
    }
}

/// One try at a token.
#[derive(Debug, PartialEq, Eq)]
pub enum Fetch {
    Got(Token),
    /// Spotify answered, but for nobody: not signed in (or the sign-in has ended).
    SignedOut,
    /// No answer worth keeping. The text never holds a token or a cookie.
    Failed(String),
}

/// Spotify's own hosts: the only ones the page that gets the token may reach.
pub fn is_spotify_host(host: &str) -> bool {
    let h = host.trim_end_matches('.').to_ascii_lowercase();
    ["spotify.com", "scdn.co", "spotifycdn.com"]
        .iter()
        .any(|root| h == *root || h.ends_with(&format!(".{root}")))
}

/// The web player's own request for its token (`open.spotify.com/api/token`).
pub fn is_token_request(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://open.spotify.com/api/token") else {
        return false;
    };
    rest.is_empty() || rest.starts_with(['?', '#'])
}

/// The page's request as it's sent on: the page's own headers and the session's cookies. `Accept-Encoding` is left to
/// the HTTP client (a copied one would hand back packed bytes).
pub fn carried_headers(page: &[(String, String)], cookie: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = page
        .iter()
        .filter(|(k, _)| {
            !k.eq_ignore_ascii_case("accept-encoding")
                && !k.eq_ignore_ascii_case("cookie")
                && !k.eq_ignore_ascii_case("host")
                && !k.eq_ignore_ascii_case("content-length")
        })
        .cloned()
        .collect();
    if !cookie.is_empty() {
        out.push(("Cookie".into(), cookie.into()));
    }
    out
}

/// What the token answer means. A token with no end time is given 30 minutes.
pub fn token_answer(status: u16, body: &str, now_ms: u64) -> Fetch {
    if status == 401 {
        return Fetch::SignedOut;
    }
    if !(200..300).contains(&status) {
        return Fetch::Failed(format!("HTTP {status}"));
    }
    let Ok(v) = serde_json::from_str::<Value>(body) else {
        return Fetch::Failed("not json".into());
    };
    if v.get("isAnonymous").and_then(Value::as_bool) == Some(true) {
        return Fetch::SignedOut;
    }
    let Some(access) = v
        .get("accessToken")
        .and_then(Value::as_str)
        .filter(|t| !t.is_empty())
    else {
        return Fetch::Failed("no token in the answer".into());
    };
    let until = v
        .get("accessTokenExpirationTimestampMs")
        .and_then(Value::as_u64)
        .filter(|&t| t > now_ms)
        .unwrap_or(now_ms + 30 * 60_000);
    Fetch::Got(Token {
        access: access.to_owned(),
        expires_at_ms: until,
    })
}

/// Sends the page's token request on (its address, its headers, the session's cookies) and says what came back.
pub fn carry(url: &str, page_headers: &[(String, String)], cookie: &str) -> Fetch {
    use reqwest::header::{HeaderName, HeaderValue};
    let Ok(client) = Client::builder().timeout(Duration::from_secs(20)).build() else {
        return Fetch::Failed("no HTTP client".into());
    };
    let mut req = client.get(url);
    for (k, v) in carried_headers(page_headers, cookie) {
        if let (Ok(k), Ok(v)) = (
            HeaderName::from_bytes(k.as_bytes()),
            HeaderValue::from_str(&v),
        ) {
            req = req.header(k, v);
        }
    }
    let now = now_ms();
    match req.send() {
        Ok(r) => {
            let status = r.status().as_u16();
            match r.text() {
                Ok(body) => token_answer(status, &body, now),
                Err(_) => Fetch::Failed("unreadable answer".into()),
            }
        }
        Err(e) => Fetch::Failed(if e.is_timeout() {
            "timed out".into()
        } else {
            "no connection".into()
        }),
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

// ---- Reading the library

#[derive(Debug, PartialEq, Eq)]
pub enum WebError {
    /// The token was refused even after a new one: the sign-in has ended.
    SignedOut,
    /// Spotify asked us to wait this many seconds.
    RateLimited(u64),
    /// Every known code for a read was refused: Spotify changed them, and Mote needs an update.
    CodesChanged,
    Other(String),
}

impl std::fmt::Display for WebError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WebError::SignedOut => write!(f, "the Spotify sign-in has ended: sign in again"),
            WebError::RateLimited(s) => {
                write!(f, "Spotify asked to wait {s} seconds: try again then")
            }
            WebError::CodesChanged => write!(
                f,
                "Spotify has changed how its web player asks for a library, and Mote needs an update for it (use Spotify's data download meanwhile)"
            ),
            WebError::Other(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for WebError {}

/// The signed-in listener's library, read with the session's token. Requests are spaced [`GAP`] apart.
pub struct SpotifyWeb {
    http: Client,
    token: Token,
    last: std::cell::Cell<Option<Instant>>,
}

impl SpotifyWeb {
    pub fn new(token: Token) -> Result<Self, WebError> {
        let http = Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|e| WebError::Other(e.to_string()))?;
        Ok(SpotifyWeb {
            http,
            token,
            last: std::cell::Cell::new(None),
        })
    }

    /// The answer's `data` for one of [`READS`]. Each known code is tried in turn; a code Spotify no longer knows
    /// answers HTTP 412 or "PersistedQueryNotFound".
    pub fn read(&self, op: &str, variables: Value) -> Result<Value, WebError> {
        if !READS.contains(&op) {
            return Err(WebError::Other(format!("not a read: {op}")));
        }
        for code in codes(op) {
            match self.post(op, code, &variables)? {
                Some(data) => return Ok(data),
                None => continue,
            }
        }
        Err(WebError::CodesChanged)
    }

    /// `None` when Spotify doesn't know the code.
    fn post(&self, op: &str, code: &str, variables: &Value) -> Result<Option<Value>, WebError> {
        if let Some(at) = self.last.get() {
            let wait = GAP.saturating_sub(at.elapsed());
            if !wait.is_zero() {
                std::thread::sleep(wait);
            }
        }
        self.last.set(Some(Instant::now()));
        let body = request_body(op, code, variables);
        let resp = self
            .http
            .post(GRAPHQL)
            .header("Authorization", format!("Bearer {}", self.token.access))
            .header("app-platform", "WebPlayer")
            .header("Origin", "https://open.spotify.com")
            .header("Referer", "https://open.spotify.com/")
            .header("Accept", "application/json")
            .header("Content-Type", "application/json;charset=UTF-8")
            .body(body)
            .send()
            .map_err(|e| WebError::Other(format!("no connection to Spotify ({e})")))?;
        let status = resp.status().as_u16();
        let retry = resp
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.trim().parse::<u64>().ok());
        let text = resp.text().unwrap_or_default();
        answer(status, &text, retry)
    }
}

/// What a read's answer means: its `data`, `None` for a code Spotify doesn't know, or why not.
pub fn answer(
    status: u16,
    text: &str,
    retry_after: Option<u64>,
) -> Result<Option<Value>, WebError> {
    let root: Option<Value> = serde_json::from_str(text).ok();
    let error = root
        .as_ref()
        .and_then(|r| r.pointer("/errors/0/message"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    if status == 412
        || error
            .as_deref()
            .is_some_and(|m| m.to_ascii_lowercase().contains("persistedquerynotfound"))
    {
        return Ok(None);
    }
    match status {
        401 => Err(WebError::SignedOut),
        429 => Err(WebError::RateLimited(
            retry_after.unwrap_or(60).clamp(1, 86_400),
        )),
        403 => Err(WebError::Other(
            error.unwrap_or_else(|| "Spotify refused (403)".into()),
        )),
        s if !(200..300).contains(&s) => Err(WebError::Other(format!(
            "Spotify answered HTTP {s}{}",
            error
                .map(|e| format!(": {}", e.chars().take(80).collect::<String>()))
                .unwrap_or_default()
        ))),
        _ => {
            if let Some(e) = error {
                return Err(WebError::Other(e.chars().take(80).collect()));
            }
            root.and_then(|r| r.get("data").cloned())
                .map(Some)
                .ok_or_else(|| WebError::Other("Spotify's answer had no data".into()))
        }
    }
}

fn request_body(op: &str, code: &str, variables: &Value) -> String {
    json!({
        "variables": variables,
        "operationName": op,
        "extensions": { "persistedQuery": { "version": 1, "sha256Hash": code } },
    })
    .to_string()
}

fn page_vars(limit: usize, offset: usize) -> Value {
    json!({ "offset": offset, "limit": limit })
}

fn library_vars(limit: usize, offset: usize) -> Value {
    json!({
        "filters": ["Playlists"],
        "order": null,
        "textFilter": "",
        "features": ["LIKED_SONGS", "YOUR_EPISODES_V2", "PRERELEASES", "EVENTS"],
        "limit": limit, "offset": offset,
        // Playlists inside folders too, each as itself.
        "flatten": true,
        "expandedFolders": [],
        "folderUri": null,
        "includeFoldersWhenFlattening": false,
    })
}

fn playlist_vars(id: &str, limit: usize, offset: usize) -> Value {
    json!({
        "uri": format!("spotify:playlist:{id}"),
        "offset": offset, "limit": limit,
        "enableWatchFeedEntrypoint": true,
    })
}

// ---- Parsing the answers

/// A playlist in the library, before its songs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub id: String,
    pub name: String,
    pub owner: String,
}

fn str_at<'a>(v: &'a Value, pointer: &str) -> Option<&'a str> {
    v.pointer(pointer).and_then(Value::as_str)
}

fn items_at<'a>(v: &'a Value, pointer: &str) -> &'a [Value] {
    v.pointer(pointer)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

/// The account's name, from `profileAttributes`.
pub fn profile_name(data: &Value) -> Option<String> {
    let p = data.pointer("/me/profile")?;
    str_at(p, "/name")
        .filter(|n| !n.is_empty())
        .or_else(|| str_at(p, "/uri").and_then(|u| u.rsplit(':').next()))
        .map(str::to_owned)
}

/// A track's data as a song to find; `None` for anything that isn't a music track (episodes, local files).
/// `uri` is the wrapper's, for when the data has none.
pub fn track(data: &Value, uri: Option<&str>) -> Option<Track> {
    let address = str_at(data, "/uri").or(uri)?;
    if !address.starts_with("spotify:track:") {
        return None;
    }
    let title = str_at(data, "/name").filter(|t| !t.trim().is_empty())?;
    let artists: Vec<&str> = items_at(data, "/artists/items")
        .iter()
        .filter_map(|a| str_at(a, "/profile/name"))
        .filter(|n| !n.is_empty())
        .collect();
    // Liked songs give the length as `duration`, playlists as `trackDuration`.
    let ms = data
        .pointer("/duration/totalMilliseconds")
        .or_else(|| data.pointer("/trackDuration/totalMilliseconds"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    Some(Track {
        title: title.to_owned(),
        artist: artists.join("; "),
        album: str_at(data, "/albumOfTrack/name").map(str::to_owned),
        duration_secs: (ms > 0).then(|| ((ms + 500) / 1000) as u32),
        youtube_id: None,
        thumbnail: None,
    })
}

/// `fetchLibraryTracks`: a page of liked songs, and how many there are in all.
pub fn liked_page(data: &Value) -> Option<(Vec<Track>, usize, usize)> {
    let t = data.pointer("/me/library/tracks")?;
    let items = items_at(t, "/items");
    let tracks = items
        .iter()
        .filter_map(|item| {
            let wrap = item.get("track")?;
            track(
                wrap.get("data")?,
                str_at(wrap, "/_uri").or_else(|| str_at(wrap, "/uri")),
            )
        })
        .collect();
    let total = t
        .get("totalCount")
        .and_then(Value::as_u64)
        .unwrap_or(items.len() as u64);
    Some((tracks, items.len(), total as usize))
}

/// `libraryV3` filtered to playlists: the listener's own and the ones they follow. Folders and Liked Songs aren't
/// playlists here. Also how many items the page held and the library's total.
pub fn playlists_page(data: &Value) -> Option<(Vec<Listed>, usize, usize)> {
    let lib = data.pointer("/me/libraryV3")?;
    let items = items_at(lib, "/items");
    let list = items
        .iter()
        .filter_map(|item| {
            let wrap = item.get("item")?;
            let d = wrap.get("data")?;
            let uri = str_at(wrap, "/_uri").or_else(|| str_at(d, "/uri"))?;
            let id = uri.strip_prefix("spotify:playlist:")?.to_owned();
            let owner = d.pointer("/ownerV2/data");
            let owner_id = owner
                .and_then(|o| {
                    str_at(o, "/uri")
                        .and_then(|u| u.rsplit(':').next())
                        .or_else(|| str_at(o, "/username"))
                })
                .unwrap_or_default();
            let owner_name = owner
                .and_then(|o| str_at(o, "/name"))
                .filter(|n| !n.is_empty())
                .unwrap_or(owner_id);
            Some(Listed {
                name: str_at(d, "/name")
                    .filter(|n| !n.is_empty())
                    .unwrap_or(&id)
                    .to_owned(),
                id,
                owner: owner_name.to_owned(),
            })
        })
        .collect();
    let total = lib
        .get("totalCount")
        .and_then(Value::as_u64)
        .unwrap_or(items.len() as u64);
    Some((list, items.len(), total as usize))
}

/// `fetchPlaylist`: a page of one playlist's songs (songs only), how many items the page held, and the total.
pub fn playlist_page(data: &Value) -> Option<(Vec<Track>, usize, usize)> {
    let c = data.pointer("/playlistV2/content")?;
    let items = items_at(c, "/items");
    let tracks = items
        .iter()
        .filter_map(|item| {
            let v2 = item.get("itemV2")?;
            match str_at(v2, "/__typename") {
                Some("TrackResponseWrapper") | None => track(v2.get("data")?, str_at(v2, "/_uri")),
                _ => None,
            }
        })
        .collect();
    let total = c
        .get("totalCount")
        .and_then(Value::as_u64)
        .unwrap_or(items.len() as u64);
    Some((tracks, items.len(), total as usize))
}

// ---- The whole library

/// What was read: the lists (liked songs first), and the names of playlists that couldn't be read.
pub struct Library {
    pub account: String,
    pub lists: Vec<Playlist>,
    pub failed: Vec<String>,
}

/// Reads the liked songs and every playlist, calling `progress` with a line for the screen as it goes.
pub fn read_library(web: &SpotifyWeb, progress: impl Fn(&str)) -> Result<Library, WebError> {
    let account = web
        .read("profileAttributes", json!({}))
        .ok()
        .and_then(|d| profile_name(&d))
        .unwrap_or_default();
    let bad = |what: &str| {
        WebError::Other(format!(
            "Spotify's answer for {what} wasn't what Mote expects"
        ))
    };

    // The list of playlists first: it tells how many there will be.
    let mut listed: Vec<Listed> = Vec::new();
    let mut offset = 0;
    for _ in 0..MAX_PAGES {
        let data = web.read("libraryV3", library_vars(PAGE, offset))?;
        let (page, held, total) = playlists_page(&data).ok_or_else(|| bad("the library"))?;
        listed.extend(page);
        offset += PAGE;
        if held == 0 || offset >= total {
            break;
        }
    }
    let mut seen = std::collections::HashSet::new();
    listed.retain(|l| seen.insert(l.id.clone()));

    let mut lists = Vec::new();
    // Liked songs.
    progress("Reading your liked songs…");
    let mut liked = Vec::new();
    let mut offset = 0;
    let mut liked_total = 0;
    for _ in 0..MAX_PAGES {
        let data = web.read("fetchLibraryTracks", page_vars(PAGE, offset))?;
        let (page, held, total) = liked_page(&data).ok_or_else(|| bad("the liked songs"))?;
        liked.extend(page);
        liked_total = total;
        offset += PAGE;
        progress(&format!(
            "Reading your liked songs: {} of {total}…",
            offset.min(total)
        ));
        if held == 0 || offset >= total {
            break;
        }
    }
    lists.push(Playlist {
        from: Service::Spotify,
        title: "Liked Songs".into(),
        by: account.clone(),
        listed_of: (liked.len() < liked_total).then_some(liked_total),
        tracks: liked,
        cut_short: false,
        liked: true,
    });

    // Each playlist. A playlist that can't be read is named, and the rest go on.
    let mut failed = Vec::new();
    let count = listed.len();
    for (n, l) in listed.into_iter().enumerate() {
        progress(&format!(
            "Reading your playlists: {} of {count} ({})…",
            n + 1,
            l.name
        ));
        let mut tracks = Vec::new();
        let mut offset = 0;
        let mut of = 0;
        let mut ok = true;
        for _ in 0..MAX_PAGES {
            match web
                .read("fetchPlaylist", playlist_vars(&l.id, PAGE, offset))
                .and_then(|d| playlist_page(&d).ok_or_else(|| bad("a playlist")))
            {
                Ok((page, held, total)) => {
                    tracks.extend(page);
                    of = total;
                    offset += PAGE;
                    if held == 0 || offset >= total {
                        break;
                    }
                }
                // These end everything: there is nothing to go on with.
                Err(
                    e @ (WebError::SignedOut | WebError::RateLimited(_) | WebError::CodesChanged),
                ) => {
                    return Err(e);
                }
                Err(_) => {
                    ok = false;
                    break;
                }
            }
        }
        if !ok && tracks.is_empty() {
            failed.push(l.name);
            continue;
        }
        lists.push(Playlist {
            from: Service::Spotify,
            title: l.name,
            by: l.owner,
            listed_of: (!ok || tracks.len() < of).then_some(of),
            tracks,
            cut_short: false,
            liked: false,
        });
    }
    Ok(Library {
        account,
        lists,
        failed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_spotifys_own_requests() {
        assert!(is_spotify_host("open.spotify.com"));
        assert!(is_spotify_host("i.scdn.co"));
        assert!(is_spotify_host("Accounts.Spotify.com."));
        assert!(!is_spotify_host("evilspotify.com"));
        assert!(!is_spotify_host("spotify.com.evil.net"));
        assert!(is_token_request(
            "https://open.spotify.com/api/token?reason=init&productType=web-player"
        ));
        assert!(is_token_request("https://open.spotify.com/api/token"));
        assert!(!is_token_request("https://open.spotify.com/api/tokens"));
        assert!(!is_token_request("http://open.spotify.com/api/token"));
        assert!(!is_token_request(
            "https://evil.com/?https://open.spotify.com/api/token"
        ));
    }

    #[test]
    fn carries_the_pages_headers_with_the_session_cookies() {
        let page = vec![
            ("Accept-Encoding".to_owned(), "gzip".to_owned()),
            ("cookie".to_owned(), "page=1".to_owned()),
            ("User-Agent".to_owned(), "UA".to_owned()),
            ("Host".to_owned(), "open.spotify.com".to_owned()),
        ];
        let out = carried_headers(&page, "sp_dc=x");
        assert_eq!(
            out,
            vec![
                ("User-Agent".into(), "UA".into()),
                ("Cookie".into(), "sp_dc=x".into())
            ]
        );
        assert_eq!(carried_headers(&page, "").len(), 1);
    }

    #[test]
    fn reads_what_a_token_answer_means() {
        let ok = r#"{"accessToken":"abc","accessTokenExpirationTimestampMs":2000000,"isAnonymous":false}"#;
        assert_eq!(
            token_answer(200, ok, 1_000),
            Fetch::Got(Token {
                access: "abc".into(),
                expires_at_ms: 2_000_000
            })
        );
        // No end time, or one already past: 30 minutes.
        let no_end = r#"{"accessToken":"abc"}"#;
        assert_eq!(
            token_answer(200, no_end, 1_000),
            Fetch::Got(Token {
                access: "abc".into(),
                expires_at_ms: 1_000 + 1_800_000
            })
        );
        assert_eq!(
            token_answer(200, r#"{"accessToken":"a","isAnonymous":true}"#, 0),
            Fetch::SignedOut
        );
        assert_eq!(token_answer(401, "", 0), Fetch::SignedOut);
        assert!(matches!(token_answer(500, "", 0), Fetch::Failed(m) if m == "HTTP 500"));
        assert!(matches!(token_answer(200, "<html>", 0), Fetch::Failed(_)));
        assert!(matches!(
            token_answer(200, r#"{"x":1}"#, 0),
            Fetch::Failed(_)
        ));
        // A token never shows in debug output.
        assert!(
            !format!(
                "{:?}",
                Token {
                    access: "secret".into(),
                    expires_at_ms: 1
                }
            )
            .contains("secret")
        );
    }

    #[test]
    fn reads_what_a_library_answer_means() {
        assert_eq!(
            answer(200, r#"{"data":{"a":1}}"#, None),
            Ok(Some(json!({"a":1})))
        );
        assert_eq!(answer(412, "", None), Ok(None));
        assert_eq!(
            answer(
                200,
                r#"{"errors":[{"message":"PersistedQueryNotFound"}]}"#,
                None
            ),
            Ok(None)
        );
        assert_eq!(answer(401, "", None), Err(WebError::SignedOut));
        assert_eq!(answer(429, "", Some(5)), Err(WebError::RateLimited(5)));
        assert_eq!(answer(429, "", None), Err(WebError::RateLimited(60)));
        assert!(matches!(answer(500, "", None), Err(WebError::Other(_))));
        assert!(
            matches!(answer(200, r#"{"errors":[{"message":"boom"}]}"#, None), Err(WebError::Other(m)) if m == "boom")
        );
        // Only reads can be sent.
        let web = SpotifyWeb::new(Token {
            access: "t".into(),
            expires_at_ms: 0,
        })
        .unwrap();
        assert!(
            matches!(web.read("addToPlaylist", json!({})), Err(WebError::Other(m)) if m.contains("not a read"))
        );
        assert!(READS.iter().all(|op| !codes(op).is_empty()));
        for op in READS {
            for c in codes(op) {
                assert_eq!(c.len(), 64);
                assert!(
                    c.bytes()
                        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
                );
            }
        }
    }

    #[test]
    fn reads_liked_songs() {
        let data = json!({ "me": { "library": { "tracks": { "totalCount": 3, "items": [
            { "addedAt": {"isoString": "2024-01-01T00:00:00Z"}, "track": { "_uri": "spotify:track:1", "data": {
                "name": "Blinding Lights", "duration": {"totalMilliseconds": 200_040},
                "artists": {"items": [ {"profile": {"name": "The Weeknd"}} ]},
                "albumOfTrack": {"name": "After Hours"} } } },
            { "track": { "_uri": "spotify:episode:2", "data": { "name": "A podcast" } } },
            { "track": { "_uri": "spotify:track:3", "data": { "name": "Get Lucky",
                "artists": {"items": [ {"profile": {"name": "Daft Punk"}}, {"profile": {"name": "Pharrell Williams"}} ]} } } },
        ] } } } });
        let (tracks, held, total) = liked_page(&data).unwrap();
        assert_eq!((held, total), (3, 3));
        assert_eq!(tracks.len(), 2, "the episode is left out");
        assert_eq!(tracks[0].title, "Blinding Lights");
        assert_eq!(tracks[0].artist, "The Weeknd");
        assert_eq!(tracks[0].album.as_deref(), Some("After Hours"));
        assert_eq!(tracks[0].duration_secs, Some(200));
        assert_eq!(tracks[1].artist, "Daft Punk; Pharrell Williams");
        assert_eq!(tracks[1].duration_secs, None);
    }

    #[test]
    fn reads_playlists_and_their_songs() {
        let lib = json!({ "me": { "libraryV3": { "totalCount": 3, "items": [
            { "item": { "_uri": "spotify:playlist:abc", "data": { "name": "Road trip",
                "ownerV2": { "data": { "uri": "spotify:user:me", "name": "Me" } } } } },
            { "item": { "_uri": "spotify:user:x:collection", "data": { "name": "Liked Songs" } } },
            { "item": { "_uri": "spotify:playlist:def", "data": { "name": "",
                "ownerV2": { "data": { "username": "someone" } } } } },
        ] } } });
        let (list, held, total) = playlists_page(&lib).unwrap();
        assert_eq!((held, total), (3, 3));
        assert_eq!(list.len(), 2);
        assert_eq!(
            list[0],
            Listed {
                id: "abc".into(),
                name: "Road trip".into(),
                owner: "Me".into()
            }
        );
        assert_eq!(list[1].name, "def", "no name: the id stands in");
        assert_eq!(list[1].owner, "someone");

        let page = json!({ "playlistV2": { "content": { "totalCount": 120, "items": [
            { "itemV2": { "__typename": "TrackResponseWrapper", "_uri": "spotify:track:1", "data": {
                "name": "Africa", "trackDuration": {"totalMilliseconds": 295_000},
                "artists": {"items": [ {"profile": {"name": "TOTO"}} ]} } } },
            { "itemV2": { "__typename": "LocalTrackResponseWrapper", "data": { "name": "my file" } } },
            { "itemV2": null },
        ] } } });
        let (tracks, held, total) = playlist_page(&page).unwrap();
        assert_eq!((tracks.len(), held, total), (1, 3, 120));
        assert_eq!(tracks[0].duration_secs, Some(295));

        assert_eq!(
            profile_name(
                &json!({"me": {"profile": {"uri": "spotify:user:abc", "name": "Soumil"}}})
            )
            .as_deref(),
            Some("Soumil")
        );
        assert_eq!(
            profile_name(&json!({"me": {"profile": {"uri": "spotify:user:abc"}}})).as_deref(),
            Some("abc")
        );
        assert!(playlists_page(&json!({})).is_none());
    }
}

//! YouTube Music: search and pages through its web API (our port of Prism's InnerTube client and parser), playable
//! streams through our port of Prism's stream resolver.
//!
//! Only the service is named here, as a source (RULES.md B4); nothing of its branding is used.

mod innertube;
mod parse;
mod player;

use std::collections::HashSet;
use std::sync::Mutex;

use serde_json::json;

use crate::music::{
    Account, Artist, Card, Collection, Credentials, Item, MusicSource, Page, Quality, Radio,
    SearchKind, Song, SourceError, Stream,
};

pub use player::{AudioChoice, pick_audio};

/// The user agent of YouTube's visionOS app, which stream URLs from its player answers expect too.
pub const VISIONOS_USER_AGENT: &str =
    "com.google.visionos.youtube/1.02(RealityDevice14,1; U; CPU visionOS 25_6_0 like Mac OS X; US)";

/// What was pasted, as a `Cookie` header: a leading "cookie:", quotes and line breaks dropped.
pub fn clean_cookie(pasted: &str) -> String {
    let t = pasted.trim();
    let t = t
        .get(..7)
        .filter(|p| p.eq_ignore_ascii_case("cookie:"))
        .map_or(t, |_| &t[7..]);
    t.split(['\r', '\n'])
        .map(str::trim)
        .collect::<String>()
        .trim()
        .trim_matches('"')
        .to_owned()
}

/// The YouTube Music source: signed out, or signed in with cookies from the listener's browser (Phase 3e). Streams
/// are always resolved signed out.
pub struct YouTubeMusic {
    api: innertube::InnerTube,
    player: Mutex<player::Resolver>,
}

impl YouTubeMusic {
    pub fn new() -> Result<Self, SourceError> {
        Ok(YouTubeMusic {
            api: innertube::InnerTube::new()?,
            player: Mutex::new(player::Resolver::new()?),
        })
    }

    fn resolver(&self) -> std::sync::MutexGuard<'_, player::Resolver> {
        self.player.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// At most this many parts of 100 songs are fetched for one playlist (5,000 songs).
const MAX_PARTS: u32 = 50;

/// At most this many parts of a page of shelves (Home) are fetched.
const PAGE_PARTS: u32 = 4;
/// Songs asked for in one "get_queue".
const SONGS_AT_ONCE: usize = 50;

/// The `params` YouTube Music's web app sends for each search tab (as in Prism's `SearchFilter`).
fn search_params(kind: SearchKind) -> &'static str {
    match kind {
        SearchKind::Songs => "EgWKAQIIAWoMEA4QChADEAQQCRAF",
        SearchKind::Videos => "EgWKAQIQAWoMEA4QChADEAQQCRAF",
        SearchKind::Albums => "EgWKAQIYAWoMEA4QChADEAQQCRAF",
        SearchKind::Artists => "EgWKAQIgAWoMEA4QChADEAQQCRAF",
        // YouTube Music's own playlists; people's playlists are another tab, left for later.
        SearchKind::Playlists => "EgeKAQQoADgBagwQDhAKEAMQBBAJEAU=",
    }
}

impl YouTubeMusic {
    /// One `get_queue`. A single unknown id fails the whole answer (404): then each half is asked on its own, down
    /// to the id at fault, which is left out. A network failure stops it.
    fn songs_part(&self, ids: &[String], out: &mut Vec<Song>) -> Result<(), SourceError> {
        match self
            .api
            .post_anonymous("music/get_queue", json!({ "videoIds": ids }))
        {
            Ok(answer) => {
                out.extend(parse::queue_songs(&answer));
                Ok(())
            }
            Err(SourceError::Service(_)) if ids.len() > 1 => {
                let (a, b) = ids.split_at(ids.len() / 2);
                self.songs_part(a, out)?;
                self.songs_part(b, out)
            }
            Err(SourceError::Service(_)) => Ok(()),
            Err(e) => Err(e),
        }
    }

    /// A `browse`, signed in when we are. Signed in, a public page can be "not found" for the account while it opens
    /// signed out (Prism #18), so a 404 is asked again without it; the account's own pages stay refused that way.
    fn browse(&self, body: serde_json::Value) -> Result<serde_json::Value, SourceError> {
        match self.api.post("browse", body.clone()) {
            Err(SourceError::Service(m)) if m.contains("404") && self.api.signed_in() => self
                .api
                .post_anonymous("browse", body)
                .map_err(|_| SourceError::Service(m)),
            other => other,
        }
    }
}

/// Library cards that aren't playlists to bring over: "New playlist", Liked music (brought over as liked songs) and
/// Episodes for later.
fn library_playlist(c: &Card) -> bool {
    let id = c.id.strip_prefix("VL").unwrap_or(&c.id);
    !matches!(id, "LM" | "SE" | "") && !id.starts_with("FEmusic")
}

impl MusicSource for YouTubeMusic {
    fn search_songs(&self, query: &str) -> Result<Vec<Song>, SourceError> {
        Ok(self
            .search(query, SearchKind::Songs)?
            .into_iter()
            .filter_map(|i| match i {
                Item::Song(s) => Some(s),
                _ => None,
            })
            .collect())
    }

    fn search(&self, query: &str, kind: SearchKind) -> Result<Vec<Item>, SourceError> {
        let query = query.trim();
        if query.is_empty() {
            return Ok(Vec::new());
        }
        // Signed out even when signed in, as Prism asks: YouTube would keep each search in the account's history.
        let answer = self.api.post_anonymous(
            "search",
            json!({ "query": query, "params": search_params(kind) }),
        )?;
        Ok(parse::search_results(&answer))
    }

    fn collection(&self, id: &str) -> Result<Collection, SourceError> {
        let page = self.browse(json!({ "browseId": id }))?;
        let mut c = parse::collection(&page, id)
            .ok_or_else(|| SourceError::Service("this page couldn't be read".into()))?;
        // A long playlist comes 100 songs at a time. A part that fails stops here: the songs so far still show.
        // YouTube sometimes sends part of a list twice: repeats are dropped, and a part with nothing new ends it.
        let mut seen: HashSet<String> = c.songs.iter().map(|s| s.id.clone()).collect();
        let mut parts = 1;
        while let Some(token) = c.more.take()
            && parts < MAX_PARTS
        {
            let Ok(answer) = self.api.post("browse", json!({ "continuation": token })) else {
                break;
            };
            let (songs, more) = parse::more_tracks(&answer);
            let before = c.songs.len();
            c.songs
                .extend(songs.into_iter().filter(|s| seen.insert(s.id.clone())));
            if c.songs.len() == before {
                break;
            }
            c.more = more;
            parts += 1;
        }
        Ok(c)
    }

    fn page(&self, id: &str, params: Option<&str>) -> Result<Page, SourceError> {
        let mut body = json!({ "browseId": id });
        if let Some(p) = params {
            body["params"] = p.into();
        }
        let (mut page, mut more) = parse::page(&self.browse(body)?);
        // Home comes in parts, a few shelves each: a few parts make a page worth scrolling.
        let mut parts = 1;
        while let Some(token) = more.take()
            && parts < PAGE_PARTS
        {
            let Ok(answer) = self.api.post("browse", json!({ "continuation": token })) else {
                break;
            };
            let (next, after) = parse::page(&answer);
            if next.shelves.is_empty() {
                break;
            }
            page.shelves.extend(next.shelves);
            more = after;
            parts += 1;
        }
        Ok(page)
    }

    fn radio(&self, song_id: &str, more: Option<&str>) -> Result<Radio, SourceError> {
        // As YouTube Music's web app asks (Prism's `next`): audio only, its normal mix of songs.
        let ask = |token: Option<&str>| {
            let mut body = json!({
                "isAudioOnly": true,
                "enablePersistentPlaylistPanel": true,
                "tunerSettingValue": "AUTOMIX_SETTING_NORMAL",
            });
            match token {
                Some(t) => body["continuation"] = t.into(),
                None => {
                    body["videoId"] = song_id.into();
                    body["playlistId"] = format!("RDAMVM{song_id}").into();
                }
            }
            self.api.post("next", body)
        };
        let answer = ask(more)?;
        if let Some(r) = parse::radio(&answer) {
            return Ok(r);
        }
        // No queue in the answer, only a token to load it with: asked once more.
        let again = parse::reload_token(&answer)
            .map(|t| ask(Some(&t)))
            .transpose()?;
        again
            .as_ref()
            .and_then(parse::radio)
            .ok_or_else(|| SourceError::Service("no radio for this song".into()))
    }

    fn songs(&self, ids: &[String]) -> Result<Vec<Song>, SourceError> {
        // The web app's "get_queue", which answers for many songs at once (how a shared queue is opened).
        let mut out = Vec::with_capacity(ids.len());
        for part in ids.chunks(SONGS_AT_ONCE) {
            self.songs_part(part, &mut out)?;
        }
        Ok(out)
    }

    fn artist(&self, id: &str) -> Result<Artist, SourceError> {
        let page = self.browse(json!({ "browseId": id }))?;
        parse::artist(&page, id)
            .ok_or_else(|| SourceError::Service("this page couldn't be read".into()))
    }

    fn sign_in(&self, cookie: &str) -> Result<(Credentials, Account), SourceError> {
        let cookie = clean_cookie(cookie);
        if innertube::authorization(&cookie, 0).is_none() {
            return Err(SourceError::Service(
                "that isn't a signed-in music.youtube.com cookie (it has no SAPISID): copy the whole cookie header of a request to music.youtube.com".into(),
            ));
        }
        let before = self.api.credentials();
        let data_sync_id = self.api.data_sync_id(&cookie)?;
        let credentials = Credentials {
            cookie,
            auth_user: 0,
            data_sync_id,
        };
        self.api.set_credentials(Some(credentials.clone()));
        match self.account() {
            Ok(account) => Ok((credentials, account)),
            Err(e) => {
                self.api.set_credentials(before);
                Err(e)
            }
        }
    }

    fn use_credentials(&self, credentials: Option<Credentials>) {
        if self.api.credentials() != credentials {
            self.api.set_credentials(credentials);
        }
    }

    fn account(&self) -> Result<Account, SourceError> {
        if !self.api.signed_in() {
            return Err(SourceError::Service("signed out".into()));
        }
        let answer = self.api.post("account/account_menu", json!({}))?;
        let (name, email, photo) = parse::account(&answer).ok_or_else(|| {
            SourceError::Service(
                "YouTube Music answered as signed out: the cookie has expired or its browser signed out".into(),
            )
        })?;
        Ok(Account { name, email, photo })
    }

    fn liked_songs(&self) -> Result<Collection, SourceError> {
        // The account's "Liked music" playlist; it comes 100 at a time like any long one.
        let mut c = self.collection("VLLM")?;
        c.title = "Liked music".into();
        Ok(c)
    }

    fn library_playlists(&self) -> Result<Vec<Card>, SourceError> {
        let (mut items, mut more) = parse::library_items(
            &self
                .api
                .post("browse", json!({ "browseId": "FEmusic_liked_playlists" }))?,
        );
        // They come 25 at a time.
        let mut parts = 1;
        while let Some(token) = more.take()
            && parts < MAX_PARTS
        {
            let Ok(answer) = self.api.post("browse", json!({ "continuation": token })) else {
                break;
            };
            let (next, after) = parse::library_items(&answer);
            if next.is_empty() {
                break;
            }
            items.extend(next);
            more = after;
            parts += 1;
        }
        let mut seen = HashSet::new();
        Ok(items
            .into_iter()
            .filter_map(|i| match i {
                Item::Playlist(c) => Some(c),
                _ => None,
            })
            .filter(library_playlist)
            .filter(|c| seen.insert(c.id.clone()))
            .collect())
    }

    fn stream(&self, song_id: &str, quality: Quality) -> Result<Stream, SourceError> {
        if let Some(f) = self.resolver().cached(song_id) {
            return f.stream(quality);
        }
        // The request runs without the lock held, so a slow answer doesn't hold up other songs.
        let client = self.resolver().client();
        let found = player::resolve(&client, song_id)?;
        self.resolver().store(song_id, &found);
        found.stream(quality)
    }

    fn forget_stream(&self, song_id: &str) {
        self.resolver().forget(song_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_a_pasted_cookie_header() {
        assert_eq!(
            clean_cookie(
                "cookie: A=1; SAPISID=x
"
            ),
            "A=1; SAPISID=x"
        );
        assert_eq!(clean_cookie("\"A=1; SAPISID=x\""), "A=1; SAPISID=x");
        assert_eq!(
            clean_cookie(
                "A=1; SAPI
SID=x"
            ),
            "A=1; SAPISID=x"
        );
        let c = |id: &str| Card {
            id: id.into(),
            title: String::new(),
            subtitle: String::new(),
            thumbnail: None,
        };
        assert!(library_playlist(&c("VLPLabc")));
        assert!(!library_playlist(&c("VLLM")));
        assert!(!library_playlist(&c("VLSE")));
    }
}

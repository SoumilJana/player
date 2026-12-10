//! YouTube Music: search and pages through its web API (our port of Prism's InnerTube client and parser), playable
//! streams through our port of Prism's stream resolver.
//!
//! Only the service is named here, as a source (RULES.md B4); nothing of its branding is used.

mod innertube;
mod parse;
mod player;

use std::sync::Mutex;

use serde_json::json;

use crate::music::{
    Artist, Collection, Item, MusicSource, Quality, SearchKind, Song, SourceError, Stream,
};

pub use player::{AudioChoice, pick_audio};

/// The user agent of YouTube's visionOS app, which stream URLs from its player answers expect too.
pub const VISIONOS_USER_AGENT: &str =
    "com.google.visionos.youtube/1.02(RealityDevice14,1; U; CPU visionOS 25_6_0 like Mac OS X; US)";

/// The YouTube Music source. Signed out for now; signing in comes in Phase 3.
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
        let answer = self.api.post(
            "search",
            json!({ "query": query, "params": search_params(kind) }),
        )?;
        Ok(parse::search_results(&answer))
    }

    fn collection(&self, id: &str) -> Result<Collection, SourceError> {
        let page = self.api.post("browse", json!({ "browseId": id }))?;
        parse::collection(&page, id)
            .ok_or_else(|| SourceError::Service("this page couldn't be read".into()))
    }

    fn artist(&self, id: &str) -> Result<Artist, SourceError> {
        let page = self.api.post("browse", json!({ "browseId": id }))?;
        parse::artist(&page, id)
            .ok_or_else(|| SourceError::Service("this page couldn't be read".into()))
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

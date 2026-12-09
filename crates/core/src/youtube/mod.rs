//! YouTube Music: search through ytmapi-rs, playable streams through our port of Prism's stream resolver.
//!
//! Only the service is named here, as a source (RULES.md B4); nothing of its branding is used.

mod player;
mod search;

use std::sync::Mutex;

use crate::music::{MusicSource, Quality, Song, SourceError, Stream};

pub use player::{AudioChoice, pick_audio};

/// The user agent of YouTube's visionOS app, which stream URLs from its player answers expect too.
pub const VISIONOS_USER_AGENT: &str =
    "com.google.visionos.youtube/1.02(RealityDevice14,1; U; CPU visionOS 25_6_0 like Mac OS X; US)";

/// The YouTube Music source. Signed out for now; signing in comes in Phase 3.
pub struct YouTubeMusic {
    search: search::Search,
    player: Mutex<player::Resolver>,
}

impl YouTubeMusic {
    pub fn new() -> Result<Self, SourceError> {
        Ok(YouTubeMusic {
            search: search::Search::new()?,
            player: Mutex::new(player::Resolver::new()?),
        })
    }

    fn resolver(&self) -> std::sync::MutexGuard<'_, player::Resolver> {
        self.player.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl MusicSource for YouTubeMusic {
    fn search_songs(&self, query: &str) -> Result<Vec<Song>, SourceError> {
        self.search.songs(query)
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

//! Song search through ytmapi-rs, signed out.
//!
//! ytmapi-rs is async; a small single-threaded tokio runtime runs its calls, and only while a search is under way
//! (rule B1: nothing runs in the background).

use std::sync::Mutex;

use tokio::runtime::{Builder, Runtime};
use ytmapi_rs::YtMusic;
use ytmapi_rs::auth::noauth::NoAuthToken;
use ytmapi_rs::common::YoutubeID;

use crate::music::{Song, SourceError, parse_clock};

pub(super) struct Search {
    runtime: Runtime,
    /// Made on the first search, and again after an error, in case its token went stale.
    api: Mutex<Option<YtMusic<NoAuthToken>>>,
}

impl Search {
    pub(super) fn new() -> Result<Self, SourceError> {
        let runtime = Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| SourceError::Service(e.to_string()))?;
        Ok(Search {
            runtime,
            api: Mutex::new(None),
        })
    }

    pub(super) fn songs(&self, query: &str) -> Result<Vec<Song>, SourceError> {
        let query = query.trim();
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let mut api = self.api.lock().unwrap_or_else(|e| e.into_inner());
        self.runtime.block_on(async {
            if api.is_none() {
                *api = Some(
                    YtMusic::new_unauthenticated()
                        .await
                        .map_err(|e| SourceError::Network(e.to_string()))?,
                );
            }
            let found = api.as_ref().expect("set above").search_songs(query).await;
            match found {
                Ok(songs) => Ok(songs
                    .into_iter()
                    .map(|s| Song {
                        id: s.video_id.get_raw().to_owned(),
                        title: s.title,
                        artists: s.artist,
                        album: s.album.map(|a| a.name),
                        duration_secs: parse_clock(&s.duration),
                        thumbnail: s
                            .thumbnails
                            .into_iter()
                            .max_by_key(|t| t.width)
                            .map(|t| t.url),
                    })
                    .collect()),
                Err(e) => {
                    *api = None;
                    Err(SourceError::Service(e.to_string()))
                }
            }
        })
    }
}

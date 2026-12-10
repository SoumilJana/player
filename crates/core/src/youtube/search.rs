//! Song search, signed out: ytmapi-rs sends the request, and we read the answer ourselves.
//!
//! ytmapi-rs's own parser fails the whole search when one row has a layout it doesn't expect (for "jalebi", one song
//! row out of 20 had an extra field). Here a row we can't read is skipped and the rest are shown, the way Prism reads
//! search answers field by field.
//!
//! ytmapi-rs is async; a small single-threaded tokio runtime runs its calls, and only while a search is under way
//! (rule B1: nothing runs in the background).

use std::sync::Mutex;

use serde_json::Value;
use tokio::runtime::{Builder, Runtime};
use ytmapi_rs::YtMusic;
use ytmapi_rs::auth::noauth::NoAuthToken;
use ytmapi_rs::query::SearchQuery;
use ytmapi_rs::query::search::SongsFilter;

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
        let answer = self.runtime.block_on(async {
            if api.is_none() {
                *api = Some(
                    YtMusic::new_unauthenticated()
                        .await
                        .map_err(|e| SourceError::Network(e.to_string()))?,
                );
            }
            let search = SearchQuery::new_filtered(query, SongsFilter);
            api.as_ref()
                .expect("set above")
                .json_query(search)
                .await
                .map_err(|e| SourceError::Service(e.to_string()))
        });
        let answer = match answer {
            Ok(json) => {
                serde_json::to_value(json).map_err(|e| SourceError::Service(e.to_string()))?
            }
            Err(e) => {
                *api = None;
                return Err(e);
            }
        };
        Ok(songs_in(&answer))
    }
}

/// Every song row in a search answer, skipping rows that can't be read or can't be played, and repeats.
fn songs_in(answer: &Value) -> Vec<Song> {
    let mut seen = std::collections::HashSet::new();
    let sections = answer
        .pointer("/contents/tabbedSearchResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents")
        .and_then(Value::as_array);
    sections
        .into_iter()
        .flatten()
        .filter_map(|s| {
            s.pointer("/musicShelfRenderer/contents")
                .and_then(Value::as_array)
        })
        .flatten()
        .filter_map(|row| row.get("musicResponsiveListItemRenderer"))
        .filter_map(song_in)
        .filter(|s| seen.insert(s.id.clone()))
        .collect()
}

/// One song row: title in the first column; "artist • album • 3:45" in the second (album sometimes missing, and
/// sometimes more fields than that).
fn song_in(row: &Value) -> Option<Song> {
    if row
        .get("musicItemRendererDisplayPolicy")
        .and_then(Value::as_str)
        == Some("MUSIC_ITEM_RENDERER_DISPLAY_POLICY_GREY_OUT")
    {
        return None; // Shown greyed out: not playable here.
    }
    let id = row
        .pointer("/playlistItemData/videoId")
        .or_else(|| {
            row.pointer(
                "/overlay/musicItemThumbnailOverlayRenderer/content/musicPlayButtonRenderer\
                 /playNavigationEndpoint/watchEndpoint/videoId",
            )
        })
        .and_then(Value::as_str)?
        .to_owned();
    let column = |n: usize| {
        row.pointer(&format!(
            "/flexColumns/{n}/musicResponsiveListItemFlexColumnRenderer/text/runs"
        ))
        .and_then(Value::as_array)
    };
    let title = column(0)?.first()?.get("text")?.as_str()?.to_owned();
    let runs = column(1)?;
    let text: String = runs
        .iter()
        .filter_map(|r| r.get("text").and_then(Value::as_str))
        .collect();
    let mut fields: Vec<&str> = text.split(" • ").map(str::trim).collect();
    // Some answers start with the kind of result.
    if matches!(fields.first(), Some(&("Song" | "Video" | "Episode"))) {
        fields.remove(0);
    }
    let duration_secs = fields.last().and_then(|f| parse_clock(f));
    if duration_secs.is_some() {
        fields.pop();
    }
    let album = runs
        .iter()
        .find(|r| page_type(r) == Some("MUSIC_PAGE_TYPE_ALBUM"))
        .and_then(|r| r.get("text").and_then(Value::as_str))
        .map(str::to_owned)
        .or_else(|| (fields.len() >= 2).then(|| fields[fields.len() - 1].to_owned()));
    let artists = fields.first().filter(|a| !a.is_empty())?.to_string();
    let thumbnail = row
        .pointer("/thumbnail/musicThumbnailRenderer/thumbnail/thumbnails")
        .and_then(Value::as_array)
        .and_then(|t| {
            t.iter()
                .max_by_key(|t| t.get("width").and_then(Value::as_u64).unwrap_or(0))
        })
        .and_then(|t| t.get("url").and_then(Value::as_str))
        .map(str::to_owned);
    Some(Song {
        id,
        title,
        artists,
        album,
        duration_secs,
        thumbnail,
    })
}

/// What a byline run links to, such as `MUSIC_PAGE_TYPE_ALBUM` or `MUSIC_PAGE_TYPE_ARTIST`.
fn page_type(run: &Value) -> Option<&str> {
    run.pointer(
        "/navigationEndpoint/browseEndpoint/browseEndpointContextSupportedConfigs         /browseEndpointContextMusicConfig/pageType",
    )
    .and_then(Value::as_str)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn run(text: &str) -> Value {
        json!({ "text": text })
    }

    fn album_run(text: &str) -> Value {
        json!({ "text": text, "navigationEndpoint": { "browseEndpoint": {
            "browseId": "MPREb_x",
            "browseEndpointContextSupportedConfigs": { "browseEndpointContextMusicConfig": {
                "pageType": "MUSIC_PAGE_TYPE_ALBUM" } } } } })
    }

    fn row(id: &str, title: &str, byline: Vec<Value>) -> Value {
        json!({ "musicResponsiveListItemRenderer": {
            "playlistItemData": { "videoId": id },
            "thumbnail": { "musicThumbnailRenderer": { "thumbnail": { "thumbnails": [
                { "url": "small", "width": 60 }, { "url": "big", "width": 120 } ] } } },
            "flexColumns": [
                { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [ run(title) ] } } },
                { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": byline } } }
            ]
        } })
    }

    fn answer(rows: Vec<Value>) -> Value {
        json!({ "contents": { "tabbedSearchResultsRenderer": { "tabs": [ { "tabRenderer": { "content": {
            "sectionListRenderer": { "contents": [ { "musicShelfRenderer": { "contents": rows } } ] } } } } ] } } })
    }

    #[test]
    fn reads_rows_and_skips_the_ones_it_cant() {
        let a = answer(vec![
            row(
                "a1",
                "Yellow",
                vec![
                    run("Coldplay"),
                    run(" • "),
                    album_run("Parachutes"),
                    run(" • "),
                    run("4:27"),
                ],
            ),
            // No album.
            row(
                "a2",
                "Single",
                vec![run("Someone"), run(" • "), run("3:05")],
            ),
            // Four fields (what broke ytmapi-rs): artist, an extra, album, length.
            row(
                "a3",
                "Jalebi Baby",
                vec![
                    run("Tesher"),
                    run(" • "),
                    run("1.2B plays"),
                    run(" • "),
                    album_run("Jalebi Baby"),
                    run(" • "),
                    run("3:00"),
                ],
            ),
            // Unreadable: no byline at all. Skipped, the others still come back.
            json!({ "musicResponsiveListItemRenderer": { "playlistItemData": { "videoId": "bad" } } }),
        ]);
        let songs = songs_in(&a);
        assert_eq!(songs.len(), 3);
        assert_eq!(songs[0].artists, "Coldplay");
        assert_eq!(songs[0].album.as_deref(), Some("Parachutes"));
        assert_eq!(songs[0].duration_secs, Some(267));
        assert_eq!(songs[0].thumbnail.as_deref(), Some("big"));
        assert_eq!(songs[1].album, None);
        assert_eq!(songs[1].duration_secs, Some(185));
        assert_eq!(songs[2].artists, "Tesher");
        assert_eq!(songs[2].album.as_deref(), Some("Jalebi Baby"));
        assert_eq!(songs[2].duration_secs, Some(180));
    }
}

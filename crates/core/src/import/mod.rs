//! Bringing music from other apps (Phase 3d): reading their playlists and finding each song on YouTube Music.

pub mod files;
pub mod keys;
pub mod links;
pub mod matcher;
pub mod spotify_web;

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::music::MusicSource;
use matcher::{Matched, Status, Track};

/// Songs looked up at the same time: quick enough for a few hundred songs in a minute or two, gentle on YouTube.
pub const AT_ONCE: usize = 4;

/// Each track's match, in the playlist's order.
pub struct Outcome {
    pub tracks: Vec<Track>,
    pub matches: Vec<Matched>,
}

impl Outcome {
    pub fn count(&self, status: Status) -> usize {
        self.matches.iter().filter(|m| m.status == status).count()
    }
}

/// Finds every track on YouTube Music, [`AT_ONCE`] at a time, calling `progress(done, total)` as each one is known.
/// A song that's in several lists is looked up once. Tracks known only by their video id (Takeout) get their
/// details first, in a few batch lookups; a video that's gone counts as not found. A track whose search fails (the
/// network) counts as not found too: the listener can try again.
pub fn find_all(
    source: &dyn MusicSource,
    mut tracks: Vec<Track>,
    progress: impl Fn(usize, usize) + Sync,
) -> Outcome {
    fill_details(source, &mut tracks);
    let total = tracks.len();
    // One lookup per different song: the first track of each key stands for the others.
    let mut first_of: HashMap<String, usize> = HashMap::new();
    let stands_for: Vec<usize> = tracks
        .iter()
        .enumerate()
        .map(|(i, t)| *first_of.entry(key_of(t)).or_insert(i))
        .collect();
    let lookups: Vec<usize> = (0..total).filter(|&i| stands_for[i] == i).collect();
    let next = AtomicUsize::new(0);
    let done = AtomicUsize::new(0);
    let results: Mutex<Vec<Option<Matched>>> = Mutex::new(vec![None; total]);
    std::thread::scope(|scope| {
        for _ in 0..AT_ONCE.min(lookups.len()) {
            scope.spawn(|| {
                loop {
                    let n = next.fetch_add(1, Ordering::Relaxed);
                    let Some(&i) = lookups.get(n) else {
                        break;
                    };
                    let t = &tracks[i];
                    let m = if t.title.is_empty() {
                        none()
                    } else {
                        matcher::find(source, t).unwrap_or_else(|_| none())
                    };
                    results.lock().unwrap_or_else(|e| e.into_inner())[i] = Some(m);
                    progress(done.fetch_add(1, Ordering::Relaxed) + 1, lookups.len());
                }
            });
        }
    });
    let results = results.into_inner().unwrap_or_else(|e| e.into_inner());
    let matches = (0..total)
        .map(|i| results[stands_for[i]].clone().unwrap_or_else(none))
        .collect();
    Outcome { tracks, matches }
}

fn none() -> Matched {
    Matched {
        status: Status::None,
        song: None,
        choices: Vec::new(),
    }
}

fn key_of(t: &Track) -> String {
    match &t.youtube_id {
        Some(id) => id.clone(),
        None => keys::song_key(&t.title, &t.artist),
    }
}

/// Tracks named only by a video id get its title, artists, length and cover; ids YouTube doesn't know keep an empty
/// title (not found).
fn fill_details(source: &dyn MusicSource, tracks: &mut [Track]) {
    let ids: Vec<String> = tracks
        .iter()
        .filter(|t| t.title.is_empty())
        .filter_map(|t| t.youtube_id.clone())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    if ids.is_empty() {
        return;
    }
    let Ok(songs) = source.songs(&ids) else {
        return;
    };
    let by_id: HashMap<&str, &crate::music::Song> =
        songs.iter().map(|s| (s.id.as_str(), s)).collect();
    for t in tracks.iter_mut().filter(|t| t.title.is_empty()) {
        if let Some(s) = t.youtube_id.as_deref().and_then(|id| by_id.get(id)) {
            t.title = s.title.clone();
            t.artist = s.artists.clone();
            t.album = s.album.clone();
            t.duration_secs = s.duration_secs;
            t.thumbnail = s.thumbnail.clone();
        }
    }
}

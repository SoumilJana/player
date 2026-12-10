//! Bringing music from other apps (Phase 3d): reading their playlists and finding each song on YouTube Music.

pub mod keys;
pub mod links;
pub mod matcher;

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
/// A track whose search fails (the network) counts as not found; the listener can try the import again.
pub fn find_all(
    source: &dyn MusicSource,
    tracks: Vec<Track>,
    progress: impl Fn(usize, usize) + Sync,
) -> Outcome {
    let total = tracks.len();
    let next = AtomicUsize::new(0);
    let done = AtomicUsize::new(0);
    let results: Mutex<Vec<Option<Matched>>> = Mutex::new(vec![None; total]);
    std::thread::scope(|scope| {
        for _ in 0..AT_ONCE.min(total) {
            scope.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(t) = tracks.get(i) else {
                        break;
                    };
                    let m = matcher::find(source, t).unwrap_or(Matched {
                        status: Status::None,
                        song: None,
                        choices: Vec::new(),
                    });
                    results.lock().unwrap_or_else(|e| e.into_inner())[i] = Some(m);
                    progress(done.fetch_add(1, Ordering::Relaxed) + 1, total);
                }
            });
        }
    });
    let matches = results
        .into_inner()
        .unwrap_or_else(|e| e.into_inner())
        .into_iter()
        .map(|m| {
            m.unwrap_or(Matched {
                status: Status::None,
                song: None,
                choices: Vec::new(),
            })
        })
        .collect();
    Outcome { tracks, matches }
}

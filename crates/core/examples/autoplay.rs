//! Checks autoplay against YouTube Music, with no UI: `cargo run --example autoplay -- "a song"`.
//! Takes the first song found as the queue, then tops it up several times in a row, as the session does when the
//! queue nears its end, and prints what each top-up added and how long it took.

use std::time::Instant;

use mote_core::autoplay::{Ask, top_up};
use mote_core::music::{MusicSource, Song};
use mote_core::youtube::YouTubeMusic;

fn main() {
    let query = std::env::args().skip(1).collect::<Vec<_>>().join(" ");
    let yt = YouTubeMusic::new().expect("source");
    let first = yt
        .search_songs(&query)
        .expect("search")
        .into_iter()
        .next()
        .expect("a song");
    println!("Queue: {} · {}", first.title, first.artists);
    let mut queue: Vec<Song> = vec![first];
    let mut seed: Option<String> = None;
    let mut more: Option<String> = None;
    for round in 1..=4 {
        let ask = Ask {
            seed: seed
                .clone()
                .unwrap_or_else(|| queue.last().unwrap().id.clone()),
            more: more.clone(),
            other_seeds: queue.iter().rev().take(3).map(|s| s.id.clone()).collect(),
            in_queue: queue.iter().map(|s| s.id.clone()).collect(),
            heard_lately: Default::default(),
        };
        let t = Instant::now();
        let up = top_up(&yt, ask).expect("top-up");
        let mut artists: Vec<String> = up.add.iter().map(|s| s.artists.clone()).collect();
        artists.dedup();
        println!(
            "Top-up {round}: {} songs in {:?} ({} artists runs), more: {}",
            up.add.len(),
            t.elapsed(),
            artists.len(),
            up.more.is_some()
        );
        for s in up.add.iter().take(3) {
            println!("  {} · {}", s.title, s.artists);
        }
        seed = Some(up.seed);
        more = up.more;
        queue.extend(up.add);
    }
    let mut ids: Vec<&str> = queue.iter().map(|s| s.id.as_str()).collect();
    let total = ids.len();
    ids.sort_unstable();
    ids.dedup();
    println!("Queue now {total} songs, {} different.", ids.len());
}

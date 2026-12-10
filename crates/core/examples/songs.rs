//! Looks up songs by their YouTube ids, with no UI: `cargo run --example songs -- <id> [id ...]`.

use std::time::Instant;

use mote_core::music::MusicSource;
use mote_core::youtube::YouTubeMusic;

fn main() {
    let ids: Vec<String> = std::env::args().skip(1).collect();
    let yt = YouTubeMusic::new().expect("source");
    let t = Instant::now();
    let songs = yt.songs(&ids).expect("songs");
    println!("{} of {} in {:?}", songs.len(), ids.len(), t.elapsed());
    for s in songs {
        println!(
            "  {} · {} · {} · {:?} · {:?}",
            s.id, s.title, s.artists, s.album, s.duration_secs
        );
    }
}

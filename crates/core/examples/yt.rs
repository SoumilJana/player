//! Searches YouTube Music and plays the first song, with no UI: `cargo run --example yt -- "song name"`.
//! For testing the stream resolver and the network reader.

use std::time::{Duration, Instant};

use mote_core::audio::{PlayState, Player};
use mote_core::music::MusicSource;
use mote_core::youtube::YouTubeMusic;

fn main() {
    let query = std::env::args().skip(1).collect::<Vec<_>>().join(" ");
    let yt = YouTubeMusic::new().expect("source");
    let t = Instant::now();
    let songs = yt.search_songs(&query).expect("search");
    println!("search: {} songs in {:?}", songs.len(), t.elapsed());
    for s in songs.iter().take(5) {
        println!(
            "  {} · {} · {:?} · {}",
            s.title, s.artists, s.duration_secs, s.id
        );
    }
    let song = songs.first().expect("no results");
    let t = Instant::now();
    let quality = match std::env::var("QUALITY").as_deref() {
        Ok("low") => mote_core::music::Quality::Low,
        Ok("normal") => mote_core::music::Quality::Normal,
        _ => mote_core::music::Quality::High,
    };
    let stream = yt.stream(&song.id, quality).expect("stream");
    println!(
        "stream: {} {} kbps in {:?}",
        stream.mime,
        stream.kbps,
        t.elapsed()
    );
    let player = Player::new().expect("player");
    let t = Instant::now();
    player.load_with_duration(&stream.url, stream.duration_secs, true);
    let secs: u64 = std::env::var("PLAY_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(15);
    let mut started = false;
    let end = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < end {
        std::thread::sleep(Duration::from_millis(100));
        let s = player.status();
        if !started && s.position_secs > 0.0 {
            started = true;
            println!("first sound after {:?}", t.elapsed());
        }
        if s.state == PlayState::Error || s.state == PlayState::Ended {
            println!("{:?} {:?}", s.state, s.error);
            break;
        }
    }
    if let Ok(at) = std::env::var("SEEK_TO") {
        player.seek(at.parse().unwrap());
        std::thread::sleep(Duration::from_secs(4));
    }
    let s = player.status();
    println!(
        "at {:.1}s of {:?}, underruns {}, error {:?}",
        s.position_secs, s.duration_secs, s.underruns, s.error
    );
}

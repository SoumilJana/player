//! Brings a playlist link over with no UI: `cargo run --example import -- <link>`.
//! Reads the playlist, finds each song on YouTube Music and prints how sure each match is, with the time taken.

use std::time::Instant;

use mote_core::import::matcher::Status;
use mote_core::import::{find_all, links};
use mote_core::youtube::YouTubeMusic;

fn main() {
    let text = std::env::args().skip(1).collect::<Vec<_>>().join(" ");
    let Some(link) = links::recognise(&text) else {
        eprintln!("not a link we can read: {text}");
        return;
    };
    let yt = YouTubeMusic::new().expect("source");
    let t = Instant::now();
    let p = links::read(&link, &yt).expect("read");
    println!(
        "{} · {} by {}: {} songs{}{} in {:?}",
        p.from.name(),
        p.title,
        p.by,
        p.tracks.len(),
        p.listed_of
            .map(|n| format!(" (of {n})"))
            .unwrap_or_default(),
        if p.cut_short {
            " (the page's limit: maybe more)"
        } else {
            ""
        },
        t.elapsed()
    );
    let t = Instant::now();
    let out = find_all(&yt, p.tracks, |_, _| {});
    println!(
        "Matched in {:?}: {} sure, {} to look at, {} not found",
        t.elapsed(),
        out.count(Status::Sure),
        out.count(Status::Review),
        out.count(Status::None)
    );
    for (track, m) in out.tracks.iter().zip(&out.matches) {
        if m.status == Status::Sure {
            continue;
        }
        let pick = m
            .song
            .as_ref()
            .map(|s| format!("{} · {} ({:?}s)", s.title, s.artists, s.duration_secs))
            .unwrap_or_else(|| "nothing".into());
        println!(
            "  {:?}: {} · {} ({:?}s) → {pick}",
            m.status, track.title, track.artist, track.duration_secs
        );
    }
}

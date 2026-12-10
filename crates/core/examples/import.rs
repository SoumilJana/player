//! Brings music over with no UI: `cargo run --example import -- <link>` or `-- <file, zip or folder> [...]`.
//! Reads the playlists, finds each song on YouTube Music and prints how sure each match is, with the time taken.

use std::time::Instant;

use mote_core::import::links::{self, Playlist};
use mote_core::import::matcher::Status;
use mote_core::import::{files, find_all};
use mote_core::youtube::YouTubeMusic;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let yt = YouTubeMusic::new().expect("source");
    let t = Instant::now();
    let lists: Vec<Playlist> = if std::path::Path::new(&args[0]).exists() {
        let found = files::read_paths(&args);
        if !found.skipped.is_empty() {
            println!("Passed over: {}", found.skipped.join(", "));
        }
        found.playlists
    } else {
        let Some(link) = links::recognise(&args.join(" ")) else {
            eprintln!("not a link or a file we can read");
            return;
        };
        vec![links::read(&link, &yt).expect("read")]
    };
    for p in &lists {
        println!(
            "{} · {}{}: {} songs{}{}",
            p.from.name(),
            p.title,
            if p.liked { " (liked)" } else { "" },
            p.tracks.len(),
            p.listed_of
                .map(|n| format!(" (of {n})"))
                .unwrap_or_default(),
            if p.cut_short {
                " (the page's limit: maybe more)"
            } else {
                ""
            },
        );
    }
    println!("Read in {:?}", t.elapsed());
    let tracks: Vec<_> = lists.into_iter().flat_map(|p| p.tracks).collect();
    let t = Instant::now();
    let out = find_all(&yt, tracks, |_, _| {});
    println!(
        "Matched in {:?}: {} sure, {} to look at, {} not found",
        t.elapsed(),
        out.count(Status::Sure),
        out.count(Status::Review),
        out.count(Status::None)
    );
    for (track, m) in out.tracks.iter().zip(&out.matches) {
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

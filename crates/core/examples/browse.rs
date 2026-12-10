//! Checks search tabs and pages against YouTube Music, with no UI: `cargo run --example browse -- "coldplay"`.
//! Prints each tab's first results, then the first album's and the first artist's pages.

use std::time::Instant;

use mote_core::music::{Item, MusicSource, SearchKind};
use mote_core::youtube::YouTubeMusic;

fn name(item: &Item) -> String {
    match item {
        Item::Song(s) => format!("song  {} · {} · {:?}s", s.title, s.artists, s.duration_secs),
        Item::Album(c) => format!("album {} · {} [{}]", c.title, c.subtitle, c.id),
        Item::Artist(c) => format!("artist {} · {} [{}]", c.title, c.subtitle, c.id),
        Item::Playlist(c) => format!("list  {} · {} [{}]", c.title, c.subtitle, c.id),
    }
}

fn main() {
    let query = std::env::args().skip(1).collect::<Vec<_>>().join(" ");
    let yt = YouTubeMusic::new().expect("source");
    let mut album = None;
    let mut artist = None;
    let mut playlist = None;
    for kind in [
        SearchKind::Songs,
        SearchKind::Videos,
        SearchKind::Albums,
        SearchKind::Artists,
        SearchKind::Playlists,
    ] {
        let t = Instant::now();
        let items = yt.search(&query, kind).expect("search");
        println!("{kind:?}: {} in {:?}", items.len(), t.elapsed());
        for i in items.iter().take(3) {
            println!("  {}", name(i));
        }
        for i in &items {
            match i {
                Item::Album(c) if album.is_none() => album = Some(c.id.clone()),
                Item::Artist(c) if artist.is_none() => artist = Some(c.id.clone()),
                Item::Playlist(c) if playlist.is_none() => playlist = Some(c.id.clone()),
                _ => {}
            }
        }
    }
    for id in [album, playlist].into_iter().flatten() {
        let t = Instant::now();
        let c = yt.collection(&id).expect("collection");
        println!(
            "\n{} · {} · {} · {} — {} songs in {:?}",
            c.title,
            c.by,
            c.subtitle,
            c.length,
            c.songs.len(),
            t.elapsed()
        );
        for s in c.songs.iter().take(3) {
            println!(
                "  {} · {} · {:?} · {:?}s",
                s.title, s.artists, s.album, s.duration_secs
            );
        }
    }
    if let Some(id) = artist {
        let t = Instant::now();
        let a = yt.artist(&id).expect("artist");
        println!("\n{} · {} — in {:?}", a.name, a.audience, t.elapsed());
        println!("  {}…", a.description.chars().take(80).collect::<String>());
        for s in &a.shelves {
            println!(
                "  [{}] {} items, first: {}",
                s.title,
                s.items.len(),
                name(&s.items[0])
            );
        }
    }
}

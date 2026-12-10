//! Checks a YouTube Music sign-in with no UI: `MOTE_COOKIE="<cookie header>" cargo run --example account`.
//! Prints who it belongs to and how many liked songs and playlists the account has. The cookie is read from the
//! environment so it never lands in a shell history or a log, and is never printed.

use std::time::Instant;

use mote_core::music::MusicSource;
use mote_core::youtube::YouTubeMusic;

fn main() {
    let cookie = std::env::var("MOTE_COOKIE").unwrap_or_default();
    let yt = YouTubeMusic::new().expect("source");
    let t = Instant::now();
    match yt.sign_in(&cookie) {
        Ok((_, a)) => println!("Signed in as {} · {} in {:?}", a.name, a.email, t.elapsed()),
        Err(e) => {
            println!("Refused in {:?}: {e}", t.elapsed());
            return;
        }
    }
    let t = Instant::now();
    match yt.liked_songs() {
        Ok(c) => println!("{} liked songs in {:?}", c.songs.len(), t.elapsed()),
        Err(e) => println!("Liked songs: {e}"),
    }
    let t = Instant::now();
    match yt.library_playlists() {
        Ok(p) => {
            println!("{} playlists in {:?}", p.len(), t.elapsed());
            for c in p {
                println!("  {} ({})", c.title, c.subtitle);
            }
        }
        Err(e) => println!("Playlists: {e}"),
    }
}

//! Plays files or URLs from the command line, with no UI: the first one now, the rest gaplessly after it.
//! Used to check the audio engine and to measure it alone (rule B1).
//!
//! `cargo run --release -p player-core --example play -- <file-or-url> [more ...]`
//! Optional: `--seek <secs>` seeks once after two seconds.

use std::time::Duration;

use player_core::audio::{PlayState, Player, display_name};

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut seek = None;
    if let Some(i) = args.iter().position(|a| a == "--seek") {
        seek = args.get(i + 1).and_then(|s| s.parse::<f64>().ok());
        args.drain(i..(i + 2).min(args.len()));
    }
    let Some((first, rest)) = args.split_first() else {
        eprintln!("usage: play <file-or-url> [more ...] [--seek <secs>]");
        std::process::exit(2);
    };
    let player = Player::new().unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(1);
    });
    let mut queue = rest.iter();
    player.load(first, true);
    player.queue_next(queue.next().map(String::as_str));

    let mut ticks = 0u32;
    let mut last_current = None;
    loop {
        std::thread::sleep(Duration::from_millis(500));
        ticks += 1;
        let s = player.status();
        if s.current != last_current {
            // A new track started: queue the one after it.
            if last_current.is_some() {
                player.queue_next(queue.next().map(String::as_str));
            }
            last_current.clone_from(&s.current);
        }
        if ticks == 4
            && let Some(at) = seek.take()
        {
            player.seek(at);
        }
        if ticks.is_multiple_of(2) || matches!(s.state, PlayState::Ended | PlayState::Error) {
            println!(
                "{:?} {} {:.1}/{} s underruns={}{}",
                s.state,
                s.current.as_deref().map(display_name).unwrap_or("-"),
                s.position_secs,
                s.duration_secs.map_or("?".into(), |d| format!("{d:.1}")),
                s.underruns,
                s.error
                    .as_deref()
                    .map(|e| format!(" error={e}"))
                    .unwrap_or_default(),
            );
        }
        if matches!(s.state, PlayState::Ended | PlayState::Error) {
            break;
        }
    }
}

//! The session with a fake source serving the test MP3s: it plays the queue through, skips a song that can't play,
//! and hands the next song to the engine ahead of time. Needs a sound device; without one (CI) it does nothing.

use std::sync::Arc;
use std::time::{Duration, Instant};

use mote_core::audio::{PlayState, Player};
use mote_core::music::{MusicSource, Radio, Song, SourceError, Stream};
use mote_core::session::Session;

struct Fixtures;

impl MusicSource for Fixtures {
    fn search_songs(&self, _: &str) -> Result<Vec<Song>, SourceError> {
        Ok(Vec::new())
    }

    fn stream(&self, id: &str, _quality: mote_core::music::Quality) -> Result<Stream, SourceError> {
        if id == "missing" {
            return Err(SourceError::Unplayable("Video unavailable".into()));
        }
        Ok(Stream {
            url: format!("{}/tests/fixtures/{id}.mp3", env!("CARGO_MANIFEST_DIR")),
            mime: "audio/mpeg".into(),
            kbps: 128,
            duration_secs: Some(1.0),
            expires: Instant::now() + Duration::from_secs(3600),
        })
    }

    fn radio(&self, id: &str, more: Option<&str>) -> Result<Radio, SourceError> {
        // gapless-1's radio: itself first (as YouTube's are), then gapless-2; nothing after that.
        match (id, more) {
            ("gapless-1", None) => Ok(Radio {
                songs: vec![song("gapless-1"), song("gapless-2")],
                more: None,
            }),
            _ => Ok(Radio {
                songs: Vec::new(),
                more: None,
            }),
        }
    }

    fn forget_stream(&self, _: &str) {}
}

fn song(id: &str) -> Song {
    Song {
        id: id.into(),
        title: id.into(),
        artists: "Test".into(),
        album: None,
        duration_secs: Some(1),
        thumbnail: None,
    }
}

#[test]
fn plays_the_queue_through_and_skips_what_wont_play() {
    let Ok(player) = Player::new() else {
        eprintln!("no sound device: skipped");
        return;
    };
    player.set_volume(0.05);
    let session = Session::new(player, Arc::new(Fixtures));
    // The queue alone, with nothing added after it.
    session.set_autoplay(false);
    let played = Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = Arc::clone(&played);
    session.set_on_played(move |song, _secs| log.lock().unwrap().push(song.id));
    session.play(
        vec![song("gapless-1"), song("missing"), song("gapless-2")],
        0,
    );

    let mut heard = Vec::new();
    let mut stopped_early = false;
    let deadline = Instant::now() + Duration::from_secs(10);
    let end = loop {
        let s = session.status();
        if let Some(song) = s.song.as_ref()
            && s.player.state == PlayState::Playing
            && heard.last() != Some(&song.id)
        {
            heard.push(song.id.clone());
        }
        if s.player.state == PlayState::Ended && s.index != Some(2) {
            stopped_early = true;
        }
        // Ended with nothing being looked up: the queue really is over.
        if (s.player.state == PlayState::Ended && !s.loading) || Instant::now() > deadline {
            break s;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(
        end.player.state,
        PlayState::Ended,
        "the queue plays to its end"
    );
    assert_eq!(
        heard,
        ["gapless-1", "gapless-2"],
        "the missing song is skipped"
    );
    assert_eq!(end.index, Some(2));
    assert!(
        !stopped_early,
        "the song after the missing one follows with no stop"
    );
    assert_eq!(
        *played.lock().unwrap(),
        ["gapless-1", "gapless-2"],
        "both songs that played count as played, the missing one doesn't"
    );
    assert!(
        end.message
            .unwrap_or_default()
            .contains("Video unavailable")
    );
}

#[test]
fn autoplay_carries_on_after_the_last_song() {
    let Ok(player) = Player::new() else {
        eprintln!("no sound device: skipped");
        return;
    };
    player.set_volume(0.05);
    let session = Session::new(player, Arc::new(Fixtures));
    session.play(vec![song("gapless-1")], 0);

    let mut heard = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    let end = loop {
        let s = session.status();
        if let Some(song) = s.song.as_ref()
            && s.player.state == PlayState::Playing
            && heard.last() != Some(&song.id)
        {
            heard.push(song.id.clone());
        }
        if (s.player.state == PlayState::Ended && !s.loading && !s.topping_up)
            || Instant::now() > deadline
        {
            break s;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(
        heard,
        ["gapless-1", "gapless-2"],
        "the radio's song plays after the queue's only one, and the seed isn't added again"
    );
    let ids: Vec<String> = session.queue().into_iter().map(|e| e.song.id).collect();
    assert_eq!(ids, ["gapless-1", "gapless-2"]);
    assert_eq!(end.index, Some(1));
}

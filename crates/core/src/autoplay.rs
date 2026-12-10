//! What goes on the end of the queue when it nears its end: autoplay, and a song's radio carrying on.
//!
//! A port of the parts of Prism's `RadioTopUp.kt` that need no history or tuning: YouTube Music's radio for a seed song,
//! its next pages through the "more" token, songs already in the queue or heard in the last hours left out, and a
//! batch of at most [`BATCH`] with an artist at most [`PER_ARTIST`] times and never twice running. Unlike Prism without
//! "No repeats", a radio that runs dry moves on to another queue song's radio instead of stopping the music.
//!
//! Blocking: run it off the controller thread.

use std::collections::HashSet;

use crate::music::{MusicSource, Song, SourceError};

/// At most this many songs a top-up.
pub const BATCH: usize = 25;
/// An artist at most this many times a batch.
pub const PER_ARTIST: usize = 3;
/// Below this many new songs, the radio's next page is read too.
pub const ENOUGH: usize = 8;
/// How many answers one top-up may ask for.
pub const MAX_ASKS: usize = 4;
/// Songs heard this long ago or less are left out (Prism's `RADIO_REST_MS`, four hours).
pub const REST_SECS: i64 = 4 * 3600;

/// What a top-up starts from.
#[derive(Clone, Debug, Default)]
pub struct Ask {
    /// The radio to carry on with.
    pub seed: String,
    /// Its next page, from the last answer; `None` asks for its first.
    pub more: Option<String>,
    /// Other songs to take a radio from if this one has nothing new left, best first.
    pub other_seeds: Vec<String>,
    /// Songs in the queue already.
    pub in_queue: HashSet<String>,
    /// Songs heard in the last hours.
    pub heard_lately: HashSet<String>,
}

/// What a top-up found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TopUp {
    pub add: Vec<Song>,
    /// The radio the next top-up carries on with, and its next page.
    pub seed: String,
    pub more: Option<String>,
}

/// The first artist of a song, for telling artists apart ("A, B" → "a").
fn primary_artist(song: &Song) -> String {
    song.artists
        .split(", ")
        .next()
        .unwrap_or_default()
        .trim()
        .to_lowercase()
}

/// At most [`BATCH`] of `songs`, in their order as far as possible, an artist at most [`PER_ARTIST`] times and never
/// twice running (a song that would be is held back for a later place, Prism's `Variety.arrange`). A song with no
/// artist named counts as nobody's.
pub fn arrange(songs: Vec<Song>) -> Vec<Song> {
    let mut out: Vec<Song> = Vec::new();
    let mut held: Vec<Song> = Vec::new();
    let mut count = std::collections::HashMap::<String, usize>::new();
    let mut last: Option<String> = None;
    let fits =
        |s: &Song, count: &std::collections::HashMap<String, usize>, last: &Option<String>| {
            let a = primary_artist(s);
            a.is_empty()
                || (count.get(&a).copied().unwrap_or(0) < PER_ARTIST && last.as_ref() != Some(&a))
        };
    for song in songs {
        if out.len() >= BATCH {
            break;
        }
        // A song held back earlier goes first once it fits.
        if let Some(i) = held.iter().position(|h| fits(h, &count, &last)) {
            let h = held.remove(i);
            take(h, &mut out, &mut count, &mut last);
            if out.len() >= BATCH {
                break;
            }
        }
        if fits(&song, &count, &last) {
            take(song, &mut out, &mut count, &mut last);
        } else {
            held.push(song);
        }
    }
    while out.len() < BATCH {
        let Some(i) = held.iter().position(|h| fits(h, &count, &last)) else {
            break;
        };
        let h = held.remove(i);
        take(h, &mut out, &mut count, &mut last);
    }
    out
}

fn take(
    song: Song,
    out: &mut Vec<Song>,
    count: &mut std::collections::HashMap<String, usize>,
    last: &mut Option<String>,
) {
    let a = primary_artist(&song);
    if !a.is_empty() {
        *count.entry(a.clone()).or_default() += 1;
    }
    *last = Some(a);
    out.push(song);
}

/// Asks the radio for songs to add. An error only when no answer came at all (the network, most likely): then nothing
/// is lost, and the next top-up asks again from the same place.
pub fn top_up(source: &dyn MusicSource, ask: Ask) -> Result<TopUp, SourceError> {
    let fresh = |s: &Song| !ask.in_queue.contains(&s.id) && !ask.heard_lately.contains(&s.id);
    let mut found: Vec<Song> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut seed = ask.seed.clone();
    let mut more = ask.more.clone();
    // The radio asked for has no next page: move on to another song's.
    let mut seeds = ask
        .other_seeds
        .iter()
        .filter(|s| **s != ask.seed)
        .cloned()
        .collect::<std::collections::VecDeque<_>>();
    let mut asking = (seed.clone(), more.clone());
    let mut answered = false;
    let mut last_error = None;
    let mut failures = 0;
    for _ in 0..MAX_ASKS {
        match source.radio(&asking.0, asking.1.as_deref()) {
            Ok(radio) => {
                answered = true;
                failures = 0;
                seed = asking.0.clone();
                more = radio.more.clone();
                for s in radio.songs {
                    if s.id != seed && fresh(&s) && seen.insert(s.id.clone()) {
                        found.push(s);
                    }
                }
            }
            Err(e) => {
                failures += 1;
                last_error = Some(e);
                // Two failures in a row is the network rather than one radio: no use going on.
                if failures >= 2 {
                    break;
                }
            }
        }
        if found.len() >= ENOUGH {
            break;
        }
        asking = match (&more, answered) {
            (Some(token), true) => (seed.clone(), Some(token.clone())),
            _ => match seeds.pop_front() {
                Some(next) => (next, None),
                None => break,
            },
        };
    }
    if !answered && let Some(e) = last_error {
        return Err(e);
    }
    Ok(TopUp {
        add: arrange(found),
        seed,
        more,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::music::{Quality, Radio, Stream};
    use std::collections::HashMap;
    use std::sync::Mutex;

    fn song(id: &str, artist: &str) -> Song {
        Song {
            id: id.into(),
            title: id.into(),
            artists: artist.into(),
            album: None,
            duration_secs: None,
            thumbnail: None,
        }
    }

    /// A radio and a page of it.
    type Key = (String, Option<String>);
    /// A page as written in a test: seed, token, songs, next token.
    type PageSpec<'a> = (&'a str, Option<&'a str>, Vec<Song>, Option<&'a str>);

    /// Radios by (seed, token): their songs and the next token.
    struct Fake {
        pages: HashMap<Key, (Vec<Song>, Option<String>)>,
        asked: Mutex<Vec<Key>>,
    }

    impl Fake {
        fn new(pages: &[PageSpec]) -> Fake {
            Fake {
                pages: pages
                    .iter()
                    .map(|(seed, tok, songs, next)| {
                        (
                            (seed.to_string(), tok.map(String::from)),
                            (songs.clone(), next.map(String::from)),
                        )
                    })
                    .collect(),
                asked: Mutex::default(),
            }
        }
    }

    impl MusicSource for Fake {
        fn search_songs(&self, _: &str) -> Result<Vec<Song>, SourceError> {
            Ok(Vec::new())
        }
        fn radio(&self, seed: &str, more: Option<&str>) -> Result<Radio, SourceError> {
            let key = (seed.to_string(), more.map(String::from));
            self.asked.lock().unwrap().push(key.clone());
            self.pages
                .get(&key)
                .map(|(songs, more)| Radio {
                    songs: songs.clone(),
                    more: more.clone(),
                })
                .ok_or_else(|| SourceError::Network("offline".into()))
        }
        fn stream(&self, _: &str, _: Quality) -> Result<Stream, SourceError> {
            Err(SourceError::Network("no".into()))
        }
        fn forget_stream(&self, _: &str) {}
    }

    fn many(prefix: &str, n: usize) -> Vec<Song> {
        (0..n)
            .map(|i| song(&format!("{prefix}{i}"), &format!("artist {i}")))
            .collect()
    }

    fn ids(songs: &[Song]) -> Vec<&str> {
        songs.iter().map(|s| s.id.as_str()).collect()
    }

    #[test]
    fn arrange_spreads_artists_and_caps_the_batch() {
        let songs = vec![
            song("a1", "A"),
            song("a2", "A, B"),
            song("b1", "B"),
            song("a3", "A"),
            song("a4", "A"),
            song("c1", "C"),
        ];
        let out = arrange(songs);
        // a2 waits behind b1 (not A twice running); a4 is A's fourth and is left out.
        assert_eq!(ids(&out), ["a1", "b1", "a2", "c1", "a3"]);
        assert_eq!(arrange(many("x", 40)).len(), BATCH);
    }

    #[test]
    fn leaves_out_the_seed_the_queue_and_songs_heard_lately() {
        let mut first = vec![song("seed", "S"), song("q", "Q"), song("late", "L")];
        first.extend(many("n", 10));
        let fake = Fake::new(&[("seed", None, first, Some("T1"))]);
        let up = top_up(
            &fake,
            Ask {
                seed: "seed".into(),
                in_queue: ["q".to_string()].into(),
                heard_lately: ["late".to_string()].into(),
                ..Ask::default()
            },
        )
        .unwrap();
        assert_eq!(up.add.len(), 10);
        assert!(up.add.iter().all(|s| s.id.starts_with('n')));
        assert_eq!((up.seed.as_str(), up.more.as_deref()), ("seed", Some("T1")));
        assert_eq!(
            fake.asked.lock().unwrap().len(),
            1,
            "enough new songs: one answer"
        );
    }

    #[test]
    fn reads_on_while_too_few_are_new() {
        let fake = Fake::new(&[
            ("s", Some("T1"), vec![song("old", "O")], Some("T2")),
            ("s", Some("T2"), many("n", 9), Some("T3")),
        ]);
        let up = top_up(
            &fake,
            Ask {
                seed: "s".into(),
                more: Some("T1".into()),
                in_queue: ["old".to_string()].into(),
                ..Ask::default()
            },
        )
        .unwrap();
        assert_eq!(up.add.len(), 9);
        assert_eq!(up.more.as_deref(), Some("T3"));
    }

    #[test]
    fn a_dry_radio_moves_on_to_another_songs() {
        let fake = Fake::new(&[
            ("s", Some("T9"), vec![song("x", "X")], None),
            ("other", None, many("o", 12), Some("U1")),
        ]);
        let up = top_up(
            &fake,
            Ask {
                seed: "s".into(),
                more: Some("T9".into()),
                other_seeds: vec!["s".into(), "other".into()],
                ..Ask::default()
            },
        )
        .unwrap();
        assert_eq!(up.add.len(), 13);
        assert_eq!(
            (up.seed.as_str(), up.more.as_deref()),
            ("other", Some("U1"))
        );
    }

    #[test]
    fn no_answer_at_all_is_an_error_and_keeps_the_place() {
        let fake = Fake::new(&[]);
        let got = top_up(
            &fake,
            Ask {
                seed: "s".into(),
                more: Some("T".into()),
                other_seeds: vec!["a".into(), "b".into(), "c".into()],
                ..Ask::default()
            },
        );
        assert!(matches!(got, Err(SourceError::Network(_))));
        assert_eq!(
            fake.asked.lock().unwrap().len(),
            2,
            "two failures and it stops"
        );
    }
}

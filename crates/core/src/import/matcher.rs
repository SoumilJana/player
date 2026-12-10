//! Finds a song from another app on YouTube Music: a port of Prism's `TrackMatcher.kt`.
//!
//! How sure it is decides what happens: a sure match goes in at once, an unsure one waits for the listener to pick
//! (with up to three choices), nothing found is said so.
//! 1. "title artist" in YouTube Music's song search, each result held to the track: the same artist, the same title
//!    (brackets and "feat." aside), no knock-off the track isn't (karaoke, cover, sped up…).
//! 2. The length decides: within [`SURE_SECS`] → sure; further, or another version word (live, acoustic, remix…) →
//!    needs a look. Without a length, the first result that fits every rule is sure. A remaster of the same length
//!    (within [`REMASTER_SECS`]) is the same recording.
//!
//! Left out from Prism: ISRC search (no source here gives one) and preferring the explicit twin (our search results
//! don't say which is explicit yet).

use std::collections::HashSet;

use super::keys::{self, KNOCKOFFS, core, norm, version_marks};
use crate::music::{MusicSource, Song, SourceError};

/// Within this many seconds of the track's length: sure.
pub const SURE_SECS: u32 = 3;
/// A remaster within this many seconds is the same recording.
pub const REMASTER_SECS: u32 = 2;

/// A song from another app to find.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Track {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    /// Its exact length, when the source says.
    pub duration_secs: Option<u32>,
    /// The YouTube video the source names itself (a YouTube Music link, Google Takeout).
    pub youtube_id: Option<String>,
    /// Its cover, when the source gives one.
    pub thumbnail: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Sure,
    Review,
    None,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Matched {
    pub status: Status,
    /// The pick (for Review, the best guess).
    pub song: Option<Song>,
    /// Up to three to choose from, the pick first.
    pub choices: Vec<Song>,
}

impl Matched {
    fn none() -> Matched {
        Matched {
            status: Status::None,
            song: None,
            choices: Vec::new(),
        }
    }
}

/// The search for a track: its title without "feat." and its main artist.
pub fn query_for(t: &Track) -> String {
    let title = keys::without_feat(&t.title);
    format!("{} {}", title.trim(), keys::main_artist(&t.artist))
        .trim()
        .to_owned()
}

/// The second try, when the first finds nothing: the title without its brackets.
pub fn plain_query(t: &Track) -> String {
    format!("{} {}", core(&t.title), norm(&keys::main_artist(&t.artist)))
        .trim()
        .to_owned()
}

/// Finds `t` with the source's song search.
pub fn find(source: &dyn MusicSource, t: &Track) -> Result<Matched, SourceError> {
    // A YouTube Music link names the songs itself, with all we'd learn from searching.
    if t.youtube_id.is_some() {
        return Ok(by_id(t, &[]));
    }
    let found = source.search_songs(&query_for(t))?;
    let r = judge(t, &found);
    // A title with words in brackets YouTube writes otherwise: once more with the title alone.
    if r.status == Status::None && core(&t.title) != norm(&t.title) {
        let again = judge(t, &source.search_songs(&plain_query(t)).unwrap_or_default());
        if again.status != Status::None {
            return Ok(again);
        }
    }
    Ok(r)
}

/// The source names the video itself: that's the song, with what search knows of it when it's among the results.
pub fn by_id(t: &Track, found: &[Song]) -> Matched {
    let Some(id) = &t.youtube_id else {
        return Matched::none();
    };
    let song = found
        .iter()
        .find(|s| &s.id == id)
        .cloned()
        .unwrap_or_else(|| Song {
            id: id.clone(),
            title: t.title.clone(),
            artists: t.artist.clone(),
            album: t.album.clone(),
            duration_secs: t.duration_secs,
            thumbnail: t.thumbnail.clone(),
        });
    Matched {
        status: Status::Sure,
        choices: vec![song.clone()],
        song: Some(song),
    }
}

fn artist_key(name: &str) -> String {
    let n = norm(name);
    n.strip_prefix("the ").unwrap_or(&n).replace(' ', "")
}

/// A result's artists: ours come joined ("A, B & C"); the whole credit counts too.
fn song_artists(song: &Song) -> Vec<String> {
    let mut out: Vec<String> = song
        .artists
        .split(", ")
        .flat_map(|a| a.split(" & "))
        .map(str::to_owned)
        .collect();
    out.push(song.artists.clone());
    out
}

fn same_artist(track: &HashSet<String>, song: &Song) -> bool {
    song_artists(song).iter().any(|a| {
        let k = artist_key(a);
        !k.is_empty()
            && (track.contains(&k)
                || track.iter().any(|x| {
                    x.chars().count() >= 4
                        && k.chars().count() >= 4
                        && (k.contains(x.as_str()) || x.contains(k.as_str()))
                }))
    })
}

/// 0..1: how alike two core titles are (word overlap; one inside the other for titles without spaces).
pub fn likeness(a: &str, b: &str) -> f64 {
    if a == b {
        return 1.0;
    }
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let wa: HashSet<&str> = a.split(' ').collect();
    let wb: HashSet<&str> = b.split(' ').collect();
    let words = wa.intersection(&wb).count() as f64 / wa.union(&wb).count() as f64;
    let (la, lb) = (a.chars().count(), b.chars().count());
    let inside = if a.contains(b) || b.contains(a) {
        la.min(lb) as f64 / la.max(lb) as f64
    } else {
        0.0
    };
    words.max(inside)
}

/// The year of a remaster, when a title names one in its brackets or tail.
fn remaster_year(title: &str) -> Option<String> {
    if !version_marks(title).contains(&"remaster") {
        return None;
    }
    let notes = keys::notes_and_tail(title);
    notes
        .split(|c: char| !c.is_ascii_digit())
        .find(|w| w.len() == 4 && (w.starts_with("19") || w.starts_with("20")))
        .map(str::to_owned)
}

/// Both name the year of their remaster and the years differ: false (Hey Jude's 2009 and 2015 are different masters).
pub fn same_remaster_year(a: &str, b: &str) -> bool {
    match (remaster_year(a), remaster_year(b)) {
        (Some(x), Some(y)) => x == y,
        _ => true,
    }
}

/// Words in brackets that only say what a recording is or where it's from: they don't make it another song.
const NOTE_WORDS: &[&str] = &[
    "version",
    "edition",
    "remaster",
    "remastered",
    "original",
    "album",
    "single",
    "explicit",
    "clean",
    "mono",
    "stereo",
    "deluxe",
    "bonus",
    "track",
    "edit",
    "radio",
    "mix",
    "live",
    "acoustic",
    "remix",
    "demo",
    "instrumental",
    "taylors",
    "from",
    "the",
    "vault",
];

/// `candidate`'s brackets hold words that are neither in `track`'s title nor only notes ("feat. …", "From …", years).
pub fn extra_notes(candidate: &str, track: &str) -> bool {
    let track_norm = norm(track);
    let track_words: HashSet<&str> = track_norm.split(' ').collect();
    keys::bracket_texts(candidate)
        .iter()
        .map(|t| norm(t))
        .filter(|n| {
            !["feat ", "ft ", "featuring ", "with ", "from "]
                .iter()
                .any(|p| n.starts_with(p))
        })
        .any(|note| {
            note.split(' ').any(|w| {
                !w.is_empty()
                    && !track_words.contains(w)
                    && !NOTE_WORDS.contains(&w)
                    && !w.chars().all(|c| c.is_ascii_digit())
            })
        })
}

struct Scored<'a> {
    song: &'a Song,
    rank: usize,
    artist_ok: bool,
    title_ok: bool,
    title_near: bool,
    marks_same: bool,
    only_remaster: bool,
    knockoff: bool,
    delta: Option<u32>,
    extra_notes: bool,
}

fn without(marks: &[&'static str], drop: &str) -> Vec<&'static str> {
    marks.iter().copied().filter(|m| *m != drop).collect()
}

fn top3(first: Option<&Scored>, rest: &[&Scored]) -> Vec<Song> {
    let mut out: Vec<Song> = Vec::new();
    for s in first.into_iter().chain(rest.iter().copied()) {
        if !out.iter().any(|o| o.id == s.song.id) {
            out.push(s.song.clone());
        }
        if out.len() == 3 {
            break;
        }
    }
    out
}

/// Judges `candidates` (YouTube's order) against `t`.
pub fn judge(t: &Track, candidates: &[Song]) -> Matched {
    let t_core = core(&t.title);
    let t_marks = version_marks(&t.title);
    let mut t_artists: HashSet<String> = keys::artists(&t.artist)
        .iter()
        .map(|a| artist_key(a))
        .collect();
    t_artists.insert(artist_key(&t.artist));
    t_artists.retain(|a| !a.is_empty());

    let mut seen = HashSet::new();
    let scored: Vec<Scored> = candidates
        .iter()
        .filter(|s| seen.insert(s.id.clone()))
        .enumerate()
        .map(|(i, s)| {
            let c_core = core(&s.title);
            let c_marks = version_marks(&s.title);
            let same_year = same_remaster_year(&s.title, &t.title);
            Scored {
                song: s,
                rank: i,
                artist_ok: same_artist(&t_artists, s),
                title_ok: c_core == t_core,
                title_near: likeness(&c_core, &t_core) >= 0.6,
                marks_same: c_marks == t_marks && same_year,
                only_remaster: without(&c_marks, "remaster") == without(&t_marks, "remaster")
                    && same_year,
                knockoff: c_marks
                    .iter()
                    .any(|m| !t_marks.contains(m) && KNOCKOFFS.contains(m)),
                delta: match (t.duration_secs, s.duration_secs) {
                    (Some(a), Some(b)) if a > 0 && b > 0 => Some(a.abs_diff(b)),
                    _ => None,
                },
                extra_notes: extra_notes(&s.title, &t.title),
            }
        })
        .collect();

    let fits: Vec<&Scored> = scored
        .iter()
        .filter(|s| s.artist_ok && s.title_near && !s.knockoff)
        .collect();
    let all: Vec<&Scored> = scored.iter().collect();
    let review = |first: &Scored| Matched {
        status: Status::Review,
        song: Some(first.song.clone()),
        choices: top3(Some(first), if fits.is_empty() { &all } else { &fits }),
    };

    let exact: Vec<&Scored> = fits
        .iter()
        .copied()
        .filter(|s| s.title_ok && (s.marks_same || s.only_remaster))
        .collect();
    if !exact.is_empty() {
        if t.duration_secs.is_some_and(|d| d > 0) {
            let closest = exact
                .iter()
                .copied()
                .filter(|s| s.delta.is_some())
                .min_by_key(|s| (s.delta, if s.marks_same { 0 } else { 1 }, s.rank));
            if let Some(c) = closest {
                let d = c.delta.unwrap_or(u32::MAX);
                let sure = if c.marks_same {
                    d <= SURE_SECS
                } else {
                    d <= REMASTER_SECS
                };
                return if sure {
                    Matched {
                        status: Status::Sure,
                        song: Some(c.song.clone()),
                        choices: top3(Some(c), &fits),
                    }
                } else {
                    review(c)
                };
            }
        }
        // No length to hold it to: the first that fits every rule, in YouTube's order. A title with more in its
        // brackets than the track's (a subtitle, another song's name) isn't sure either.
        if let Some(first) = exact
            .iter()
            .copied()
            .find(|s| s.marks_same && !s.extra_notes)
        {
            return Matched {
                status: Status::Sure,
                song: Some(first.song.clone()),
                choices: top3(Some(first), &fits),
            };
        }
        return review(exact[0]);
    }
    if let Some(best) = fits.iter().copied().min_by_key(|s| {
        (
            if s.title_ok { 0 } else { 1 },
            if s.marks_same { 0 } else { 1 },
            s.delta.unwrap_or(u32::MAX),
            s.rank,
        )
    }) {
        return review(best);
    }
    // The right title by another name for the artist ("Ye" for Kanye West, a name in another script).
    if let Some(named) = scored
        .iter()
        .find(|s| s.title_ok && !s.knockoff && s.marks_same)
    {
        return Matched {
            status: Status::Review,
            song: Some(named.song.clone()),
            choices: top3(Some(named), &all),
        };
    }
    Matched::none()
}

#[cfg(test)]
mod tests {
    //! Prism's `TrackMatcherTest.kt` cases, in seconds.
    use super::*;

    fn song(id: &str, title: &str, artist: &str, secs: u32) -> Song {
        Song {
            id: id.into(),
            title: title.into(),
            artists: artist.into(),
            album: None,
            duration_secs: Some(secs),
            thumbnail: None,
        }
    }

    fn track(title: &str, artist: &str, secs: Option<u32>) -> Track {
        Track {
            title: title.into(),
            artist: artist.into(),
            duration_secs: secs,
            ..Track::default()
        }
    }

    fn blinding() -> Track {
        track("Blinding Lights", "The Weeknd", Some(200))
    }

    #[test]
    fn same_song_within_three_seconds_is_sure() {
        let r = judge(
            &blinding(),
            &[
                song("cover", "Blinding Lights", "Some Cover Band", 200),
                song("real", "Blinding Lights", "The Weeknd", 201),
            ],
        );
        assert_eq!(r.status, Status::Sure);
        assert_eq!(r.song.unwrap().id, "real");
    }

    #[test]
    fn further_off_needs_a_look_and_the_closest_length_wins() {
        let r = judge(
            &blinding(),
            &[song("radio", "Blinding Lights", "The Weeknd", 207)],
        );
        assert_eq!(r.status, Status::Review);
        assert_eq!(r.choices[0].id, "radio");
        let r = judge(
            &blinding(),
            &[
                song("single", "Blinding Lights", "The Weeknd", 222),
                song("album", "Blinding Lights", "The Weeknd", 200),
            ],
        );
        assert_eq!(
            (r.status, r.song.unwrap().id.as_str()),
            (Status::Sure, "album")
        );
    }

    #[test]
    fn another_version_needs_a_look() {
        let live = track("Hotel California - Live On MTV, 1994", "Eagles", Some(427));
        assert_eq!(
            judge(&live, &[song("s", "Hotel California", "Eagles", 391)]).status,
            Status::Review
        );
        let studio = track("Hotel California", "Eagles", Some(391));
        assert_eq!(
            judge(
                &studio,
                &[song("l", "Hotel California (Live)", "Eagles", 427)]
            )
            .status,
            Status::Review
        );
        assert_eq!(
            judge(
                &live,
                &[song(
                    "l",
                    "Hotel California (Live on MTV, 1994)",
                    "Eagles",
                    427
                )]
            )
            .status,
            Status::Sure
        );
    }

    #[test]
    fn a_remaster_of_the_same_length_is_the_same_recording() {
        let t = track("Bohemian Rhapsody - Remastered 2011", "Queen", Some(354));
        assert_eq!(
            judge(&t, &[song("b", "Bohemian Rhapsody", "Queen", 355)]).status,
            Status::Sure
        );
        assert_eq!(
            judge(&t, &[song("b", "Bohemian Rhapsody", "Queen", 358)]).status,
            Status::Review
        );
    }

    #[test]
    fn knock_offs_never_stand_for_the_song_and_nothing_like_it_is_none() {
        let r = judge(
            &blinding(),
            &[
                song("k", "Blinding Lights (Karaoke Version)", "The Weeknd", 200),
                song("s", "Blinding Lights (Sped Up)", "The Weeknd", 200),
            ],
        );
        assert_eq!(r.status, Status::None);
        assert_eq!(
            judge(&blinding(), &[song("x", "Starboy", "The Weeknd", 230)]).status,
            Status::None
        );
        assert_eq!(judge(&blinding(), &[]).status, Status::None);
    }

    #[test]
    fn without_a_length_the_first_that_fits_is_sure() {
        let t = track("HUMBLE.", "Kendrick Lamar", None);
        let r = judge(&t, &[song("a", "HUMBLE.", "Kendrick Lamar", 177)]);
        assert_eq!(r.status, Status::Sure);
    }

    #[test]
    fn featured_artists_accents_and_the() {
        let t = track(
            "Get Lucky (feat. Pharrell Williams & Nile Rodgers)",
            "Daft Punk",
            Some(369),
        );
        assert_eq!(
            judge(&t, &[song("g", "Get Lucky", "Daft Punk", 369)]).status,
            Status::Sure
        );
        let t = track("Halo", "Beyonce", Some(261));
        assert_eq!(
            judge(&t, &[song("h", "Halo", "Beyoncé", 262)]).status,
            Status::Sure
        );
        let t = track("Mr. Brightside", "Killers", Some(222));
        assert_eq!(
            judge(&t, &[song("m", "Mr. Brightside", "The Killers", 223)]).status,
            Status::Sure
        );
        // Ours come as "A, B & C": one of them is enough.
        let t = track("Get Lucky", "Pharrell Williams", Some(369));
        assert_eq!(
            judge(
                &t,
                &[song(
                    "g",
                    "Get Lucky",
                    "Daft Punk, Pharrell Williams & Nile Rodgers",
                    369
                )]
            )
            .status,
            Status::Sure
        );
    }

    #[test]
    fn the_right_title_by_another_name_for_the_artist_needs_a_look() {
        let t = track("Lemon", "米津玄師", Some(255));
        let r = judge(&t, &[song("l", "Lemon", "Kenshi Yonezu", 255)]);
        assert_eq!(
            (r.status, r.song.unwrap().id.as_str()),
            (Status::Review, "l")
        );
    }

    #[test]
    fn without_a_length_another_remaster_or_a_subtitle_isnt_sure() {
        let jude = track("Hey Jude - Remastered 2015", "The Beatles", None);
        let c = [
            song("2009", "Hey Jude (Remastered 2009)", "The Beatles", 430),
            song("1", "Hey Jude", "The Beatles", 426),
        ];
        assert_eq!(judge(&jude, &c).status, Status::Review);
        let timed = Track {
            duration_secs: Some(426),
            ..jude
        };
        assert_eq!(judge(&timed, &c).status, Status::Sure);
        let jai = track("Jai Ho", "A.R. Rahman", None);
        assert_eq!(
            judge(
                &jai,
                &[song(
                    "pcd",
                    "Jai Ho! (You Are My Destiny) (feat. Nicole Scherzinger)",
                    "A. R. Rahman",
                    223
                )]
            )
            .status,
            Status::Review
        );
        let k = track("Kesariya", "Arijit Singh", None);
        assert_eq!(
            judge(
                &k,
                &[song(
                    "k",
                    "Kesariya (From \"Brahmastra\")",
                    "Arijit Singh",
                    269
                )]
            )
            .status,
            Status::Sure
        );
    }

    #[test]
    fn a_named_video_is_that_song() {
        let t = Track {
            youtube_id: Some("AAAAAAAAAAA".into()),
            ..track("Song", "Artist", None)
        };
        let r = by_id(&t, &[]);
        assert_eq!(
            (r.status, r.song.unwrap().id.as_str()),
            (Status::Sure, "AAAAAAAAAAA")
        );
        assert_eq!(
            query_for(&track(
                "Get Lucky (feat. Pharrell Williams)",
                "Daft Punk feat. Pharrell Williams",
                None
            )),
            "Get Lucky Daft Punk"
        );
    }
}

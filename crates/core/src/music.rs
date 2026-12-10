//! What the player plays, and where it comes from.
//!
//! Every music service is reached through [`MusicSource`], so a broken or replaced service only touches its own
//! module (PLAN.md, section 7).

use std::fmt;

/// One song, as a source describes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Song {
    /// The source's id for it (a YouTube video id).
    pub id: String,
    pub title: String,
    /// The artists, joined for display.
    pub artists: String,
    pub album: Option<String>,
    pub duration_secs: Option<u32>,
    /// The largest thumbnail offered, if any.
    pub thumbnail: Option<String>,
}

/// An album, artist or playlist, as a search result or a card on a page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    /// The id its page opens with.
    pub id: String,
    pub title: String,
    /// For example "Album • Coldplay • 2024" or "495M monthly audience".
    pub subtitle: String,
    pub thumbnail: Option<String>,
}

/// A link to another page of the service: a mood, a genre, Charts, New releases…
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub title: String,
    pub id: String,
    /// What the page needs besides its id (a mood's page is one id with a different `params` per mood).
    pub params: Option<String>,
}

/// One result or one entry on a page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    Song(Song),
    Album(Card),
    Artist(Card),
    Playlist(Card),
    Link(Link),
}

/// A titled row of items on a page ("Top songs", "Albums", "Fans might also like").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shelf {
    pub title: String,
    pub items: Vec<Item>,
}

/// What a search looks for: one tab of search results.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchKind {
    Songs,
    Videos,
    Albums,
    Artists,
    Playlists,
}

/// An album's or a playlist's page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Collection {
    pub id: String,
    pub title: String,
    /// The artist for an album, the maker for a playlist.
    pub by: String,
    /// For example "Album • 2024" or "Playlist • 2026".
    pub subtitle: String,
    /// For example "12 songs • 45 minutes".
    pub length: String,
    pub thumbnail: Option<String>,
    pub songs: Vec<Song>,
    /// Set while a long playlist has more songs to fetch (the source fetches them all before answering).
    pub more: Option<String>,
}

/// A page of shelves: Home, Explore, a mood or genre, Charts…
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    pub title: String,
    pub shelves: Vec<Shelf>,
}

/// Songs like one song, as YouTube Music's radio for it picks them; the song itself comes first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Radio {
    pub songs: Vec<Song>,
    /// Asks for more of the same radio, when there is more.
    pub more: Option<String>,
}

/// An artist's page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Artist {
    pub id: String,
    pub name: String,
    pub description: String,
    /// For example "495M monthly audience".
    pub audience: String,
    pub thumbnail: Option<String>,
    pub shelves: Vec<Shelf>,
}

/// A playable stream for a song.
#[derive(Clone, Debug)]
pub struct Stream {
    pub url: String,
    /// For example `audio/webm` (Opus) or `audio/mp4` (AAC).
    pub mime: String,
    pub kbps: u32,
    /// The length, as the service gives it (WebM streams don't carry one).
    pub duration_secs: Option<f64>,
    /// When the URL stops working.
    pub expires: std::time::Instant,
}

/// Which of a song's streams to play (Prism's `AudioQuality`).
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    serde::Serialize,
    serde::Deserialize,
)]
pub enum Quality {
    /// The smallest stream (about 50–70 kbps).
    Low,
    /// About half of High (signed out, Opus ~70 kbps).
    Normal,
    /// The best stream offered (signed out, YouTube's ~130–160 kbps Opus).
    #[default]
    High,
}

impl Quality {
    pub fn higher(self) -> Option<Quality> {
        match self {
            Quality::Low => Some(Quality::Normal),
            Quality::Normal => Some(Quality::High),
            Quality::High => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Quality::High => "High",
            Quality::Normal => "Normal",
            Quality::Low => "Low",
        }
    }

    pub fn lower(self) -> Option<Quality> {
        match self {
            Quality::High => Some(Quality::Normal),
            Quality::Normal => Some(Quality::Low),
            Quality::Low => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SourceError {
    /// The service couldn't be reached.
    Network(String),
    /// The service answered, but not with something usable.
    Service(String),
    /// The song can't be played (removed, region-locked, needs an account…). The text says why.
    Unplayable(String),
}

impl fmt::Display for SourceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SourceError::Network(m) => write!(f, "network error: {m}"),
            SourceError::Service(m) => write!(f, "service error: {m}"),
            SourceError::Unplayable(m) => write!(f, "can't play this song: {m}"),
        }
    }
}

impl std::error::Error for SourceError {}

/// A music service. Calls block, so callers run them off the UI and audio threads.
pub trait MusicSource: Send + Sync {
    fn search_songs(&self, query: &str) -> Result<Vec<Song>, SourceError>;

    /// One tab of search results.
    fn search(&self, query: &str, kind: SearchKind) -> Result<Vec<Item>, SourceError> {
        match kind {
            SearchKind::Songs => Ok(self
                .search_songs(query)?
                .into_iter()
                .map(Item::Song)
                .collect()),
            _ => Err(SourceError::Service("not offered by this source".into())),
        }
    }

    /// An album's or a playlist's page.
    fn collection(&self, _id: &str) -> Result<Collection, SourceError> {
        Err(SourceError::Service("not offered by this source".into()))
    }

    /// The radio for `song_id`; with `more` (from an earlier answer), the next songs of the same radio.
    fn radio(&self, _song_id: &str, _more: Option<&str>) -> Result<Radio, SourceError> {
        Err(SourceError::Service("not offered by this source".into()))
    }

    /// A page of shelves. Home is `"FEmusic_home"`, Explore `"FEmusic_explore"`; links carry their own.
    fn page(&self, _id: &str, _params: Option<&str>) -> Result<Page, SourceError> {
        Err(SourceError::Service("not offered by this source".into()))
    }

    /// The songs with these ids, with their details, in the same order; ids it doesn't know are left out.
    fn songs(&self, _ids: &[String]) -> Result<Vec<Song>, SourceError> {
        Err(SourceError::Service("not offered by this source".into()))
    }

    /// An artist's page.
    fn artist(&self, _id: &str) -> Result<Artist, SourceError> {
        Err(SourceError::Service("not offered by this source".into()))
    }

    /// A playable stream for `song_id` at `quality`. Answers may be cached until they expire.
    fn stream(&self, song_id: &str, quality: Quality) -> Result<Stream, SourceError>;

    /// Forgets a cached stream, after its server turned it away.
    fn forget_stream(&self, song_id: &str);
}

/// "3:45" or "1:02:03" → seconds.
pub fn parse_clock(text: &str) -> Option<u32> {
    let mut secs = 0u32;
    let mut parts = 0;
    for part in text.trim().split(':') {
        secs = secs
            .checked_mul(60)?
            .checked_add(part.trim().parse().ok()?)?;
        parts += 1;
    }
    (1..=3).contains(&parts).then_some(secs)
}

#[cfg(test)]
mod tests {
    use super::parse_clock;

    #[test]
    fn parses_clock_times() {
        assert_eq!(parse_clock("3:45"), Some(225));
        assert_eq!(parse_clock("1:02:03"), Some(3723));
        assert_eq!(parse_clock("42"), Some(42));
        assert_eq!(parse_clock(""), None);
        assert_eq!(parse_clock("a:b"), None);
    }
}

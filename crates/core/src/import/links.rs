//! Playlist links from other apps: which app a pasted link is from, and its songs, signed out.
//!
//! - **YouTube Music / YouTube:** our own client reads the playlist or album; its songs need no matching.
//! - **Spotify:** the public embed page (`open.spotify.com/embed/…`) lists a playlist's first 100 songs, with title,
//!   artists and length. Longer playlists need Spotify's export files or sign-in (later).
//! - **Apple Music:** the public page (`music.apple.com/…`) carries its songs as JSON, with title, artists, album and
//!   length.
//!
//! No tokens are taken from these pages: only what a browser shows anyone who opens the link.

use std::time::Duration;

use serde_json::Value;

use super::matcher::Track;
use crate::music::{MusicSource, SourceError};

/// Spotify's embed page lists at most this many songs.
pub const SPOTIFY_EMBED_MAX: usize = 100;

/// Where a link is from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Service {
    YouTubeMusic,
    Spotify,
    AppleMusic,
    /// A file from another tool (Exportify and the like).
    File,
}

impl Service {
    pub fn name(self) -> &'static str {
        match self {
            Service::YouTubeMusic => "YouTube Music",
            Service::Spotify => "Spotify",
            Service::AppleMusic => "Apple Music",
            Service::File => "a file",
        }
    }
}

/// A recognised link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Link {
    /// A YouTube Music page to browse: `VL` + a playlist id, or an album's `MPREb…` id.
    YouTube {
        browse_id: String,
    },
    /// `kind` is "playlist", "album" or "track".
    Spotify {
        kind: String,
        id: String,
    },
    Apple {
        url: String,
    },
}

impl Link {
    pub fn service(&self) -> Service {
        match self {
            Link::YouTube { .. } => Service::YouTubeMusic,
            Link::Spotify { .. } => Service::Spotify,
            Link::Apple { .. } => Service::AppleMusic,
        }
    }
}

/// A playlist read from a link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Playlist {
    pub from: Service,
    pub title: String,
    /// Who made it, or the album's artist.
    pub by: String,
    pub tracks: Vec<Track>,
    /// How many songs the page says it has, when that's more than it listed.
    pub listed_of: Option<usize>,
    /// The page stopped at its limit and may have more (Spotify's embed shows 100 at most).
    pub cut_short: bool,
    /// Liked songs: they go into Liked songs, not a playlist of their own.
    pub liked: bool,
}

fn query_value<'a>(url: &'a str, key: &str) -> Option<&'a str> {
    let query = url.split_once('?')?.1;
    let query = query.split('#').next().unwrap_or(query);
    query
        .split('&')
        .filter_map(|kv| kv.split_once('='))
        .find(|(k, _)| *k == key)
        .map(|(_, v)| v)
        .filter(|v| !v.is_empty())
}

/// The path's parts after the host, without the query.
fn path_parts(url: &str, host: &str) -> Vec<String> {
    let after = url.split_once(host).map_or("", |(_, a)| a);
    let path = after.split(['?', '#']).next().unwrap_or("");
    path.split('/')
        .filter(|p| !p.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Which app `text` links to, if it's a link we can read. Takes the first link in the text.
pub fn recognise(text: &str) -> Option<Link> {
    let word = text
        .split_whitespace()
        .find(|w| w.contains("spotify") || w.contains("apple.com") || w.contains("youtu"))?;
    let url = word.trim_matches(|c: char| c == '<' || c == '>' || c == '"' || c == '\'');
    if let Some(rest) = url.strip_prefix("spotify:") {
        let (kind, id) = rest.split_once(':')?;
        return spotify(kind, id);
    }
    if url.contains("open.spotify.com") {
        let parts = path_parts(url, "open.spotify.com");
        let mut it = parts
            .iter()
            .filter(|p| !p.starts_with("intl-") && *p != "embed");
        let kind = it.next()?;
        let id = it.next()?;
        return spotify(kind, id);
    }
    if url.contains("music.apple.com") {
        let parts = path_parts(url, "music.apple.com");
        let ok = parts
            .iter()
            .any(|p| p == "playlist" || p == "album" || p == "song");
        return ok.then(|| Link::Apple {
            url: url.split('#').next().unwrap_or(url).to_owned(),
        });
    }
    if url.contains("youtube.com") || url.contains("youtu.be") {
        if let Some(list) = query_value(url, "list") {
            return Some(Link::YouTube {
                browse_id: format!("VL{list}"),
            });
        }
        let parts = path_parts(url, ".com");
        if parts.first().is_some_and(|p| p == "browse")
            && let Some(id) = parts.get(1)
            && (id.starts_with("VL") || id.starts_with("MPREb"))
        {
            return Some(Link::YouTube {
                browse_id: id.clone(),
            });
        }
    }
    None
}

fn spotify(kind: &str, id: &str) -> Option<Link> {
    let ok = matches!(kind, "playlist" | "album" | "track")
        && !id.is_empty()
        && id.chars().all(|c| c.is_ascii_alphanumeric());
    ok.then(|| Link::Spotify {
        kind: kind.to_owned(),
        id: id.to_owned(),
    })
}

/// Reads the songs behind `link`. YouTube links go through `source`; the others are public web pages.
pub fn read(link: &Link, source: &dyn MusicSource) -> Result<Playlist, SourceError> {
    match link {
        Link::YouTube { browse_id } => {
            // `RD…` ids are mixes made for each listener; `RDCLAK…` are YouTube Music's own playlists, open to all.
            if browse_id.starts_with("VLRD") && !browse_id.starts_with("VLRDCLAK") {
                return Err(SourceError::Service(
                    "this is a mix YouTube makes for each listener: it can't be brought over"
                        .into(),
                ));
            }
            if browse_id == "VLLM" || browse_id == "VLLL" {
                return Err(SourceError::Service(
                    "liked songs are private: they come with sign-in or Google Takeout".into(),
                ));
            }
            let c = source.collection(browse_id)?;
            Ok(Playlist {
                from: Service::YouTubeMusic,
                title: c.title,
                by: c.by,
                tracks: c
                    .songs
                    .into_iter()
                    .map(|s| Track {
                        title: s.title,
                        artist: s.artists,
                        album: s.album,
                        duration_secs: s.duration_secs,
                        youtube_id: Some(s.id),
                        thumbnail: s.thumbnail,
                    })
                    .collect(),
                listed_of: None,
                cut_short: false,
                liked: false,
            })
        }
        Link::Spotify { kind, id } => {
            let html = fetch(&format!("https://open.spotify.com/embed/{kind}/{id}"))?;
            let json =
                script_json(&html, "id=\"__NEXT_DATA__\"").ok_or_else(|| unreadable("Spotify"))?;
            spotify_page(&json).ok_or_else(|| unreadable("Spotify"))
        }
        Link::Apple { url } => {
            let html = fetch(url)?;
            let json = script_json(&html, "id=\"serialized-server-data\"")
                .ok_or_else(|| unreadable("Apple Music"))?;
            apple_page(&json).ok_or_else(|| unreadable("Apple Music"))
        }
    }
}

fn unreadable(service: &str) -> SourceError {
    SourceError::Service(format!(
        "{service}'s page couldn't be read: is the playlist public, and the link whole?"
    ))
}

fn fetch(url: &str) -> Result<String, SourceError> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(20))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0 Safari/537.36")
        .build()
        .map_err(|e| SourceError::Network(e.to_string()))?;
    let r = client
        .get(url)
        .send()
        .map_err(|e| SourceError::Network(e.to_string()))?;
    if r.status().as_u16() == 404 {
        return Err(SourceError::Service(
            "that page doesn't exist (a private playlist, or a link cut short?)".into(),
        ));
    }
    if !r.status().is_success() {
        return Err(SourceError::Service(format!(
            "the page answered {}",
            r.status()
        )));
    }
    r.text().map_err(|e| SourceError::Network(e.to_string()))
}

/// The JSON in the `<script … marker …>` element of a page.
pub fn script_json(html: &str, marker: &str) -> Option<Value> {
    let at = html.find(marker)?;
    let open_end = at + html[at..].find('>')? + 1;
    let close = open_end + html[open_end..].find("</script>")?;
    serde_json::from_str(&html[open_end..close]).ok()
}

fn s<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn ms_to_secs(v: Option<&Value>) -> Option<u32> {
    let ms = v?.as_u64()?;
    (ms > 0).then(|| ((ms + 500) / 1000) as u32)
}

/// Spotify's artists come as "A,\u{a0}B": written "A; B", so a comma inside a name stays (Tyler, The Creator).
fn spotify_artists(subtitle: &str) -> String {
    subtitle
        .split(",\u{a0}")
        .map(str::trim)
        .filter(|a| !a.is_empty())
        .collect::<Vec<_>>()
        .join("; ")
}

/// The embed page's `__NEXT_DATA__`: a playlist or album with its `trackList`, or a single track.
pub fn spotify_page(json: &Value) -> Option<Playlist> {
    let e = json.pointer("/props/pageProps/state/data/entity")?;
    let kind = s(e, "type");
    let tracks: Vec<Track> = if kind == "track" {
        vec![Track {
            title: s(e, "name").to_owned(),
            artist: e
                .get("artists")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .map(|x| s(x, "name"))
                        .collect::<Vec<_>>()
                        .join("; ")
                })
                .unwrap_or_else(|| spotify_artists(s(e, "subtitle"))),
            duration_secs: ms_to_secs(e.get("duration")),
            ..Track::default()
        }]
    } else {
        e.get("trackList")?
            .as_array()?
            .iter()
            .map(|t| Track {
                title: s(t, "title").to_owned(),
                artist: spotify_artists(s(t, "subtitle")),
                album: (kind == "album").then(|| s(e, "name").to_owned()),
                duration_secs: ms_to_secs(t.get("duration")),
                ..Track::default()
            })
            .filter(|t| !t.title.is_empty())
            .collect()
    };
    if tracks.is_empty() {
        return None;
    }
    // The embed doesn't say how many there are: only that it may have stopped at its limit.
    let cut_short = kind == "playlist" && tracks.len() >= SPOTIFY_EMBED_MAX;
    Some(Playlist {
        from: Service::Spotify,
        title: s(e, "name").to_owned(),
        by: s(e, "subtitle").replace('\u{a0}', " "),
        listed_of: None,
        cut_short,
        liked: false,
        tracks,
    })
}

/// The page's `serialized-server-data`: a header and a `trackLockup` section.
pub fn apple_page(json: &Value) -> Option<Playlist> {
    let sections = json.pointer("/data/0/data/sections")?.as_array()?;
    let header = sections
        .iter()
        .find(|x| s(x, "itemKind") == "containerDetailHeaderLockup")
        .and_then(|x| x.pointer("/items/0"))?;
    let title = s(header, "title").to_owned();
    let names = |v: Option<&Value>| -> Vec<String> {
        v.and_then(Value::as_array)
            .map(|a| a.iter().map(|x| s(x, "title").to_owned()).collect())
            .unwrap_or_default()
    };
    let by = names(header.get("subtitleLinks")).join(", ");
    let is_album = header
        .pointer("/contentDescriptor/kind")
        .and_then(Value::as_str)
        == Some("album");
    let tracks: Vec<Track> = sections
        .iter()
        .filter(|x| s(x, "itemKind") == "trackLockup")
        .flat_map(|x| {
            x.get("items")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
        })
        .map(|t| {
            let artists = names(t.get("subtitleLinks"));
            let album = names(t.get("tertiaryLinks")).into_iter().next();
            Track {
                title: s(t, "title").to_owned(),
                artist: if artists.is_empty() {
                    by.clone()
                } else {
                    artists.join("; ")
                },
                album: album.or_else(|| is_album.then(|| title.clone())),
                duration_secs: ms_to_secs(t.get("duration")),
                ..Track::default()
            }
        })
        .filter(|t| !t.title.is_empty())
        .collect();
    if tracks.is_empty() {
        return None;
    }
    let count = header
        .get("trackCount")
        .and_then(Value::as_u64)
        .map(|n| n as usize);
    Some(Playlist {
        from: Service::AppleMusic,
        title,
        by,
        listed_of: count.filter(|n| *n > tracks.len()),
        cut_short: false,
        liked: false,
        tracks,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn recognises_links_wherever_they_come_from() {
        assert_eq!(
            recognise(
                "look https://open.spotify.com/intl-de/playlist/37i9dQZF1DXcBWIGoYBM5M?si=abc"
            ),
            Some(Link::Spotify {
                kind: "playlist".into(),
                id: "37i9dQZF1DXcBWIGoYBM5M".into()
            })
        );
        assert_eq!(
            recognise("spotify:album:4cOdK2wGLETKBW3PvgPWqT"),
            Some(Link::Spotify {
                kind: "album".into(),
                id: "4cOdK2wGLETKBW3PvgPWqT".into()
            })
        );
        assert_eq!(
            recognise(
                "https://music.youtube.com/playlist?list=PLx0sYbCqOb8TBPRdmBHs5Iftvv9TPboYG&si=1"
            ),
            Some(Link::YouTube {
                browse_id: "VLPLx0sYbCqOb8TBPRdmBHs5Iftvv9TPboYG".into()
            })
        );
        assert_eq!(
            recognise("https://www.youtube.com/watch?v=abc&list=OLAK5uy_abc"),
            Some(Link::YouTube {
                browse_id: "VLOLAK5uy_abc".into()
            })
        );
        assert_eq!(
            recognise("https://music.youtube.com/browse/MPREb_abc"),
            Some(Link::YouTube {
                browse_id: "MPREb_abc".into()
            })
        );
        assert!(matches!(
            recognise(
                "https://music.apple.com/us/playlist/todays-hits/pl.f4d106fed2bd41149aaacabb233eb5eb"
            ),
            Some(Link::Apple { .. })
        ));
        assert_eq!(
            recognise(
                "https://music.youtube.com/playlist?list=RDCLAK5uy_kmPRjHDECIcuVwnKsx2Ng7fyNgFKWNJFs"
            ),
            Some(Link::YouTube {
                browse_id: "VLRDCLAK5uy_kmPRjHDECIcuVwnKsx2Ng7fyNgFKWNJFs".into()
            })
        );
        assert_eq!(recognise("coldplay yellow"), None);
        assert_eq!(recognise("https://open.spotify.com/artist/123"), None);
        assert_eq!(recognise("https://www.youtube.com/watch?v=abc"), None);
    }

    #[test]
    fn finds_a_pages_json() {
        let html =
            r#"<html><script id="__NEXT_DATA__" type="application/json">{"a":1}</script></html>"#;
        assert_eq!(
            script_json(html, "id=\"__NEXT_DATA__\""),
            Some(json!({"a": 1}))
        );
        assert_eq!(script_json(html, "id=\"other\""), None);
    }

    #[test]
    fn reads_a_spotify_embed() {
        let page = json!({ "props": { "pageProps": { "state": { "data": { "entity": {
            "type": "playlist", "name": "Mix", "subtitle": "Someone",
            "trackList": [
                { "title": "DtMF", "subtitle": "Bad Bunny", "duration": 237117 },
                { "title": "Duet", "subtitle": "Tyler, The Creator,\u{a0}Kali Uchis", "duration": 200000 }
            ]
        } } } } } });
        let p = spotify_page(&page).unwrap();
        assert_eq!(
            (p.title.as_str(), p.tracks.len(), p.listed_of),
            ("Mix", 2, None)
        );
        assert_eq!(p.tracks[0].duration_secs, Some(237));
        assert_eq!(p.tracks[1].artist, "Tyler, The Creator; Kali Uchis");
    }

    #[test]
    fn reads_an_apple_music_page() {
        let page = json!({ "data": [ { "data": { "sections": [
            { "itemKind": "containerDetailHeaderLockup", "items": [ {
                "title": "A Head Full of Dreams", "subtitleLinks": [ { "title": "Coldplay" } ],
                "contentDescriptor": { "kind": "album" }, "trackCount": 3
            } ] },
            { "itemKind": "trackLockup", "items": [
                { "title": "Adventure of a Lifetime", "duration": 263000, "subtitleLinks": null },
                { "title": "Hymn for the Weekend", "duration": 258000,
                  "subtitleLinks": [ { "title": "Coldplay" }, { "title": "Beyoncé" } ] }
            ] }
        ] } } ] });
        let p = apple_page(&page).unwrap();
        assert_eq!(
            (p.by.as_str(), p.tracks.len(), p.listed_of),
            ("Coldplay", 2, Some(3))
        );
        assert_eq!(p.tracks[0].artist, "Coldplay");
        assert_eq!(p.tracks[0].album.as_deref(), Some("A Head Full of Dreams"));
        assert_eq!(p.tracks[1].artist, "Coldplay; Beyoncé");
    }
}

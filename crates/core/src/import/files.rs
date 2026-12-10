//! Export files from other apps: what each holds, as playlists of songs to find.
//!
//! - **Spotify's data download** (Privacy page, "Account data"): `Playlist*.json` (every playlist, any length) and
//!   `YourLibrary.json` (Liked Songs), as Prism's `SpotifyExport.kt` reads them.
//! - **Google Takeout** ("YouTube and YouTube Music"): each playlist is a CSV of video ids (`<name>-videos.csv`, or the
//!   older layout with a header block); the library's songs (`music library songs.csv`) come with titles and artists.
//! - **Apple Music:** the library file (File → Library → Export Library: `Library.xml`, every playlist) and one
//!   playlist exported as text (File → Library → Export Playlist: tab-separated, UTF-16).
//! - **Any CSV** with title and artist columns (Exportify and similar tools).
//!
//! A zip is read as it came, a folder file by file. Files that aren't any of these are passed over and counted.

use std::collections::HashMap;
use std::io::Read;
use std::path::Path;

use serde_json::{Map, Value};

use super::links::{Playlist, Service};
use super::matcher::Track;

/// A file larger than this isn't read (no export file comes near it; a video in a Takeout zip might).
const MAX_FILE: u64 = 200 * 1024 * 1024;

/// What a set of files held.
#[derive(Debug, Default)]
pub struct Found {
    pub playlists: Vec<Playlist>,
    /// Files passed over, by name.
    pub skipped: Vec<String>,
}

/// Reads each path: a file, a zip or a folder.
pub fn read_paths(paths: &[impl AsRef<Path>]) -> Found {
    let mut found = Found::default();
    for p in paths {
        read_path(p.as_ref(), &mut found);
    }
    // Playlists with nothing in them aren't worth listing.
    found.playlists.retain(|p| !p.tracks.is_empty());
    found
}

fn read_path(path: &Path, found: &mut Found) {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    if path.is_dir() {
        let Ok(entries) = std::fs::read_dir(path) else {
            found.skipped.push(name);
            return;
        };
        let mut paths: Vec<_> = entries.flatten().map(|e| e.path()).collect();
        paths.sort();
        for p in paths {
            read_path(&p, found);
        }
        return;
    }
    if std::fs::metadata(path).is_ok_and(|m| m.len() > MAX_FILE) {
        found.skipped.push(name);
        return;
    }
    let Ok(bytes) = std::fs::read(path) else {
        found.skipped.push(name);
        return;
    };
    let full = path.to_string_lossy().replace('\\', "/");
    read_bytes(&full, &bytes, found);
}

/// One file's bytes; `path` is its name with its folders (a zip's entries have theirs).
pub fn read_bytes(path: &str, bytes: &[u8], found: &mut Found) {
    // Zips packed on Windows (PowerShell's Compress-Archive) keep \ in their entries' names.
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path).to_owned();
    if bytes.starts_with(b"PK") {
        read_zip(bytes, found);
        return;
    }
    let lower = name.to_lowercase();
    let before = found.playlists.len();
    if lower.ends_with(".json") {
        if let Some(json) = json_of(bytes) {
            if lower == "yourlibrary.json" {
                found.playlists.extend(spotify_library(&json));
            } else if lower.starts_with("playlist") {
                found.playlists.extend(spotify_playlists(&json));
            }
        }
    } else if lower.ends_with(".csv") {
        found.playlists.extend(csv_playlist(&name, &text_of(bytes)));
    } else if lower.ends_with(".xml") {
        found.playlists.extend(apple_library(&text_of(bytes)));
    } else if lower.ends_with(".txt") {
        found.playlists.extend(apple_text(&name, &text_of(bytes)));
    }
    if found.playlists.len() == before {
        found.skipped.push(name);
    }
}

fn read_zip(bytes: &[u8], found: &mut Found) {
    let Ok(mut zip) = zip::ZipArchive::new(std::io::Cursor::new(bytes)) else {
        found.skipped.push("a zip that couldn't be opened".into());
        return;
    };
    for i in 0..zip.len() {
        let Ok(mut file) = zip.by_index(i) else {
            continue;
        };
        if file.is_dir() {
            continue;
        }
        let Ok(path) = file.name().map(|n| n.into_owned()) else {
            continue;
        };
        let lower = path.to_lowercase();
        // Only the kinds of file we read: a Takeout zip also holds videos and photos.
        if ![".json", ".csv", ".xml", ".txt"]
            .iter()
            .any(|e| lower.ends_with(e))
        {
            continue;
        }
        if file.size() > MAX_FILE {
            found.skipped.push(path);
            continue;
        }
        let mut data = Vec::with_capacity(file.size() as usize);
        if file.read_to_end(&mut data).is_err() {
            found.skipped.push(path);
            continue;
        }
        read_bytes(&path, &data, found);
    }
}

/// Text from UTF-8 or UTF-16 (Apple's exports), without a byte order mark.
pub fn text_of(bytes: &[u8]) -> String {
    let utf16 = |le: bool, b: &[u8]| {
        let units: Vec<u16> = b
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| {
                if le {
                    u16::from_le_bytes(c)
                } else {
                    u16::from_be_bytes(c)
                }
            })
            .collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [0xFF, 0xFE, rest @ ..] => utf16(true, rest),
        [0xFE, 0xFF, rest @ ..] => utf16(false, rest),
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

fn json_of(bytes: &[u8]) -> Option<Value> {
    serde_json::from_str(&text_of(bytes)).ok()
}

fn str_of<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn playlist(from: Service, title: &str, tracks: Vec<Track>) -> Playlist {
    Playlist {
        from,
        title: title.to_owned(),
        by: String::new(),
        tracks,
        listed_of: None,
        cut_short: false,
        liked: false,
    }
}

// ---- Spotify

/// `YourLibrary.json`: its `tracks` are the Liked Songs.
pub fn spotify_library(json: &Value) -> Option<Playlist> {
    let tracks: Vec<Track> = json
        .get("tracks")?
        .as_array()?
        .iter()
        .filter_map(|t| {
            Some(Track {
                title: str_of(t, "track")?.to_owned(),
                artist: str_of(t, "artist")?.to_owned(),
                album: str_of(t, "album").map(str::to_owned),
                ..Track::default()
            })
        })
        .collect();
    let mut p = playlist(Service::Spotify, "Liked Songs", tracks);
    p.liked = true;
    Some(p)
}

/// `Playlist*.json`: `playlists` [{name, items: [{track: {trackName, artistName, albumName}}]}]. Episodes and the
/// phone's own files aren't songs to find.
pub fn spotify_playlists(json: &Value) -> Vec<Playlist> {
    json.get("playlists")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|p| {
            let name = str_of(p, "name")?;
            let tracks = p
                .get("items")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|item| {
                    let t = item.get("track").filter(|t| t.is_object())?;
                    Some(Track {
                        title: str_of(t, "trackName")?.to_owned(),
                        artist: str_of(t, "artistName")?.to_owned(),
                        album: str_of(t, "albumName").map(str::to_owned),
                        ..Track::default()
                    })
                })
                .collect();
            Some(playlist(Service::Spotify, name, tracks))
        })
        .collect()
}

// ---- CSV: Google Takeout, and other tools' exports

/// Rows of a CSV: commas, double quotes around fields that need them, "" for a quote inside.
pub fn csv_rows(text: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            match c {
                '"' if chars.peek() == Some(&'"') => {
                    field.push('"');
                    chars.next();
                }
                '"' => quoted = false,
                _ => field.push(c),
            }
            continue;
        }
        match c {
            '"' => quoted = true,
            ',' => row.push(std::mem::take(&mut field)),
            '\r' => {}
            '\n' => {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
            }
            _ => field.push(c),
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows
}

/// The column whose header is one of `names` (case and spaces aside).
fn column(header: &[String], names: &[&str]) -> Option<usize> {
    let norm = |s: &str| s.trim().to_lowercase();
    header
        .iter()
        .position(|h| names.iter().any(|n| norm(h) == *n))
}

/// A playlist's name from its file: "Road trip-videos.csv" → "Road trip".
fn name_from_file(file: &str) -> String {
    let stem = file.rsplit_once('.').map_or(file, |(s, _)| s);
    let stem = stem
        .strip_suffix("-videos")
        .or_else(|| stem.strip_suffix(" videos"))
        .unwrap_or(stem);
    match stem.to_lowercase().as_str() {
        "music library songs" => "YouTube Music library".to_owned(),
        _ => stem.trim().to_owned(),
    }
}

/// A clock ("3:45"), seconds, or milliseconds (when the header says ms).
fn length_of(text: &str, ms: bool) -> Option<u32> {
    let t = text.trim();
    if t.contains(':') {
        return crate::music::parse_clock(t);
    }
    let n: f64 = t.parse().ok()?;
    let secs = if ms { n / 1000.0 } else { n };
    (secs > 0.0).then(|| secs.round() as u32)
}

/// A CSV that lists songs: by video id (Takeout) or by title and artist (other tools). Takeout's older layout has
/// a block about the playlist first; its own header row is found where the songs start.
pub fn csv_playlist(file: &str, text: &str) -> Option<Playlist> {
    let rows = csv_rows(text);
    let start = rows.iter().position(|r| {
        column(r, &["video id"]).is_some()
            || (column(r, TITLES).is_some() && column(r, ARTISTS).is_some())
    })?;
    let header = &rows[start];
    let id_col = column(header, &["video id"]);
    let title_col = column(header, TITLES);
    let artist_cols: Vec<usize> = header
        .iter()
        .enumerate()
        .filter(|(_, h)| {
            let h = h.trim().to_lowercase();
            ARTISTS.contains(&h.as_str()) || h.starts_with("artist name ")
        })
        .map(|(i, _)| i)
        .collect();
    let album_col = column(header, &["album", "album name", "album title"]);
    let ms_col = column(
        header,
        &["duration (ms)", "duration_ms", "track duration (ms)"],
    );
    let len_col = ms_col.or_else(|| column(header, &["duration", "time", "length"]));
    // Takeout's older layout names the playlist in its first block.
    let title_in_file = (start > 0)
        .then(|| {
            let head = &rows[0];
            column(head, &["title"]).and_then(|c| rows.get(1)?.get(c).cloned())
        })
        .flatten()
        .filter(|t| !t.trim().is_empty());
    let cell = |r: &Vec<String>, c: Option<usize>| {
        c.and_then(|c| r.get(c))
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
    };
    let tracks: Vec<Track> = rows[start + 1..]
        .iter()
        .filter_map(|r| {
            let id = cell(r, id_col).filter(|id| id.len() == 11);
            let title = cell(r, title_col).unwrap_or_default();
            let artist = artist_cols
                .iter()
                .filter_map(|&c| cell(r, Some(c)))
                .collect::<Vec<_>>()
                .join("; ")
                // Exportify writes several artists as "A,B".
                .replace(',', "; ");
            if id.is_none() && (title.is_empty() || artist.is_empty()) {
                return None;
            }
            Some(Track {
                title,
                artist,
                album: cell(r, album_col),
                duration_secs: cell(r, len_col).and_then(|t| length_of(&t, ms_col.is_some())),
                youtube_id: id,
                thumbnail: None,
            })
        })
        .collect();
    let from = if id_col.is_some() {
        Service::YouTubeMusic
    } else {
        Service::File
    };
    let mut p = playlist(
        from,
        &title_in_file.unwrap_or_else(|| name_from_file(file)),
        tracks,
    );
    p.liked = name_from_file(file).eq_ignore_ascii_case("liked music");
    Some(p)
}

const TITLES: &[&str] = &["track name", "song title", "title", "name", "track", "song"];
const ARTISTS: &[&str] = &[
    "artist name(s)",
    "artist names",
    "artist",
    "artist name",
    "artists",
];

// ---- Apple Music

/// `Library.xml`, a property list: `Tracks` by id, and `Playlists` naming them. The library itself becomes "Apple
/// Music library"; Apple's own lists (Music, Downloaded…) and folders are passed over.
pub fn apple_library(xml: &str) -> Vec<Playlist> {
    let Some(root) = plist(xml) else {
        return Vec::new();
    };
    let Some(tracks) = root.get("Tracks").and_then(Value::as_object) else {
        return Vec::new();
    };
    let track = |id: &str| -> Option<Track> {
        let t = tracks.get(id)?;
        // Videos, podcasts and audiobooks aren't songs to find.
        if t.get("Podcast").is_some() || t.get("Movie").is_some() || t.get("Music Video").is_some()
        {
            return None;
        }
        Some(Track {
            title: str_of(t, "Name")?.to_owned(),
            artist: str_of(t, "Artist")
                .or_else(|| str_of(t, "Album Artist"))?
                .to_owned(),
            album: str_of(t, "Album").map(str::to_owned),
            duration_secs: t
                .get("Total Time")
                .and_then(Value::as_u64)
                .map(|ms| ((ms + 500) / 1000) as u32),
            ..Track::default()
        })
    };
    let mut out = Vec::new();
    for p in root
        .get("Playlists")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let master = p.get("Master").and_then(Value::as_bool) == Some(true);
        let skip = p.get("Folder").and_then(Value::as_bool) == Some(true)
            || p.get("Visible").and_then(Value::as_bool) == Some(false) && !master
            || p.get("Distinguished Kind").is_some();
        if skip {
            continue;
        }
        let items: Vec<Track> = p
            .get("Playlist Items")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|i| i.get("Track ID").and_then(Value::as_u64))
            .filter_map(|id| track(&id.to_string()))
            .collect();
        let name = if master {
            "Apple Music library"
        } else {
            str_of(p, "Name").unwrap_or("Playlist")
        };
        out.push(playlist(Service::AppleMusic, name, items));
    }
    out
}

/// One playlist exported as text: tab-separated, with Name, Artist, Album and Time (seconds) among its columns.
pub fn apple_text(file: &str, text: &str) -> Option<Playlist> {
    let mut lines = text.lines();
    let header: Vec<String> = lines.next()?.split('\t').map(str::to_owned).collect();
    let name = column(&header, &["name"])?;
    let artist = column(&header, &["artist"])?;
    let album = column(&header, &["album"]);
    let time = column(&header, &["time"]);
    let tracks = lines
        .filter_map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            let get = |c: Option<usize>| {
                c.and_then(|c| f.get(c))
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty())
            };
            Some(Track {
                title: get(Some(name))?,
                artist: get(Some(artist))?,
                album: get(album),
                duration_secs: get(time).and_then(|t| length_of(&t, false)),
                ..Track::default()
            })
        })
        .collect();
    Some(playlist(Service::AppleMusic, &name_from_file(file), tracks))
}

/// A property list as JSON: dict → object, array → array, integer → number, string and date → string.
pub fn plist(xml: &str) -> Option<Value> {
    let mut tags = Tags { s: xml, at: 0 };
    // Up to the first value inside <plist>.
    loop {
        let (tag, _) = tags.next_tag()?;
        if matches!(tag, "dict" | "array") {
            return tags.value(tag);
        }
    }
}

struct Tags<'a> {
    s: &'a str,
    at: usize,
}

impl<'a> Tags<'a> {
    /// The next element's tag name (without `/` for closing ones, which come back as "/name"), and whether it
    /// closes itself (`<true/>`).
    fn next_tag(&mut self) -> Option<(&'a str, bool)> {
        loop {
            let open = self.at + self.s[self.at..].find('<')?;
            let close = open + self.s[open..].find('>')?;
            self.at = close + 1;
            let inner = &self.s[open + 1..close];
            if inner.starts_with('?') || inner.starts_with('!') {
                continue;
            }
            let empty = inner.ends_with('/');
            let inner = inner.trim_end_matches('/');
            let name = inner.split_whitespace().next().unwrap_or("");
            return Some((name, empty));
        }
    }

    /// The text up to the element's closing tag.
    fn text(&mut self, tag: &str) -> Option<String> {
        let end_tag = format!("</{tag}>");
        let end = self.at + self.s[self.at..].find(&end_tag)?;
        let raw = &self.s[self.at..end];
        self.at = end + end_tag.len();
        Some(unescape(raw))
    }

    fn value(&mut self, tag: &str) -> Option<Value> {
        match tag {
            "dict" => {
                let mut map = Map::new();
                loop {
                    let (t, _) = self.next_tag()?;
                    match t {
                        "/dict" => return Some(Value::Object(map)),
                        "key" => {
                            let key = self.text("key")?;
                            let (vt, empty) = self.next_tag()?;
                            let v = if empty {
                                self.empty(vt)
                            } else {
                                self.value(vt)?
                            };
                            map.insert(key, v);
                        }
                        _ => {}
                    }
                }
            }
            "array" => {
                let mut items = Vec::new();
                loop {
                    let (t, empty) = self.next_tag()?;
                    if t == "/array" {
                        return Some(Value::Array(items));
                    }
                    items.push(if empty { self.empty(t) } else { self.value(t)? });
                }
            }
            "integer" => {
                let t = self.text(tag)?;
                Some(
                    t.trim()
                        .parse::<i64>()
                        .map(Value::from)
                        .unwrap_or(Value::Null),
                )
            }
            "real" => {
                let t = self.text(tag)?;
                Some(
                    t.trim()
                        .parse::<f64>()
                        .map(Value::from)
                        .unwrap_or(Value::Null),
                )
            }
            "true" | "false" => {
                self.text(tag)?;
                Some(Value::Bool(tag == "true"))
            }
            _ => Some(Value::String(self.text(tag)?)),
        }
    }

    fn empty(&self, tag: &str) -> Value {
        match tag {
            "true" => Value::Bool(true),
            "false" => Value::Bool(false),
            "dict" => Value::Object(Map::new()),
            "array" => Value::Array(Vec::new()),
            _ => Value::String(String::new()),
        }
    }
}

/// XML's escapes: &amp; &lt; &gt; &quot; &apos; and numbered ones.
fn unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_owned();
    }
    let named: HashMap<&str, char> = [
        ("amp", '&'),
        ("lt", '<'),
        ("gt", '>'),
        ("quot", '"'),
        ("apos", '\''),
    ]
    .into();
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        let Some(semi) = after.find(';').filter(|&n| n <= 10) else {
            out.push('&');
            rest = after;
            continue;
        };
        let name = &after[..semi];
        let c = if let Some(n) = name.strip_prefix("#x") {
            u32::from_str_radix(n, 16).ok().and_then(char::from_u32)
        } else if let Some(n) = name.strip_prefix('#') {
            n.parse().ok().and_then(char::from_u32)
        } else {
            named.get(name).copied()
        };
        match c {
            Some(c) => {
                out.push(c);
                rest = &after[semi + 1..];
            }
            None => {
                out.push('&');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prism_fixture(name: &str) -> Option<Vec<u8>> {
        // Prism's own test files, when the reference copy is next to us (it is in this repository's folder).
        let p = format!(
            "{}/../../Prism-Fork-WebApp/app/src/test/resources/imports/{name}",
            env!("CARGO_MANIFEST_DIR")
        );
        std::fs::read(p).ok()
    }

    #[test]
    fn reads_spotifys_playlists_and_liked_songs() {
        let json: Value = serde_json::from_str(
            r#"{ "playlists": [ { "name": "Road trip", "items": [
                { "track": { "trackName": "Africa", "artistName": "TOTO", "albumName": "Toto IV" } },
                { "track": null, "episode": { "episodeName": "An episode" } }
            ] } ] }"#,
        )
        .unwrap();
        let p = spotify_playlists(&json);
        assert_eq!((p[0].title.as_str(), p[0].tracks.len()), ("Road trip", 1));
        assert_eq!(p[0].tracks[0].artist, "TOTO");
        let lib: Value = serde_json::from_str(
            r#"{ "tracks": [ { "artist": "The Weeknd", "album": "After Hours", "track": "Blinding Lights" } ] }"#,
        )
        .unwrap();
        let l = spotify_library(&lib).unwrap();
        assert!(l.liked);
        assert_eq!(l.tracks[0].title, "Blinding Lights");
        // Prism's own fixtures read the same way.
        if let (Some(a), Some(b)) = (
            prism_fixture("Playlist1.json"),
            prism_fixture("YourLibrary.json"),
        ) {
            let mut f = Found::default();
            read_bytes("Playlist1.json", &a, &mut f);
            read_bytes("YourLibrary.json", &b, &mut f);
            assert!(f.playlists.iter().any(|p| p.title == "Road trip"));
            assert!(f.playlists.iter().any(|p| p.liked && !p.tracks.is_empty()));
        }
    }

    #[test]
    fn reads_takeouts_playlists_old_and_new() {
        let new = "Video ID,Playlist Video Creation Timestamp\nfHI8X4OXluQ,2024-01-01T00:00:00+00:00\nyKNxeF4KMsY,2024-01-02T00:00:00+00:00\n";
        let p = csv_playlist("Road trip-videos.csv", new).unwrap();
        assert_eq!((p.title.as_str(), p.tracks.len()), ("Road trip", 2));
        assert_eq!(p.tracks[0].youtube_id.as_deref(), Some("fHI8X4OXluQ"));
        let old = "Playlist ID,Channel ID,Time Created,Time Updated,Title,Description,Visibility\r\nPL1,UC1,2020,2021,\"Gym, loud\",,Private\r\n\r\nVideo ID,Time Added\r\nfHI8X4OXluQ,2020-01-01 \r\n";
        let p = csv_playlist("whatever.csv", old).unwrap();
        assert_eq!((p.title.as_str(), p.tracks.len()), ("Gym, loud", 1));
        let liked = csv_playlist("Liked music-videos.csv", new).unwrap();
        assert!(liked.liked);
        // Not a list of songs.
        assert!(
            csv_playlist(
                "subscriptions.csv",
                "Channel Id,Channel Url,Channel Title\nUC1,u,t\n"
            )
            .is_none()
        );
    }

    #[test]
    fn reads_other_tools_csv() {
        let text = "Track URI,Track Name,Artist Name(s),Album Name,Duration (ms)\nspotify:track:1,\"Hello, World\",\"A,B\",Al,200500\n";
        let p = csv_playlist("Gym.csv", text).unwrap();
        assert_eq!(p.from, Service::File);
        let t = &p.tracks[0];
        assert_eq!(
            (t.title.as_str(), t.artist.as_str(), t.duration_secs),
            ("Hello, World", "A; B", Some(201))
        );
    }

    #[test]
    fn reads_apples_library_and_text_playlists() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>Major Version</key><integer>1</integer>
  <key>Tracks</key><dict>
    <key>101</key><dict><key>Track ID</key><integer>101</integer><key>Name</key><string>Rock &amp; Roll</string><key>Artist</key><string>Led Zeppelin</string><key>Album</key><string>IV</string><key>Total Time</key><integer>220400</integer></dict>
    <key>102</key><dict><key>Track ID</key><integer>102</integer><key>Name</key><string>A Show</string><key>Artist</key><string>Host</string><key>Podcast</key><true/></dict>
  </dict>
  <key>Playlists</key><array>
    <dict><key>Name</key><string>Library</string><key>Master</key><true/><key>Visible</key><false/><key>Playlist Items</key><array><dict><key>Track ID</key><integer>101</integer></dict><dict><key>Track ID</key><integer>102</integer></dict></array></dict>
    <dict><key>Name</key><string>Music</string><key>Distinguished Kind</key><integer>4</integer><key>Playlist Items</key><array><dict><key>Track ID</key><integer>101</integer></dict></array></dict>
    <dict><key>Name</key><string>Drive</string><key>Playlist Items</key><array><dict><key>Track ID</key><integer>101</integer></dict></array></dict>
  </array>
</dict></plist>"#;
        let lists = apple_library(xml);
        let names: Vec<&str> = lists.iter().map(|p| p.title.as_str()).collect();
        assert_eq!(names, ["Apple Music library", "Drive"]);
        assert_eq!(lists[0].tracks.len(), 1, "the podcast is left out");
        let t = &lists[1].tracks[0];
        assert_eq!(
            (t.title.as_str(), t.artist.as_str(), t.duration_secs),
            ("Rock & Roll", "Led Zeppelin", Some(220))
        );

        let mut bytes = vec![0xFF, 0xFE];
        for u in "Name\tArtist\tComposer\tAlbum\tTime\r\nYellow\tColdplay\t\tParachutes\t269\r\n"
            .encode_utf16()
        {
            bytes.extend(u.to_le_bytes());
        }
        let mut f = Found::default();
        read_bytes("Chill.txt", &bytes, &mut f);
        let p = &f.playlists[0];
        assert_eq!(
            (p.title.as_str(), p.tracks[0].duration_secs),
            ("Chill", Some(269))
        );
    }

    #[test]
    fn reads_a_zip_and_skips_the_rest() {
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut z = zip::ZipWriter::new(&mut buf);
            let o = zip::write::SimpleFileOptions::default();
            z.start_file(
                "Takeout/YouTube and YouTube Music/playlists/Mix-videos.csv",
                o,
            )
            .unwrap();
            std::io::Write::write_all(
                &mut z,
                b"Video ID,Playlist Video Creation Timestamp\nfHI8X4OXluQ,t\n",
            )
            .unwrap();
            z.start_file("Takeout/notes.txt", o).unwrap();
            std::io::Write::write_all(&mut z, b"hello").unwrap();
            z.finish().unwrap();
        }
        let mut f = Found::default();
        read_bytes("takeout.zip", buf.get_ref(), &mut f);
        assert_eq!(f.playlists.len(), 1);
        assert_eq!(f.playlists[0].title, "Mix");
        assert_eq!(f.skipped, ["notes.txt"]);
        // A zip re-packed on Windows names its entries with \.
        let mut f = Found::default();
        read_bytes(
            "Takeout\\YouTube and YouTube Music\\playlists\\Evening-videos.csv",
            b"Video ID\nfHI8X4OXluQ\n",
            &mut f,
        );
        assert_eq!(f.playlists[0].title, "Evening");
    }
}

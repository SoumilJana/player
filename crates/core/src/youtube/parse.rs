//! Reading YouTube Music's answers: search results, album, playlist and artist pages.
//!
//! Port of Prism's `data/innertube/Parser.kt` (`responsive`, `twoRow`, `shelves`) and the page readers in
//! `YouTubeMusic.kt` (`album`, `artist`). Everything is read field by field and anything unreadable is skipped: one odd
//! row must never fail a whole page (ytmapi-rs failed the "jalebi" search over one row, 2026-12-10).

use std::collections::HashSet;

use serde_json::Value;

use crate::music::{Artist, Card, Collection, Item, Link, Page, Radio, Shelf, Song, parse_clock};

const ALBUM: &str = "MUSIC_PAGE_TYPE_ALBUM";
const ARTIST: &str = "MUSIC_PAGE_TYPE_ARTIST";
const CHANNEL: &str = "MUSIC_PAGE_TYPE_USER_CHANNEL";
const PLAYLIST: &str = "MUSIC_PAGE_TYPE_PLAYLIST";
/// What some bylines start with, which isn't an artist.
const KINDS: [&str; 6] = ["Song", "Video", "Episode", "Single", "EP", "Album"];

/// The text of a `{runs: [...]}` or `{simpleText}` object.
fn text(v: Option<&Value>) -> String {
    let Some(v) = v else {
        return String::new();
    };
    if let Some(s) = v.get("simpleText").and_then(Value::as_str) {
        return s.to_owned();
    }
    runs(Some(v))
        .iter()
        .filter_map(|r| r.get("text").and_then(Value::as_str))
        .collect()
}

fn runs(v: Option<&Value>) -> &[Value] {
    v.and_then(|v| v.get("runs"))
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

/// What a link opens: an album, artist or playlist page.
fn page_type(nav: Option<&Value>) -> Option<&str> {
    nav?.pointer(
        "/browseEndpoint/browseEndpointContextSupportedConfigs/browseEndpointContextMusicConfig/pageType",
    )
    .and_then(Value::as_str)
}

fn browse_id(nav: Option<&Value>) -> Option<&str> {
    nav?.pointer("/browseEndpoint/browseId")
        .and_then(Value::as_str)
}

/// The first value under `key`, anywhere inside `v`.
fn find<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    match v {
        Value::Object(map) => map
            .get(key)
            .or_else(|| map.values().find_map(|c| find(c, key))),
        Value::Array(list) => list.iter().find_map(|c| find(c, key)),
        _ => None,
    }
}

/// Every value under `key`, anywhere inside `v` (not looking inside a match).
fn find_all<'a>(v: &'a Value, key: &str, out: &mut Vec<&'a Value>) {
    match v {
        Value::Object(map) => {
            for (k, c) in map {
                if k == key {
                    out.push(c);
                } else {
                    find_all(c, key, out);
                }
            }
        }
        Value::Array(list) => list.iter().for_each(|c| find_all(c, key, out)),
        _ => {}
    }
}

/// The widest picture among the thumbnails inside `v`.
fn thumbnail(v: Option<&Value>) -> Option<String> {
    find(v?, "thumbnails")?
        .as_array()?
        .iter()
        .max_by_key(|t| t.get("width").and_then(Value::as_u64).unwrap_or(0))?
        .get("url")?
        .as_str()
        .map(str::to_owned)
}

/// The artist part of a byline such as "Coldplay • Parachutes • 4:27" or "Song • Coldplay • 3:10".
fn artist_in(byline: &str) -> String {
    byline
        .split(" • ")
        .map(str::trim)
        .find(|f| {
            !f.is_empty()
                && !KINDS.contains(f)
                && parse_clock(f).is_none()
                && !f.ends_with(" views")
                && !f.ends_with(" plays")
        })
        .unwrap_or_default()
        .to_owned()
}

fn album_in(runs: &[Value]) -> Option<String> {
    runs.iter()
        .find(|r| page_type(r.get("navigationEndpoint")) == Some(ALBUM))
        .and_then(|r| r.get("text").and_then(Value::as_str))
        .map(str::to_owned)
}

/// A list row (`musicResponsiveListItemRenderer`): a song or video, or a link to an album, artist or playlist.
pub(super) fn row(r: &Value) -> Option<Item> {
    if r.get("musicItemRendererDisplayPolicy")
        .and_then(Value::as_str)
        == Some("MUSIC_ITEM_RENDERER_DISPLAY_POLICY_GREY_OUT")
    {
        return None; // Shown greyed out: not playable here.
    }
    let columns: Vec<&Value> = r
        .get("flexColumns")?
        .as_array()?
        .iter()
        .filter_map(|c| c.pointer("/musicResponsiveListItemFlexColumnRenderer/text"))
        .collect();
    let title = text(columns.first().copied());
    if title.is_empty() {
        return None;
    }
    let nav = r.get("navigationEndpoint");
    let video_id = r
        .pointer("/playlistItemData/videoId")
        .or_else(|| {
            r.pointer(
                "/overlay/musicItemThumbnailOverlayRenderer/content/musicPlayButtonRenderer\
                 /playNavigationEndpoint/watchEndpoint/videoId",
            )
        })
        .and_then(Value::as_str);
    let byline = columns.get(1).copied();
    let byline_text = text(byline);
    if let Some(id) = video_id
        && page_type(nav).is_none()
    {
        let duration = r
            .pointer("/fixedColumns/0/musicResponsiveListItemFixedColumnRenderer/text")
            .map(|t| text(Some(t)))
            .or_else(|| byline_text.split(" • ").last().map(str::to_owned))
            .and_then(|d| parse_clock(&d));
        let album_runs: Vec<Value> = columns[1..]
            .iter()
            .flat_map(|c| runs(Some(c)).iter().cloned())
            .collect();
        return Some(Item::Song(Song {
            id: id.to_owned(),
            title,
            artists: artist_in(&byline_text),
            album: album_in(&album_runs),
            duration_secs: duration,
            thumbnail: thumbnail(r.get("thumbnail")),
        }));
    }
    let card = Card {
        id: browse_id(nav)?.to_owned(),
        title,
        subtitle: columns[1..]
            .iter()
            .map(|c| text(Some(c)))
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join(" • "),
        thumbnail: thumbnail(r.get("thumbnail")),
    };
    card_of(page_type(nav), card)
}

fn card_of(kind: Option<&str>, card: Card) -> Option<Item> {
    match kind {
        Some(ALBUM) => Some(Item::Album(card)),
        Some(ARTIST | CHANNEL) => Some(Item::Artist(card)),
        Some(PLAYLIST) => Some(Item::Playlist(card)),
        _ if card.id.starts_with("VL") || card.id.starts_with("PL") => Some(Item::Playlist(card)),
        _ => None,
    }
}

/// A card in a row of cards (`musicTwoRowItemRenderer`): an album, artist, playlist, or a song or video.
pub(super) fn card(r: &Value) -> Option<Item> {
    let title = text(r.get("title"));
    if title.is_empty() {
        return None;
    }
    let subtitle = text(r.get("subtitle"));
    let thumb = thumbnail(r.get("thumbnailRenderer"));
    let nav = r.get("navigationEndpoint")?;
    if let Some(watch) = nav.get("watchEndpoint") {
        let id = watch.get("videoId").and_then(Value::as_str)?;
        let kind = subtitle.split(" • ").next().unwrap_or_default().trim();
        // A station or mix card starts a radio, not this song: radios come with 3b.2.
        if matches!(kind, "Station" | "Mix") {
            return None;
        }
        return Some(Item::Song(Song {
            id: id.to_owned(),
            title,
            artists: artist_in(&subtitle),
            album: album_in(runs(r.get("subtitle"))),
            duration_secs: None,
            thumbnail: thumb,
        }));
    }
    let card = Card {
        id: browse_id(Some(nav))?.to_owned(),
        title,
        subtitle,
        thumbnail: thumb,
    };
    card_of(page_type(Some(nav)), card)
}

/// A button that opens another page (`musicNavigationButtonRenderer`): a mood, a genre, Charts…
fn link(r: &Value) -> Option<Item> {
    let title = text(r.get("buttonText"));
    let nav = r.pointer("/clickCommand/browseEndpoint")?;
    let id = nav.get("browseId").and_then(Value::as_str)?;
    if title.is_empty() {
        return None;
    }
    Some(Item::Link(Link {
        title,
        id: id.to_owned(),
        params: nav.get("params").and_then(Value::as_str).map(str::to_owned),
    }))
}

fn item(wrapper: &Value) -> Option<Item> {
    if let Some(r) = wrapper.get("musicResponsiveListItemRenderer") {
        return row(r);
    }
    if let Some(r) = wrapper.get("musicNavigationButtonRenderer") {
        return link(r);
    }
    wrapper.get("musicTwoRowItemRenderer").and_then(card)
}

fn item_id(item: &Item) -> &str {
    match item {
        Item::Song(s) => &s.id,
        Item::Album(c) | Item::Artist(c) | Item::Playlist(c) => &c.id,
        Item::Link(l) => &l.id,
    }
}

/// Every result in a search answer, skipping what can't be read, and repeats.
pub(super) fn search_results(answer: &Value) -> Vec<Item> {
    let mut shelves = Vec::new();
    find_all(answer, "musicShelfRenderer", &mut shelves);
    let mut seen = HashSet::new();
    shelves
        .iter()
        .filter_map(|s| s.get("contents").and_then(Value::as_array))
        .flatten()
        .filter_map(item)
        .filter(|i| seen.insert(item_id(i).to_owned()))
        .collect()
}

/// The titled rows of a page: lists of songs and rows of cards.
pub(super) fn shelves(page: &Value) -> Vec<Shelf> {
    let mut sections = Vec::new();
    find_all(page, "sectionListRenderer", &mut sections);
    // The next part of a long page (Home) comes as a continuation of its section list.
    find_all(page, "sectionListContinuation", &mut sections);
    let nodes = sections
        .iter()
        .filter_map(|s| s.get("contents").and_then(Value::as_array))
        .flatten();
    let mut out = Vec::new();
    for node in nodes {
        let (title, contents) = if let Some(s) = node.get("musicCarouselShelfRenderer") {
            (
                text(s.pointer("/header/musicCarouselShelfBasicHeaderRenderer/title")),
                s.get("contents"),
            )
        } else if let Some(s) = node.get("musicShelfRenderer") {
            (text(s.get("title")), s.get("contents"))
        } else if let Some(s) = node.get("gridRenderer") {
            (
                text(s.pointer("/header/gridHeaderRenderer/title")),
                s.get("items"),
            )
        } else {
            continue;
        };
        let items: Vec<Item> = contents
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(item)
            .collect();
        if !items.is_empty() {
            out.push(Shelf { title, items });
        }
    }
    out
}

/// The cards and rows of a library page (the account's playlists) or one of its later parts, and the token for the
/// next part: older answers carry `nextContinuationData`, newer ones a `continuationCommand` (Prism's `libraryItems`).
pub(super) fn library_items(answer: &Value) -> (Vec<Item>, Option<String>) {
    let mut found = Vec::new();
    find_all(answer, "musicTwoRowItemRenderer", &mut found);
    let mut items: Vec<Item> = found.into_iter().filter_map(card).collect();
    let mut rows = Vec::new();
    find_all(answer, "musicResponsiveListItemRenderer", &mut rows);
    items.extend(rows.into_iter().filter_map(row));
    let token = find(answer, "nextContinuationData")
        .and_then(|c| c.get("continuation"))
        .or_else(|| find(answer, "continuationCommand").and_then(|c| c.get("token")))
        .and_then(Value::as_str)
        .map(str::to_owned);
    (items, token)
}

/// The signed-in account's name, e-mail (or handle) and picture, from `account/account_menu`.
pub(super) fn account(answer: &Value) -> Option<(String, String, Option<String>)> {
    let h = find(answer, "activeAccountHeaderRenderer")?;
    let name = text(h.get("accountName"));
    let mut email = text(h.get("email"));
    if email.is_empty() {
        email = text(h.get("channelHandle"));
    }
    Some((name, email, thumbnail(h.get("accountPhoto"))))
}

/// A page of shelves (Home, Explore, a mood…), its title, and the token for its next part.
pub(super) fn page(answer: &Value) -> (Page, Option<String>) {
    let title = find(answer, "musicHeaderRenderer")
        .map(|h| text(h.get("title")))
        .unwrap_or_default();
    let more = find(answer, "sectionListRenderer")
        .or_else(|| find(answer, "sectionListContinuation"))
        .and_then(|s| s.pointer("/continuations/0/nextContinuationData/continuation"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    (
        Page {
            title,
            shelves: shelves(answer),
        },
        more,
    )
}

/// An album's or a playlist's page. Album tracks come without artist, album or cover: the page's own fill them in.
pub(super) fn collection(page: &Value, id: &str) -> Option<Collection> {
    let header = find(page, "musicResponsiveHeaderRenderer")
        .or_else(|| find(page, "musicDetailHeaderRenderer"))?;
    let title = text(header.get("title"));
    let by = text(header.get("straplineTextOne"));
    let thumb = thumbnail(header.get("thumbnail"));
    let is_album = id.starts_with("MPRE");
    // The track list: a playlist's own shelf, or an album's first list (not "Other versions" beside it).
    let list = find(page, "musicPlaylistShelfRenderer")
        .or_else(|| find(page, "musicShelfRenderer"))
        .and_then(|s| s.get("contents"))
        .and_then(Value::as_array);
    let list = list.map_or(&[][..], Vec::as_slice);
    let mut songs = tracks(list);
    for s in &mut songs {
        if s.artists.is_empty() {
            s.artists = by.clone();
        }
        if s.album.is_none() && is_album {
            s.album = Some(title.clone());
        }
        if s.thumbnail.is_none() {
            s.thumbnail = thumb.clone();
        }
    }
    Some(Collection {
        id: id.to_owned(),
        title,
        by,
        subtitle: text(header.get("subtitle")),
        length: text(header.get("secondSubtitle")),
        thumbnail: thumb,
        songs,
        more: list_token(list),
    })
}

/// The songs among a list's rows.
fn tracks(list: &[Value]) -> Vec<Song> {
    list.iter()
        .filter_map(|w| w.get("musicResponsiveListItemRenderer"))
        .filter_map(row)
        .filter_map(|i| match i {
            Item::Song(s) => Some(s),
            _ => None,
        })
        .collect()
}

/// The token a long list ends with, to ask for its next rows.
fn list_token(list: &[Value]) -> Option<String> {
    list.last()?
        .pointer("/continuationItemRenderer/continuationEndpoint/continuationCommand/token")?
        .as_str()
        .map(str::to_owned)
}

/// The next rows of a long playlist, and the token for the rows after them.
pub(super) fn more_tracks(answer: &Value) -> (Vec<Song>, Option<String>) {
    let rows: Vec<Value> = answer
        .get("onResponseReceivedActions")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|a| a.pointer("/appendContinuationItemsAction/continuationItems"))
        .filter_map(Value::as_array)
        .flatten()
        .cloned()
        .collect();
    (tracks(&rows), list_token(&rows))
}

/// One song in a play queue (`playlistPanelVideoRenderer`), as the radio answers list them.
fn panel_song(r: &Value) -> Option<Song> {
    let id = r.get("videoId").and_then(Value::as_str)?;
    let title = text(r.get("title"));
    if title.is_empty() {
        return None;
    }
    let byline = r.get("longBylineText");
    let artists: Vec<&str> = runs(byline)
        .iter()
        .filter(|r| {
            matches!(
                page_type(r.get("navigationEndpoint")),
                Some(ARTIST | CHANNEL)
            )
        })
        .filter_map(|r| r.get("text").and_then(Value::as_str))
        .collect();
    let artists = if artists.is_empty() {
        artist_in(&text(byline))
    } else {
        artists.join(", ")
    };
    Some(Song {
        id: id.to_owned(),
        title,
        artists,
        album: album_in(runs(byline)),
        duration_secs: parse_clock(&text(r.get("lengthText"))),
        thumbnail: thumbnail(r.get("thumbnail")),
    })
}

/// The songs of a `get_queue` answer, in its order.
pub(super) fn queue_songs(answer: &Value) -> Vec<Song> {
    answer
        .get("queueDatas")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|q| {
            let c = q.get("content")?;
            c.get("playlistPanelVideoRenderer").or_else(|| {
                c.pointer(
                    "/playlistPanelVideoWrapperRenderer/primaryRenderer/playlistPanelVideoRenderer",
                )
            })
        })
        .filter_map(panel_song)
        .collect()
}

/// The songs of a radio (or its next part), and the token for more. `None` when the answer holds no queue at all.
pub(super) fn radio(answer: &Value) -> Option<Radio> {
    let panel = find(answer, "playlistPanelRenderer")
        .or_else(|| find(answer, "playlistPanelContinuation"))?;
    let mut seen = HashSet::new();
    let songs = panel
        .get("contents")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|item| {
            item.get("playlistPanelVideoRenderer").or_else(|| {
                item.pointer(
                    "/playlistPanelVideoWrapperRenderer/primaryRenderer/playlistPanelVideoRenderer",
                )
            })
        })
        .filter_map(panel_song)
        .filter(|s| seen.insert(s.id.clone()))
        .collect();
    let more = ["nextRadioContinuationData", "nextContinuationData"]
        .iter()
        .find_map(|k| find(panel, k))
        .and_then(|c| c.get("continuation"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    Some(Radio { songs, more })
}

/// The token a single song's page gives to load its queue with (since late 2026, as Prism found).
pub(super) fn reload_token(answer: &Value) -> Option<String> {
    find(answer, "reloadContinuationData")?
        .get("continuation")?
        .as_str()
        .map(str::to_owned)
}

/// An artist's page: name, picture, about, and their shelves.
pub(super) fn artist(page: &Value, id: &str) -> Option<Artist> {
    let header = find(page, "musicImmersiveHeaderRenderer")
        .or_else(|| find(page, "musicVisualHeaderRenderer"))
        .or_else(|| find(page, "musicResponsiveHeaderRenderer"))?;
    let about = find(page, "musicDescriptionShelfRenderer")
        .map(|a| text(a.get("description")))
        .filter(|d| !d.is_empty());
    Some(Artist {
        id: id.to_owned(),
        name: text(header.get("title")),
        description: about.unwrap_or_else(|| text(header.get("description"))),
        audience: text(header.get("monthlyListenerCount")),
        thumbnail: thumbnail(header.get("thumbnail"))
            .or_else(|| thumbnail(header.get("foregroundThumbnail"))),
        shelves: shelves(page),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn run(text: &str) -> Value {
        json!({ "text": text })
    }

    fn linked(text: &str, page: &str, id: &str) -> Value {
        json!({ "text": text, "navigationEndpoint": { "browseEndpoint": {
            "browseId": id,
            "browseEndpointContextSupportedConfigs": { "browseEndpointContextMusicConfig": { "pageType": page } } } } })
    }

    fn columns(cols: Vec<Vec<Value>>) -> Value {
        Value::Array(
            cols.into_iter()
                .map(|r| json!({ "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": r } } }))
                .collect(),
        )
    }

    fn song_row(id: &str, title: &str, byline: Vec<Value>) -> Value {
        json!({ "musicResponsiveListItemRenderer": {
            "playlistItemData": { "videoId": id },
            "thumbnail": { "musicThumbnailRenderer": { "thumbnail": { "thumbnails": [
                { "url": "small", "width": 60 }, { "url": "big", "width": 120 } ] } } },
            "flexColumns": columns(vec![vec![run(title)], byline]),
        } })
    }

    fn link_row(id: &str, page: &str, title: &str, sub: &str) -> Value {
        json!({ "musicResponsiveListItemRenderer": {
            "navigationEndpoint": linked("", page, id)["navigationEndpoint"].clone(),
            "flexColumns": columns(vec![vec![run(title)], vec![run(sub)]]),
        } })
    }

    fn answer(rows: Vec<Value>) -> Value {
        json!({ "contents": { "tabbedSearchResultsRenderer": { "tabs": [ { "tabRenderer": { "content": {
            "sectionListRenderer": { "contents": [ { "musicShelfRenderer": { "contents": rows } } ] } } } } ] } } })
    }

    fn songs(items: Vec<Item>) -> Vec<Song> {
        items
            .into_iter()
            .filter_map(|i| match i {
                Item::Song(s) => Some(s),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn reads_song_rows_and_skips_the_ones_it_cant() {
        let a = answer(vec![
            song_row(
                "a1",
                "Yellow",
                vec![
                    run("Coldplay"),
                    run(" • "),
                    linked("Parachutes", ALBUM, "MPRE1"),
                    run(" • "),
                    run("4:27"),
                ],
            ),
            song_row(
                "a2",
                "Single",
                vec![run("Someone"), run(" • "), run("3:05")],
            ),
            // Four fields (what broke ytmapi-rs): artist, an extra, album, length.
            song_row(
                "a3",
                "Jalebi Baby",
                vec![
                    run("Tesher"),
                    run(" • "),
                    run("1.2B plays"),
                    run(" • "),
                    linked("Jalebi Baby", ALBUM, "MPRE2"),
                    run(" • "),
                    run("3:00"),
                ],
            ),
            // A video: "artist • views • length".
            song_row(
                "v1",
                "Fix You (Live)",
                vec![run("Coldplay • 70M views • 5:08")],
            ),
            // Unreadable: no columns. Skipped; the others still come back.
            json!({ "musicResponsiveListItemRenderer": { "playlistItemData": { "videoId": "bad" } } }),
            // A repeat.
            song_row(
                "a2",
                "Single",
                vec![run("Someone"), run(" • "), run("3:05")],
            ),
        ]);
        let s = songs(search_results(&a));
        assert_eq!(s.len(), 4);
        assert_eq!(s[0].artists, "Coldplay");
        assert_eq!(s[0].album.as_deref(), Some("Parachutes"));
        assert_eq!(s[0].duration_secs, Some(267));
        assert_eq!(s[0].thumbnail.as_deref(), Some("big"));
        assert_eq!(s[1].album, None);
        assert_eq!(s[2].artists, "Tesher");
        assert_eq!(s[2].album.as_deref(), Some("Jalebi Baby"));
        assert_eq!(s[2].duration_secs, Some(180));
        assert_eq!(s[3].artists, "Coldplay");
        assert_eq!(s[3].duration_secs, Some(308));
    }

    #[test]
    fn reads_album_artist_and_playlist_results() {
        let a = answer(vec![
            link_row("MPREb_1", ALBUM, "2000 Miles", "Single • Coldplay • 2003"),
            link_row("UC1", ARTIST, "Coldplay", "Artist • 495M monthly audience"),
            link_row(
                "VLRD1",
                PLAYLIST,
                "Presenting Coldplay",
                "YouTube Music • 45 songs",
            ),
        ]);
        let items = search_results(&a);
        assert!(
            matches!(&items[0], Item::Album(c) if c.id == "MPREb_1" && c.subtitle == "Single • Coldplay • 2003")
        );
        assert!(matches!(&items[1], Item::Artist(c) if c.title == "Coldplay"));
        assert!(matches!(&items[2], Item::Playlist(c) if c.id == "VLRD1"));
    }

    #[test]
    fn album_tracks_take_the_pages_artist_and_cover() {
        let track = json!({ "musicResponsiveListItemRenderer": {
            "playlistItemData": { "videoId": "t1" },
            "flexColumns": columns(vec![vec![run("2000 Miles")], vec![], vec![run("582K plays")]]),
            "fixedColumns": [ { "musicResponsiveListItemFixedColumnRenderer": { "text": { "runs": [ run("3:16") ] } } } ],
        } });
        let page = json!({ "contents": { "twoColumnBrowseResultsRenderer": {
            "tabs": [ { "tabRenderer": { "content": { "sectionListRenderer": { "contents": [ { "musicResponsiveHeaderRenderer": {
                "title": { "runs": [ run("2000 Miles") ] },
                "straplineTextOne": { "runs": [ run("Coldplay") ] },
                "subtitle": { "runs": [ run("Single • 2003") ] },
                "secondSubtitle": { "runs": [ run("1 song • 3 minutes, 16 seconds") ] },
                "thumbnail": { "musicThumbnailRenderer": { "thumbnail": { "thumbnails": [ { "url": "cover", "width": 544 } ] } } },
            } } ] } } } } ],
            "secondaryContents": { "sectionListRenderer": { "contents": [ { "musicShelfRenderer": { "contents": [ track ] } } ] } },
        } } });
        let c = collection(&page, "MPREb_1").expect("page");
        assert_eq!(c.more, None);
        assert_eq!(c.title, "2000 Miles");
        assert_eq!(c.by, "Coldplay");
        assert_eq!(c.length, "1 song • 3 minutes, 16 seconds");
        assert_eq!(c.songs.len(), 1);
        let t = &c.songs[0];
        assert_eq!(
            (t.artists.as_str(), t.album.as_deref(), t.duration_secs),
            ("Coldplay", Some("2000 Miles"), Some(196))
        );
        assert_eq!(t.thumbnail.as_deref(), Some("cover"));
    }

    #[test]
    fn reads_the_rest_of_a_long_playlist() {
        let answer = json!({ "onResponseReceivedActions": [ { "appendContinuationItemsAction": { "continuationItems": [
            song_row("p1", "One", vec![run("Someone • 3:00")]),
            song_row("p2", "Two", vec![run("Someone • 3:00")]),
            { "continuationItemRenderer": { "continuationEndpoint": { "continuationCommand": { "token": "NEXT" } } } },
        ] } } ] });
        let (songs, more) = more_tracks(&answer);
        assert_eq!(songs.len(), 2);
        assert_eq!(more.as_deref(), Some("NEXT"));
    }

    #[test]
    fn reads_pages_with_grids_links_and_more() {
        let mood = json!({ "musicNavigationButtonRenderer": {
            "buttonText": { "runs": [ run("Chill") ] },
            "clickCommand": { "browseEndpoint": { "browseId": "FEmusic_moods_and_genres_category", "params": "P1" } },
        } });
        let answer = json!({
            "header": { "musicHeaderRenderer": { "title": { "runs": [ run("Moods & genres") ] } } },
            "contents": { "sectionListRenderer": {
                "contents": [
                    { "gridRenderer": {
                        "header": { "gridHeaderRenderer": { "title": { "runs": [ run("Moods & moments") ] } } },
                        "items": [ mood, { "musicNavigationButtonRenderer": { "buttonText": { "runs": [ run("Broken") ] } } } ] } },
                    { "musicTastebuilderShelfRenderer": {} },
                ],
                "continuations": [ { "nextContinuationData": { "continuation": "NEXT" } } ],
            } },
        });
        let (p, more) = page(&answer);
        assert_eq!(p.title, "Moods & genres");
        assert_eq!(p.shelves.len(), 1);
        assert_eq!(p.shelves[0].title, "Moods & moments");
        assert!(
            matches!(&p.shelves[0].items[..], [Item::Link(l)] if l.title == "Chill" && l.params.as_deref() == Some("P1"))
        );
        assert_eq!(more.as_deref(), Some("NEXT"));
        // The next part of Home.
        let next = json!({ "continuationContents": { "sectionListContinuation": { "contents": [
            { "musicCarouselShelfRenderer": {
                "header": { "musicCarouselShelfBasicHeaderRenderer": { "title": { "runs": [ run("Mixed for you") ] } } },
                "contents": [ { "musicTwoRowItemRenderer": {
                    "title": { "runs": [ run("Chill Mix") ] },
                    "navigationEndpoint": linked("", PLAYLIST, "VLRD1")["navigationEndpoint"].clone() } } ] } } ] } } });
        let (p2, more2) = page(&next);
        assert_eq!(p2.shelves[0].title, "Mixed for you");
        assert_eq!(more2, None);
    }

    #[test]
    fn reads_a_radio_and_its_token() {
        let song = |id: &str, title: &str| {
            json!({ "playlistPanelVideoRenderer": {
                "videoId": id,
                "title": { "runs": [ run(title) ] },
                "longBylineText": { "runs": [
                    linked("Coldplay", ARTIST, "UC1"), run(" • "), linked("Parachutes", ALBUM, "MPRE1"), run(" • "), run("2000") ] },
                "lengthText": { "runs": [ run("4:27") ] },
            } })
        };
        let answer = json!({ "contents": { "playlistPanelRenderer": {
            "contents": [
                song("a", "Yellow"),
                { "playlistPanelVideoWrapperRenderer": { "primaryRenderer": song("b", "Trouble") } },
                { "automixPreviewVideoRenderer": {} },
                song("a", "Yellow"),
            ],
            "continuations": [ { "nextRadioContinuationData": { "continuation": "MORE" } } ],
        } } });
        let r = radio(&answer).expect("radio");
        assert_eq!(r.songs.len(), 2);
        assert_eq!(r.songs[0].artists, "Coldplay");
        assert_eq!(r.songs[0].album.as_deref(), Some("Parachutes"));
        assert_eq!(r.songs[0].duration_secs, Some(267));
        assert_eq!(r.songs[1].id, "b");
        assert_eq!(r.more.as_deref(), Some("MORE"));
        assert!(radio(&json!({ "reloadContinuationData": { "continuation": "R" } })).is_none());
        assert_eq!(
            reload_token(&json!({ "x": { "reloadContinuationData": { "continuation": "R" } } }))
                .as_deref(),
            Some("R")
        );
    }

    #[test]
    fn artist_page_has_its_shelves() {
        let album = json!({ "musicTwoRowItemRenderer": {
            "title": { "runs": [ run("Moon Music") ] },
            "subtitle": { "runs": [ run("2024") ] },
            "navigationEndpoint": linked("", ALBUM, "MPRE9")["navigationEndpoint"].clone(),
        } });
        let video = json!({ "musicTwoRowItemRenderer": {
            "title": { "runs": [ run("The Scientist") ] },
            "subtitle": { "runs": [ run("Coldplay • 1.3B views") ] },
            "navigationEndpoint": { "watchEndpoint": { "videoId": "RB-RcX5DS5A" } },
        } });
        let page = json!({
            "header": { "musicImmersiveHeaderRenderer": {
                "title": { "runs": [ run("Coldplay") ] },
                "monthlyListenerCount": { "runs": [ run("495M monthly audience") ] },
            } },
            "contents": { "singleColumnBrowseResultsRenderer": { "tabs": [ { "tabRenderer": { "content": {
                "sectionListRenderer": { "contents": [
                    { "musicShelfRenderer": { "title": { "runs": [ run("Top songs") ] },
                        "contents": [ song_row("s1", "Yellow", vec![run("Coldplay • 1B plays")]) ] } },
                    { "musicCarouselShelfRenderer": {
                        "header": { "musicCarouselShelfBasicHeaderRenderer": { "title": { "runs": [ run("Albums") ] } } },
                        "contents": [ album ] } },
                    { "musicCarouselShelfRenderer": {
                        "header": { "musicCarouselShelfBasicHeaderRenderer": { "title": { "runs": [ run("Videos") ] } } },
                        "contents": [ video ] } },
                    { "musicDescriptionShelfRenderer": { "description": { "runs": [ run("A British band.") ] } } },
                ] } } } } ] } },
        });
        let a = artist(&page, "UC1").expect("page");
        assert_eq!(a.name, "Coldplay");
        assert_eq!(a.description, "A British band.");
        assert_eq!(a.audience, "495M monthly audience");
        let titles: Vec<&str> = a.shelves.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(titles, ["Top songs", "Albums", "Videos"]);
        assert!(matches!(&a.shelves[2].items[0], Item::Song(s) if s.artists == "Coldplay"));
    }
}

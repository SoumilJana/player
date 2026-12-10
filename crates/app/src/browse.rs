//! Browsing (Phase 3b.1): search tabs, album, playlist and artist pages, and going back.
//!
//! A page is fetched on a short-lived thread and shown as one flat list: shelf headings, songs and cards. Opening a
//! card pushes the page shown onto a history, so Back returns to it (or to the search results).

use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use mote_core::music::{Card, Item, SearchKind, Song, SourceError};
use slint::Model;

use crate::{App, CardRow, DetailRow, library, row, with_app};

/// The page number of the album, playlist and artist page in the window.
pub const PAGE: i32 = 5;

/// Bumped for each page asked for, so one that arrives late is dropped.
static OPENING: AtomicU64 = AtomicU64::new(0);

/// A page that can be opened again from the history.
#[derive(Clone)]
pub enum View {
    Collection(String),
    Artist(String),
    /// A page of shelves: Home, Explore, a mood or genre… The title shows until the page brings its own.
    Shelves {
        id: String,
        params: Option<String>,
        title: String,
    },
}

/// Home, as the service names it.
pub const HOME: &str = "FEmusic_home";
/// Explore: new releases, charts, moods and genres.
pub const EXPLORE: &str = "FEmusic_explore";

/// One line of the page shown.
pub enum Entry {
    Heading(String),
    /// A song, and which shelf it's on (playing it plays its shelf).
    Song(Song, usize),
    Card(Item),
}

/// The search tab picked in the window.
pub fn kind(tab: i32) -> SearchKind {
    match tab {
        1 => SearchKind::Videos,
        2 => SearchKind::Albums,
        3 => SearchKind::Artists,
        4 => SearchKind::Playlists,
        _ => SearchKind::Songs,
    }
}

fn label(item: &Item) -> &'static str {
    match item {
        Item::Song(_) => "Song",
        Item::Album(_) => "Album",
        Item::Artist(_) => "Artist",
        Item::Playlist(_) => "Playlist",
        Item::Link(_) => "",
    }
}

fn card_of(item: &Item) -> Option<&Card> {
    match item {
        Item::Album(c) | Item::Artist(c) | Item::Playlist(c) => Some(c),
        Item::Song(_) | Item::Link(_) => None,
    }
}

pub fn card_row(item: &Item) -> CardRow {
    if let Item::Link(l) = item {
        return CardRow {
            title: l.title.as_str().into(),
            subtitle: "".into(),
            label: "".into(),
        };
    }
    let c = card_of(item);
    CardRow {
        title: c.map(|c| c.title.as_str()).unwrap_or_default().into(),
        subtitle: c.map(|c| c.subtitle.as_str()).unwrap_or_default().into(),
        label: label(item).into(),
    }
}

pub fn wire(app: &Rc<App>) {
    app.window
        .set_cards(slint::ModelRc::from(Rc::clone(&app.cards_model)));
    app.window
        .set_detail_rows(slint::ModelRc::from(Rc::clone(&app.detail_model)));
    let w = &app.window;
    w.on_open_card(|i| {
        with_app(|app| {
            let item = app.cards.borrow().get(i as usize).cloned();
            if let Some(item) = item {
                // From the search results: the history starts afresh.
                app.history.borrow_mut().clear();
                open_item(app, &item);
            }
        })
    });
    w.on_detail_open(|i| {
        with_app(|app| {
            let item = match app.detail.borrow().get(i as usize) {
                Some(Entry::Card(item)) => Some(item.clone()),
                _ => None,
            };
            if let Some(item) = item {
                if let Some(v) = app.view.borrow().clone() {
                    app.history.borrow_mut().push(v);
                }
                open_item(app, &item);
            }
        })
    });
    w.on_open_home(|| with_app(|app| open_top(app, HOME, "Home")));
    w.on_open_explore(|| with_app(|app| open_top(app, EXPLORE, "Explore")));
    w.on_go_back(|| {
        with_app(|app| {
            let back = app.history.borrow_mut().pop();
            match back {
                Some(v) => open(app, v),
                None => {
                    OPENING.fetch_add(1, Ordering::Relaxed);
                    *app.view.borrow_mut() = None;
                    app.window.set_page(0);
                }
            }
        })
    });
    w.on_detail_play_row(|i| {
        with_app(|app| {
            if let Some((songs, start)) = shelf_of(app, i as usize) {
                app.session.play(songs, start);
            }
        })
    });
    w.on_detail_next(|i| with_song(i, |app, s| app.session.add_next(s)));
    w.on_detail_last(|i| with_song(i, |app, s| app.session.add_last(s)));
    w.on_detail_like(|i| with_song(i, |app, s| library::toggle_like(app, &s)));
    w.on_detail_to_playlist(|i| with_song(i, |app, s| library::ask_playlist(app, vec![s])));
    w.on_detail_radio(|i| with_song(i, start_radio));
    w.on_radio_result(|i| {
        with_app(|app| {
            let song = app.results.borrow().get(i as usize).cloned();
            if let Some(song) = song {
                start_radio(app, song);
            }
        })
    });
    w.on_radio_now(|| {
        with_app(|app| {
            if let Some(song) = app.session.status().song {
                start_radio(app, song);
            }
        })
    });
    w.on_detail_play(|shuffled| {
        with_app(|app| {
            let songs: Vec<Song> = app
                .detail
                .borrow()
                .iter()
                .filter_map(|e| match e {
                    Entry::Song(s, _) => Some(s.clone()),
                    _ => None,
                })
                .collect();
            if songs.is_empty() {
                return;
            }
            if shuffled != app.session.status().shuffle {
                app.session.toggle_shuffle();
            }
            app.session.play(songs, 0);
        })
    });
}

fn with_song(i: i32, f: impl FnOnce(&Rc<App>, Song)) {
    with_app(|app| {
        let song = match app.detail.borrow().get(i as usize) {
            Some(Entry::Song(s, _)) => Some(s.clone()),
            _ => None,
        };
        if let Some(song) = song {
            f(app, song);
        }
    });
}

/// The songs on the same shelf as line `i`, and where line `i` is among them.
fn shelf_of(app: &App, i: usize) -> Option<(Vec<Song>, usize)> {
    let detail = app.detail.borrow();
    let Some(Entry::Song(_, shelf)) = detail.get(i) else {
        return None;
    };
    let mut songs = Vec::new();
    let mut start = 0;
    for (j, e) in detail.iter().enumerate() {
        if let Entry::Song(s, sh) = e
            && sh == shelf
        {
            if j == i {
                start = songs.len();
            }
            songs.push(s.clone());
        }
    }
    Some((songs, start))
}

fn open_item(app: &Rc<App>, item: &Item) {
    match item {
        Item::Album(c) | Item::Playlist(c) => open(app, View::Collection(c.id.clone())),
        Item::Artist(c) => open(app, View::Artist(c.id.clone())),
        Item::Link(l) => open(
            app,
            View::Shelves {
                id: l.id.clone(),
                params: l.params.clone(),
                title: l.title.clone(),
            },
        ),
        Item::Song(_) => {}
    }
}

/// Opens Home or Explore from the header: the history starts afresh there.
pub fn open_top(app: &Rc<App>, id: &str, title: &str) {
    app.history.borrow_mut().clear();
    open(
        app,
        View::Shelves {
            id: id.to_owned(),
            params: None,
            title: title.to_owned(),
        },
    );
}

/// Fetches and shows a page.
pub fn open(app: &Rc<App>, view: View) {
    let id = OPENING.fetch_add(1, Ordering::Relaxed) + 1;
    *app.view.borrow_mut() = Some(view.clone());
    let w = &app.window;
    w.set_page(PAGE);
    w.set_detail_loading(true);
    w.set_detail_title(match &view {
        View::Shelves { title, .. } => title.as_str().into(),
        _ => "".into(),
    });
    w.set_detail_top(matches!(&view, View::Shelves { id, .. } if id == HOME || id == EXPLORE));
    w.set_detail_line("Loading…".into());
    w.set_detail_about("".into());
    w.set_detail_playable(false);
    app.detail.borrow_mut().clear();
    app.detail_model.set_vec(Vec::new());
    let source = Arc::clone(&app.source);
    let spawned = std::thread::Builder::new()
        .name("page".into())
        .spawn(move || {
            let page = fetch(source.as_ref(), &view);
            let _ = slint::invoke_from_event_loop(move || {
                if OPENING.load(Ordering::Relaxed) == id {
                    with_app(|app| show(app, page));
                }
            });
        });
    if let Err(e) = spawned {
        w.set_detail_line(e.to_string().into());
    }
}

/// A fetched page, ready to show.
struct Page {
    title: String,
    line: String,
    about: String,
    playable: bool,
    entries: Vec<Entry>,
}

fn fetch(source: &dyn mote_core::music::MusicSource, view: &View) -> Result<Page, SourceError> {
    match view {
        View::Collection(id) => {
            let c = source.collection(id)?;
            let line = [c.by.as_str(), c.subtitle.as_str(), c.length.as_str()]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" · ");
            Ok(Page {
                title: c.title,
                line,
                about: String::new(),
                playable: !c.songs.is_empty(),
                entries: c.songs.into_iter().map(|s| Entry::Song(s, 0)).collect(),
            })
        }
        View::Artist(id) => {
            let a = source.artist(id)?;
            Ok(Page {
                title: a.name,
                line: a.audience,
                about: a.description,
                playable: false,
                entries: entries_of(a.shelves),
            })
        }
        View::Shelves { id, params, title } => {
            let p = source.page(id, params.as_deref())?;
            Ok(Page {
                title: if p.title.is_empty() {
                    title.clone()
                } else {
                    p.title
                },
                line: String::new(),
                about: String::new(),
                playable: false,
                entries: entries_of(p.shelves),
            })
        }
    }
}

/// Shelves as one list: a heading (when the shelf has a title), then its songs and cards.
fn entries_of(shelves: Vec<mote_core::music::Shelf>) -> Vec<Entry> {
    let mut entries = Vec::new();
    for (n, shelf) in shelves.into_iter().enumerate() {
        if !shelf.title.is_empty() {
            entries.push(Entry::Heading(shelf.title));
        }
        for item in shelf.items {
            entries.push(match item {
                Item::Song(s) => Entry::Song(s, n),
                other => Entry::Card(other),
            });
        }
    }
    entries
}

fn show(app: &Rc<App>, page: Result<Page, SourceError>) {
    let w = &app.window;
    w.set_detail_loading(false);
    let page = match page {
        Ok(p) => p,
        Err(e) => {
            w.set_detail_line(format!("This page couldn't be loaded: {e}").into());
            return;
        }
    };
    w.set_detail_title(page.title.into());
    w.set_detail_line(page.line.into());
    w.set_detail_about(page.about.into());
    w.set_detail_playable(page.playable);
    let rows: Vec<DetailRow> = page.entries.iter().map(|e| detail_row(app, e)).collect();
    app.detail_model.set_vec(rows);
    *app.detail.borrow_mut() = page.entries;
}

fn detail_row(app: &App, e: &Entry) -> DetailRow {
    match e {
        Entry::Heading(title) => DetailRow {
            title: title.as_str().into(),
            ..DetailRow::default()
        },
        Entry::Song(s, _) => {
            let r = row(s, false, library::is_liked(app, &s.id));
            DetailRow {
                kind: 1,
                title: r.title,
                subtitle: r.subtitle,
                duration: r.duration,
                label: "".into(),
                liked: r.liked,
            }
        }
        Entry::Card(item) => {
            let c = card_row(item);
            DetailRow {
                kind: 2,
                title: c.title,
                subtitle: c.subtitle,
                duration: "".into(),
                label: c.label,
                liked: false,
            }
        }
    }
}

/// Puts the hearts right on the page shown.
pub fn fix_likes(app: &App) {
    let liked = app.liked.borrow();
    for (i, e) in app.detail.borrow().iter().enumerate() {
        if let Entry::Song(s, _) = e
            && let Some(mut r) = app.detail_model.row_data(i)
        {
            let l = liked.contains(&s.id);
            if r.liked != l {
                r.liked = l;
                app.detail_model.set_row_data(i, r);
            }
        }
    }
}

/// Plays `song` at once, then queues songs like it (its radio) after it when they arrive.
pub fn start_radio(app: &Rc<App>, song: Song) {
    let seed = song.id.clone();
    let playing = app.session.status().song.is_some_and(|s| s.id == seed);
    if playing {
        // Already playing: keep it going and replace only what follows.
        app.session.clear_queue();
    } else {
        app.session.play(vec![song], 0);
    }
    let source = Arc::clone(&app.source);
    let spawned = std::thread::Builder::new()
        .name("radio".into())
        .spawn(move || {
            let found = source.radio(&seed, None);
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| {
                    // Only if the listener is still on that song (they may have moved on meanwhile).
                    if app.session.status().song.is_none_or(|s| s.id != seed) {
                        return;
                    }
                    match found {
                        Ok(radio) => {
                            for s in radio.songs.into_iter().filter(|s| s.id != seed) {
                                app.session.add_last(s);
                            }
                        }
                        Err(e) => app
                            .window
                            .set_results_text(format!("Couldn't start the radio: {e}").into()),
                    }
                })
            });
        });
    if let Err(e) = spawned {
        eprintln!("[radio] {e}");
    }
}

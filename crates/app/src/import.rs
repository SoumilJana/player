//! "Bring your music" (Phase 3d): a pasted playlist link, or export files from another app, are read; the lists
//! wanted are chosen; their songs found on YouTube Music; the doubtful ones shown to check; and the lot saved, each
//! list as a playlist in the library, liked songs into Liked songs.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use mote_core::import::links::{self, Link, Playlist};
use mote_core::import::matcher::{Status, Track};
use mote_core::import::{Outcome, files, find_all};
use mote_core::music::{MusicSource, Song};
use slint::{ModelRc, SharedString, VecModel};

use crate::library::{refresh_likes, show_library, with_library};
use crate::{App, ImportList, ImportRow, clock, with_app};

/// The page's number in the window.
pub const PAGE: i32 = 6;

// What the page shows (`import-state`).
pub const WAITING: i32 = 0;
pub const READING: i32 = 1;
const FINDING: i32 = 2;
const READY: i32 = 3;
const SAVED: i32 = 4;
const CHOOSING: i32 = 5;

/// Bumped for each import, so an older one's answers are dropped.
static RUN: AtomicU64 = AtomicU64::new(0);

/// A list being brought over, without its songs.
struct List {
    title: String,
    from: links::Service,
    liked: bool,
}

/// An import that has been matched: what the listener is checking.
pub struct Import {
    lists: Vec<List>,
    /// For each track, its list.
    list_of: Vec<usize>,
    outcome: Outcome,
    /// For each track, which of its choices goes in (`None`: left out).
    picked: Vec<Option<usize>>,
    /// The rows shown, as indexes into the tracks.
    shown: Vec<usize>,
}

impl Import {
    /// The songs going into list `l`, in its order, each once.
    fn songs_of(&self, l: usize) -> Vec<Song> {
        let mut seen = std::collections::HashSet::new();
        (0..self.outcome.tracks.len())
            .filter(|&i| self.list_of[i] == l)
            .filter_map(|i| {
                let p = self.picked[i]?;
                self.outcome.matches[i].choices.get(p).cloned()
            })
            .filter(|s| seen.insert(s.id.clone()))
            .collect()
    }

    fn all_songs(&self) -> Vec<Song> {
        (0..self.lists.len())
            .flat_map(|l| self.songs_of(l))
            .collect()
    }
}

pub fn wire(app: &Rc<App>) {
    let w = &app.window;
    w.set_import_rows(ModelRc::from(Rc::clone(&app.import_model)));
    w.set_import_lists(ModelRc::from(Rc::clone(&app.import_lists_model)));
    w.on_import_start(|text| with_app(|app| start(app, &text)));
    w.on_import_files(|| {
        // The system's own file picker; it runs its own loop until a choice is made.
        let picked = rfd::FileDialog::new()
            .set_title("Export files from another app")
            .add_filter("Export files", &["zip", "json", "csv", "xml", "txt"])
            .pick_files();
        if let Some(paths) = picked {
            with_app(|app| read_files(app, paths));
        }
    });
    w.on_import_folder(|| {
        let picked = rfd::FileDialog::new()
            .set_title("An unzipped export (Takeout, Spotify data)")
            .pick_folder();
        if let Some(path) = picked {
            with_app(|app| read_files(app, vec![path]));
        }
    });
    w.on_import_toggle(|i| {
        with_app(|app| {
            if let Some(f) = app.import_found.borrow_mut().get_mut(i as usize) {
                f.1 = !f.1;
            }
            show_found(app);
        })
    });
    w.on_import_bring(|| with_app(bring_chosen));
    w.on_import_show(|filter| {
        with_app(|app| {
            app.window.set_import_filter(filter);
            show(app);
        })
    });
    w.on_import_pick(|row, choice| {
        with_app(|app| {
            if let Some(imp) = app.import.borrow_mut().as_mut()
                && let Some(&i) = imp.shown.get(row as usize)
            {
                imp.picked[i] = usize::try_from(choice).ok();
            }
            show(app);
        })
    });
    w.on_import_save(|name| with_app(|app| save(app, &name)));
    w.on_import_play(|| {
        with_app(|app| {
            let songs = app
                .import
                .borrow()
                .as_ref()
                .map(Import::all_songs)
                .unwrap_or_default();
            if !songs.is_empty() {
                app.session.play(songs, 0);
            }
        })
    });
}

/// `text` holds a link we can read: opens the page and brings it over. Returns whether it did.
pub fn take_link(app: &Rc<App>, text: &str) -> bool {
    if links::recognise(text).is_none() {
        return false;
    }
    app.window.set_page(PAGE);
    app.window.set_import_link(text.trim().into());
    start(app, text);
    true
}

pub fn set_status(app: &App, state: i32, text: impl Into<SharedString>) {
    app.window.set_import_state(state);
    app.window.set_import_status(text.into());
}

/// A new import: whatever the last one was doing is dropped.
pub fn begin(app: &Rc<App>) -> u64 {
    *app.import.borrow_mut() = None;
    app.import_found.borrow_mut().clear();
    app.import_model.set_vec(Vec::new());
    app.import_lists_model.set_vec(Vec::new());
    RUN.fetch_add(1, Ordering::Relaxed) + 1
}

/// Forgets the import in progress (the profile is closing: its lists mustn't go into the next one's library).
pub fn reset(app: &App) {
    RUN.fetch_add(1, Ordering::Relaxed);
    *app.import.borrow_mut() = None;
    app.import_found.borrow_mut().clear();
    app.import_model.set_vec(Vec::new());
    app.import_lists_model.set_vec(Vec::new());
    set_status(app, WAITING, "");
}

/// On another thread: updates go back to the window only while this is still the latest import.
pub fn on_ui(run: u64, f: impl FnOnce(&Rc<App>) + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || {
        if RUN.load(Ordering::Relaxed) == run {
            with_app(f);
        }
    });
}

pub fn spawn(app: &Rc<App>, f: impl FnOnce() + Send + 'static) {
    if let Err(e) = std::thread::Builder::new().name("import".into()).spawn(f) {
        set_status(app, WAITING, e.to_string());
    }
}

/// Reads the link, then finds its songs.
fn start(app: &Rc<App>, text: &str) {
    let Some(link) = links::recognise(text) else {
        set_status(
            app,
            WAITING,
            "That isn't a link Mote can read. Paste a playlist or album link from YouTube Music, Spotify or Apple Music.",
        );
        return;
    };
    let run = begin(app);
    set_status(
        app,
        READING,
        format!("Reading the {} link…", link.service().name()),
    );
    let source = Arc::clone(&app.source);
    spawn(app, move || read_link(run, &link, source));
}

fn read_link(run: u64, link: &Link, source: Arc<dyn MusicSource>) {
    match links::read(link, source.as_ref()) {
        Ok(p) => find(run, vec![p], source),
        Err(e) => {
            let text = format!("Couldn't read it: {e}");
            on_ui(run, move |app| set_status(app, WAITING, text));
        }
    }
}

/// Reads export files (a zip can be large: off the UI thread), then offers their lists to choose from.
fn read_files(app: &Rc<App>, paths: Vec<PathBuf>) {
    let run = begin(app);
    set_status(app, READING, "Reading the files…");
    spawn(app, move || {
        let found = files::read_paths(&paths);
        on_ui(run, move |app| {
            let note = (!found.skipped.is_empty())
                .then(|| format!(" Passed over: {}.", shorten(&found.skipped)));
            offer(
                app,
                found.playlists,
                note,
                "No playlists or liked songs were found in that. Mote reads Spotify's data download, Google Takeout's YouTube Music playlists, Apple Music's Library.xml or an exported playlist, and CSV files with title and artist columns.",
            );
        });
    });
}

/// The signed-in account's liked songs and library playlists, offered like a download's lists. Their songs are known
/// by id, so nothing needs searching.
pub fn bring_account(app: &Rc<App>) {
    app.window.set_page(PAGE);
    let run = begin(app);
    set_status(app, READING, "Reading your YouTube Music library…");
    let source = Arc::clone(&app.source);
    spawn(app, move || {
        let tracks = |songs: Vec<Song>| -> Vec<Track> {
            songs
                .into_iter()
                .map(|s| Track {
                    title: s.title,
                    artist: s.artists,
                    album: s.album,
                    duration_secs: s.duration_secs,
                    youtube_id: Some(s.id),
                    thumbnail: s.thumbnail,
                })
                .collect()
        };
        let list = |title: String, songs: Vec<Song>, liked: bool| Playlist {
            from: links::Service::YouTubeMusic,
            title,
            by: String::new(),
            tracks: tracks(songs),
            listed_of: None,
            cut_short: false,
            liked,
        };
        let mut lists = Vec::new();
        let mut failed = Vec::new();
        match source.liked_songs() {
            Ok(c) => lists.push(list("Liked music".into(), c.songs, true)),
            Err(e) => failed.push(format!("Liked music ({e})")),
        }
        let cards = match source.library_playlists() {
            Ok(cards) => cards,
            Err(e) => {
                failed.push(format!("your playlists ({e})"));
                Vec::new()
            }
        };
        let total = cards.len();
        for (n, card) in cards.into_iter().enumerate() {
            on_ui(run, move |app| {
                app.window.set_import_status(
                    format!(
                        "Reading your YouTube Music library: playlist {} of {total}…",
                        n + 1
                    )
                    .into(),
                );
            });
            match source.collection(&card.id) {
                Ok(c) => lists.push(list(card.title, c.songs, false)),
                Err(_) => failed.push(card.title),
            }
        }
        on_ui(run, move |app| {
            let note =
                (!failed.is_empty()).then(|| format!(" Couldn't read: {}.", shorten(&failed)));
            offer(
                app,
                lists,
                note,
                "Nothing was found in your YouTube Music library.",
            );
        });
    });
}

/// Lists found (in files or the account) to choose from; `note` is added to the line above them.
pub fn offer(app: &Rc<App>, mut found: Vec<Playlist>, note: Option<String>, none: &str) {
    found.retain(|p| !p.tracks.is_empty());
    if found.is_empty() {
        set_status(app, WAITING, format!("{none}{}", note.unwrap_or_default()));
        return;
    }
    let lists = found.len();
    let songs: usize = found.iter().map(|p| p.tracks.len()).sum();
    let text = format!(
        "Found {lists} list{} with {songs} songs. Untick any you don't want, then bring them over.{}",
        if lists == 1 { "" } else { "s" },
        note.unwrap_or_default()
    );
    *app.import_found.borrow_mut() = found.into_iter().map(|p| (p, true)).collect();
    set_status(app, CHOOSING, text);
    show_found(app);
}

/// A few names, then how many more.
pub fn shorten(names: &[String]) -> String {
    let mut s = names.iter().take(4).cloned().collect::<Vec<_>>().join(", ");
    if names.len() > 4 {
        s.push_str(&format!(" and {} more", names.len() - 4));
    }
    s
}

fn show_found(app: &Rc<App>) {
    let found = app.import_found.borrow();
    let rows: Vec<ImportList> = found
        .iter()
        .map(|(p, chosen)| ImportList {
            name: p.title.as_str().into(),
            detail: format!(
                "{} songs · {}{}",
                p.tracks.len(),
                p.from.name(),
                if p.liked { " · into Liked songs" } else { "" }
            )
            .into(),
            chosen: *chosen,
        })
        .collect();
    let chosen = found.iter().filter(|(_, c)| *c).count();
    drop(found);
    app.import_lists_model.set_vec(rows);
    app.window.set_import_going(chosen as i32);
}

fn bring_chosen(app: &Rc<App>) {
    let chosen: Vec<Playlist> = app
        .import_found
        .borrow()
        .iter()
        .filter(|(_, c)| *c)
        .map(|(p, _)| p.clone())
        .collect();
    if chosen.is_empty() {
        return;
    }
    let run = RUN.fetch_add(1, Ordering::Relaxed) + 1;
    app.import_lists_model.set_vec(Vec::new());
    set_status(app, FINDING, "Finding songs on YouTube Music…");
    let source = Arc::clone(&app.source);
    spawn(app, move || find(run, chosen, source));
}

/// Finds the songs of `lists` (on the import thread).
fn find(run: u64, mut lists: Vec<Playlist>, source: Arc<dyn MusicSource>) {
    let mut tracks: Vec<Track> = Vec::new();
    let mut list_of = Vec::new();
    for (l, p) in lists.iter_mut().enumerate() {
        list_of.extend(std::iter::repeat_n(l, p.tracks.len()));
        tracks.append(&mut p.tracks);
    }
    let total = tracks.len();
    let what = match lists.as_slice() {
        [one] => format!("“{}”", one.title),
        _ => format!("{} lists", lists.len()),
    };
    on_ui(run, move |app| {
        set_status(
            app,
            FINDING,
            format!("{what}: finding {total} songs on YouTube Music…"),
        );
        app.window.set_import_progress(0.0);
    });
    let outcome = find_all(source.as_ref(), tracks, |done, total| {
        on_ui(run, move |app| {
            app.window
                .set_import_progress(done as f32 / total.max(1) as f32);
            app.window.set_import_status(
                format!("Finding songs on YouTube Music: {done} of {total}…").into(),
            );
        });
    });
    on_ui(run, move |app| matched(app, lists, list_of, outcome));
}

fn matched(app: &Rc<App>, lists: Vec<Playlist>, list_of: Vec<usize>, outcome: Outcome) {
    let picked = outcome
        .matches
        .iter()
        .map(|m| (m.status != Status::None && !m.choices.is_empty()).then_some(0))
        .collect();
    let (sure, look, none) = (
        outcome.count(Status::Sure),
        outcome.count(Status::Review),
        outcome.count(Status::None),
    );
    let mut text = match lists.as_slice() {
        [one] => format!("“{}” from {}: ", one.title, one.from.name()),
        _ => format!("{} lists: ", lists.len()),
    };
    text.push_str(&format!("{sure} found"));
    if look > 0 {
        text.push_str(&format!(
            ", {look} to check (Mote's best guess is picked: change it or leave it out)"
        ));
    }
    if none > 0 {
        text.push_str(&format!(", {none} not found"));
    }
    text.push('.');
    for p in &lists {
        if let Some(of) = p.listed_of {
            text.push_str(&format!(
                " “{}”'s page listed only part of its {of} songs.",
                p.title
            ));
        }
        if p.cut_short {
            text.push_str(&format!(
                " Spotify shows only the first 100 songs of “{}” without signing in: for the rest, use Spotify's data download (Account privacy → Download your data) and choose its files here.",
                p.title
            ));
        }
    }
    let single = match lists.as_slice() {
        [one] if !one.liked => Some(one.title.clone()),
        _ => None,
    };
    app.window.set_import_single(single.is_some());
    app.window
        .set_import_name(single.unwrap_or_default().as_str().into());
    // The doubtful ones first, if any.
    app.window
        .set_import_filter(if look + none > 0 { 1 } else { 0 });
    set_status(app, READY, text);
    *app.import.borrow_mut() = Some(Import {
        lists: lists
            .into_iter()
            .map(|p| List {
                title: p.title,
                from: p.from,
                liked: p.liked,
            })
            .collect(),
        list_of,
        outcome,
        picked,
        shown: Vec::new(),
    });
    show(app);
}

fn describe(song: &Song) -> String {
    let mut s = format!("{} · {}", song.title, song.artists);
    if let Some(d) = song.duration_secs {
        s.push_str(&format!(" · {}", clock(f64::from(d))));
    }
    s
}

fn track_line(t: &Track, list: Option<&str>) -> String {
    let mut s = t.artist.replace("; ", ", ");
    if let Some(d) = t.duration_secs {
        s.push_str(&format!(" · {}", clock(f64::from(d))));
    }
    if let Some(l) = list {
        s.push_str(&format!(" · in {l}"));
    }
    s
}

/// Lists the rows for the filter chosen: 0 all, 1 to check (needs a look or not found), 2 not found.
fn show(app: &Rc<App>) {
    let filter = app.window.get_import_filter();
    let mut guard = app.import.borrow_mut();
    let Some(imp) = guard.as_mut() else {
        app.import_model.set_vec(Vec::new());
        return;
    };
    imp.shown = (0..imp.outcome.tracks.len())
        .filter(|&i| match filter {
            1 => imp.outcome.matches[i].status != Status::Sure,
            2 => imp.outcome.matches[i].status == Status::None,
            _ => true,
        })
        .collect();
    let several = imp.lists.len() > 1;
    let rows: Vec<ImportRow> = imp
        .shown
        .iter()
        .map(|&i| {
            let t = &imp.outcome.tracks[i];
            let m = &imp.outcome.matches[i];
            let choices: Vec<SharedString> = m.choices.iter().map(|s| describe(s).into()).collect();
            let list = several.then(|| imp.lists[imp.list_of[i]].title.as_str());
            let title = match (&t.youtube_id, t.title.is_empty()) {
                (Some(id), true) => format!("Video {id} (no longer on YouTube)"),
                _ => t.title.clone(),
            };
            ImportRow {
                title: title.into(),
                subtitle: track_line(t, list).into(),
                status: match m.status {
                    Status::Sure => 0,
                    Status::Review => 1,
                    Status::None => 2,
                },
                choices: ModelRc::new(VecModel::from(choices)),
                picked: imp.picked[i].map_or(-1, |p| p as i32),
            }
        })
        .collect();
    let counts = [
        imp.outcome.tracks.len(),
        imp.outcome.matches.len() - imp.outcome.count(Status::Sure),
        imp.outcome.count(Status::None),
    ];
    let going = imp.picked.iter().filter(|p| p.is_some()).count();
    drop(guard);
    app.import_model.set_vec(rows);
    app.window.set_import_counts(ModelRc::new(VecModel::from(
        counts.map(|c| c as i32).to_vec(),
    )));
    app.window.set_import_going(going as i32);
}

fn save(app: &Rc<App>, name: &str) {
    let guard = app.import.borrow();
    let Some(imp) = guard.as_ref() else {
        return;
    };
    let mut playlists = 0;
    let mut liked = 0;
    let mut first_playlist = None;
    for (l, list) in imp.lists.iter().enumerate() {
        let songs = imp.songs_of(l);
        if songs.is_empty() {
            continue;
        }
        if list.liked {
            if with_library(app, |lib| lib.like_many(&songs)).is_some() {
                app.liked
                    .borrow_mut()
                    .extend(songs.iter().map(|s| s.id.clone()));
                liked += songs.len();
            }
            continue;
        }
        let title = if imp.lists.len() == 1 && !name.trim().is_empty() {
            name.trim().to_owned()
        } else {
            list.title.clone()
        };
        let made = with_library(app, |lib| {
            let id = lib.create_playlist(&title)?;
            lib.add_to_playlist(id, &songs)?;
            Ok(id)
        });
        if let Some(id) = made {
            playlists += 1;
            first_playlist.get_or_insert(id);
        }
    }
    // "from Spotify" when every list came from one app.
    let from = match imp.lists.first() {
        Some(f) if imp.lists.iter().all(|l| l.from == f.from) => format!(" from {}", f.from.name()),
        _ => String::new(),
    };
    drop(guard);
    if playlists == 0 && liked == 0 {
        set_status(app, READY, "No songs are picked: nothing to save.");
        return;
    }
    let mut parts = Vec::new();
    if playlists > 0 {
        parts.push(format!(
            "{playlists} playlist{}",
            if playlists == 1 { "" } else { "s" }
        ));
    }
    if liked > 0 {
        parts.push(format!("{liked} songs to Liked songs"));
    }
    set_status(
        app,
        SAVED,
        format!("Saved {}{from} to your library.", parts.join(" and ")),
    );
    refresh_likes(app);
    // Open what was saved in the library: the first playlist, or Liked songs.
    let at = first_playlist.and_then(|id| {
        with_library(app, |lib| lib.playlists())
            .and_then(|ps| ps.iter().position(|p| p.id == id))
            .map(|i| i + 1)
    });
    app.window.set_page(3);
    show_library(app, Some(at.unwrap_or(0)));
}

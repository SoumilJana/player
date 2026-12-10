//! "Bring your music" (Phase 3d): a pasted playlist link is read, its songs found on YouTube Music, the doubtful ones
//! shown to check, and the lot saved as a playlist in the library.

use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use mote_core::import::links::{self, Link, Playlist};
use mote_core::import::matcher::{Status, Track};
use mote_core::import::{Outcome, find_all};
use mote_core::music::Song;
use slint::{ModelRc, SharedString, VecModel};

use crate::library::{show_library, with_library};
use crate::{App, ImportRow, clock, with_app};

/// The page's number in the window.
pub const PAGE: i32 = 6;

/// Bumped for each import, so an older one's answers are dropped.
static RUN: AtomicU64 = AtomicU64::new(0);

/// An import that has been matched: what the listener is checking.
pub struct Import {
    playlist: Playlist,
    outcome: Outcome,
    /// For each track, which of its choices goes in (`None`: left out).
    picked: Vec<Option<usize>>,
    /// The rows shown, as indexes into the tracks.
    shown: Vec<usize>,
}

impl Import {
    fn songs(&self) -> Vec<Song> {
        self.outcome
            .matches
            .iter()
            .zip(&self.picked)
            .filter_map(|(m, p)| p.and_then(|i| m.choices.get(i).cloned()))
            .collect()
    }
}

pub fn wire(app: &Rc<App>) {
    let w = &app.window;
    w.set_import_rows(ModelRc::from(Rc::clone(&app.import_model)));
    w.on_import_start(|text| with_app(|app| start(app, &text)));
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
                .map(Import::songs)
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

fn set_status(app: &App, state: i32, text: impl Into<SharedString>) {
    app.window.set_import_state(state);
    app.window.set_import_status(text.into());
}

/// Reads the link, then finds its songs, on a thread of its own.
fn start(app: &Rc<App>, text: &str) {
    let Some(link) = links::recognise(text) else {
        set_status(
            app,
            0,
            "That isn't a link Mote can read. Paste a playlist or album link from YouTube Music, Spotify or Apple Music.",
        );
        return;
    };
    let run = RUN.fetch_add(1, Ordering::Relaxed) + 1;
    *app.import.borrow_mut() = None;
    app.import_model.set_vec(Vec::new());
    set_status(
        app,
        1,
        format!("Reading the {} link…", link.service().name()),
    );
    let source = Arc::clone(&app.source);
    let spawned = std::thread::Builder::new()
        .name("import".into())
        .spawn(move || bring(run, &link, source));
    if let Err(e) = spawned {
        set_status(app, 0, e.to_string());
    }
}

/// On the import thread: updates go back to the window only while this is still the latest import.
fn on_ui(run: u64, f: impl FnOnce(&Rc<App>) + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || {
        if RUN.load(Ordering::Relaxed) == run {
            with_app(f);
        }
    });
}

fn bring(run: u64, link: &Link, source: Arc<dyn mote_core::music::MusicSource>) {
    let mut playlist = match links::read(link, source.as_ref()) {
        Ok(p) => p,
        Err(e) => {
            let text = format!("Couldn't read it: {e}");
            on_ui(run, move |app| set_status(app, 0, text));
            return;
        }
    };
    let tracks = std::mem::take(&mut playlist.tracks);
    let total = tracks.len();
    let title = playlist.title.clone();
    on_ui(run, move |app| {
        set_status(
            app,
            2,
            format!("“{title}”: finding {total} songs on YouTube Music…"),
        );
        app.window.set_import_progress(0.0);
    });
    let outcome = find_all(source.as_ref(), tracks, |done, total| {
        // A few updates a second at most would be enough, but each is tiny and they stop with the import.
        on_ui(run, move |app| {
            app.window
                .set_import_progress(done as f32 / total.max(1) as f32);
            app.window.set_import_status(
                format!("Finding songs on YouTube Music: {done} of {total}…").into(),
            );
        });
    });
    on_ui(run, move |app| matched(app, playlist, outcome));
}

fn matched(app: &Rc<App>, playlist: Playlist, outcome: Outcome) {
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
    let mut text = format!("“{}” from {}: ", playlist.title, playlist.from.name());
    text.push_str(&format!("{sure} found"));
    if look > 0 {
        text.push_str(&format!(
            ", {look} to check (Mote's best guess is picked: change it or skip it)"
        ));
    }
    if none > 0 {
        text.push_str(&format!(", {none} not found"));
    }
    text.push('.');
    if let Some(of) = playlist.listed_of {
        text.push_str(&format!(
            " The page listed {} of its {of} songs.",
            sure + look + none
        ));
    }
    if playlist.cut_short {
        text.push_str(
            " Spotify shows only the first 100 songs of a playlist without signing in: the rest will come with Spotify's export files.",
        );
    }
    app.window.set_import_name(playlist.title.as_str().into());
    // The doubtful ones first, if any.
    app.window
        .set_import_filter(if look + none > 0 { 1 } else { 0 });
    set_status(app, 3, text);
    *app.import.borrow_mut() = Some(Import {
        playlist,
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

fn track_line(t: &Track) -> String {
    let mut s = t.artist.replace("; ", ", ");
    if let Some(d) = t.duration_secs {
        s.push_str(&format!(" · {}", clock(f64::from(d))));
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
    let rows: Vec<ImportRow> = imp
        .shown
        .iter()
        .map(|&i| {
            let t = &imp.outcome.tracks[i];
            let m = &imp.outcome.matches[i];
            let choices: Vec<SharedString> = m.choices.iter().map(|s| describe(s).into()).collect();
            ImportRow {
                title: t.title.as_str().into(),
                subtitle: track_line(t).into(),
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
    let Some((songs, fallback)) = app
        .import
        .borrow()
        .as_ref()
        .map(|imp| (imp.songs(), imp.playlist.title.clone()))
    else {
        return;
    };
    if songs.is_empty() {
        set_status(app, 3, "No songs are picked: nothing to save.");
        return;
    }
    let name = if name.trim().is_empty() {
        fallback
    } else {
        name.trim().to_owned()
    };
    let saved = with_library(app, |lib| {
        let id = lib.create_playlist(&name)?;
        lib.add_to_playlist(id, &songs)?;
        Ok(id)
    });
    let Some(id) = saved else {
        return; // with_library put the problem on the status line.
    };
    set_status(
        app,
        4,
        format!("Saved “{name}” to your library with {} songs.", songs.len()),
    );
    // Open it in the library.
    let at = with_library(app, |lib| lib.playlists())
        .and_then(|ps| ps.iter().position(|p| p.id == id))
        .unwrap_or(0);
    app.window.set_page(3);
    show_library(app, Some(at + 1));
}

// No console window behind the app in release builds on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod account;
mod browse;
mod covers;
mod import;
mod library;
mod media;
mod remote;
mod spotify;
#[cfg(windows)]
mod webview;

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use mote_core::audio::{PlayState, Player};
use mote_core::music::{Item, MusicSource, Song};
use mote_core::queue::Repeat;
use mote_core::session::{Session, SessionStatus};
use mote_core::store::library::{Library, PlaylistInfo};
use mote_core::store::profiles::{Profile, Profiles};
use mote_core::store::settings::Settings;
use mote_core::youtube::YouTubeMusic;
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

slint::include_modules!();

/// How often the screen asks for the position while the window is shown. Only changed values cause a redraw.
const UI_REFRESH: Duration = Duration::from_millis(250);
/// How long typing must pause before a live search starts.
const TYPING_PAUSE: Duration = Duration::from_millis(350);
/// Where bugs go (RULES.md A6): our repository, never Prism's.
const ISSUES_URL: &str = "https://github.com/SoumilJana/player/issues";

/// Everything the UI thread holds. Reached from other threads' callbacks through [`with_app`].
struct App {
    window: MainWindow,
    tray: Option<Tray>,
    session: Arc<Session>,
    source: Arc<dyn MusicSource>,
    results: RefCell<Vec<Song>>,
    results_model: Rc<VecModel<SongRow>>,
    /// The album, artist or playlist results of the tab shown.
    cards: RefCell<Vec<Item>>,
    cards_model: Rc<VecModel<CardRow>>,
    // The page shown (browse.rs), what it lists, and the pages Back returns to.
    view: RefCell<Option<browse::View>>,
    detail: RefCell<Vec<browse::Entry>>,
    detail_model: Rc<VecModel<DetailRow>>,
    history: RefCell<Vec<browse::View>>,
    queue_model: Rc<VecModel<SongRow>>,
    /// The queue as last shown: its version and the current index.
    shown_queue: Cell<Option<(u64, Option<usize>)>>,
    /// The thumbnail URL of the cover shown.
    cover_for: RefCell<Option<String>>,
    media: RefCell<Option<media::Media>>,
    timer: slint::Timer,
    /// Waits for typing to pause before a live search.
    search_timer: slint::Timer,
    visible: Cell<bool>,

    // The profile and its library (library.rs).
    profiles: RefCell<Profiles>,
    profile: RefCell<Option<Profile>>,
    folder: RefCell<Option<PathBuf>>,
    /// Shared with the session's thread, which counts plays into it.
    library: Arc<Mutex<Option<Library>>>,
    settings: RefCell<Settings>,
    liked: RefCell<HashSet<String>>,
    collections_model: Rc<VecModel<CollectionRow>>,
    collection_model: Rc<VecModel<SongRow>>,
    choices_model: Rc<VecModel<CollectionRow>>,
    /// The library's playlists as last listed.
    playlists: RefCell<Vec<PlaylistInfo>>,
    /// The list shown in the library: 0 Liked songs, then playlists.
    selected: Cell<usize>,
    collection: RefCell<Vec<Song>>,
    /// Songs waiting for "Add to playlist".
    pending: RefCell<Vec<Song>>,

    // "Bring your music" (import.rs).
    import: RefCell<Option<import::Import>>,
    import_model: Rc<VecModel<ImportRow>>,
    /// Lists read from export files, and whether each is chosen to bring over.
    import_found: RefCell<Vec<(mote_core::import::links::Playlist, bool)>>,
    import_lists_model: Rc<VecModel<ImportList>>,

    // The phone remote (remote.rs): the change counter its pages wait on, and the server while it is switched on.
    feed: Arc<mote_core::remote::Feed>,
    remote: RefCell<Option<remote::Running>>,
}

thread_local! {
    static APP: RefCell<Option<Rc<App>>> = const { RefCell::new(None) };
}

/// Runs `f` with the app, on the UI thread. For callbacks that come from other threads through
/// `slint::invoke_from_event_loop`.
fn with_app(f: impl FnOnce(&Rc<App>)) {
    let app = APP.with(|a| a.borrow().clone());
    if let Some(app) = app {
        f(&app);
    }
}

/// Bumped for each search, so the answer to an older one is dropped.
static SEARCH: AtomicU64 = AtomicU64::new(0);
/// Set by `MOTE_AUTOPLAY`: the first search results play, hidden.
static AUTOPLAY: AtomicBool = AtomicBool::new(false);

fn main() -> Result<(), slint::PlatformError> {
    select_renderer()?;
    let window = MainWindow::new()?;
    window.set_app_name(mote_core::APP_NAME.into());
    window.set_notice(mote_core::NOTICE.into());
    window.set_issues_url(ISSUES_URL.into());
    window.on_open_issues(|| open_in_browser(ISSUES_URL));

    let source: Arc<dyn MusicSource> = match YouTubeMusic::new() {
        Ok(s) => Arc::new(s),
        Err(e) => return show_fatal(&window, &e.to_string()),
    };
    let player = match Player::new() {
        Ok(p) => p,
        // The window still opens, so the user sees why nothing can play.
        Err(e) => return show_fatal(&window, &e.to_string()),
    };
    player.set_volume(window.get_volume() / 100.0);
    let session = Arc::new(Session::new(player, Arc::clone(&source)));

    let results_model = Rc::new(VecModel::default());
    let queue_model = Rc::new(VecModel::default());
    window.set_results(ModelRc::from(Rc::clone(&results_model)));
    window.set_queue(ModelRc::from(Rc::clone(&queue_model)));
    window.set_results_text("Search YouTube Music for a song to play.".into());

    let profiles = match Profiles::open(&mote_core::store::data_dir()) {
        Ok(p) => p,
        Err(e) => {
            return show_fatal(
                &window,
                &format!("Couldn't open the app's data folder: {e}"),
            );
        }
    };

    let tray = Tray::new().ok();
    let app = Rc::new(App {
        window,
        tray,
        session,
        source,
        results: RefCell::default(),
        results_model,
        cards: RefCell::default(),
        cards_model: Rc::new(VecModel::default()),
        view: RefCell::default(),
        detail: RefCell::default(),
        detail_model: Rc::new(VecModel::default()),
        history: RefCell::default(),
        queue_model,
        shown_queue: Cell::new(None),
        cover_for: RefCell::default(),
        media: RefCell::default(),
        timer: slint::Timer::default(),
        search_timer: slint::Timer::default(),
        visible: Cell::new(true),
        profiles: RefCell::new(profiles),
        profile: RefCell::default(),
        folder: RefCell::default(),
        library: Arc::default(),
        settings: RefCell::default(),
        liked: RefCell::default(),
        collections_model: Rc::new(VecModel::default()),
        collection_model: Rc::new(VecModel::default()),
        choices_model: Rc::new(VecModel::default()),
        playlists: RefCell::default(),
        selected: Cell::new(0),
        collection: RefCell::default(),
        pending: RefCell::default(),
        import: RefCell::default(),
        import_model: Rc::new(VecModel::default()),
        import_found: RefCell::default(),
        import_lists_model: Rc::new(VecModel::default()),
        feed: Arc::default(),
        remote: RefCell::default(),
    });
    APP.with(|a| *a.borrow_mut() = Some(Rc::clone(&app)));
    wire_window(&app);
    import::wire(&app);
    account::wire(&app);
    spotify::wire(&app);
    remote::wire(&app);
    browse::wire(&app);
    wire_tray(&app);
    library::start(&app);

    // What's playing changed: refresh, even with the window hidden, so the OS's media controls follow.
    let feed = Arc::clone(&app.feed);
    app.session.set_on_change(move || {
        // Wakes a phone waiting on the remote (nothing is waiting while it is off).
        feed.bump();
        let _ = slint::invoke_from_event_loop(|| with_app(refresh));
    });

    app.window.show()?;
    // The OS media controls need the native window, which exists once the event loop runs.
    slint::Timer::single_shot(Duration::from_millis(50), || with_app(start_media));
    start_timer(&app);
    refresh(&app);

    // For testing the sign-in window inside the real app (it once crashed there, and not in a standalone example):
    // `MOTE_TEST_SIGNIN=1` opens it three seconds after start, with the profile open.
    // `MOTE_TEST_SIGNIN=spotify` starts the Spotify import instead (its window is checked hidden first).
    if let Some(which) = std::env::var_os("MOTE_TEST_SIGNIN") {
        let spotify = which == "spotify";
        slint::Timer::single_shot(Duration::from_secs(3), move || {
            with_app(|app| {
                if spotify {
                    spotify::bring(app)
                } else {
                    account::open_sign_in_window(app)
                }
            })
        });
    }

    // `MOTE_TEST_REMOTE=loopback` switches the phone remote on, three seconds after start, on this computer alone.
    if std::env::var_os("MOTE_TEST_REMOTE").is_some() {
        slint::Timer::single_shot(Duration::from_secs(3), || with_app(remote::start));
    }

    // For measuring (RULES B1): `MOTE_AUTOPLAY="a search"` plays the results on repeat with the window hidden.
    if let Ok(query) = std::env::var("MOTE_AUTOPLAY") {
        AUTOPLAY.store(true, Ordering::Relaxed);
        search(query);
    } else {
        // The app opens on Home, like YouTube Music.
        browse::open_top(&app, browse::HOME, "Home");
    }

    // Closing the window hides it to the tray; only Quit (tray menu) ends the app.
    slint::run_event_loop_until_quit()?;
    with_app(|app| library::close_profile(app));
    APP.with(|a| a.borrow_mut().take());
    Ok(())
}

fn start_media(app: &Rc<App>) {
    let raise = || {
        let _ = slint::invoke_from_event_loop(|| with_app(show_window));
    };
    *app.media.borrow_mut() = media::Media::new(
        app.window.window(),
        mote_core::APP_NAME,
        Arc::clone(&app.session),
        raise,
    );
    refresh(app);
}

fn show_fatal(window: &MainWindow, message: &str) -> Result<(), slint::PlatformError> {
    window.set_status_text(message.into());
    window.run()
}

fn wire_window(app: &Rc<App>) {
    let w = &app.window;
    w.on_search(|query| {
        let mut taken = false;
        with_app(|app| {
            app.search_timer.stop();
            // A playlist link from another app, pasted where songs are searched: it's brought over instead.
            taken = import::take_link(app, &query);
        });
        if !taken {
            search(query.to_string());
        }
    });
    w.on_search_typed(|query| {
        let query = query.to_string();
        with_app(|app| {
            if import::take_link(app, &query) {
                app.search_timer.stop();
                return;
            }
            if query.trim().chars().count() < 2 {
                app.search_timer.stop();
                return;
            }
            // Restarted on every key, so only a pause in typing searches.
            app.search_timer
                .start(slint::TimerMode::SingleShot, TYPING_PAUSE, move || {
                    search(query.clone())
                });
        });
    });
    w.on_play_result(|i| {
        with_app(|app| {
            let songs = app.results.borrow().clone();
            if (i as usize) < songs.len() {
                // Like Prism playing from a list: the results become the queue, starting at the one picked.
                app.session.play(songs, i as usize);
            }
        });
    });
    w.on_result_next(|i| {
        with_app(|app| {
            if let Some(song) = app.results.borrow().get(i as usize) {
                app.session.add_next(song.clone());
            }
        })
    });
    w.on_result_last(|i| {
        with_app(|app| {
            if let Some(song) = app.results.borrow().get(i as usize) {
                app.session.add_last(song.clone());
            }
        })
    });
    w.on_play_queue(|i| with_app(|app| app.session.jump(i as usize)));
    w.on_remove_queue(|i| with_app(|app| app.session.remove(i as usize)));
    w.on_toggle_play(|| with_app(|app| app.session.toggle()));
    w.on_next(|| with_app(|app| app.session.next()));
    w.on_previous(|| with_app(|app| app.session.previous()));
    w.on_seek(|secs| with_app(|app| app.session.player().seek(f64::from(secs))));
    w.on_volume_changed(|v| with_app(|app| app.session.player().set_volume(v / 100.0)));
    w.on_clear_queue(|| with_app(|app| app.session.clear_queue()));
    w.on_toggle_shuffle(|| with_app(|app| app.session.toggle_shuffle()));
    w.on_cycle_repeat(|| with_app(|app| app.session.cycle_repeat()));

    w.window().on_close_requested(|| {
        with_app(went_hidden);
        slint::CloseRequestResponse::HideWindow
    });
}

/// The window was hidden to the tray.
fn went_hidden(app: &Rc<App>) {
    app.visible.set(false);
    // Rule B1: with the window hidden, nothing on screen is updated.
    app.timer.stop();
    covers::cancel();
    if app.tray.is_none() {
        slint::quit_event_loop().ok();
    }
}

fn wire_tray(app: &Rc<App>) {
    let Some(tray) = app.tray.as_ref() else {
        return;
    };
    tray.set_app_name(mote_core::APP_NAME.into());
    tray.on_show_window(|| with_app(show_window));
    tray.on_toggle_play(|| with_app(|app| app.session.toggle()));
    tray.on_next(|| with_app(|app| app.session.next()));
    tray.on_previous(|| with_app(|app| app.session.previous()));
    tray.on_quit(|| {
        slint::quit_event_loop().ok();
    });
}

fn show_window(app: &Rc<App>) {
    if app.window.show().is_ok() {
        app.visible.set(true);
        // Whatever changed while hidden is drawn now.
        app.shown_queue.set(None);
        start_timer(app);
        refresh(app);
    }
}

fn start_timer(app: &Rc<App>) {
    app.timer
        .start(slint::TimerMode::Repeated, UI_REFRESH, || with_app(refresh));
}

fn search(query: String) {
    let query = query.trim().to_owned();
    if query.is_empty() {
        return;
    }
    let id = SEARCH.fetch_add(1, Ordering::Relaxed) + 1;
    let source = APP.with(|a| a.borrow().as_ref().map(|app| Arc::clone(&app.source)));
    let Some(source) = source else {
        return;
    };
    let mut kind = mote_core::music::SearchKind::Songs;
    with_app(|app| {
        kind = browse::kind(app.window.get_search_tab());
        app.window.set_searching(true);
        app.window
            .set_results_text(format!("Searching for “{query}”…").into());
    });
    let spawned = std::thread::Builder::new()
        .name("search".into())
        .spawn(move || {
            if SEARCH.load(Ordering::Relaxed) != id {
                return; // Typed on since; a newer search follows.
            }
            let found = source.search(&query, kind);
            let _ = slint::invoke_from_event_loop(move || {
                if SEARCH.load(Ordering::Relaxed) != id {
                    return;
                }
                with_app(|app| show_results(app, &query, kind, found));
            });
        });
    if let Err(e) = spawned {
        with_app(|app| app.window.set_results_text(e.to_string().into()));
    }
}

fn show_results(
    app: &Rc<App>,
    query: &str,
    kind: mote_core::music::SearchKind,
    found: Result<Vec<Item>, mote_core::music::SourceError>,
) {
    app.window.set_searching(false);
    match found {
        Ok(items) => {
            let (songs, cards): (Vec<Item>, Vec<Item>) =
                items.into_iter().partition(|i| matches!(i, Item::Song(_)));
            let songs: Vec<Song> = songs
                .into_iter()
                .filter_map(|i| match i {
                    Item::Song(s) => Some(s),
                    _ => None,
                })
                .collect();
            let what = format!("{kind:?}").to_lowercase();
            let text = match songs.len() + cards.len() {
                0 => format!("No {what} found for “{query}”."),
                n if cards.is_empty() => {
                    format!("{n} {what} for “{query}”. Double-click one to play it.")
                }
                n => format!("{n} {what} for “{query}”. Click one to open it."),
            };
            app.cards_model
                .set_vec(cards.iter().map(browse::card_row).collect::<Vec<_>>());
            *app.cards.borrow_mut() = cards;
            app.window.set_results_text(text.into());
            app.results_model.set_vec(
                songs
                    .iter()
                    .map(|s| row(s, false, library::is_liked(app, &s.id)))
                    .collect::<Vec<_>>(),
            );
            if AUTOPLAY.swap(false, Ordering::Relaxed) && !songs.is_empty() {
                app.session.play(songs.clone(), 0);
                app.session.cycle_repeat(); // Off → All
                let _ = app.window.hide();
                went_hidden(app);
            }
            *app.results.borrow_mut() = songs;
        }
        Err(e) => app
            .window
            .set_results_text(format!("Search failed: {e}").into()),
    }
}

fn row(song: &Song, current: bool, liked: bool) -> SongRow {
    let mut subtitle = song.artists.clone();
    if let Some(album) = song.album.as_deref().filter(|a| !a.is_empty()) {
        subtitle.push_str(" · ");
        subtitle.push_str(album);
    }
    SongRow {
        title: song.title.as_str().into(),
        subtitle: subtitle.into(),
        duration: song
            .duration_secs
            .map(|d| clock(f64::from(d)))
            .unwrap_or_default()
            .into(),
        current,
        liked,
    }
}

/// Brings the screen and the OS's media controls up to date with the session.
fn refresh(app: &Rc<App>) {
    let s = app.session.status();
    remote::sync(app, &s);
    if let Some(media) = app.media.borrow_mut().as_mut() {
        media.update(&s);
    }
    if let Some(tray) = app.tray.as_ref() {
        tray.set_playing(s.player.state == PlayState::Playing);
        let tip = s.song.as_ref().map_or_else(
            || mote_core::APP_NAME.to_owned(),
            |song| format!("{} · {}", song.title, song.artists),
        );
        tray.set_app_name(tip.into());
    }
    if !app.visible.get() {
        return; // Rule B1: nothing on screen is updated while hidden.
    }
    show_status(app, &s);
}

fn show_status(app: &Rc<App>, s: &SessionStatus) {
    let w = &app.window;
    // The queue is rebuilt only when it or the current song changed.
    let key = Some((s.queue_version, s.index));
    if app.shown_queue.get() != key {
        app.shown_queue.set(key);
        let entries = app.session.queue();
        let rows: Vec<SongRow> = entries
            .iter()
            .enumerate()
            .map(|(i, e)| row(&e.song, Some(i) == s.index, false))
            .collect();
        if rows.len() == app.queue_model.row_count() {
            for (i, r) in rows.into_iter().enumerate() {
                if app.queue_model.row_data(i).as_ref() != Some(&r) {
                    app.queue_model.set_row_data(i, r);
                }
            }
        } else {
            app.queue_model.set_vec(rows);
        }
    }

    match s.song.as_ref() {
        Some(song) => {
            w.set_now_title(song.title.as_str().into());
            w.set_now_subtitle(row(song, false, false).subtitle);
        }
        None => {
            w.set_now_title("Nothing playing".into());
            w.set_now_subtitle(SharedString::default());
        }
    }
    show_cover(app, s.song.as_ref().and_then(|song| song.thumbnail.clone()));
    let liked = s
        .song
        .as_ref()
        .is_some_and(|song| library::is_liked(app, &song.id));
    if w.get_now_liked() != liked {
        w.set_now_liked(liked);
    }
    if w.get_page() == 4 {
        library::show_quality_now(app);
    }

    let state = s.player.state;
    w.set_playing(state == PlayState::Playing);
    w.set_loading(s.loading);
    w.set_has_track(s.song.is_some() && state != PlayState::Idle);
    w.set_shuffle(s.shuffle);
    w.set_repeat(match s.repeat {
        Repeat::Off => 0,
        Repeat::All => 1,
        Repeat::One => 2,
    });
    let duration = s.player.duration_secs.or(s
        .song
        .as_ref()
        .and_then(|song| song.duration_secs.map(f64::from)));
    w.set_duration(duration.unwrap_or(0.0).max(1.0) as f32);
    if !w.get_dragging() {
        w.set_position(s.player.position_secs as f32);
    }
    w.set_elapsed_text(clock(s.player.position_secs).into());
    w.set_total_text(duration.map_or_else(|| "--:--".to_owned(), clock).into());
    let text = s
        .message
        .clone()
        .or_else(|| s.player.error.clone())
        .unwrap_or_default();
    w.set_status_text(text.into());
}

fn show_cover(app: &Rc<App>, thumbnail: Option<String>) {
    if *app.cover_for.borrow() == thumbnail {
        return;
    }
    app.window.set_has_cover(false);
    *app.cover_for.borrow_mut() = thumbnail.clone();
    match thumbnail {
        Some(url) => covers::load(covers::bigger(&url), |pixels| {
            with_app(|app| {
                if let Some(p) = pixels {
                    app.window.set_cover(slint::Image::from_rgba8(p));
                    app.window.set_has_cover(true);
                }
            });
        }),
        None => covers::cancel(),
    }
}

fn clock(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

fn open_in_browser(url: &str) {
    #[cfg(windows)]
    let opened = std::process::Command::new("rundll32")
        .args(["url.dll,FileProtocolHandler", url])
        .spawn();
    #[cfg(target_os = "macos")]
    let opened = std::process::Command::new("open").arg(url).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let opened = std::process::Command::new("xdg-open").arg(url).spawn();
    if let Err(e) = opened {
        eprintln!("couldn't open {url}: {e}");
    }
}

/// Slint's software renderer by default (rule B1): measured on Windows, an idle window used ~25 MB working set versus
/// ~96 MB with the OpenGL renderer, both at 0% CPU. `SLINT_BACKEND` (e.g. `winit-femtovg`) still overrides it.
fn select_renderer() -> Result<(), slint::PlatformError> {
    if std::env::var_os("SLINT_BACKEND").is_some() {
        return Ok(());
    }
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name("software".into())
        .select()
}

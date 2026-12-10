//! Bringing a Spotify library over by signing in (Phase 3e.2): the listener signs in on Spotify's own page in a
//! window, Mote gets the web player's token the way its page does, and reads their liked songs and playlists with
//! it (`mote_core::import::spotify_web`). The lists then go through the same chooser, matching and review as every
//! other import. Unofficial and against Spotify's terms; read-only.
//!
//! The window is the system's WebView2 (Windows). Elsewhere Spotify's data download is the way.

use std::rc::Rc;

use crate::import;
use crate::{App, with_app};

pub fn wire(app: &Rc<App>) {
    let w = &app.window;
    w.set_spotify_window(cfg!(windows));
    w.on_spotify_bring(|| with_app(bring));
    w.on_spotify_forget(|| with_app(forget));
}

#[cfg(not(windows))]
pub fn bring(app: &Rc<App>) {
    import::set_status(
        app,
        import::WAITING,
        "Signing in to Spotify isn't offered here yet: use Spotify's data download (Account privacy → Download your data) and choose its files.",
    );
}

#[cfg(not(windows))]
fn forget(_app: &Rc<App>) {}

#[cfg(windows)]
fn forget(app: &Rc<App>) {
    if let Some(folder) = app.folder.borrow().clone() {
        crate::webview::clear_spotify(&folder);
    }
    import::set_status(
        app,
        import::WAITING,
        "Signed out of Spotify on this computer: the sign-in was deleted.",
    );
}

/// Checks a kept Spotify sign-in with a window that's never shown; with none, the sign-in window opens.
#[cfg(windows)]
pub fn bring(app: &Rc<App>) {
    use crate::webview::{self, SpotifyOutcome};

    let Some(folder) = app.folder.borrow().clone() else {
        import::set_status(app, import::WAITING, "Open a profile first.");
        return;
    };
    let run = import::begin(app);
    import::set_status(app, import::READING, "Checking your Spotify sign-in…");
    let opened = webview::open_spotify(&folder, false, {
        let folder = folder.clone();
        move |outcome| {
            import::on_ui(run, move |app| match outcome {
                SpotifyOutcome::Token(t) => read(app, run, t),
                SpotifyOutcome::SignedOut => sign_in(app, run, folder),
                SpotifyOutcome::Closed => import::set_status(app, import::WAITING, ""),
                SpotifyOutcome::Failed(why) => import::set_status(
                    app,
                    import::WAITING,
                    format!("Couldn't reach Spotify's player to check the sign-in ({why})."),
                ),
            });
        }
    });
    if !opened {
        import::set_status(app, import::WAITING, "A sign-in window is open already.");
    }
}

/// The visible window on Spotify's sign-in page; it closes by itself once the token has come.
#[cfg(windows)]
fn sign_in(app: &Rc<App>, run: u64, folder: std::path::PathBuf) {
    use crate::webview::{self, SpotifyOutcome};

    import::set_status(
        app,
        import::READING,
        "Sign in to Spotify in the window that opened. It closes by itself when you're in. This is unofficial and against Spotify's terms: Mote only reads your playlists and liked songs, and never changes anything.",
    );
    let opened = webview::open_spotify(&folder, true, move |outcome| {
        import::on_ui(run, move |app| match outcome {
            SpotifyOutcome::Token(t) => read(app, run, t),
            SpotifyOutcome::Closed | SpotifyOutcome::SignedOut => import::set_status(
                app,
                import::WAITING,
                "The Spotify sign-in window was closed.",
            ),
            SpotifyOutcome::Failed(why) => import::set_status(
                app,
                import::WAITING,
                format!(
                    "The Spotify sign-in couldn't finish ({why}). Spotify's data download is the other way."
                ),
            ),
        });
    });
    if !opened {
        import::set_status(app, import::WAITING, "A sign-in window is open already.");
    }
}

/// Reads the library with the token, on its own thread, then offers the lists.
#[cfg(windows)]
fn read(app: &Rc<App>, run: u64, token: mote_core::import::spotify_web::Token) {
    use mote_core::import::spotify_web::{SpotifyWeb, read_library};

    import::set_status(app, import::READING, "Reading your Spotify library…");
    import::spawn(app, move || {
        let result = SpotifyWeb::new(token).and_then(|web| {
            read_library(&web, |line| {
                let line = line.to_owned();
                import::on_ui(run, move |app| app.window.set_import_status(line.into()));
            })
        });
        import::on_ui(run, move |app| match result {
            Ok(lib) => {
                let mut note = String::new();
                if !lib.account.is_empty() {
                    note.push_str(&format!(" Spotify account: {}.", lib.account));
                }
                if !lib.failed.is_empty() {
                    note.push_str(&format!(
                        " Couldn't read: {}.",
                        import::shorten(&lib.failed)
                    ));
                }
                import::offer(
                    app,
                    lib.lists,
                    Some(note),
                    "Nothing was found in your Spotify library.",
                );
            }
            Err(e) => import::set_status(
                app,
                import::WAITING,
                format!("Couldn't read your Spotify library: {e}."),
            ),
        });
    });
}

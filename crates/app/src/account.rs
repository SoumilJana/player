//! Signing in to YouTube Music (Phase 3e.1), on the Settings page: the listener pastes the cookie of a request their
//! browser sends to music.youtube.com. It's kept in the profile's folder only, used only with music.youtube.com, and
//! deleted on sign-out. Streams stay signed out either way.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use mote_core::music::{Account, SourceError};
use mote_core::store::account;

use crate::{App, browse, import, with_app};

/// Bumped when the profile or the sign-in changes, so an older check's answer is dropped.
static RUN: AtomicU64 = AtomicU64::new(0);

pub fn wire(app: &Rc<App>) {
    let w = &app.window;
    w.set_yt_google(cfg!(windows));
    w.on_yt_sign_in(|text| with_app(|app| sign_in(app, &text)));
    w.on_yt_sign_in_google(|| with_app(open_sign_in_window));
    w.on_yt_sign_out(|| with_app(sign_out));
    w.on_yt_open_site(|| open_url("https://music.youtube.com"));
    w.on_yt_bring(|| with_app(import::bring_account));
}

/// A profile was opened: its kept sign-in, if any, is used from now on and checked in the background.
pub fn profile_opened(app: &Rc<App>, folder: &Path) {
    let kept = account::load(folder);
    let signed_in = kept.is_some();
    app.source.use_credentials(kept);
    let run = RUN.fetch_add(1, Ordering::Relaxed) + 1;
    show(
        app,
        signed_in,
        "",
        if signed_in {
            "Checking the sign-in…"
        } else {
            ""
        },
    );
    // Always: Home may still be the last profile's own.
    reload_home(app);
    if signed_in {
        check(app, run);
    }
}

/// The profile was closed: nothing is signed in any more.
pub fn profile_closed(app: &App) {
    RUN.fetch_add(1, Ordering::Relaxed);
    app.source.use_credentials(None);
}

fn show(app: &App, signed_in: bool, who: &str, status: &str) {
    let w = &app.window;
    w.set_yt_signed_in(signed_in);
    w.set_yt_account(who.into());
    w.set_yt_status(status.into());
}

fn who(a: &Account) -> String {
    match (a.name.is_empty(), a.email.is_empty()) {
        (false, false) => format!("{} · {}", a.name, a.email),
        (false, true) => a.name.clone(),
        _ => a.email.clone(),
    }
}

/// Asks who's signed in; a session YouTube no longer takes is set aside for now (the file stays until sign-out or
/// the next sign-in), a network failure leaves things as they are.
fn check(app: &App, run: u64) {
    let source = Arc::clone(&app.source);
    std::thread::spawn(move || {
        let answer = source.account();
        let _ = slint::invoke_from_event_loop(move || {
            if RUN.load(Ordering::Relaxed) != run {
                return;
            }
            with_app(|app| match answer {
                Ok(a) => show(app, true, &who(&a), ""),
                Err(e) if !ended(&e) => show(
                    app,
                    true,
                    "",
                    &format!("Signed in, but it couldn't be checked just now ({e})."),
                ),
                Err(e) => {
                    app.source.use_credentials(None);
                    show(
                        app,
                        false,
                        "",
                        &format!(
                            "The sign-in has ended ({e}). Paste a new cookie to sign in again."
                        ),
                    );
                    reload_home(app);
                }
            });
        });
    });
}

/// Whether YouTube said the session is over (signed out, or refused), rather than failed to answer (a network
/// error, a 5xx, too many requests): only then is the sign-in set aside.
fn ended(e: &SourceError) -> bool {
    match e {
        SourceError::Service(m) => {
            m.contains("signed out") || m.contains("HTTP 401") || m.contains("HTTP 403")
        }
        _ => false,
    }
}

fn folder(app: &App) -> Option<PathBuf> {
    app.folder.borrow().clone()
}

fn sign_in(app: &Rc<App>, text: &str) {
    let Some(folder) = folder(app) else {
        show(
            app,
            false,
            "",
            "Open a profile first: the sign-in is kept with it.",
        );
        return;
    };
    if text.trim().is_empty() {
        return;
    }
    let run = RUN.fetch_add(1, Ordering::Relaxed) + 1;
    app.window.set_yt_busy(true);
    show(app, false, "", "Signing in…");
    let source = Arc::clone(&app.source);
    let text = text.to_owned();
    std::thread::spawn(move || {
        let answer = source.sign_in(&text);
        let _ = slint::invoke_from_event_loop(move || {
            if RUN.load(Ordering::Relaxed) != run {
                return;
            }
            with_app(|app| {
                app.window.set_yt_busy(false);
                match answer {
                    Ok((credentials, a)) => {
                        // The box is cleared: the cookie is only in the profile's folder from here on.
                        app.window.set_yt_cookie("".into());
                        match account::save(&folder, &credentials) {
                            Ok(()) => show(app, true, &who(&a), ""),
                            Err(e) => show(
                                app,
                                true,
                                &who(&a),
                                &format!("Signed in for now, but it couldn't be kept: {e}"),
                            ),
                        }
                        reload_home(app);
                    }
                    Err(e) => show(app, false, "", &format!("Couldn't sign in: {e}")),
                }
            });
        });
    });
}

/// "Sign in with Google": a window with Google's own sign-in page; when it has the session's cookies it closes and
/// they're used like a pasted cookie. Only where WebView2 is (Windows); elsewhere the pasted cookie is the way.
#[cfg(windows)]
pub fn open_sign_in_window(app: &Rc<App>) {
    let Some(folder) = folder(app) else {
        show(
            app,
            false,
            "",
            "Open a profile first: the sign-in is kept with it.",
        );
        return;
    };
    let kept = folder.clone();
    let opened = crate::webview::open(&folder, move |outcome| {
        let _ = slint::invoke_from_event_loop(move || {
            with_app(|app| {
                app.window.set_yt_busy(false);
                // Another profile was opened meanwhile: this sign-in isn't theirs.
                if self::folder(app).as_ref() != Some(&kept) {
                    crate::webview::clear(&kept);
                    return;
                }
                match outcome {
                    crate::webview::Outcome::SignedIn(cookie) => sign_in(app, &cookie),
                    crate::webview::Outcome::Closed => {
                        show(app, false, "", "The sign-in window was closed.")
                    }
                    crate::webview::Outcome::Failed(e) => show(
                        app,
                        false,
                        "",
                        &format!(
                            "The sign-in window couldn't open: {e}. Use Advanced to paste a cookie instead."
                        ),
                    ),
                }
            });
        });
    });
    if opened {
        app.window.set_yt_busy(true);
        show(
            app,
            false,
            "",
            "Sign in in the window that opened. It closes by itself when you're in.",
        );
    } else {
        show(app, false, "", "The sign-in window is open already.");
    }
}

#[cfg(not(windows))]
pub fn open_sign_in_window(app: &Rc<App>) {
    show(
        app,
        false,
        "",
        "Sign in with Google isn't offered here yet: use Advanced to paste a cookie.",
    );
}

fn sign_out(app: &Rc<App>) {
    RUN.fetch_add(1, Ordering::Relaxed);
    app.source.use_credentials(None);
    #[cfg(windows)]
    if let Some(f) = folder(app) {
        // Google's own sign-in, kept in the window's browsing data, goes too.
        crate::webview::clear(&f);
    }
    let status = match folder(app).map(|f| account::forget(&f)) {
        Some(Err(e)) => format!("Signed out, but the kept sign-in couldn't be deleted: {e}"),
        _ => "Signed out. The cookie was deleted from this computer; to end the session itself, sign out in the browser too.".to_owned(),
    };
    show(app, false, "", &status);
    reload_home(app);
}

/// Home shows the account's own when signed in: it's asked again when that changes.
fn reload_home(app: &App) {
    let on_home = matches!(
        app.view.borrow().as_ref(),
        Some(browse::View::Shelves { id, .. }) if id == browse::HOME
    );
    if on_home && app.window.get_page() == browse::PAGE {
        with_app(|app| browse::open_top(app, browse::HOME, "Home"));
    }
}

/// Opens `url` in the system's browser.
fn open_url(url: &str) {
    #[cfg(windows)]
    let cmd = std::process::Command::new("explorer").arg(url).spawn();
    #[cfg(target_os = "macos")]
    let cmd = std::process::Command::new("open").arg(url).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let cmd = std::process::Command::new("xdg-open").arg(url).spawn();
    if let Err(e) = cmd {
        eprintln!("couldn't open {url}: {e}");
    }
}

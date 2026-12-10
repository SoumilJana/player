//! "Sign in with Google" (Phase 3e.1): a window with the system's WebView2 at Google's sign-in page, continuing to
//! music.youtube.com, like Prism's `LoginScreen.kt`. The password is typed into Google's own page and never reaches
//! Mote; once music.youtube.com's cookies include `SAPISID`, they are read from WebView2's cookie manager (which
//! includes the HttpOnly ones the page's scripts can't see), the window closes and the cookies are handed on.
//!
//! The window lives on its own thread with its own event loop and exists only while signing in (RULES B1: nothing
//! runs afterwards). Its browsing data (Google's own sign-in) is kept in the profile's `webview` folder and removed
//! with [`clear`] on sign-out.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::platform::run_return::EventLoopExtRunReturn;
use tao::platform::windows::{EventLoopBuilderExtWindows, WindowBuilderExtWindows};
use tao::window::WindowBuilder;
use wry::{PageLoadEvent, WebContext, WebViewBuilder};

const START: &str = "https://accounts.google.com/ServiceLogin?continue=https%3A%2F%2Fmusic.youtube.com%2F&service=youtube&passive=true";
const MUSIC: &str = "https://music.youtube.com/";
/// A plain desktop Chrome: Google refuses sign-in from agents that say they're an embedded view.
const BROWSER: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) \
                       Chrome/140.0.0.0 Safari/537.36";

/// How the window ended.
#[derive(Debug)]
pub enum Outcome {
    /// The cookies of music.youtube.com, as a `Cookie` header's value.
    SignedIn(String),
    /// The window was closed first.
    Closed,
    /// The window couldn't be made (no WebView2 runtime, say), and why.
    Failed(String),
}

/// Only one sign-in window at a time.
static OPEN: AtomicBool = AtomicBool::new(false);

/// The profile's folder for the window's browsing data.
pub fn data_folder(profile: &Path) -> PathBuf {
    profile.join("webview")
}

/// Deletes the window's browsing data (Google's own sign-in in it). Its browser process may take a moment to let go
/// of the files after the window closes, so it's tried for a few seconds on its own thread.
pub fn clear(profile: &Path) {
    let folder = data_folder(profile);
    if !folder.exists() {
        return;
    }
    std::thread::spawn(move || {
        for _ in 0..20 {
            match std::fs::remove_dir_all(&folder) {
                Ok(()) => return,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
                Err(_) => std::thread::sleep(Duration::from_millis(500)),
            }
        }
        eprintln!("couldn't delete {}", folder.display());
    });
}

enum Ping {
    /// A page finished loading, at this address.
    Loaded(String),
}

/// Opens the window; `done` gets the outcome, on the window's thread. Returns false when one is open already.
pub fn open(profile: &Path, done: impl FnOnce(Outcome) + Send + 'static) -> bool {
    if OPEN.swap(true, Ordering::Relaxed) {
        return false;
    }
    let folder = data_folder(profile);
    let spawned = std::thread::Builder::new()
        .name("sign-in window".into())
        .spawn(move || {
            let outcome = run(folder);
            OPEN.store(false, Ordering::Relaxed);
            done(outcome);
        });
    if spawned.is_err() {
        OPEN.store(false, Ordering::Relaxed);
    }
    spawned.is_ok()
}

fn run(folder: PathBuf) -> Outcome {
    let _ = std::fs::create_dir_all(&folder);
    let mut event_loop = EventLoopBuilder::<Ping>::with_user_event()
        .with_any_thread(true)
        .build();
    let proxy: EventLoopProxy<Ping> = event_loop.create_proxy();
    let window = match WindowBuilder::new()
        // Its own window class: tao and Slint's winit both register "Window Class" by default, and the second to
        // register got the first's window procedure: an access violation (c0000005) when the window opened.
        .with_window_classname("MoteSignIn")
        .with_title("Sign in to YouTube Music")
        .with_inner_size(LogicalSize::new(520.0, 720.0))
        .build(&event_loop)
    {
        Ok(w) => w,
        Err(e) => return Outcome::Failed(e.to_string()),
    };
    let mut context = WebContext::new(Some(folder));
    let webview = match WebViewBuilder::new_with_web_context(&mut context)
        .with_user_agent(BROWSER)
        .with_url(START)
        .with_on_page_load_handler(move |event, url| {
            if matches!(event, PageLoadEvent::Finished) {
                let _ = proxy.send_event(Ping::Loaded(url));
            }
        })
        .build(&window)
    {
        Ok(w) => w,
        Err(e) => {
            return Outcome::Failed(format!(
                "{e}. The window needs Microsoft's WebView2 runtime (Windows 11 has it; it's a free download for Windows 10)"
            ));
        }
    };
    let mut outcome = Outcome::Closed;
    let mut hops = 0;
    event_loop.run_return(|event, _, flow| {
        *flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => *flow = ControlFlow::Exit,
            Event::WindowEvent {
                event: WindowEvent::Resized(size),
                ..
            } => {
                let _ = webview.set_bounds(wry::Rect {
                    position: tao::dpi::LogicalPosition::new(0, 0).into(),
                    size: size.into(),
                });
            }
            Event::UserEvent(Ping::Loaded(url)) => {
                // Signed in once the session cookies exist, whatever page we're on (Prism's `checkCookies`).
                if let Some(header) = session_cookie(&webview, MUSIC) {
                    outcome = Outcome::SignedIn(header);
                    *flow = ControlFlow::Exit;
                    return;
                }
                // Signed in to Google but on another page (youtube.com's home, Google's account page): go to
                // Music so its own session cookies get set. Twice at most, so it can't loop.
                let on_music = url.contains("//music.youtube.com");
                if !on_music && hops < 2 && has(&webview, "https://accounts.google.com", "SID") {
                    hops += 1;
                    let _ = webview.load_url(MUSIC);
                }
            }
            _ => {}
        }
    });
    // The webview goes before the window and its folder's browser process with it.
    drop(webview);
    drop(window);
    outcome
}

/// The cookies for `url` as a `Cookie` header's value, if they include the `SAPISID` the requests are signed with.
fn session_cookie(webview: &wry::WebView, url: &str) -> Option<String> {
    let cookies = webview.cookies_for_url(url).ok()?;
    cookies
        .iter()
        .any(|c| matches!(c.name(), "SAPISID" | "__Secure-3PAPISID"))
        .then(|| {
            cookies
                .iter()
                .map(|c| format!("{}={}", c.name(), c.value()))
                .collect::<Vec<_>>()
                .join("; ")
        })
}

/// Whether `url` has a cookie called `name`.
fn has(webview: &wry::WebView, url: &str, name: &str) -> bool {
    webview
        .cookies_for_url(url)
        .is_ok_and(|c| c.iter().any(|c| c.name() == name))
}

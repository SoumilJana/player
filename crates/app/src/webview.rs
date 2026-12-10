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
    delete_folder(data_folder(profile));
}

fn delete_folder(folder: PathBuf) {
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

// ---- Spotify (Phase 3e.2)

use std::sync::{Arc, Mutex};

use mote_core::import::spotify_web::{
    self as spotify, Fetch, Token, is_spotify_host, is_token_request,
};
use tao::event::StartCause;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL, ICoreWebView2WebResourceRequest,
};
use webview2_com::{WebResourceRequestedEventHandler, take_pwstr};
use windows::core::{BOOL, HSTRING, PWSTR};
use wry::WebViewExtWindows;

/// How a Spotify window ended.
#[derive(Debug)]
pub enum SpotifyOutcome {
    /// The web player's token for the signed-in listener.
    Token(Token),
    /// Not signed in (or the sign-in has ended): the window is needed in view, to sign in.
    SignedOut,
    /// The window was closed first.
    Closed,
    /// No token came, or the window couldn't be made, and why.
    Failed(String),
}

enum SpotifyPing {
    Loaded(String),
    Fetched(Fetch),
}

/// The folder for Spotify's own browsing data, apart from Google's.
pub fn spotify_folder(profile: &Path) -> PathBuf {
    profile.join("webview-spotify")
}

/// Deletes the Spotify sign-in kept for the profile (see [`clear`]).
pub fn clear_spotify(profile: &Path) {
    delete_folder(spotify_folder(profile));
}

/// Gets the web player's token the way Spotify's own page does, without copying any of its code: the page is loaded
/// and, when it asks for its own token (`open.spotify.com/api/token`), Mote sends that one request on unchanged (its
/// address, its headers, the session's cookies), keeps the token from the answer, and gives the page an empty answer,
/// so the page never becomes a player. No script is put into the page and nothing is read out of it.
///
/// With `visible` false the window is never shown: it checks a kept sign-in and gives [`SpotifyOutcome::SignedOut`]
/// when there is none. With `visible` true it opens on Spotify's sign-in page and waits for the listener (the password
/// is typed into Spotify's own page); it ends when the token comes.
pub fn open_spotify(
    profile: &Path,
    visible: bool,
    done: impl FnOnce(SpotifyOutcome) + Send + 'static,
) -> bool {
    if OPEN.swap(true, Ordering::Relaxed) {
        return false;
    }
    let folder = spotify_folder(profile);
    let spawned = std::thread::Builder::new()
        .name("spotify window".into())
        .spawn(move || {
            let outcome = run_spotify(folder, visible);
            OPEN.store(false, Ordering::Relaxed);
            done(outcome);
        });
    if spawned.is_err() {
        OPEN.store(false, Ordering::Relaxed);
    }
    spawned.is_ok()
}

/// The cookies for `url` as a `Cookie` header's value.
fn cookie_header(webview: &wry::WebView, url: &str) -> String {
    webview
        .cookies_for_url(url)
        .map(|cookies| {
            cookies
                .iter()
                .map(|c| format!("{}={}", c.name(), c.value()))
                .collect::<Vec<_>>()
                .join("; ")
        })
        .unwrap_or_default()
}

fn host_of(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let end = rest.find(['/', ':', '?', '#']).unwrap_or(rest.len());
    &rest[..end]
}

fn run_spotify(folder: PathBuf, visible: bool) -> SpotifyOutcome {
    let _ = std::fs::create_dir_all(&folder);
    let mut event_loop = EventLoopBuilder::<SpotifyPing>::with_user_event()
        .with_any_thread(true)
        .build();
    let proxy: EventLoopProxy<SpotifyPing> = event_loop.create_proxy();
    let window = match WindowBuilder::new()
        .with_window_classname("MoteSpotify")
        .with_title("Sign in to Spotify")
        .with_visible(visible)
        .with_inner_size(LogicalSize::new(520.0, 720.0))
        .build(&event_loop)
    {
        Ok(w) => w,
        Err(e) => return SpotifyOutcome::Failed(e.to_string()),
    };
    let cookies = Arc::new(Mutex::new(String::new()));
    let loaded = proxy.clone();
    let mut context = WebContext::new(Some(folder));
    let webview = match WebViewBuilder::new_with_web_context(&mut context)
        .with_user_agent(BROWSER)
        .with_url(if visible {
            spotify::SIGN_IN_URL
        } else {
            spotify::PLAYER_URL
        })
        .with_on_page_load_handler(move |event, url| {
            if matches!(event, PageLoadEvent::Finished) {
                let _ = loaded.send_event(SpotifyPing::Loaded(url));
            }
        })
        .build(&window)
    {
        Ok(w) => w,
        Err(e) => {
            return SpotifyOutcome::Failed(format!(
                "{e}. The window needs Microsoft's WebView2 runtime (Windows 11 has it; it's a free download for Windows 10)"
            ));
        }
    };

    // The page's own token request is answered here; everything not Spotify's is answered empty while hidden.
    let shared = Arc::clone(&cookies);
    let sender = proxy.clone();
    let env = webview.environment();
    let handler_env = env.clone();
    let registered = unsafe {
        let core = webview.webview();
        core.AddWebResourceRequestedFilter(
            &HSTRING::from("*"),
            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
        )
        .and_then(|()| {
            let mut token = 0i64;
            core.add_WebResourceRequested(
                &WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
                    let Some(args) = args else {
                        return Ok(());
                    };
                    let request = args.Request()?;
                    let mut uri = PWSTR::null();
                    request.Uri(&mut uri)?;
                    let uri = take_pwstr(uri);
                    let empty = || {
                        handler_env.CreateWebResourceResponse(
                            None,
                            204,
                            &HSTRING::from("No Content"),
                            &HSTRING::new(),
                        )
                    };
                    if !is_spotify_host(host_of(&uri)) {
                        // Hidden, nothing but Spotify's own hosts is reached; the sign-in page needs its
                        // captcha's hosts, so a visible window lets them through.
                        if !visible {
                            args.SetResponse(&empty()?)?;
                        }
                        return Ok(());
                    }
                    if !is_token_request(&uri) {
                        return Ok(());
                    }
                    let page = request_headers(&request)?;
                    let cookie = shared.lock().unwrap_or_else(|e| e.into_inner()).clone();
                    // No session cookie: nobody is signed in, and the page's token would be anonymous.
                    let fetch = if cookie.contains("sp_dc=") {
                        spotify::carry(&uri, &page, &cookie)
                    } else {
                        Fetch::SignedOut
                    };
                    // While the listener is signing in, a token for nobody is no end to it: keep waiting.
                    if !(visible && fetch == Fetch::SignedOut) {
                        let _ = sender.send_event(SpotifyPing::Fetched(fetch));
                    }
                    args.SetResponse(&empty()?)?;
                    Ok(())
                })),
                &mut token,
            )
        })
    };
    if let Err(e) = registered {
        return SpotifyOutcome::Failed(format!("couldn't watch the page's requests ({e})"));
    }

    let mut outcome = SpotifyOutcome::Closed;
    let mut hops = 0;
    // Hidden, the page has half a minute to ask for its token (Prism's limit).
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    event_loop.run_return(|event, _, flow| {
        *flow = if visible {
            ControlFlow::Wait
        } else {
            ControlFlow::WaitUntil(deadline)
        };
        match event {
            Event::NewEvents(StartCause::ResumeTimeReached { .. }) if !visible => {
                outcome =
                    SpotifyOutcome::Failed("the page asked for no token in 30 seconds".into());
                *flow = ControlFlow::Exit;
            }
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
            Event::UserEvent(SpotifyPing::Loaded(url)) => {
                let header = cookie_header(&webview, "https://open.spotify.com");
                let signed_in = header.contains("sp_dc=");
                *cookies.lock().unwrap_or_else(|e| e.into_inner()) = header;
                // Signed in on another Spotify page (the account page): go to the player, whose page asks for
                // the token. Twice at most.
                if visible && signed_in && !url.contains("//open.spotify.com") && hops < 2 {
                    hops += 1;
                    let _ = webview.load_url(spotify::PLAYER_URL);
                }
            }
            Event::UserEvent(SpotifyPing::Fetched(fetch)) => {
                outcome = match fetch {
                    Fetch::Got(t) => SpotifyOutcome::Token(t),
                    Fetch::SignedOut => SpotifyOutcome::SignedOut,
                    Fetch::Failed(why) => SpotifyOutcome::Failed(why),
                };
                *flow = ControlFlow::Exit;
            }
            _ => {}
        }
    });
    drop(webview);
    drop(window);
    outcome
}

/// A request's headers as (name, value) pairs.
fn request_headers(
    request: &ICoreWebView2WebResourceRequest,
) -> windows::core::Result<Vec<(String, String)>> {
    let mut out = Vec::new();
    unsafe {
        let headers = request.Headers()?.GetIterator()?;
        let mut has_current = BOOL::default();
        headers.HasCurrentHeader(&mut has_current)?;
        while has_current.as_bool() {
            let mut key = PWSTR::null();
            let mut value = PWSTR::null();
            headers.GetCurrentHeader(&mut key, &mut value)?;
            out.push((take_pwstr(key), take_pwstr(value)));
            headers.MoveNext(&mut has_current)?;
        }
    }
    Ok(out)
}

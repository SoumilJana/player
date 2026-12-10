//! The phone remote's switch, address, QR code and pairings, on the Settings page (Phase 3f). The server itself is
//! `mote_core::remote`; it exists only while this is on (RULES B1), and only for the open profile.

use std::cell::Cell;
use std::net::{IpAddr, Ipv4Addr};
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use mote_core::audio::PlayState;
use mote_core::remote::auth::Auth;
use mote_core::remote::{Hooks, Remote, net};
use mote_core::session::SessionStatus;
use slint::{Image, Rgb8Pixel, SharedPixelBuffer, SharedString, VecModel};

use crate::{App, library, with_app};

/// A running remote and what Settings last showed of it.
pub struct Running {
    remote: Remote,
    auth: Arc<Auth>,
    shown: Cell<u64>,
    /// What the phone was last told of, so only a real change wakes it.
    signature: Cell<u64>,
}

pub fn wire(app: &Rc<App>) {
    let w = &app.window;
    w.set_remote_paired(Rc::new(VecModel::<SharedString>::default()).into());
    w.on_remote_set(|on| {
        with_app(|app| {
            if on {
                start(app);
            } else {
                stop(app);
            }
        })
    });
    w.on_remote_autostart_set(|on| {
        with_app(|app| {
            app.settings.borrow_mut().remote_autostart = on;
            library::save_settings(app);
            app.window.set_remote_autostart(on);
        })
    });
    w.on_remote_new_code(|| {
        with_app(|app| {
            if let Some(r) = app.remote.borrow().as_ref() {
                r.auth.new_code_now();
            }
            show(app);
        })
    });
    w.on_remote_forget(|i| {
        with_app(|app| {
            if let Some(r) = app.remote.borrow().as_ref()
                && let Some(p) = r.auth.paired().get(i as usize)
            {
                r.auth.forget(&p.id);
            }
            show(app);
        })
    });
    w.on_remote_forget_all(|| {
        with_app(|app| {
            if let Some(r) = app.remote.borrow().as_ref() {
                r.auth.forget_all();
            }
            show(app);
        })
    });
}

/// A profile was opened: the remote comes back only if this profile asked for it.
pub fn profile_opened(app: &Rc<App>, autostart: bool) {
    app.window.set_remote_autostart(autostart);
    if autostart {
        start(app);
    } else {
        show(app);
    }
}

/// The profile was closed: its remote, and so its port, go with it.
pub fn profile_closed(app: &App) {
    app.remote.borrow_mut().take();
}

pub fn start(app: &Rc<App>) {
    if app.remote.borrow().is_some() {
        return;
    }
    let Some(folder) = app.folder.borrow().clone() else {
        return;
    };
    let auth = Arc::new(Auth::open(Some(Path::new(&folder))));
    let session = Arc::clone(&app.session);
    let hooks = {
        let session = Arc::clone(&app.session);
        Hooks {
            // The phone moved the volume: the player now, the slider and the saved setting on the UI thread.
            set_volume: Box::new(move |v| {
                session.player().set_volume(v / 100.0);
                let _ = slint::invoke_from_event_loop(move || {
                    with_app(|app| {
                        app.window.set_volume(v);
                        app.settings.borrow_mut().volume = v;
                    })
                });
            }),
        }
    };
    let started = Remote::start(
        bind_address(),
        session,
        Arc::clone(&app.source),
        Arc::clone(&auth),
        Arc::clone(&app.feed),
        hooks,
    );
    match started {
        Ok(remote) => {
            *app.remote.borrow_mut() = Some(Running {
                remote,
                auth,
                shown: Cell::new(u64::MAX),
                signature: Cell::new(0),
            });
            app.window.set_remote_note("".into());
        }
        Err(e) => {
            app.window
                .set_remote_note(format!("Couldn't start the phone remote: {e}").into());
        }
    }
    show(app);
}

/// Every address on this computer; the server then answers only private peers. `MOTE_TEST_REMOTE=loopback` listens
/// on this computer alone, for checking inside the real app without Windows' firewall asking.
fn bind_address() -> IpAddr {
    if std::env::var_os("MOTE_TEST_REMOTE").is_some_and(|v| v == "loopback") {
        IpAddr::V4(Ipv4Addr::LOCALHOST)
    } else {
        IpAddr::V4(Ipv4Addr::UNSPECIFIED)
    }
}

fn stop(app: &Rc<App>) {
    app.remote.borrow_mut().take();
    app.window.set_remote_note("".into());
    show(app);
}

/// Draws the switch's state: the address and QR code, the pairing code, and who is paired.
fn show(app: &App) {
    let w = &app.window;
    let running = app.remote.borrow();
    let Some(r) = running.as_ref() else {
        w.set_remote_on(false);
        return;
    };
    r.shown.set(r.auth.changes());
    w.set_remote_on(true);
    w.set_remote_code(r.auth.code().into());
    match net::own_address() {
        Some(ip) => {
            let url = format!("http://{ip}:{}", r.remote.port());
            w.set_remote_address(url.as_str().into());
            w.set_remote_qr(qr(&url));
        }
        None => {
            w.set_remote_address("No home network found".into());
            w.set_remote_qr(Image::default());
            w.set_remote_note(
                "Mote couldn't find this computer's address on a home network. Connect to Wi-Fi or Ethernet, then switch the remote off and on."
                    .into(),
            );
        }
    }
    let names: Vec<SharedString> = r
        .auth
        .paired()
        .iter()
        .map(|p| SharedString::from(p.name.as_str()))
        .collect();
    w.set_remote_paired(Rc::new(VecModel::from(names)).into());
}

/// Called with every refresh of the screen: tells a waiting phone when what it shows has changed, and redraws
/// Settings when the pairings changed. Does nothing while the remote is off.
pub fn sync(app: &App, s: &SessionStatus) {
    let running = app.remote.borrow();
    let Some(r) = running.as_ref() else { return };
    let mut sig: u64 = 17;
    let mut mix = |n: u64| sig = sig.wrapping_mul(1_099_511_628_211).wrapping_add(n);
    mix(u64::from(s.player.state == PlayState::Playing));
    mix(s.index.map_or(u64::MAX, |i| i as u64));
    mix(s.queue_version);
    mix(u64::from(s.shuffle));
    mix(s.repeat as u64);
    mix(u64::from(s.loading));
    mix(app.session.player().volume().to_bits().into());
    if let Some(song) = &s.song {
        for b in song.id.bytes() {
            mix(u64::from(b));
        }
    }
    if r.signature.replace(sig) != sig {
        app.feed.bump();
    }
    if r.shown.get() != r.auth.changes() {
        drop(running);
        show(app);
    }
}

/// The address as a QR code, black on white with a wide quiet zone, in whole pixels (drawn pixelated).
fn qr(text: &str) -> Image {
    use qrcode::{Color, QrCode};
    const SCALE: usize = 4;
    const QUIET: usize = 4;
    let Ok(code) = QrCode::new(text.as_bytes()) else {
        return Image::default();
    };
    let n = code.width();
    let side = (n + 2 * QUIET) * SCALE;
    let mut buf = SharedPixelBuffer::<Rgb8Pixel>::new(side as u32, side as u32);
    let colors = code.to_colors();
    let pixels = buf.make_mut_slice();
    for y in 0..side {
        for x in 0..side {
            let (mx, my) = (x / SCALE, y / SCALE);
            let dark = mx >= QUIET
                && my >= QUIET
                && mx < n + QUIET
                && my < n + QUIET
                && colors[(my - QUIET) * n + (mx - QUIET)] == Color::Dark;
            let v = if dark { 0 } else { 255 };
            pixels[y * side + x] = Rgb8Pixel { r: v, g: v, b: v };
        }
    }
    Image::from_rgb8(buf)
}

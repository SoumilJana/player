//! The OS's media controls and media keys, through souvlaki: Windows' media overlay (SMTC), macOS Now Playing and
//! Linux MPRIS. They keep working with the window closed to the tray (rule B1 keeps only audio and media keys
//! running then).

use std::sync::Arc;
use std::time::Duration;

use player_core::audio::PlayState;
use player_core::music::Song;
use player_core::session::{Session, SessionStatus};
use souvlaki::{
    MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig,
    SeekDirection,
};

/// How far the OS's seek buttons jump, when they don't say.
const SEEK_STEP_SECS: f64 = 10.0;

pub struct Media {
    controls: MediaControls,
    /// What was last told to the OS, so it's only told again when something changed.
    song: Option<String>,
    state: Option<PlayState>,
}

impl Media {
    /// Starts the OS's media controls for `window`. `raise` brings the window back when the OS asks.
    pub fn new(
        window: &slint::Window,
        app_name: &str,
        session: Arc<Session>,
        raise: impl Fn() + Send + 'static,
    ) -> Option<Media> {
        let hwnd = window_handle(window);
        if cfg!(windows) && hwnd.is_none() {
            eprintln!("[media] no window handle yet");
            return None;
        }
        let config = PlatformConfig {
            display_name: app_name,
            dbus_name: "player_working_name",
            hwnd,
        };
        let mut controls = match MediaControls::new(config) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("[media] media controls unavailable: {e:?}");
                return None;
            }
        };
        let attached = controls.attach(move |event| handle(&session, event, &raise));
        if let Err(e) = attached {
            eprintln!("[media] media keys unavailable: {e:?}");
            return None;
        }
        Some(Media {
            controls,
            song: None,
            state: None,
        })
    }

    /// Tells the OS what's playing, when it changed.
    pub fn update(&mut self, status: &SessionStatus) {
        let id = status.song.as_ref().map(|s| s.id.clone());
        if id != self.song {
            self.song = id;
            if let Some(song) = status.song.as_ref() {
                self.set_metadata(song, status);
            }
            self.state = None; // Say the state again with the new song.
        }
        let state = if status.song.is_some() {
            status.player.state
        } else {
            PlayState::Idle
        };
        if Some(state) != self.state {
            self.state = Some(state);
            let progress = Some(MediaPosition(Duration::from_secs_f64(
                status.player.position_secs.max(0.0),
            )));
            let playback = match state {
                PlayState::Playing => MediaPlayback::Playing { progress },
                PlayState::Paused => MediaPlayback::Paused { progress },
                _ => MediaPlayback::Stopped,
            };
            if let Err(e) = self.controls.set_playback(playback) {
                eprintln!("[media] {e:?}");
            }
        }
    }

    fn set_metadata(&mut self, song: &Song, status: &SessionStatus) {
        let duration = status
            .player
            .duration_secs
            .or(song.duration_secs.map(f64::from))
            .map(Duration::from_secs_f64);
        let cover = song.thumbnail.as_deref().map(crate::covers::bigger);
        let metadata = MediaMetadata {
            title: Some(&song.title),
            artist: Some(&song.artists),
            album: song.album.as_deref(),
            cover_url: cover.as_deref(),
            duration,
        };
        if let Err(e) = self.controls.set_metadata(metadata) {
            eprintln!("[media] {e:?}");
        }
    }
}

/// Runs on souvlaki's thread. The session takes commands from any thread.
fn handle(session: &Session, event: MediaControlEvent, raise: &impl Fn()) {
    let player = session.player();
    match event {
        MediaControlEvent::Play => player.play(),
        MediaControlEvent::Pause => player.pause(),
        MediaControlEvent::Toggle => session.toggle(),
        MediaControlEvent::Next => session.next(),
        MediaControlEvent::Previous => session.previous(),
        MediaControlEvent::Stop => player.stop(),
        MediaControlEvent::Seek(dir) => seek_by(session, dir, SEEK_STEP_SECS),
        MediaControlEvent::SeekBy(dir, by) => seek_by(session, dir, by.as_secs_f64()),
        MediaControlEvent::SetPosition(MediaPosition(at)) => player.seek(at.as_secs_f64()),
        MediaControlEvent::Raise => raise(),
        _ => {}
    }
}

fn seek_by(session: &Session, dir: SeekDirection, secs: f64) {
    let now = session.player().status().position_secs;
    let to = match dir {
        SeekDirection::Forward => now + secs,
        SeekDirection::Backward => now - secs,
    };
    session.player().seek(to.max(0.0));
}

/// The native window handle souvlaki needs on Windows (its media overlay is tied to a window).
#[cfg(windows)]
fn window_handle(window: &slint::Window) -> Option<*mut std::ffi::c_void> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let handle = window.window_handle();
    match handle.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get() as *mut std::ffi::c_void),
        _ => None,
    }
}

#[cfg(not(windows))]
fn window_handle(_: &slint::Window) -> Option<*mut std::ffi::c_void> {
    None
}

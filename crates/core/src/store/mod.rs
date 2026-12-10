//! What the app keeps on this computer: profiles, and each profile's library and settings.
//!
//! Everything lives in one folder ([`data_dir`]); nothing is sent anywhere (RULES.md B2, B3), except the YouTube Music
//! sign-in, which goes to music.youtube.com only.
//!
//! ```text
//! <data dir>/profiles.json          the profiles and which was used last
//! <data dir>/profiles/<id>/library.db   likes, playlists, plays (SQLite)
//! <data dir>/profiles/<id>/settings.json
//! <data dir>/profiles/<id>/youtube-account.json   the YouTube Music sign-in, if any (deleted on sign-out)
//! <data dir>/covers/                 cover art, shared by all profiles, capped (covers.rs)
//! ```

pub mod account;
pub mod covers;
pub mod library;
pub mod profiles;
pub mod settings;

use std::path::PathBuf;

/// The folder's name.
const FOLDER: &str = "Mote";
/// The folder's name before the app was named; [`data_dir`] moves it once.
const OLD_FOLDER: &str = "player-working-name";

/// Where the app keeps its data: `MOTE_DATA_DIR` if set (tests, portable use), else the OS's place for app data
/// (`%APPDATA%` on Windows, `~/Library/Application Support` on macOS, `$XDG_DATA_HOME` or `~/.local/share` on Linux).
pub fn data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("MOTE_DATA_DIR") {
        return PathBuf::from(dir);
    }
    let home = || std::env::var_os("HOME").map(PathBuf::from);
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        home().map(|h| h.join("Library").join("Application Support"))
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| home().map(|h| h.join(".local").join("share")))
    };
    let base = base.unwrap_or_else(std::env::temp_dir);
    let dir = base.join(FOLDER);
    let old = base.join(OLD_FOLDER);
    if !dir.exists() && old.is_dir() {
        // Best effort: if the move fails, the app starts with no profiles and the old folder stays untouched.
        let _ = std::fs::rename(&old, &dir);
    }
    dir
}

/// Seconds since 1970, from this computer's clock.
pub fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Bytes a file or folder takes on disk (0 when it isn't there).
pub fn disk_size(path: &std::path::Path) -> u64 {
    let Ok(meta) = std::fs::metadata(path) else {
        return 0;
    };
    if meta.is_file() {
        return meta.len();
    }
    std::fs::read_dir(path)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| disk_size(&e.path()))
        .sum()
}

//! A profile's settings, kept in its folder as `settings.json`.

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::music::Quality;

/// How streams are chosen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum QualitySetting {
    /// From the measured network speed: lower when it can't keep up, back up when it recovers.
    #[default]
    Auto,
    Fixed(Quality),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub quality: QualitySetting,
    /// 0–100.
    pub volume: f32,
    /// Plays older than this many months are folded into monthly counts (0: never).
    pub keep_plays_months: u32,
    /// When the queue ends, songs like the last ones keep playing.
    pub autoplay: bool,
    /// The phone remote starts with the profile (off unless the owner turns it on: RULES B1).
    pub remote_autostart: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            quality: QualitySetting::Auto,
            volume: 80.0,
            keep_plays_months: 12,
            autoplay: true,
            remote_autostart: false,
        }
    }
}

impl Settings {
    fn path(folder: &Path) -> PathBuf {
        folder.join("settings.json")
    }

    /// The saved settings; defaults when there are none or they can't be read.
    pub fn load(folder: &Path) -> Settings {
        std::fs::read(Self::path(folder))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, folder: &Path) -> io::Result<()> {
        let json = serde_json::to_vec_pretty(self).map_err(io::Error::other)?;
        super::profiles::write_atomic(&Self::path(folder), &json)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_and_fill_in_new_fields() {
        let dir = std::env::temp_dir().join(format!("player-test-settings-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(Settings::load(&dir), Settings::default());
        let s = Settings {
            quality: QualitySetting::Fixed(Quality::Low),
            volume: 40.0,
            keep_plays_months: 0,
            autoplay: false,
            remote_autostart: true,
        };
        s.save(&dir).unwrap();
        assert_eq!(Settings::load(&dir), s);
        // A file from an older version, without the newer fields.
        std::fs::write(dir.join("settings.json"), br#"{"volume": 55.0}"#).unwrap();
        let old = Settings::load(&dir);
        assert_eq!(old.volume, 55.0);
        assert_eq!(old.quality, QualitySetting::Auto);
        assert!(old.autoplay, "autoplay is on unless switched off");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

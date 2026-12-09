//! The app's core: player, audio engine, music sources, lyrics and library.
//! It has no UI, so it can be tested on its own. See PLAN.md for the phases.

pub mod audio;
pub mod music;
pub mod queue;
pub mod session;
pub mod youtube;

/// Placeholder until the app is named (RULES.md A4: it must not be "Prism").
pub const APP_NAME: &str = "Player (working name)";

/// Shown on the About page and in the README (RULES.md A2, A5, A6).
pub const NOTICE: &str = "Unofficial. Based on Prism by Yigder, but not made or supported by him. \
Not affiliated with Google, YouTube, Spotify or Apple.";

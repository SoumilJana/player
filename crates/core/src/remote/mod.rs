//! The phone remote (Phase 3f): a small web page on the home network that controls what's playing. It exists only
//! while the owner has it switched on (RULES B1): the thread, the port and the page all go with the switch. It
//! answers only addresses on the user's own network (B2) and keeps pairing keys only as hashes (B3).

pub mod auth;
pub mod net;
mod server;

pub use server::{Feed, Hooks, Remote};

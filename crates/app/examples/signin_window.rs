//! Opens the "Sign in with Google" window for a few seconds, to see that it comes up: `cargo run --example
//! signin_window`. Prints how it ended; never prints a cookie.
#![cfg(windows)]
#[allow(dead_code)]
#[path = "../src/webview.rs"]
mod webview;

fn main() {
    let dir = std::env::temp_dir().join("mote-signin-window-test");
    let (tx, rx) = std::sync::mpsc::channel();
    webview::open(&dir, move |outcome| {
        let _ = tx.send(match outcome {
            webview::Outcome::SignedIn(c) => {
                format!("signed in ({} characters of cookies)", c.len())
            }
            other => format!("{other:?}"),
        });
    });
    match rx.recv_timeout(std::time::Duration::from_secs(12)) {
        Ok(text) => println!("The window ended: {text}"),
        Err(_) => println!("The window stayed open for 12 s, as it should while nobody signs in."),
    }
    webview::clear(&dir);
    std::thread::sleep(std::time::Duration::from_secs(3));
    println!("Folder left: {}", dir.join("webview").exists());
}

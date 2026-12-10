//! The phone remote over a real loopback connection: it refuses what it should, pairs with the right code, controls
//! the session, wakes a waiting page on a change, and gives its port back when stopped. Needs a sound device (for the
//! session); without one (CI) it does nothing.

use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use mote_core::audio::Player;
use mote_core::music::{MusicSource, Song, SourceError};
use mote_core::remote::auth::Auth;
use mote_core::remote::{Feed, Hooks, Remote};
use mote_core::session::Session;

struct Fake;

impl MusicSource for Fake {
    fn search_songs(&self, q: &str) -> Result<Vec<Song>, SourceError> {
        Ok(vec![Song {
            id: format!("id-{q}"),
            title: format!("Song {q}"),
            artists: "Test".into(),
            album: None,
            duration_secs: Some(10),
            thumbnail: None,
        }])
    }
    fn stream(
        &self,
        _: &str,
        _: mote_core::music::Quality,
    ) -> Result<mote_core::music::Stream, SourceError> {
        Err(SourceError::Unplayable("test".into()))
    }
    fn forget_stream(&self, _: &str) {}
}

struct Reply {
    status: u16,
    cookie: Option<String>,
    body: String,
}

fn request(
    port: u16,
    host: &str,
    method: &str,
    path: &str,
    extra: &[(&str, &str)],
    body: &str,
) -> Reply {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let mut head = format!(
        "{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\nContent-Length: {}\r\n",
        body.len()
    );
    for (k, v) in extra {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    s.write_all(head.as_bytes()).unwrap();
    s.write_all(body.as_bytes()).unwrap();
    let mut raw = String::new();
    let _ = s.read_to_string(&mut raw);
    let (head, body) = raw.split_once("\r\n\r\n").unwrap_or((&raw, ""));
    let status = head
        .split_whitespace()
        .nth(1)
        .and_then(|c| c.parse().ok())
        .unwrap_or(0);
    let cookie = head
        .lines()
        .find(|l| l.to_ascii_lowercase().starts_with("set-cookie:"))
        .and_then(|l| l.split_once(':'))
        .map(|(_, v)| v.trim().split(';').next().unwrap().to_owned());
    Reply {
        status,
        cookie,
        body: body.to_owned(),
    }
}

/// A running remote, its pairings, its change feed, the session it controls, and the volume the phone last set.
type Rig = (Remote, Arc<Auth>, Arc<Feed>, Arc<Session>, Arc<AtomicU32>);

fn start() -> Option<Rig> {
    let Ok(player) = Player::new() else {
        eprintln!("no sound device: skipped");
        return None;
    };
    player.set_volume(0.0);
    let session = Arc::new(Session::new(player, Arc::new(Fake)));
    session.set_autoplay(false);
    let auth = Arc::new(Auth::open(None));
    let feed = Arc::new(Feed::default());
    let volume = Arc::new(AtomicU32::new(0));
    let v = Arc::clone(&volume);
    let remote = Remote::start(
        IpAddr::V4(Ipv4Addr::LOCALHOST),
        Arc::clone(&session),
        Arc::new(Fake),
        Arc::clone(&auth),
        Arc::clone(&feed),
        Hooks {
            set_volume: Box::new(move |x| v.store(x as u32, Ordering::SeqCst)),
        },
    )
    .expect("starts");
    Some((remote, auth, feed, session, volume))
}

#[test]
fn refuses_strangers_pairs_controls_and_stops() {
    let Some((mut remote, auth, feed, _session, volume)) = start() else {
        return;
    };
    let port = remote.port();
    let host = format!("127.0.0.1:{port}");

    // The page is public; nothing else is.
    assert_eq!(request(port, &host, "GET", "/", &[], "").status, 200);
    assert_eq!(
        request(port, &host, "GET", "/api/state", &[], "").status,
        401
    );
    // A page on another site pointing its name here (wrong Host), or posting from another origin.
    assert_eq!(
        request(port, "evil.example.com", "GET", "/", &[], "").status,
        403
    );
    let wrong_origin = [("Origin", "https://evil.example.com")];
    assert_eq!(
        request(port, &host, "POST", "/api/pair", &wrong_origin, "{}").status,
        403
    );

    // A wrong code, then the right one.
    assert_eq!(
        request(
            port,
            &host,
            "POST",
            "/api/pair",
            &[],
            r#"{"code":"000000"}"#
        )
        .status,
        403
    );
    let body = format!(r#"{{"code":"{}","name":"Test phone"}}"#, auth.code());
    let paired = request(port, &host, "POST", "/api/pair", &[], &body);
    assert_eq!(paired.status, 200);
    let cookie = paired.cookie.expect("a key is set");
    let with_key = [("Cookie", cookie.as_str())];

    let state = request(port, &host, "GET", "/api/state", &with_key, "");
    assert_eq!(state.status, 200);
    assert!(state.body.contains("\"queue\":[]"), "{}", state.body);

    // Control: the volume goes to the app's hook; a seek or a bad action does no harm.
    let r = request(
        port,
        &host,
        "POST",
        "/api/control",
        &with_key,
        r#"{"action":"volume","value":42}"#,
    );
    assert_eq!(r.status, 200);
    assert_eq!(volume.load(Ordering::SeqCst), 42);
    assert_eq!(
        request(
            port,
            &host,
            "POST",
            "/api/control",
            &with_key,
            r#"{"action":"nonsense"}"#
        )
        .status,
        200
    );
    assert_eq!(
        request(
            port,
            &host,
            "POST",
            "/api/queue",
            &with_key,
            r#"{"action":"remove","index":99}"#
        )
        .status,
        200
    );

    // Search, then play a result the page names by id; an id we never offered is refused.
    let found = request(port, &host, "GET", "/api/search?q=abc", &with_key, "");
    assert!(found.body.contains("id-abc"), "{}", found.body);
    assert_eq!(
        request(
            port,
            &host,
            "POST",
            "/api/play",
            &with_key,
            r#"{"id":"made-up","mode":"now"}"#
        )
        .status,
        404
    );
    assert_eq!(
        request(
            port,
            &host,
            "POST",
            "/api/play",
            &with_key,
            r#"{"id":"id-abc","mode":"last"}"#
        )
        .status,
        200
    );

    // A page waiting for a change is woken by one, and let go on stop.
    let seen = feed.version();
    let waiter = {
        let (h, c) = (host.clone(), cookie.clone());
        std::thread::spawn(move || {
            let t = Instant::now();
            let r = request(
                port,
                &h,
                "GET",
                &format!("/api/state?seen={seen}"),
                &[("Cookie", c.as_str())],
                "",
            );
            (r.status, t.elapsed())
        })
    };
    std::thread::sleep(Duration::from_millis(300));
    feed.bump();
    let (status, took) = waiter.join().unwrap();
    assert_eq!(status, 200);
    assert!(
        took < Duration::from_secs(5),
        "woke on the change, not the timeout: {took:?}"
    );

    let seen = feed.version();
    let held = {
        let c = cookie.clone();
        let h = host.clone();
        std::thread::spawn(move || {
            request(
                port,
                &h,
                "GET",
                &format!("/api/state?seen={seen}"),
                &[("Cookie", c.as_str())],
                "",
            )
            .status
        })
    };
    std::thread::sleep(Duration::from_millis(300));
    let t = Instant::now();
    remote.stop();
    assert!(
        t.elapsed() < Duration::from_secs(5),
        "stop doesn't wait out the long poll"
    );
    let _ = held.join();
    assert!(
        TcpStream::connect(("127.0.0.1", port)).is_err(),
        "the port is closed after stop"
    );
}

#[test]
fn a_forgotten_browser_is_refused() {
    let Some((remote, auth, _feed, _session, _volume)) = start() else {
        return;
    };
    let port = remote.port();
    let host = format!("127.0.0.1:{port}");
    let body = format!(r#"{{"code":"{}"}}"#, auth.code());
    let cookie = request(port, &host, "POST", "/api/pair", &[], &body)
        .cookie
        .unwrap();
    let with_key = [("Cookie", cookie.as_str())];
    assert_eq!(
        request(port, &host, "GET", "/api/state", &with_key, "").status,
        200
    );
    let id = auth.paired()[0].id.clone();
    auth.forget(&id);
    assert_eq!(
        request(port, &host, "GET", "/api/state", &with_key, "").status,
        401
    );
}

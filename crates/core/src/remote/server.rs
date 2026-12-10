//! The phone remote's server: a blocking `tiny_http` loop on one thread, a short-lived thread for each request, and
//! a change counter the page waits on (long-poll), so nothing runs on a timer while the phone is idle.

use std::collections::HashMap;
use std::io::{self, Read};
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use tiny_http::{Header, Method, Request, Response, Server};

use super::auth::{Auth, PairResult};
use super::net;
use crate::audio::PlayState;
use crate::music::{MusicSource, Song};
use crate::queue::Repeat;
use crate::session::Session;

const PORT: u16 = 47320;
const COOKIE: &str = "mote_remote";
const MAX_WORKERS: usize = 16;
const MAX_BODY: u64 = 8 * 1024;
/// How long a page waits for a change before asking again.
const POLL: Duration = Duration::from_secs(25);
const MAX_QUEUE_SHOWN: usize = 300;

const PAGE: &str = include_str!("page/index.html");
const CSS: &str = include_str!("page/remote.css");
const JS: &str = include_str!("page/remote.js");

/// Counts changes to what's playing, and wakes whoever waits for the next one. The app bumps it when the song, the
/// queue, play/pause, shuffle, repeat or volume change; nothing bumps it for the moving position.
#[derive(Default)]
pub struct Feed {
    version: Mutex<u64>,
    changed: Condvar,
}

impl Feed {
    pub fn bump(&self) {
        *self.version.lock().unwrap_or_else(|e| e.into_inner()) += 1;
        self.changed.notify_all();
    }

    pub fn version(&self) -> u64 {
        *self.version.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Waits until the version is not `seen`, `running` goes false, or `timeout` passes; returns the version.
    fn wait(&self, seen: u64, timeout: Duration, running: &AtomicBool) -> u64 {
        let end = Instant::now() + timeout;
        let mut v = self.version.lock().unwrap_or_else(|e| e.into_inner());
        while *v == seen && running.load(Ordering::SeqCst) {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            v = self
                .changed
                .wait_timeout(v, left)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        *v
    }
}

/// What the remote needs from the app that the core doesn't own.
pub struct Hooks {
    /// The phone moved the volume (0–100). The app sets the player, the slider and the saved setting.
    pub set_volume: Box<dyn Fn(f32) + Send + Sync>,
}

struct Ctx {
    session: Arc<Session>,
    source: Arc<dyn MusicSource>,
    auth: Arc<Auth>,
    feed: Arc<Feed>,
    hooks: Hooks,
    running: AtomicBool,
    port: u16,
    /// The last search's songs, so the page can ask for one by id and never hands us a song of its own making.
    found: Mutex<Vec<Song>>,
    busy: AtomicUsize,
}

pub struct Remote {
    ctx: Arc<Ctx>,
    server: Option<Arc<Server>>,
    thread: Option<JoinHandle<()>>,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

impl Remote {
    /// Starts listening on `bind` (the first free port from 47320). `Err` when no port can be had.
    pub fn start(
        bind: IpAddr,
        session: Arc<Session>,
        source: Arc<dyn MusicSource>,
        auth: Arc<Auth>,
        feed: Arc<Feed>,
        hooks: Hooks,
    ) -> io::Result<Remote> {
        let mut found = None;
        for port in PORT..PORT + 20 {
            if let Ok(server) = Server::http(SocketAddr::new(bind, port)) {
                found = Some((server, port));
                break;
            }
        }
        let Some((server, port)) = found else {
            return Err(io::Error::new(
                io::ErrorKind::AddrInUse,
                "no free port for the phone remote",
            ));
        };
        let server = Arc::new(server);
        let ctx = Arc::new(Ctx {
            session,
            source,
            auth,
            feed,
            hooks,
            running: AtomicBool::new(true),
            port,
            found: Mutex::new(Vec::new()),
            busy: AtomicUsize::new(0),
        });
        let (s, c) = (Arc::clone(&server), Arc::clone(&ctx));
        let thread = std::thread::Builder::new()
            .name("remote".into())
            .spawn(move || accept(&s, &c))?;
        Ok(Remote {
            ctx,
            server: Some(server),
            thread: Some(thread),
        })
    }

    pub fn port(&self) -> u16 {
        self.ctx.port
    }

    /// Closes the port and ends the thread; pages waiting for a change are let go.
    pub fn stop(&mut self) {
        self.ctx.running.store(false, Ordering::SeqCst);
        if let Some(server) = self.server.take() {
            server.unblock();
            self.ctx.feed.bump();
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
            // The last hold on the listening socket: dropping it gives the port back.
            drop(server);
        }
    }
}

impl Drop for Remote {
    fn drop(&mut self) {
        self.stop();
    }
}

fn accept(server: &Server, ctx: &Arc<Ctx>) {
    while ctx.running.load(Ordering::SeqCst) {
        let Ok(request) = server.recv() else { break };
        if !ctx.running.load(Ordering::SeqCst) {
            break;
        }
        // Each request on its own thread, so a page waiting for a change doesn't hold up the others.
        if ctx.busy.fetch_add(1, Ordering::SeqCst) >= MAX_WORKERS {
            ctx.busy.fetch_sub(1, Ordering::SeqCst);
            let _ = request.respond(Response::empty(503));
            continue;
        }
        let c = Arc::clone(ctx);
        let spawned = std::thread::Builder::new()
            .name("remote-request".into())
            .spawn(move || {
                handle(&c, request);
                c.busy.fetch_sub(1, Ordering::SeqCst);
            });
        if spawned.is_err() {
            ctx.busy.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

type Reply = Response<io::Cursor<Vec<u8>>>;

fn header(name: &str, value: &str) -> Header {
    Header::from_bytes(name.as_bytes(), value.as_bytes()).expect("a valid header")
}

fn with_security(r: Reply, type_: &str) -> Reply {
    r.with_header(header("Content-Type", type_))
        .with_header(header("Cache-Control", "no-store"))
        .with_header(header("X-Content-Type-Options", "nosniff"))
        .with_header(header("Referrer-Policy", "no-referrer"))
        .with_header(header(
            "Content-Security-Policy",
            "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' https: data:; \
             connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
        ))
}

fn text(status: u16, type_: &str, body: &str) -> Reply {
    with_security(Response::from_string(body).with_status_code(status), type_)
}

fn json_reply(status: u16, v: &Value) -> Reply {
    text(status, "application/json; charset=utf-8", &v.to_string())
}

fn header_value(req: &Request, name: &str) -> Option<String> {
    req.headers()
        .iter()
        .find(|h| h.field.as_str().as_str().eq_ignore_ascii_case(name))
        .map(|h| h.value.as_str().to_owned())
}

fn handle(ctx: &Ctx, mut req: Request) {
    let reply = route(ctx, &mut req);
    let _ = req.respond(reply);
}

fn route(ctx: &Ctx, req: &mut Request) -> Reply {
    // Only the owner's own network, and only by our own address.
    let Some(peer) = req.remote_addr().map(SocketAddr::ip) else {
        return text(403, "text/plain", "no");
    };
    if !net::is_private(peer) {
        return text(403, "text/plain", "no");
    }
    let host = header_value(req, "Host").unwrap_or_default();
    if !net::host_ok(&host, ctx.port) {
        return text(403, "text/plain", "no");
    }
    let post = *req.method() == Method::Post;
    if !post && *req.method() != Method::Get {
        return text(405, "text/plain", "no");
    }
    if post && !net::origin_ok(header_value(req, "Origin").as_deref(), &host) {
        return text(403, "text/plain", "no");
    }
    let url = req.url().to_owned();
    let path = url.split('?').next().unwrap_or("/");

    if !path.starts_with("/api/") {
        return match path {
            "/" | "/index.html" => text(200, "text/html; charset=utf-8", PAGE),
            "/remote.css" => text(200, "text/css; charset=utf-8", CSS),
            "/remote.js" => text(200, "text/javascript; charset=utf-8", JS),
            _ => text(404, "text/plain", "not found"),
        };
    }
    let body: Value = if post {
        let mut bytes = Vec::new();
        let _ = req.as_reader().take(MAX_BODY).read_to_end(&mut bytes);
        serde_json::from_slice(&bytes).unwrap_or(Value::Null)
    } else {
        Value::Null
    };
    if path == "/api/pair" {
        return if post {
            pair(ctx, &body, peer)
        } else {
            text(405, "text/plain", "no")
        };
    }
    let token = header_value(req, "Cookie")
        .and_then(|c| net::cookie(&c, COOKIE).map(str::to_owned))
        .unwrap_or_default();
    if !ctx.auth.check(&token) {
        return json_reply(401, &json!({"error": "pair"}));
    }
    match (path, post) {
        ("/api/state", false) => {
            let seen = net::query_value(&url, "seen").and_then(|s| s.parse::<u64>().ok());
            if let Some(seen) = seen {
                ctx.feed.wait(seen, POLL, &ctx.running);
            }
            json_reply(200, &state(ctx))
        }
        ("/api/search", false) => search(ctx, &net::query_value(&url, "q").unwrap_or_default()),
        ("/api/control", true) => {
            control(ctx, &body);
            json_reply(200, &json!({"ok": true}))
        }
        ("/api/queue", true) => {
            queue(ctx, &body);
            json_reply(200, &json!({"ok": true}))
        }
        ("/api/play", true) => play(ctx, &body),
        ("/api/forget", true) => {
            ctx.auth.forget_token(&token);
            json_reply(200, &json!({"ok": true})).with_header(header(
                "Set-Cookie",
                &format!("{COOKIE}=; Path=/; Max-Age=0; HttpOnly; SameSite=Strict"),
            ))
        }
        _ => text(404, "text/plain", "not found"),
    }
}

fn pair(ctx: &Ctx, body: &Value, peer: IpAddr) -> Reply {
    let code = body["code"].as_str().unwrap_or_default();
    let name = body["name"].as_str().unwrap_or_default();
    match ctx.auth.pair(code, name, peer, now_ms()) {
        PairResult::Paired(token) => json_reply(200, &json!({"ok": true})).with_header(header(
            "Set-Cookie",
            &format!("{COOKIE}={token}; Path=/; Max-Age=31536000; HttpOnly; SameSite=Strict"),
        )),
        PairResult::Wrong => json_reply(403, &json!({"error": "wrong"})),
        PairResult::Locked(seconds) => {
            json_reply(429, &json!({"error": "locked", "seconds": seconds}))
        }
    }
}

fn song_json(s: &Song) -> Value {
    json!({
        "id": s.id, "title": s.title, "artists": s.artists,
        "art": s.thumbnail, "secs": s.duration_secs,
    })
}

fn state(ctx: &Ctx) -> Value {
    let st = ctx.session.status();
    let queue = ctx.session.queue();
    let shown: Vec<Value> = queue
        .iter()
        .take(MAX_QUEUE_SHOWN)
        .map(|e| song_json(&e.song))
        .collect();
    let song = st.song.as_ref().map(song_json);
    json!({
        "v": ctx.feed.version(),
        "song": song,
        "playing": st.player.state == PlayState::Playing,
        "loading": st.loading,
        "position": st.player.position_secs,
        "duration": st.player.duration_secs.or_else(|| st.song.as_ref().and_then(|s| s.duration_secs).map(f64::from)),
        "shuffle": st.shuffle,
        "repeat": match st.repeat { Repeat::Off => "off", Repeat::All => "all", Repeat::One => "one" },
        "volume": (ctx.session.player().volume() * 100.0).round(),
        "index": st.index,
        "queue": shown,
        "message": st.message,
    })
}

fn control(ctx: &Ctx, body: &Value) {
    let s = &ctx.session;
    let value = body["value"].as_f64().filter(|v| v.is_finite());
    match body["action"].as_str().unwrap_or_default() {
        "toggle" => s.toggle(),
        "play" => {
            if s.player().status().state != PlayState::Playing {
                s.toggle();
            }
        }
        "pause" => {
            if s.player().status().state == PlayState::Playing {
                s.player().pause();
            }
        }
        "next" => s.next(),
        "previous" => s.previous(),
        "shuffle" => s.toggle_shuffle(),
        "repeat" => s.cycle_repeat(),
        "seek" => {
            if let Some(v) = value {
                s.player().seek(v.max(0.0));
            }
        }
        "volume" => {
            if let Some(v) = value {
                (ctx.hooks.set_volume)(v.clamp(0.0, 100.0) as f32);
            }
        }
        _ => return,
    }
    // Play, pause and volume don't tell the session's listener; the page that asked must see them at once.
    ctx.feed.bump();
}

fn queue(ctx: &Ctx, body: &Value) {
    let s = &ctx.session;
    let len = s.queue().len();
    let index = body["index"]
        .as_u64()
        .map(|i| i as usize)
        .filter(|&i| i < len);
    match (body["action"].as_str().unwrap_or_default(), index) {
        ("jump", Some(i)) => s.jump(i),
        ("remove", Some(i)) => s.remove(i),
        ("clear", _) => s.clear_queue(),
        _ => return,
    }
    ctx.feed.bump();
}

fn search(ctx: &Ctx, q: &str) -> Reply {
    let q: String = q.trim().chars().take(200).collect();
    if q.is_empty() {
        return json_reply(200, &json!({"songs": []}));
    }
    match ctx.source.search_songs(&q) {
        Ok(songs) => {
            let out: Vec<Value> = songs.iter().map(song_json).collect();
            *ctx.found.lock().unwrap_or_else(|e| e.into_inner()) = songs;
            json_reply(200, &json!({"songs": out}))
        }
        Err(e) => json_reply(502, &json!({"error": e.to_string()})),
    }
}

fn play(ctx: &Ctx, body: &Value) -> Reply {
    let id = body["id"].as_str().unwrap_or_default();
    let found = ctx.found.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let by_id: HashMap<&str, usize> = found
        .iter()
        .enumerate()
        .rev()
        .map(|(i, s)| (s.id.as_str(), i))
        .collect();
    let Some(&i) = by_id.get(id) else {
        return json_reply(404, &json!({"error": "search again"}));
    };
    let song = found[i].clone();
    match body["mode"].as_str().unwrap_or("now") {
        // The tapped song first, the rest of the results after it, like tapping a result on the laptop.
        "now" => ctx.session.play(found, i),
        "next" => ctx.session.add_next(song),
        "last" => ctx.session.add_last(song),
        "radio" => ctx.session.start_radio(song),
        _ => return json_reply(400, &json!({"error": "mode"})),
    }
    ctx.feed.bump();
    json_reply(200, &json!({"ok": true}))
}

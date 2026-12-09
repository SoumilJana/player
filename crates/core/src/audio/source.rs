//! Where audio bytes come from: a local file or an HTTP(S) URL.
//!
//! A URL is read by a network thread of its own ([`ReadAhead`]), which keeps up to [`READ_AHEAD`] bytes ready in
//! front of the decoder, fetched as short range requests. So the engine thread doesn't wait on the network for every
//! read, memory stays bounded (rule B1), and seeking never downloads the whole file.
//!
//! YouTube's servers (`googlevideo.com/videoplayback`) slow long open-ended reads down to playback speed, and want
//! the range in the query string, as a POST. Short ranges asked that way arrive at full line speed. This follows
//! Prism's `YouTubeStreamInterceptor` (`data/stream/StreamResolver.kt`).

use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use reqwest::blocking::{Client, Response};
use reqwest::header::{
    ACCEPT_ENCODING, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, RANGE, USER_AGENT,
};
use reqwest::{StatusCode, Url};
use symphonia::core::formats::probe::Hint;
use symphonia::core::io::MediaSource;

use super::AudioError;

/// Bytes asked for in one request.
const CHUNK: u64 = 512 * 1024;
/// Bytes kept fetched in front of the decoder: about 100 s of a 160 kbps stream.
const READ_AHEAD: u64 = 2 * 1024 * 1024;
/// Bytes kept behind the decoder, for the small backward seeks demuxers make.
const KEEP_BEHIND: u64 = 256 * 1024;
/// How long a read waits for the network before giving up.
const READ_TIMEOUT: Duration = Duration::from_secs(30);
/// A read that waits this long for the network, mid-stream, counts as a stall.
const STALL: Duration = Duration::from_millis(500);

/// The download speed last measured, smoothed (kbps; 0 until a chunk was timed).
static NET_KBPS: AtomicU32 = AtomicU32::new(0);
/// Reads that had to wait for the network mid-stream ([`STALL`]).
static STALLS: AtomicU64 = AtomicU64::new(0);

/// How the network has been keeping up with streaming, for "Auto" quality.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NetStats {
    /// The smoothed download speed, if one was measured yet.
    pub kbps: Option<u32>,
    /// Times playback had to wait for the network mid-song, since the app started.
    pub stalls: u64,
}

pub fn net_stats() -> NetStats {
    let kbps = NET_KBPS.load(Ordering::Relaxed);
    NetStats {
        kbps: (kbps > 0).then_some(kbps),
        stalls: STALLS.load(Ordering::Relaxed),
    }
}

/// Adds one timed download to the smoothed speed.
fn note_speed(bytes: usize, took: Duration) {
    // A short tail chunk says little about the network.
    if bytes < 64 * 1024 || took.is_zero() {
        return;
    }
    let sample =
        (bytes as f64 * 8.0 / 1000.0 / took.as_secs_f64()).min(f64::from(u32::MAX / 4)) as u32;
    let old = NET_KBPS.load(Ordering::Relaxed);
    let new = if old == 0 {
        sample
    } else {
        (old * 2 + sample) / 3
    };
    NET_KBPS.store(new.max(1), Ordering::Relaxed);
}
/// What YouTube's servers expect from a desktop browser (Prism's `DESKTOP_UA`).
const DESKTOP_UA: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:140.0) Gecko/20100101 Firefox/140.0";

/// Opens `input` (a file path or an `http://` / `https://` URL) and guesses a format hint from it.
pub fn open(input: &str) -> Result<(Box<dyn MediaSource>, Hint), AudioError> {
    let input = clean_input(input);
    if is_url(input) {
        let src = ReadAhead::open(input)?;
        let mut hint = Hint::new();
        if let Some(mime) = src.mime.as_deref() {
            hint.mime_type(mime);
        }
        if let Some(ext) = url_extension(input) {
            hint.with_extension(ext);
        }
        Ok((Box::new(src), hint))
    } else {
        let path = Path::new(input);
        let file = File::open(path).map_err(|e| AudioError::Open(format!("{input}: {e}")))?;
        let mut hint = Hint::new();
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(ext);
        }
        Ok((Box::new(file), hint))
    }
}

/// Trims spaces and the quotes Windows' "Copy as path" puts around a path.
pub fn clean_input(input: &str) -> &str {
    input.trim().trim_matches('"').trim()
}

pub fn is_url(input: &str) -> bool {
    let lower = input.get(..8).unwrap_or(input).to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

fn url_extension(url: &str) -> Option<&str> {
    let path = url.split(['?', '#']).next()?;
    let last = path.rsplit('/').next()?;
    let (_, ext) = last.rsplit_once('.')?;
    (!ext.is_empty() && ext.len() <= 5).then_some(ext)
}

/// A YouTube stream URL, which wants its ranges asked for YouTube's way.
fn is_googlevideo(url: &Url) -> bool {
    url.host_str()
        .is_some_and(|h| h.ends_with(".googlevideo.com"))
        && url.path().starts_with("/videoplayback")
}

fn query(url: &Url, key: &str) -> Option<String> {
    url.query_pairs()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.into_owned())
}

fn client() -> Result<Client, AudioError> {
    Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(READ_TIMEOUT)
        .build()
        .map_err(|e| AudioError::Open(e.to_string()))
}

/// How the network thread gets bytes.
enum Fetch {
    /// The server takes range requests: each chunk is a request of its own.
    Ranged {
        client: Client,
        url: Url,
        youtube: bool,
        /// YouTube's request counter (`rn`).
        requests: AtomicU64,
    },
    /// The server ignores ranges: one response read in order, which can't seek.
    Stream(Response),
}

impl Fetch {
    /// Bytes `from..=to` (or from `from` to the end).
    fn range(&mut self, from: u64, to: Option<u64>) -> io::Result<Vec<u8>> {
        match self {
            Fetch::Ranged {
                client,
                url,
                youtube,
                requests,
            } => {
                // googlevideo sometimes turns a request away once (HTTP 403); one quick retry usually works.
                for attempt in 0..2 {
                    let resp = if *youtube {
                        youtube_request(client, url, requests, from, to)
                    } else {
                        let range = match to {
                            Some(to) => format!("bytes={from}-{to}"),
                            None => format!("bytes={from}-"),
                        };
                        client.get(url.clone()).header(RANGE, range).send()
                    }
                    .map_err(io::Error::other)?;
                    let status = resp.status();
                    if status == StatusCode::FORBIDDEN && attempt == 0 {
                        std::thread::sleep(Duration::from_millis(350));
                        continue;
                    }
                    if status == StatusCode::RANGE_NOT_SATISFIABLE {
                        return Ok(Vec::new()); // Asked from the end on: nothing more.
                    }
                    if !status.is_success() {
                        return Err(io::Error::other(format!("HTTP {status} at byte {from}")));
                    }
                    if !*youtube && from > 0 && status != StatusCode::PARTIAL_CONTENT {
                        return Err(io::Error::other("server ignored the range request"));
                    }
                    let mut bytes = Vec::with_capacity(to.map_or(CHUNK, |t| t + 1 - from) as usize);
                    resp.take(to.map_or(u64::MAX, |t| t + 1 - from))
                        .read_to_end(&mut bytes)?;
                    return Ok(bytes);
                }
                unreachable!("the loop returns on its second attempt")
            }
            Fetch::Stream(resp) => {
                let mut bytes = Vec::with_capacity(CHUNK as usize);
                Read::by_ref(resp).take(CHUNK).read_to_end(&mut bytes)?;
                Ok(bytes)
            }
        }
    }
}

/// The POST googlevideo expects for a range: `range` and `rn` in the query, and the client's user agent.
fn youtube_request(
    client: &Client,
    url: &Url,
    requests: &AtomicU64,
    from: u64,
    to: Option<u64>,
) -> reqwest::Result<Response> {
    let mut url = url.clone();
    let others: Vec<(String, String)> = url
        .query_pairs()
        .filter(|(k, _)| k != "range" && k != "rn")
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    let n = requests.fetch_add(1, Ordering::Relaxed) + 1;
    url.query_pairs_mut()
        .clear()
        .extend_pairs(others)
        .append_pair(
            "range",
            &format!("{from}-{}", to.map(|t| t.to_string()).unwrap_or_default()),
        )
        .append_pair("rn", &n.to_string());
    let agent = if query(&url, "c").as_deref() == Some("VISIONOS") {
        crate::youtube::VISIONOS_USER_AGENT
    } else {
        DESKTOP_UA
    };
    client
        .post(url)
        .header(USER_AGENT, agent)
        .header(ACCEPT_ENCODING, "identity")
        .body(vec![0x78, 0])
        .send()
}

struct State {
    /// File offset of `buf[0]`.
    start: u64,
    buf: VecDeque<u8>,
    /// Where the decoder reads next.
    pos: u64,
    /// Bumped on every restart, so a fetch under way for the old place is thrown away.
    generation: u64,
    /// Everything up to the end has been fetched.
    eof: bool,
    error: Option<String>,
    /// The reader was dropped: the network thread ends.
    closed: bool,
}

impl State {
    fn end(&self) -> u64 {
        self.start + self.buf.len() as u64
    }
}

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// A seekable reader over HTTP, fed by a network thread that stays [`READ_AHEAD`] bytes in front.
pub struct ReadAhead {
    shared: Arc<Shared>,
    len: Option<u64>,
    seekable: bool,
    mime: Option<String>,
}

impl ReadAhead {
    fn open(input: &str) -> Result<Self, AudioError> {
        let url = Url::parse(input).map_err(|e| AudioError::Open(format!("{input}: {e}")))?;
        let client = client()?;
        let mut first = Vec::new();
        let (fetch, len, seekable, mime) = if is_googlevideo(&url) {
            let len = query(&url, "clen").and_then(|v| v.parse().ok());
            let mime = query(&url, "mime");
            let fetch = Fetch::Ranged {
                client,
                url,
                youtube: true,
                requests: AtomicU64::new(0),
            };
            (fetch, len, true, mime)
        } else {
            let resp = client
                .get(url.clone())
                .header(RANGE, format!("bytes=0-{}", CHUNK - 1))
                .send()
                .map_err(|e| AudioError::Open(format!("{input}: {e}")))?;
            let status = resp.status();
            if !status.is_success() {
                return Err(AudioError::Open(format!("{input}: HTTP {status}")));
            }
            let header = |name| {
                resp.headers()
                    .get(name)
                    .and_then(|v: &reqwest::header::HeaderValue| v.to_str().ok())
                    .map(str::to_owned)
            };
            let mime =
                header(CONTENT_TYPE).map(|v| v.split(';').next().unwrap_or(&v).trim().to_owned());
            if status == StatusCode::PARTIAL_CONTENT {
                // "bytes 0-999/1000" → 1000
                let len = header(CONTENT_RANGE).and_then(|v| v.rsplit('/').next()?.parse().ok());
                resp.take(CHUNK)
                    .read_to_end(&mut first)
                    .map_err(|e| AudioError::Open(format!("{input}: {e}")))?;
                let fetch = Fetch::Ranged {
                    client,
                    url,
                    youtube: false,
                    requests: AtomicU64::new(0),
                };
                (fetch, len, true, mime)
            } else {
                let len = header(CONTENT_LENGTH).and_then(|v| v.parse().ok());
                (Fetch::Stream(resp), len, false, mime)
            }
        };
        let eof = len.is_some_and(|l| first.len() as u64 >= l);
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                start: 0,
                buf: first.into(),
                pos: 0,
                generation: 0,
                eof,
                error: None,
                closed: false,
            }),
            changed: Condvar::new(),
        });
        let thread_shared = Arc::clone(&shared);
        std::thread::Builder::new()
            .name("audio-net".into())
            .spawn(move || fetch_loop(&thread_shared, fetch, len))
            .map_err(|e| AudioError::Open(e.to_string()))?;
        Ok(ReadAhead {
            shared,
            len,
            seekable,
            mime,
        })
    }
}

/// The network thread: keeps the buffer [`READ_AHEAD`] bytes in front of the reader, one chunk at a time.
fn fetch_loop(shared: &Shared, mut fetch: Fetch, len: Option<u64>) {
    loop {
        let (generation, from) = {
            let mut st = shared.lock();
            loop {
                if st.closed {
                    return;
                }
                if st.error.is_none() && !st.eof && st.end() < st.pos + READ_AHEAD {
                    break (st.generation, st.end());
                }
                st = shared.changed.wait(st).unwrap_or_else(|e| e.into_inner());
            }
        };
        let to = from + CHUNK - 1;
        let to = len.map_or(to, |l| to.min(l.saturating_sub(1)));
        let started = Instant::now();
        let got = fetch.range(from, Some(to));
        if let Ok(bytes) = &got {
            note_speed(bytes.len(), started.elapsed());
        }
        let mut st = shared.lock();
        if st.generation != generation {
            continue; // The reader jumped elsewhere while this was on its way.
        }
        match got {
            Ok(bytes) => {
                st.eof = bytes.is_empty() || len.is_some_and(|l| from + bytes.len() as u64 >= l);
                st.buf.extend(bytes);
                // Drop what is well behind the reader.
                let behind = st.pos.saturating_sub(st.start);
                if behind > KEEP_BEHIND {
                    let drop = (behind - KEEP_BEHIND).min(st.buf.len() as u64);
                    st.buf.drain(..drop as usize);
                    st.start += drop;
                }
            }
            Err(e) => st.error = Some(e.to_string()),
        }
        shared.changed.notify_all();
    }
}

impl Read for ReadAhead {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        let began = Instant::now();
        let deadline = began + READ_TIMEOUT;
        let mut jumped = false;
        let mut st = self.shared.lock();
        loop {
            let end = st.end();
            if st.pos >= st.start && st.pos < end {
                let at = (st.pos - st.start) as usize;
                let n = out.len().min(st.buf.len() - at);
                let (a, b) = st.buf.as_slices();
                if at < a.len() {
                    let first = n.min(a.len() - at);
                    out[..first].copy_from_slice(&a[at..at + first]);
                    out[first..n].copy_from_slice(&b[..n - first]);
                } else {
                    out[..n].copy_from_slice(&b[at - a.len()..at - a.len() + n]);
                }
                if !jumped && st.pos > 0 && began.elapsed() >= STALL {
                    STALLS.fetch_add(1, Ordering::Relaxed);
                }
                st.pos += n as u64;
                self.shared.changed.notify_all(); // There may be room to fetch more now.
                return Ok(n);
            }
            if self.len.is_some_and(|l| st.pos >= l) || (st.eof && st.pos >= end) {
                return Ok(0);
            }
            // Further than the chunk on its way, or behind what's kept: start again from there.
            if st.pos < st.start || st.pos > end + CHUNK {
                if !self.seekable {
                    return Err(io::Error::new(
                        io::ErrorKind::Unsupported,
                        "this URL can't seek",
                    ));
                }
                jumped = true;
                st.start = st.pos;
                st.buf.clear();
                st.eof = false;
                st.error = None;
                st.generation += 1;
                self.shared.changed.notify_all();
            } else if let Some(e) = &st.error {
                return Err(io::Error::other(e.clone()));
            }
            let now = Instant::now();
            if now >= deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "the stream stopped arriving",
                ));
            }
            st = self
                .shared
                .changed
                .wait_timeout(st, deadline - now)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }
}

impl Seek for ReadAhead {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let mut st = self.shared.lock();
        let new = match to {
            SeekFrom::Start(p) => Some(p),
            SeekFrom::Current(d) => st.pos.checked_add_signed(d),
            SeekFrom::End(d) => self.len.and_then(|len| len.checked_add_signed(d)),
        }
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid seek"))?;
        if new != st.pos && !self.seekable && (new < st.start || new > st.end()) {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "this URL can't seek",
            ));
        }
        // Only the position moves; the next read fetches from there if it isn't buffered.
        st.pos = new;
        self.shared.changed.notify_all();
        Ok(new)
    }
}

impl MediaSource for ReadAhead {
    fn is_seekable(&self) -> bool {
        self.seekable
    }

    fn byte_len(&self) -> Option<u64> {
        self.len
    }
}

impl Drop for ReadAhead {
    fn drop(&mut self) {
        self.shared.lock().closed = true;
        self.shared.changed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_windows_copy_as_path() {
        assert_eq!(
            clean_input("  \"C:\\Music\\a b.mp3\"  "),
            "C:\\Music\\a b.mp3"
        );
    }

    #[test]
    fn detects_urls_and_extensions() {
        assert!(is_url("HTTPS://example.com/a.mp3"));
        assert!(!is_url("C:\\a.mp3"));
        assert_eq!(
            url_extension("https://x.org/dir/song.flac?x=1"),
            Some("flac")
        );
        assert_eq!(url_extension("https://x.org/stream"), None);
    }

    #[test]
    fn recognises_youtube_stream_urls() {
        let yt =
            Url::parse("https://rr1---sn-abc.googlevideo.com/videoplayback?clen=10&c=VISIONOS")
                .unwrap();
        assert!(is_googlevideo(&yt));
        assert_eq!(query(&yt, "clen").as_deref(), Some("10"));
        assert!(!is_googlevideo(
            &Url::parse("https://example.com/videoplayback").unwrap()
        ));
    }
}

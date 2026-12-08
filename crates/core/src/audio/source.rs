//! Where audio bytes come from: a local file or a direct HTTP(S) URL.
//!
//! URLs are read with HTTP range requests, so seeking never downloads the whole file and memory stays bounded
//! (rule B1). Symphonia's `MediaSourceStream` adds its own small read buffer on top.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;
use std::time::Duration;

use reqwest::blocking::{Client, Response};
use reqwest::header::{ACCEPT_RANGES, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, RANGE};
use symphonia::core::formats::probe::Hint;
use symphonia::core::io::MediaSource;

use super::AudioError;

/// Opens `input` (a file path or an `http://` / `https://` URL) and guesses a format hint from it.
pub fn open(input: &str) -> Result<(Box<dyn MediaSource>, Hint), AudioError> {
    let input = clean_input(input);
    if is_url(input) {
        let src = HttpSource::open(input)?;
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

/// A seekable reader over HTTP. Each seek drops the open response and the next read asks for `Range: bytes=pos-`.
struct HttpSource {
    client: Client,
    url: String,
    pos: u64,
    len: Option<u64>,
    seekable: bool,
    mime: Option<String>,
    resp: Option<Response>,
}

impl HttpSource {
    fn open(url: &str) -> Result<Self, AudioError> {
        let client = Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|e| AudioError::Open(e.to_string()))?;
        let mut src = HttpSource {
            client,
            url: url.to_owned(),
            pos: 0,
            len: None,
            seekable: false,
            mime: None,
            resp: None,
        };
        let resp = src
            .request(0)
            .map_err(|e| AudioError::Open(format!("{url}: {e}")))?;
        let headers = resp.headers();
        let header = |name| {
            headers
                .get(name)
                .and_then(|v: &reqwest::header::HeaderValue| v.to_str().ok())
        };
        if resp.status() == reqwest::StatusCode::PARTIAL_CONTENT {
            src.seekable = true;
            // "bytes 0-999/1000" → 1000
            src.len = header(CONTENT_RANGE).and_then(|v| v.rsplit('/').next()?.parse().ok());
        } else {
            src.seekable = header(ACCEPT_RANGES) == Some("bytes");
            src.len = header(CONTENT_LENGTH).and_then(|v| v.parse().ok());
        }
        src.mime = header(CONTENT_TYPE).map(|v| v.split(';').next().unwrap_or(v).trim().to_owned());
        src.resp = Some(resp);
        Ok(src)
    }

    fn request(&self, from: u64) -> io::Result<Response> {
        let resp = self
            .client
            .get(&self.url)
            .header(RANGE, format!("bytes={from}-"))
            .send()
            .map_err(io::Error::other)?;
        let status = resp.status();
        if !status.is_success() {
            return Err(io::Error::other(format!("HTTP {status}")));
        }
        if from > 0 && status != reqwest::StatusCode::PARTIAL_CONTENT {
            return Err(io::Error::other("server ignored the range request"));
        }
        Ok(resp)
    }
}

impl Read for HttpSource {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.len.is_some_and(|len| self.pos >= len) {
            return Ok(0);
        }
        // One retry: a dropped connection resumes from the current position.
        for attempt in 0..2 {
            if self.resp.is_none() {
                self.resp = Some(self.request(self.pos)?);
            }
            let resp = self.resp.as_mut().expect("response opened above");
            match resp.read(buf) {
                Ok(n) => {
                    self.pos += n as u64;
                    return Ok(n);
                }
                Err(_) if attempt == 0 && self.seekable => self.resp = None,
                Err(e) => return Err(e),
            }
        }
        unreachable!("the loop returns on its second attempt")
    }
}

impl Seek for HttpSource {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let new = match to {
            SeekFrom::Start(p) => Some(p),
            SeekFrom::Current(d) => self.pos.checked_add_signed(d),
            SeekFrom::End(d) => self.len.and_then(|len| len.checked_add_signed(d)),
        }
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid seek"))?;
        if new != self.pos {
            if !self.seekable {
                return Err(io::Error::new(
                    io::ErrorKind::Unsupported,
                    "this URL can't seek",
                ));
            }
            self.resp = None;
            self.pos = new;
        }
        Ok(self.pos)
    }
}

impl MediaSource for HttpSource {
    fn is_seekable(&self) -> bool {
        self.seekable
    }

    fn byte_len(&self) -> Option<u64> {
        self.len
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
}

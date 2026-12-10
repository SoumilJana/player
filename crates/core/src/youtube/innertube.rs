//! Requests to YouTube Music's web API (InnerTube, as the `WEB_REMIX` client), signed out.
//!
//! Port of Prism's `data/innertube/InnerTube.kt`, the signed-out part: the live web client version and a visitor id
//! are read once from music.youtube.com's page, so requests look like the current web app (without a visitor id
//! YouTube answers differently). Then every request is one POST to `youtubei/v1/<endpoint>`.

use std::sync::Mutex;
use std::time::Duration;

use reqwest::blocking::Client;
use reqwest::header::{CONTENT_TYPE, USER_AGENT};
use serde_json::{Value, json};

use crate::music::SourceError;

const ORIGIN: &str = "https://music.youtube.com";
/// A current desktop Chrome, as Prism sends.
const BROWSER: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) \
                       Chrome/140.0.0.0 Safari/537.36";
/// Used until the page tells us the live version (Prism's default, 2026-09).
const FALLBACK_VERSION: &str = "1.20260928.13.00";
const HL: &str = "en";
const GL: &str = "US";

pub(super) struct InnerTube {
    http: Client,
    /// The web client version and visitor id, read on the first request.
    session: Mutex<Option<(String, String)>>,
}

impl InnerTube {
    pub(super) fn new() -> Result<Self, SourceError> {
        let http = Client::builder()
            .timeout(Duration::from_secs(20))
            .build()
            .map_err(|e| SourceError::Service(e.to_string()))?;
        Ok(InnerTube {
            http,
            session: Mutex::new(None),
        })
    }

    /// Sends `body` (with the client context added) to `endpoint`, such as `search` or `browse`.
    pub(super) fn post(&self, endpoint: &str, body: Value) -> Result<Value, SourceError> {
        let (version, visitor) = self.session();
        let mut payload = json!({
            "context": {
                "client": {
                    "clientName": "WEB_REMIX",
                    "clientVersion": version,
                    "hl": HL,
                    "gl": GL,
                    "platform": "DESKTOP",
                    "userAgent": BROWSER,
                },
                "user": {},
            }
        });
        if !visitor.is_empty() {
            payload["context"]["client"]["visitorData"] = Value::from(visitor.as_str());
        }
        if let (Some(p), Value::Object(extra)) = (payload.as_object_mut(), body) {
            p.extend(extra);
        }
        let mut req = self
            .http
            .post(format!("{ORIGIN}/youtubei/v1/{endpoint}?prettyPrint=false"))
            .header(USER_AGENT, BROWSER)
            .header(CONTENT_TYPE, "application/json")
            .header("Origin", ORIGIN)
            .header("Referer", format!("{ORIGIN}/"))
            .header("X-Origin", ORIGIN)
            .header("X-YouTube-Client-Name", "67")
            .header("X-YouTube-Client-Version", version.as_str())
            .body(payload.to_string());
        if !visitor.is_empty() {
            req = req.header("X-Goog-Visitor-Id", visitor.as_str());
        }
        let resp = req
            .send()
            .map_err(|e| SourceError::Network(e.to_string()))?;
        let status = resp.status();
        if !status.is_success() {
            if status.is_client_error() {
                // A stale visitor id or version: read them afresh next time.
                *self.session.lock().unwrap_or_else(|e| e.into_inner()) = None;
            }
            return Err(SourceError::Service(format!(
                "YouTube Music returned HTTP {status}"
            )));
        }
        resp.json().map_err(|e| SourceError::Service(e.to_string()))
    }

    fn session(&self) -> (String, String) {
        let mut slot = self.session.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(s) = slot.as_ref() {
            return s.clone();
        }
        let page = self
            .http
            .get(ORIGIN)
            .header(USER_AGENT, BROWSER)
            .send()
            .and_then(|r| r.text())
            .unwrap_or_default();
        let found = (
            between(&page, "\"INNERTUBE_CLIENT_VERSION\":\"", "\"")
                .unwrap_or(FALLBACK_VERSION)
                .to_owned(),
            between(&page, "\"VISITOR_DATA\":\"", "\"")
                .unwrap_or_default()
                .to_owned(),
        );
        // Kept only when the page answered, so a failed read is tried again on the next request.
        if !page.is_empty() {
            *slot = Some(found.clone());
        }
        found
    }
}

/// The text between `start` and the next `end` in `s`.
fn between<'a>(s: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let from = s.find(start)? + start.len();
    let len = s[from..].find(end)?;
    Some(&s[from..from + len])
}

#[cfg(test)]
mod tests {
    use super::between;

    #[test]
    fn reads_values_from_the_page() {
        let page = r#"ytcfg.set({"INNERTUBE_CLIENT_VERSION":"1.20261201.01.00","VISITOR_DATA":"Cgt4eHg%3D"})"#;
        assert_eq!(
            between(page, "\"INNERTUBE_CLIENT_VERSION\":\"", "\""),
            Some("1.20261201.01.00")
        );
        assert_eq!(
            between(page, "\"VISITOR_DATA\":\"", "\""),
            Some("Cgt4eHg%3D")
        );
        assert_eq!(between(page, "\"MISSING\":\"", "\""), None);
    }
}

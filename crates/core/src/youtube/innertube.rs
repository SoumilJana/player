//! Requests to YouTube Music's web API (InnerTube, as the `WEB_REMIX` client), signed out or signed in.
//!
//! Port of Prism's `data/innertube/InnerTube.kt`: the live web client version and a visitor id are read once from
//! music.youtube.com's page, so requests look like the current web app (without a visitor id YouTube answers
//! differently). Then every request is one POST to `youtubei/v1/<endpoint>`. Signed in, the browser's cookies go with
//! it, with a `SAPISIDHASH` header made from one of them (the scheme ytmusicapi and Prism use), and a brand account's
//! id. The cookies go only to music.youtube.com (RULES B3).

use std::sync::Mutex;
use std::time::Duration;

use reqwest::blocking::Client;
use reqwest::header::{CONTENT_TYPE, USER_AGENT};
use serde_json::{Value, json};

use crate::music::{Credentials, SourceError};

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
    /// The signed-in session, if any.
    credentials: Mutex<Option<Credentials>>,
    /// Set when YouTube refused a signed-in request as "invalid argument" and it went through without the brand
    /// account's delegation (Prism's `plainContext`): kept to for the rest of the session.
    plain: std::sync::atomic::AtomicBool,
}

/// The value of `name` among a `Cookie` header's `a=b; c=d` pairs.
pub(super) fn cookie_value<'a>(cookie: &'a str, name: &str) -> Option<&'a str> {
    cookie.split(';').find_map(|part| {
        let (k, v) = part.split_once('=')?;
        (k.trim() == name).then(|| v.trim())
    })
}

/// `SAPISIDHASH <time>_<sha1("<time> <SAPISID> <origin>")>`, or `None` without the cookie it's made from.
pub(super) fn authorization(cookie: &str, now_secs: u64) -> Option<String> {
    let sapisid =
        cookie_value(cookie, "SAPISID").or_else(|| cookie_value(cookie, "__Secure-3PAPISID"))?;
    let hash = sha1_smol::Sha1::from(format!("{now_secs} {sapisid} {ORIGIN}"))
        .digest()
        .to_string();
    Some(format!("SAPISIDHASH {now_secs}_{hash}"))
}

/// A brand account's id, when the channel in use is one (`DATASYNC_ID` "brand||user").
fn on_behalf_of(data_sync_id: &str) -> Option<&str> {
    let (brand, user) = data_sync_id.split_once("||")?;
    (!brand.is_empty() && !user.is_empty()).then_some(brand)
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
            credentials: Mutex::new(None),
            plain: std::sync::atomic::AtomicBool::new(false),
        })
    }

    pub(super) fn credentials(&self) -> Option<Credentials> {
        self.credentials
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Signs in with `c` (or out): the visitor id is read again, with the cookies, on the next request.
    pub(super) fn set_credentials(&self, c: Option<Credentials>) {
        *self.credentials.lock().unwrap_or_else(|e| e.into_inner()) = c;
        *self.session.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.plain
            .store(false, std::sync::atomic::Ordering::Relaxed);
    }

    /// music.youtube.com's page, with `cookie`: its `DATASYNC_ID` (the channel in use), for a session just pasted.
    pub(super) fn data_sync_id(&self, cookie: &str) -> Result<String, SourceError> {
        let page = self
            .http
            .get(ORIGIN)
            .header(USER_AGENT, BROWSER)
            .header("Cookie", cookie)
            .send()
            .and_then(|r| r.text())
            .map_err(|e| SourceError::Network(e.to_string()))?;
        Ok(between(&page, "\"DATASYNC_ID\":\"", "\"")
            .unwrap_or_default()
            .to_owned())
    }

    /// Sends `body` (with the client context added) to `endpoint`, such as `search` or `browse`.
    pub(super) fn post(&self, endpoint: &str, body: Value) -> Result<Value, SourceError> {
        use std::sync::atomic::Ordering::Relaxed;
        let plain = self.plain.load(Relaxed);
        match self.post_once(endpoint, &body, plain, false) {
            // "Request contains an invalid argument", seen signed in with a brand account YouTube won't take that
            // way: the plain request usually goes through (Prism); keep to it.
            Err(SourceError::Service(m))
                if m.contains("400") && !plain && self.brand().is_some() =>
            {
                let again = self.post_once(endpoint, &body, true, false);
                if again.is_ok() {
                    self.plain.store(true, Relaxed);
                }
                again
            }
            other => other,
        }
    }

    /// The same request without the account, even when signed in (Prism's `postAnonymous`): searches (signed in,
    /// YouTube keeps each in the account's history) and lookups such as an import's hundreds.
    pub(super) fn post_anonymous(&self, endpoint: &str, body: Value) -> Result<Value, SourceError> {
        self.post_once(endpoint, &body, true, true)
    }

    pub(super) fn signed_in(&self) -> bool {
        self.credentials
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some()
    }

    fn brand(&self) -> Option<String> {
        let c = self.credentials.lock().unwrap_or_else(|e| e.into_inner());
        c.as_ref()
            .and_then(|c| on_behalf_of(&c.data_sync_id))
            .map(str::to_owned)
    }

    fn post_once(
        &self,
        endpoint: &str,
        body: &Value,
        plain: bool,
        anonymous: bool,
    ) -> Result<Value, SourceError> {
        let credentials = if anonymous { None } else { self.credentials() };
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
        if let Some(brand) = credentials
            .as_ref()
            .and_then(|c| on_behalf_of(&c.data_sync_id))
            .filter(|_| !plain)
        {
            payload["context"]["user"]["onBehalfOfUser"] = Value::from(brand);
        }
        if let (Some(p), Value::Object(extra)) = (payload.as_object_mut(), body.clone()) {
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
        if let Some(c) = &credentials {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            req = req
                .header("Cookie", c.cookie.as_str())
                .header("X-Goog-AuthUser", c.auth_user.to_string());
            if let Some(auth) = authorization(&c.cookie, now) {
                req = req.header("Authorization", auth);
            }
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
        let mut get = self.http.get(ORIGIN).header(USER_AGENT, BROWSER);
        // Signed in, the account's own visitor id (Prism's `sessionInfo`).
        if let Some(c) = self.credentials() {
            get = get.header("Cookie", c.cookie);
        }
        let page = get.send().and_then(|r| r.text()).unwrap_or_default();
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
    use super::*;

    #[test]
    fn signs_like_the_web_app() {
        let cookie = "HSID=abc; SAPISID=xyz/AbC; __Secure-3PAPISID=other";
        assert_eq!(cookie_value(cookie, "SAPISID"), Some("xyz/AbC"));
        // sha1("1700000000 xyz/AbC https://music.youtube.com"), as ytmusicapi makes it.
        // sha1 of that text, worked out apart (Python's hashlib).
        let expected = "dc5e21b1fd71e204ede8ba3381a5321735d073ce";
        assert_eq!(
            authorization(cookie, 1_700_000_000).unwrap(),
            format!("SAPISIDHASH 1700000000_{expected}")
        );
        assert_eq!(expected.len(), 40);
        assert!(authorization("HSID=abc", 1).is_none());
        assert_eq!(on_behalf_of("1234||5678"), Some("1234"));
        assert_eq!(on_behalf_of("||5678"), None);
        assert_eq!(on_behalf_of("5678"), None);
    }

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

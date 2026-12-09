//! A playable stream URL for a video id, without signing in.
//!
//! Port of the first step of Prism's `data/stream/StreamResolver.kt` (`directFormats`) and its
//! `InnerTube.visionOsPlayer`: one `player` request as YouTube's visionOS app, whose stream URLs need no signature or
//! "n" solving and which googlevideo serves whole. A visitor id is asked for once and kept; a bot check gets one fresh
//! id and one more try.
//!
//! Not ported yet: NewPipe's anonymous fallback (Java only) and the signed-in clients with yt-dlp's EJS solver, which
//! come with sign-in in Phase 3. Songs the visionOS answer won't play fail with the reason YouTube gives.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use reqwest::blocking::Client as Http;
use reqwest::header::{CONTENT_TYPE, USER_AGENT};
use serde_json::{Value, json};

use super::VISIONOS_USER_AGENT;
use crate::music::{SourceError, Stream};

const API: &str = "https://www.youtube.com/youtubei/v1";
/// The visionOS app version asked as (NewPipe 0.26.5's, as in Prism). If YouTube stops answering it, newer NewPipe
/// releases' `ClientsConstants` have the current one.
const VISIONOS_VERSION: &str = "1.02";
const HL: &str = "en";
const GL: &str = "US";
/// A stream URL is taken as expired this long before YouTube says, so it isn't used right at its end.
const EXPIRY_MARGIN: Duration = Duration::from_secs(10 * 60);

/// What's needed to ask YouTube: the HTTP client and the visitor id, shared by every request.
#[derive(Clone)]
pub(super) struct Client {
    http: Http,
    visitor: Arc<Mutex<Option<String>>>,
}

pub(super) struct Resolver {
    client: Client,
    cache: HashMap<String, Stream>,
}

impl Resolver {
    pub(super) fn new() -> Result<Self, SourceError> {
        let http = Http::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(20))
            .build()
            .map_err(|e| SourceError::Network(e.to_string()))?;
        Ok(Resolver {
            client: Client {
                http,
                visitor: Arc::default(),
            },
            cache: HashMap::new(),
        })
    }

    pub(super) fn client(&self) -> Client {
        self.client.clone()
    }

    pub(super) fn cached(&mut self, id: &str) -> Option<Stream> {
        let now = Instant::now();
        self.cache.retain(|_, s| s.expires > now);
        self.cache.get(id).cloned()
    }

    pub(super) fn store(&mut self, id: &str, stream: &Stream) {
        self.cache.insert(id.to_owned(), stream.clone());
    }

    pub(super) fn forget(&mut self, id: &str) {
        self.cache.remove(id);
    }
}

fn post(
    client: &Client,
    endpoint: &str,
    body: Value,
    visitor: Option<&str>,
) -> Result<Value, SourceError> {
    let mut payload = json!({
        "context": {
            "client": {
                "clientName": "VISIONOS",
                "clientVersion": VISIONOS_VERSION,
                "clientScreen": "WATCH",
                "platform": "MOBILE",
                "deviceMake": "Apple",
                "deviceModel": "RealityDevice14,1",
                "osName": "visionOS",
                "osVersion": "25.6.0.23O471",
                "hl": HL,
                "gl": GL,
                "utcOffsetMinutes": 0,
            }
        }
    });
    if let Some(v) = visitor {
        payload["context"]["client"]["visitorData"] = Value::from(v);
    }
    if let (Some(p), Value::Object(extra)) = (payload.as_object_mut(), body) {
        p.extend(extra);
    }
    let mut req = client
        .http
        .post(format!("{API}/{endpoint}?prettyPrint=false"))
        .header(USER_AGENT, VISIONOS_USER_AGENT)
        .header(CONTENT_TYPE, "application/json")
        .header("X-Goog-Api-Format-Version", "2")
        .header("X-YouTube-Client-Name", "101")
        .header("X-YouTube-Client-Version", VISIONOS_VERSION)
        .body(payload.to_string());
    if let Some(v) = visitor {
        req = req.header("X-Goog-Visitor-Id", v);
    }
    let resp = req
        .send()
        .map_err(|e| SourceError::Network(e.to_string()))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(SourceError::Service(format!(
            "YouTube returned HTTP {status}"
        )));
    }
    resp.json().map_err(|e| SourceError::Service(e.to_string()))
}

fn visitor(client: &Client) -> Result<String, SourceError> {
    let mut slot = client.visitor.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(v) = slot.as_ref() {
        return Ok(v.clone());
    }
    let res = post(client, "visitor_id", json!({}), None)?;
    let v = res["responseContext"]["visitorData"]
        .as_str()
        .ok_or_else(|| SourceError::Service("no visitor id".into()))?
        .to_owned();
    *slot = Some(v.clone());
    Ok(v)
}

fn player_answer(client: &Client, id: &str) -> Result<Value, SourceError> {
    let body = json!({ "videoId": id, "contentCheckOk": true, "racyCheckOk": true });
    let res = post(client, "player", body.clone(), Some(&visitor(client)?))?;
    let bot_check = res["playabilityStatus"]["status"] == "LOGIN_REQUIRED"
        && res["playabilityStatus"]["reason"]
            .as_str()
            .is_some_and(|r| r.to_ascii_lowercase().contains("bot"));
    if !bot_check {
        return Ok(res);
    }
    *client.visitor.lock().unwrap_or_else(|e| e.into_inner()) = None;
    post(client, "player", body, Some(&visitor(client)?))
}

/// Asks YouTube for `id`'s streams and picks the audio one to play. Blocking.
pub(super) fn resolve(client: &Client, id: &str) -> Result<Stream, SourceError> {
    let res = player_answer(client, id)?;
    parse(&res, Instant::now())
}

/// One audio format of a player answer.
#[derive(Clone, Debug, PartialEq)]
pub struct AudioChoice {
    pub mime: String,
    pub codec: Option<String>,
    /// YouTube's nominal bitrate (0 when it gave none).
    pub kbps: u32,
    /// The original audio, not a dubbed track.
    pub original: bool,
}

impl AudioChoice {
    fn opus(&self) -> bool {
        self.codec
            .as_deref()
            .map_or(self.mime.contains("webm"), |c| {
                c.to_ascii_lowercase().contains("opus")
            })
    }

    fn nominal(&self) -> u32 {
        if self.kbps > 0 { self.kbps } else { 128 }
    }

    /// Opus at 128 kbps sounds about as good as AAC at 160–170 kbps, so it counts for 1.3 times its bitrate.
    fn worth(&self) -> f64 {
        f64::from(self.nominal()) * if self.opus() { 1.3 } else { 1.0 }
    }
}

/// Which audio format to play: the best by [`AudioChoice::worth`], Opus first when equal. A dubbed track is only
/// used when there's nothing else. Port of Prism's `AudioPick.pick` at its "High" quality, the default on Wi-Fi.
pub fn pick_audio(choices: &[AudioChoice]) -> Option<usize> {
    let mut usable: Vec<usize> = (0..choices.len())
        .filter(|&i| choices[i].original)
        .collect();
    if usable.is_empty() {
        usable = (0..choices.len()).collect();
    }
    usable.into_iter().max_by(|&a, &b| {
        let (a, b) = (&choices[a], &choices[b]);
        a.worth()
            .total_cmp(&b.worth())
            .then(a.opus().cmp(&b.opus()))
    })
}

fn parse(res: &Value, now: Instant) -> Result<Stream, SourceError> {
    let status = res["playabilityStatus"]["status"].as_str().unwrap_or("");
    if status != "OK" {
        let reason = res["playabilityStatus"]["reason"]
            .as_str()
            .unwrap_or("YouTube didn't say why");
        return Err(SourceError::Unplayable(format!("{reason} ({status})")));
    }
    let details = &res["videoDetails"];
    if details["isLive"] == true || details["isLive"] == "true" {
        return Err(SourceError::Unplayable(
            "live streams can't play yet".into(),
        ));
    }
    let data = &res["streamingData"];
    let mut choices = Vec::new();
    let mut urls = Vec::new();
    let mut lengths = Vec::new();
    for f in data["adaptiveFormats"].as_array().into_iter().flatten() {
        let Some(mime_full) = f["mimeType"].as_str() else {
            continue;
        };
        let protected = f["drmFamilies"].as_array().is_some_and(|d| !d.is_empty());
        if !mime_full.starts_with("audio/") || protected {
            continue;
        }
        let Some(url) = f["url"].as_str() else {
            continue; // Ciphered: needs the player JS, which comes with sign-in.
        };
        if url.contains("&n=") || url.contains("?n=") {
            continue; // An "n" to solve, or it plays at a crawl.
        }
        let mime = mime_full
            .split(';')
            .next()
            .unwrap_or(mime_full)
            .trim()
            .to_owned();
        let codec = mime_full
            .split("codecs=\"")
            .nth(1)
            .and_then(|c| c.split(['"', ',']).next())
            .map(|c| c.trim().to_owned());
        let bitrate = f["averageBitrate"]
            .as_u64()
            .or_else(|| f["bitrate"].as_u64())
            .unwrap_or(0);
        let original = f["audioTrack"]["audioIsDefault"] != false;
        choices.push(AudioChoice {
            mime,
            codec,
            kbps: (bitrate / 1000) as u32,
            original,
        });
        urls.push(url.to_owned());
        lengths.push(
            f["approxDurationMs"]
                .as_str()
                .and_then(|ms| ms.parse::<f64>().ok())
                .map(|ms| ms / 1000.0),
        );
    }
    let pick = pick_audio(&choices).ok_or_else(|| {
        SourceError::Unplayable("no audio stream YouTube lets play signed out".into())
    })?;
    let expires_in = data["expiresInSeconds"]
        .as_str()
        .and_then(|s| s.parse().ok())
        .unwrap_or(3600u64);
    let expires = now + Duration::from_secs(expires_in).saturating_sub(EXPIRY_MARGIN);
    let choice = &choices[pick];
    let length = details["lengthSeconds"]
        .as_str()
        .and_then(|s| s.parse::<f64>().ok());
    Ok(Stream {
        url: urls.swap_remove(pick),
        mime: choice.mime.clone(),
        kbps: choice.kbps,
        duration_secs: lengths[pick].or(length),
        expires,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choice(mime: &str, codec: &str, kbps: u32) -> AudioChoice {
        AudioChoice {
            mime: mime.into(),
            codec: Some(codec.into()),
            kbps,
            original: true,
        }
    }

    #[test]
    fn prefers_opus_at_the_same_tier() {
        // AAC 140 is often nominally a little higher than Opus 251; Opus still wins, as in YouTube Music.
        let c = [
            choice("audio/mp4", "mp4a.40.2", 130),
            choice("audio/webm", "opus", 128),
        ];
        assert_eq!(pick_audio(&c), Some(1));
    }

    #[test]
    fn premium_aac_beats_standard_opus() {
        let c = [
            choice("audio/webm", "opus", 135),
            choice("audio/mp4", "mp4a.40.2", 256),
        ];
        assert_eq!(pick_audio(&c), Some(1));
    }

    #[test]
    fn dubbed_tracks_only_as_a_last_resort() {
        let mut dub = choice("audio/webm", "opus", 160);
        dub.original = false;
        let c = [dub, choice("audio/mp4", "mp4a.40.2", 128)];
        assert_eq!(pick_audio(&c), Some(1));
    }

    #[test]
    fn parses_a_player_answer() {
        let res = json!({
            "playabilityStatus": { "status": "OK" },
            "videoDetails": { "lengthSeconds": "200" },
            "streamingData": {
                "expiresInSeconds": "21540",
                "adaptiveFormats": [
                    { "mimeType": "video/mp4; codecs=\"avc1\"", "url": "https://v", "bitrate": 900000 },
                    { "mimeType": "audio/mp4; codecs=\"mp4a.40.2\"", "url": "https://a140", "bitrate": 130000 },
                    { "mimeType": "audio/webm; codecs=\"opus\"", "url": "https://a251", "averageBitrate": 128000, "approxDurationMs": "200021" },
                    { "mimeType": "audio/webm; codecs=\"opus\"", "signatureCipher": "s=x&url=y", "bitrate": 160000 },
                ]
            }
        });
        let s = parse(&res, Instant::now()).unwrap();
        assert_eq!(s.url, "https://a251");
        assert_eq!(s.mime, "audio/webm");
        assert_eq!(s.duration_secs, Some(200.021));
    }

    #[test]
    fn reports_why_a_song_wont_play() {
        let res = json!({ "playabilityStatus": { "status": "UNPLAYABLE", "reason": "Video unavailable" } });
        let err = parse(&res, Instant::now()).unwrap_err();
        assert_eq!(
            err,
            SourceError::Unplayable("Video unavailable (UNPLAYABLE)".into())
        );
    }
}

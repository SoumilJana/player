# Tech stack research and Prism feature coverage

_Researched 2026-12-07. Versions were checked on crates.io that day. Related: [PLAN.md](PLAN.md), [RULES.md](RULES.md)._

## 1. Prism's technology and our Rust replacement

| Job | Prism (Android, Kotlin) | Our app (Rust) |
|---|---|---|
| User interface | Jetpack Compose + Material 3 | **Slint** |
| Blur / glass effects | Haze | Slint's built-in effects (used sparingly, rule B1) |
| Images and covers | Coil 3 | **image** + our own memory/disk cache |
| Colours from album art | AndroidX Palette | Own small extractor (or **kmeans_colors**) |
| Audio playback | Media3 ExoPlayer | **Symphonia** (decode) + **opus** (Opus) + **cpal** (output) + **rubato** (resample) |
| Sound effects (EQ, normalize, crossfade, pitch) | Prism's own ExoPlayer `AudioProcessor`s | Our own DSP, rewritten from Prism's |
| Media keys / now-playing panel | Media3 MediaSession + notification | **souvlaki** |
| Tray / notifications | Android notification | **tray-icon** + **notify-rust** |
| YouTube Music browsing | Prism's own InnerTube client on OkHttp | **ytmapi-rs** + our own calls on **reqwest** |
| Playable stream URLs | NewPipe Extractor + yt-dlp EJS solver in androidx.javascriptengine | **Port of Prism's resolver** + EJS solver in **rquickjs** |
| Web requests | OkHttp | **reqwest** |
| JSON | kotlinx.serialization | **serde** / **serde_json** |
| Background work | Kotlin coroutines + WorkManager | **tokio** |
| Database | Room (SQLite) | **rusqlite** (bundled SQLite) |
| Settings | AndroidX DataStore | TOML file via **serde** |
| HTML parsing (Genius lyrics, etc.) | jsoup | **scraper** |
| Japanese romanization | Kuromoji | **lindera** |
| Sing (vocal removal model) | ONNX Runtime for Android | **ort** |
| QR codes (Blend) | ZXing + CameraX | **qrcode** (show only, no camera) |
| Devices on Wi-Fi | Android NsdManager | **mdns-sd** |
| Spotify | Prism's own Spotify Web API code | **rspotify** |
| Discord status | Prism's own Discord code | **discord-rich-presence** |
| Sign-in | Android WebView capturing cookies | System browser + cookie import |
| Microphone (recognition) | Android AudioRecord | **cpal** input |
| Widgets, Android Auto, lock screen, TV | Glance, Media3 car, Android TV | Not built |

## 2. Version compatibility

Requires **Rust 1.95 or newer**, because that is Slint's minimum.

| Crate | Pinned version | Last release | Licence | Fits with the others? |
|---|---|---|---|---|
| slint | 1.19.1 | 2026-11-24 | GPL-3.0 (one of three options) | Yes. `windows` 0.62, `image` 0.25, `winit` 0.30 |
| symphonia | 0.6.1 | 2026-08-13 | MPL-2.0 | Yes, used directly (not through rodio) |
| opus | 0.4.0 | 2026-08-23 | MIT/Apache | Yes |
| cpal | 0.18.2 | 2026-08-16 | Apache-2.0 | Yes. `windows` 0.62, same as Slint |
| rubato | 5.1.0 | 2026-11-12 | MIT/Apache | Yes. Note: its 5.x API takes `audioadapter` buffers (re-exported as `rubato::audioadapter_buffers`) |
| rtrb | 0.4.1 | | MIT/Apache | Yes. Added in Phase 1: the lock-free ring buffer between the engine thread and the audio callback |
| souvlaki | 0.9.3 | 2026-10-27 | MIT | Yes. `windows` 0.62; on Linux use the `zbus` feature (zbus 5, same as Slint) |
| tray-icon | 0.28.0 | 2026-12-03 | MIT/Apache | Yes, with Slint's menubar feature off (avoids two `muda` versions) |
| notify-rust | 4.19.0 | 2026-11-08 | MIT/Apache | Partly. On Linux it pulls zbus 6 beside Slint's zbus 5, so slightly bigger |
| ytmapi-rs | 0.3.4 | 2026-11-07 | MIT | Yes. `reqwest` 0.13, `tokio` 1 |
| reqwest | 0.13.5 | 2026-09-08 | MIT/Apache | Yes (matches ytmapi-rs) |
| rquickjs | 0.15.0 | 2026-11-27 | MIT | Yes |
| tokio | 1.54.1 | 2026-10-21 | MIT | Yes |
| tiny_http | 0.12.0 | 2026-12-10 | MIT/Apache-2.0 | Yes. Phone remote server (Phase 3f), blocking, no async |
| qrcode | 0.15.0 | 2026-12-10 | MIT/Apache-2.0 | Yes. The remote's QR code (default features off) |
| getrandom | 0.4.4 | 2026-12-10 | MIT/Apache-2.0 | Yes. Pairing keys and codes (already in the tree through zip) |
| serde / serde_json | 1.0.229 / 1.0.157 | 2026 | MIT/Apache | Yes |
| rusqlite | 0.43.0 (`bundled`) | 2026-11-15 | MIT | Yes |
| image | 0.25.10 | 2026-03-10 | MIT/Apache | Yes (same as Slint) |
| scraper | 0.29.0 | 2026-10-21 | ISC | Yes |
| lindera | 7.3.0 | 2026-12-02 | MIT | Yes. Large dictionary, so load it only when needed |
| qrcode | 0.15.0 | 2026-11-19 | MIT/Apache | Yes |
| mdns-sd | 0.22.1 | 2026-12-02 | MIT/Apache | Yes |
| rspotify | 0.16.1 | 2026-04-25 | MIT | Yes |
| discord-rich-presence | 1.1.0 | 2026-01-26 | MIT | Yes |
| ort | 2.0.0-rc.15 | 2026-10-19 | MIT/Apache | Pre-release only. Optional feature, downloaded on first use |

All licences are compatible with GPL-3.0-or-later (rule A2).

### Conflicts found and how they're avoided
| Conflict | Fix |
|---|---|
| `rodio` 0.23 depends on Symphonia 0.5, which would mean two Symphonia copies | Don't use rodio; use Symphonia 0.6.1 + cpal directly |
| `tray-icon` 0.28 uses `muda` 0.22, but Slint's optional menubar uses `muda` 0.21 | Keep Slint's menubar feature off |
| `notify-rust` uses zbus 6, Slint uses zbus 5 (Linux only) | Accept it for now; replace it later if size matters |
| RustyPipe (originally planned) uses `reqwest` 0.12 | RustyPipe is dropped; everything is on `reqwest` 0.13 |

## 3. Better options found

| Area | Before | After | Why |
|---|---|---|---|
| YouTube Music browsing | RustyPipe 0.11.4 | **ytmapi-rs 0.3.4** | RustyPipe's last release was 2025-04 and its last code change 2025-06, too stale for YouTube. ytmapi-rs is actively released (Nov 2026) |
| Stream URLs | RustyPipe's deciphering | **Port of Prism's stream resolver + yt-dlp EJS solver in rquickjs** | Same method Prism uses, so Yigder's fixes can be followed |
| Opus audio | Assumed in Symphonia | **opus** crate added | Symphonia 0.6 has no Opus decoder. AAC streams work without it |
| UI framework | Slint | **Slint (kept)** | Among the lightest in benchmarks. egui and iced are close; Freya and GPUI are heavier or slower |
| Audio helper | (rodio considered) | **Not used** | Pins an older Symphonia, and isn't needed on top of cpal |
| rusty_ytdl | (considered) | **Not used** | Last release 2024-08 |

## 4. How much of Prism we can bring over

This is an estimate, made by counting 73 features from Prism's README and source code.

| Result | Features | Share |
|---|---|---|
| **Fully** | 58 | **79%** |
| **Partly** | 8 | **11%** |
| **Not possible** | 7 | **10%** |

- **Overall: about 85%**, counting partial features as half.
- **Excluding phone-only features: about 88%** of everything a laptop could have.

### Fully (58)
1. Search, suggestions, result ranking
2. Home (Quick picks, Speed dial, shelves)
3. Explore, charts, moods & genres
4. Album pages
5. Artist pages (incl. bios)
6. Playlist pages
7. YouTube podcasts (speed, skip, resume)
8. RSS podcasts
9. Likes / dislikes, playlist edits
10. YouTube Music uploads
11. Playlists and albums without an account
12. Queue, shuffle, repeat, reorder
13. Smart Shuffle
14. Autoplay and radio
15. Sleep timer
16. Lyrics from 10 sources
17. Word-by-word synced lyrics
18. Lyrics translation and romanization
19. Lyric styles
20. Sing (vocal removal), opt-in
21. DJ mode
22. Crossfade
23. Equalizer
24. Headphone correction (AutoEq)
25. Normalize volume
26. Speed and pitch
27. Lossless playback of own files
28. Spatial audio
29. Daily Mixes / Made for you
30. Release Radar / new from your artists
31. Seasonal and holiday mixes
32. Replay (top songs, artists, genres)
33. Rewind yearly story
34. Listening clock, calendar, milestones, monthly recap
35. Finish the lyric game
36. History search and removal
37. History import (Spotify, YouTube Music, Last.fm)
38. Song recognition
39. Colours from album art
40. Downloads with lyrics and covers
41. Smart downloads
42. Local music files
43. Offline artist pages
44. Chromecast / Google TV casting
45. UPnP / DLNA speakers
46. Browser remote control
47. Last.fm scrobbling
48. Discord status
49. Spotify connection
50. 31 languages
51. Backup and restore
52. Share cards (images)
53. Media keys and OS now-playing (desktop equivalent of the notification)
54. Update check (replaces the APK updater)
55. Onboarding tour
56. Duplicates detection
57. Smart playlists and tags
58. Performance mode (the app is light by default)

### Partly (8)
| Feature | Limitation |
|---|---|
| Sign-in and library sync | Cookie import from the browser instead of an in-app login page |
| Music videos | Needs a video player component, which adds weight. Planned later, optional |
| Immersive mode / lyric video | Fine for lyrics; the moving-video background needs the same video component |
| Animated covers (Canvas) | Same video component |
| Blend | Shows a QR code, but can't scan one (no camera); a code is pasted instead |
| Looks, themes, backgrounds | Fewer heavy blur and glass effects, to stay light (rule B1) |
| Handoff with phones | Must exactly match Prism's protocol to work with the phone app |
| Listen Together with phones | Same protocol-matching work |

### Not possible (7)
Lock-screen player · Android Auto · home-screen widgets · quick-settings tiles · Pause when face down · TV interface ·
voice-assistant search.

## 5. Sources
- crates.io API, version and dependency data for every crate above (checked 2026-12-07)
- RustyPipe repository: <https://codeberg.org/ThetaDev/rustypipe>
- ytmapi-rs: <https://lib.rs/crates/ytmapi-rs>, youtui: <https://github.com/nick42d/youtui>
- Symphonia codec support: <https://docs.rs/crate/symphonia/0.6.1>, <https://docs.rs/symphonia-adapter-libopus>
- UI framework memory and size: <https://zenn.dev/mizugeeks/articles/1019cf2353d343?locale=en>,
  <https://news.ycombinator.com/item?id=50593737>, <https://areweactuallyguiyet.vercel.app/>,
  <https://blog.zortax.de/posts/benchmarking-gui-frameworks>,
  <https://www.pistack.xyz/posts/2026-08-25-rust-gui-frameworks-egui-iced-slint-comparison/>

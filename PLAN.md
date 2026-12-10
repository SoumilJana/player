# Build plan: desktop music app in Rust

_Name: **Mote** (said the British way, rhymes with "boat"; chosen 2026-12-10). It is not "Prism", per [RULES.md](RULES.md) A4._

## 1. Goal

A **lightweight desktop music player for Windows, macOS and Linux**, written in **Rust**. It uses Prism
(`Prism-Fork-WebApp/`, Kotlin, v1.8.5) as its **blueprint**: we re-implement Prism's features and behaviour, and we never copy its Android code.
Every decision is checked against [RULES.md](RULES.md). The rule that drives the design is **B1: ≤ 1% CPU and ≤ 150 MB RAM
while playing minimized**.

## 2. Why Rust, and what we gave up

| Gained | Given up |
|---|---|
| ~30–80 MB RAM and near-zero idle CPU (B1) | Prism's code can't be compiled in. Every feature is written fresh |
| Small installers (~15–30 MB) | Yigder's new features don't arrive automatically (see section 9 for how we track them) |
| No Java runtime to bundle | Slower start: more phases before the app does everything Prism does |
| One native binary per OS | |

## 3. Technology

| Need | Choice | Notes |
|---|---|---|
| UI | **Slint** (declarative, native, GPU or software renderer) | Low memory; redraws only what changes; GPL-3 licence fits ours. Fallback: `iced` |
| Async runtime | `tokio` (small worker pool) | Kept small to save RAM |
| YouTube Music: browse, search, library, playlists | **ytmapi-rs** (MIT, active) | Replaced RustyPipe, which has had no release since 2025-04 (see section 3a) |
| Playable stream URLs | **Our port of Prism's stream resolver** + yt-dlp's EJS solver (`assets/ejs`, Unlicense) run in **rquickjs** | Same method Prism uses today, so we can follow Yigder's fixes when YouTube changes things |
| Our own InnerTube calls ytmapi-rs lacks | `reqwest` + `serde_json` | Port of Prism's `data/innertube/{InnerTube,YouTubeMusic,Parser}.kt` logic |
| Audio decode | **Symphonia** (AAC, MP3, FLAC, Vorbis, ALAC) + **`opus`** (libopus) for Opus | Symphonia 0.6 has no Opus decoder. Start with AAC streams (pure Rust); add Opus for higher quality |
| Audio output | **cpal** | WASAPI (Windows), CoreAudio (macOS), ALSA/PipeWire (Linux) |
| Resampling | `rubato` | |
| DSP (EQ, normalize, crossfade, speed/pitch) | our own, ported from Prism's `playback/*Processor.kt` | Runs in the audio thread with zero allocation |
| Database (history, cache, library) | **SQLite** via `rusqlite` (bundled) | Same idea as Prism's Room schema (`data/db/Database.kt`) |
| Settings | TOML file via `serde` | |
| Lyrics | `reqwest` + our parsers | Port of `data/lyrics/*`: LRCLIB, Better Lyrics, NetEase, KuGou, etc.; LRC/TTML/word timing |
| Images (covers) | `image` + disk cache | Thumbnails decoded at display size only |
| OS media controls | **`souvlaki`** | Windows SMTC, macOS Now Playing, Linux MPRIS, plus media keys |
| Tray | `tray-icon` | Close-to-tray keeps only audio running |
| Spotify import | Web API with the user's own app (PKCE, loopback redirect) | Same approach as Prism's `data/spotify/*`, no server (B2) |
| Apple Music import | Exported playlist files (CSV/XML) first; MusicKit later if a developer token is available | |
| Sign-in to YouTube Music | WebView2 window (`wry`/`tao`, Windows) read for cookies; cookie paste as the fallback. *Changed 2026-12-10: the paste came first, the window followed at once because Prism signs in that way and pasting from DevTools is too much to ask* | Never stores cookies outside the app's data folder (B3) |
| Packaging | `cargo-packager` / `cargo-bundle` | MSI/EXE (Windows), DMG (macOS), AppImage + .deb (Linux) |
| CI | GitHub Actions on Windows, macOS and Ubuntu runners | Builds all installers |

## 3a. Pinned versions (checked on crates.io, 2026-12-07)

Requires **Rust 1.95 or newer** (Slint's minimum).

| Crate | Version | Fits with the others? |
|---|---|---|
| slint | 1.19.1 | Yes. Uses `windows` 0.62, `image` 0.25, `winit` 0.30 |
| symphonia | 0.6.1 | Yes. Use it directly, not through `rodio` (rodio 0.23 still pulls symphonia 0.5, which would mean two copies) |
| opus | 0.4.0 | Yes |
| cpal | 0.18.2 | Yes. `windows` 0.62, same as Slint |
| rubato | 5.1.0 | Yes |
| rtrb | 0.4.1 | Yes (added in Phase 1, lock-free audio ring buffer) |
| souvlaki | 0.9.3 | Yes. `windows` 0.62. On Linux, use its `zbus` feature (shares zbus 5 with Slint) |
| tray-icon | 0.28.0 | Yes. Uses `muda` 0.22; keep Slint's own menubar feature off so `muda` 0.21 isn't also pulled in |
| notify-rust | 4.19.0 | Partly: on Linux it uses zbus 6, which adds a second copy beside Slint's zbus 5. Fine to start with; replace with souvlaki/Slint notifications if size matters |
| ytmapi-rs | 0.3.4 | Yes. Uses `reqwest` 0.13 and `tokio` 1 |
| reqwest | 0.13.5 | Yes (matches ytmapi-rs) |
| rquickjs | 0.15.0 | Yes |
| tokio | 1.54.1 | Yes |
| serde / serde_json | 1.0.229 / 1.0.157 | Yes |
| rusqlite | 0.43.0 (`bundled`) | Yes |
| image | 0.25.10 | Yes (same as Slint) |
| scraper | 0.29.0 | Yes |
| lindera | 7.3.0 | Yes. Its dictionary is large, so load it only when Japanese romanization is on |
| qrcode | 0.15.0 | Yes |
| mdns-sd | 0.22.1 | Yes |
| rspotify | 0.16.1 | Yes |
| discord-rich-presence | 1.1.0 | Yes |
| ort | 2.0.0-rc.15 | Pre-release only, and the biggest dependency. Used only for Sing, behind an optional build feature, downloaded on first use like Prism does |

Rejected or replaced:
- **RustyPipe 0.11.4**: last release 2025-04, last code change 2025-06. Too stale for a service that changes as often as YouTube.
- **rusty_ytdl 0.7.4**: last release 2024-08.
- **rodio**: pins an older Symphonia, and it's not needed on top of cpal.

## 4. Architecture

```
┌──────────────── UI process (Slint) ────────────────┐
│ screens ← view-models ← app state (single store)    │
└──────────────┬──────────────────────────────────────┘
               │ commands / state events (channels)
┌──────────────▼──────────────────────────────────────┐
│ core                                                 │
│  ├─ player: queue, shuffle, repeat, autoplay, radio  │
│  ├─ audio: fetch → decode → DSP chain → crossfade → cpal │
│  ├─ sources: ytmusic (ytmapi-rs + ours), local files │
│  ├─ lyrics: providers + parsers + timing             │
│  ├─ library: SQLite (history, likes, playlists, cache) │
│  ├─ recs: mixes, radio, Replay stats (later phases)  │
│  └─ imports: Spotify, Apple files, YT library        │
└──────────────────────────────────────────────────────┘
```

Workspace layout (new repository, `SoumilJana/<app-name>`):
```
<app>/
  Cargo.toml            workspace
  crates/
    core/               no UI: player, audio, sources, lyrics, library
    app/                Slint UI + main binary
  ui/                   .slint files
  docs/                 PLAN.md, RULES.md, upstream-tracking.md
  .github/workflows/    build + package for 3 OSes
```

**Light by design (B1):**
- When the window is hidden or minimized, the UI stops: no timers, animations, lyric scrolling or image decoding. The
  core keeps playing.
- Audio buffers are bounded (about 10 s ahead). Streams are fetched in ranges, never whole files into RAM.
- Cover cache: in-memory LRU capped at about 20 MB, the rest on disk.
- No background jobs while on battery saver. Sync jobs run at low thread priority.
- A memory/CPU check runs in CI and in a debug overlay, and every release records the numbers.

## 5. Feature map: Prism → the app

| Area | Prism source (blueprint) | Phase |
|---|---|---|
| Search, suggestions, result ranking | `data/innertube/SearchRank.kt`, `YouTubeMusic.kt` | 2 |
| Playback, queue, shuffle, repeat | `playback/PlayerConnection.kt`, `QueueState.kt` | 2 |
| Home, Explore, charts, moods | `ui/screens/HomeScreen.kt`, `ExploreScreen.kt` | 3 |
| Album, artist, playlist, podcast pages | `ui/screens/{Collection,Artist,Podcasts}Screen.kt` | 3 |
| Sign-in, library sync, likes, playlist edits | `data/LibraryRepository.kt`, `ui/screens/LoginScreen.kt` | 3 |
| Synced lyrics (all sources), word-by-word, romanization, translation | `data/lyrics/*`, `ui/player/PlayerLyrics.kt` | 5 |
| Design: themes from album colour, Looks, now playing, cover rows | `ui/theme/*`, `data/looks/*`, `ui/screens/*` | 4 |
| EQ, normalize, AutoEq, speed/pitch | `playback/*Processor.kt`, `data/HeadphoneEq.kt` | 6 |
| Crossfade, DJ mode | `playback/Mix.kt`, `DjMode.kt`, `DjSequencer.kt` | 6 |
| Radio, autoplay (3); Daily Mixes, Release Radar (7) | `data/foryou/*` | 3 / 7 |
| History, Replay, Rewind, milestones | `data/{Replay*,Rewind*,Milestones}.kt` | 7 |
| Import: playlists from Spotify, Apple (3); Last.fm, Takeout history (7) | `data/imports/*`, `data/spotify/*` | 3 / 7 |
| Backup/restore | `data/Backup.kt` | 7 |
| Downloads/offline, local music files | `download/*`, `data/local/*` | 8 |
| Media keys, tray, OS now-playing | (desktop only) | 2 (basic) / 9 |
| Discord status, Last.fm scrobble | `playback/DiscordPresence.kt`, `data/lastfm/LastFm.kt` | 9 |
| Browser remote (phone control) | `connect/RemoteServer.kt`, `WebRemote.kt`, `assets/remote/` | **3f** (moved up, 2026-12-10) |
| Cast / UPnP / Handoff / Listen Together | `connect/*`, `playback/together/*` | 10 (only if it stays light) |
| Sing (vocal removal), song recognition | `playback/sing/*`, `data/recognize/*` | 10 (optional, off by default) |
| Lock screen, Android Auto, widgets, TV | n/a | Not planned |

## 6. Phases

Each phase ends with a build that runs, plus a RULES checklist pass.

| Phase | Delivers | Done when |
|---|---|---|
| **0. Setup** | Rust toolchain, new repo, workspace, CI building an empty window for Win/Mac/Linux, RULES/PLAN in `docs/` | Installers for all three OSes come out of CI |
| **1. Audio core** | Play a local file and a direct URL: Symphonia → cpal, seek, pause, volume, gapless; idle measurements | Plays for 1 hour minimized within B1 targets |
| **2. MVP** | Search (ytmapi-rs) → stream (Prism resolver port) → play; queue; mini player + now playing; media keys; tray | **First usable app:** search a song and play it, controlled from the keyboard's media keys |
| **3. Browse & library** | Local profile (on this computer only, no password); library DB (likes, playlists, history) with a size cap; Home, Explore, album/artist/playlist pages, radio, search tabs; autoplay; audio quality Auto/High/Normal/Low; **easy switching**: paste a YouTube Music, Spotify or Apple Music playlist link, export files, matching with review; optional YouTube Music sign-in last | You switch from another app in a few minutes: your playlists and likes come over and play, and Home → album → play works signed out |
| **4. Design** | A major UI phase of its own, once the basics work: the app made to look and feel great, in the spirit of Prism and Spotify, taking the best ideas from many players. A design system (type, spacing, icons, motion); shelves as rows of covers; a rich now-playing screen; colours from the album art, themes and Looks; mini player; transitions and small animations (only while the window is shown, rule B1) | It looks and feels as good as Prism and Spotify, and still meets B1 |
| **5. Lyrics** | Lyrics from all sources, synced and word-by-word, romanization, translation | Lyrics follow the song within ±100 ms |
| **6. Sound** | EQ, normalize, AutoEq, speed/pitch, crossfade, DJ mode | DSP chain costs < 0.5% CPU |
| **7. Smart** | Mixes, Smart Shuffle, Replay/Rewind, Last.fm history import, backup (playlist imports and autoplay moved to Phase 3) | Mixes come from your own history |
| **8. Offline** | Downloads, local music folders | Plays offline |
| **9. Integrations** | Discord, Last.fm scrobbling, polish of OS integration | |
| **10. Connect** | Cast/UPnP/handoff/Together, only if each passes B1 (the phone remote moved up to 3f) | |
| **11. Extras** | Sing, recognition (opt-in) | |

_Phase 4 (Design) added 2026-12-10 at the user's request: one big design phase after the basics, instead of
restyling a little in each phase. Until then screens stay plain and working; the later phases were renumbered (+1)._

## 7. Risks

| Risk | Mitigation |
|---|---|
| YouTube changes its stream protection and playback breaks | Follow Prism's `data/stream` fixes and update the bundled EJS solver; the source is a swappable trait so a fallback (a user-installed `yt-dlp`) can plug in |
| ytmapi-rs breaks or goes stale | Every call goes through our own `MusicSource` trait; Prism's InnerTube client is the blueprint for replacing any call ourselves |
| A Slint UI can't match Prism's heavy visuals (blur, animated backdrops) | Aim for clean and fast over flashy (B1 wins). Keep a few effects, optional |
| Sign-in to YouTube Music without a heavy embedded browser | *Changed 2026-12-10:* the system's WebView2 (no browser bundled), in a window that exists only while signing in; a pasted cookie stays as the fallback. Linux (WebKitGTK) and macOS (WKWebView) later |
| The rewrite takes long | MVP first (phase 2); features in order of value |
| macOS builds need a Mac to test | CI builds them; testing on a Mac (yours or a friend's) before each release. Signing is optional ($99/yr) |

## 8. Verification

- `cargo test` for parsers (lyrics, search ranking, imports), using Prism's test fixtures in `app/src/test/resources` as reference data.
- B1 measurements per release: CPU % and RAM during one hour of minimized playback on Windows (Task Manager / `perf` script) and macOS (Activity Monitor).
- Manual run-through per phase on Windows, and on macOS and Linux via CI artefacts.
- RULES.md checklist ticked in every release's notes.

## 9. Keeping up with Yigder's Prism

Prism's code can't flow in, but its ideas can:
- `Prism-Fork-WebApp/` stays as a **read-only reference**, with an `upstream` remote set to `Yigder/Prism`.
- Before each of our releases: `git fetch upstream`, read the new `CHANGELOG.md` entries, and log each new feature in
  `docs/upstream-tracking.md` as *port / skip / later*, with the Prism files it touched.
- Never open PRs to Prism (RULES A10).

## 10. Needed on this laptop (Phase 0)

Rust is **not installed** yet. Phase 0 needs:
1. **Visual Studio Build Tools** with the "Desktop development with C++" workload (Rust needs Microsoft's linker on Windows).
2. **rustup**, the official Rust installer from rustup.rs, which installs `cargo` and `rustc`.
3. An app name, so the repository and crate can be created.

## Phase 3 parts (order set 2026-12-10)

| Part | What | Done when |
|---|---|---|
| **3a** ✅ | Local profiles, library DB (likes, playlists, plays), audio quality with Auto, the name Mote | Done 2026-12-10 |
| **3b.1** ✅ | Search tabs (Songs, Albums, Artists, Playlists, Videos); album and artist pages; a back button through pages | Search "coldplay" → artist → album → play |
| **3b.2** ✅ | Playlist pages (any YouTube Music playlist, save to library); song radio ("Start radio") | A radio from any song plays on and on. _Done 2026-12-10, except: saving a YouTube playlist to the library (moved to 3d, with imports) and topping up a radio past its first ~50 songs (comes with autoplay, 3c, which uses the same "more" token)._ |
| **3b.3** ✅ | Home and Explore: shelves, new releases, charts, moods and genres | Opening Mote shows music to play without searching |
| **3b.4** ✅ | Cover cache on disk with a cap (200 MB, oldest first), shown on the Storage page | Covers load from disk the second time; the cap holds |
| **3c** ✅ | Autoplay: when the queue ends, similar songs keep playing (YouTube's radio for the last songs); on by default, a switch in Settings | Music doesn't stop at the end of the queue. _Done 2026-12-10, with radios topped up past ~50 songs; checked in the app._ |
| **3d.1** ✅ | Bring your music, links: the matcher (Prism's `TrackMatcher`), playlist and album links from YouTube Music, Spotify (public embed page: first 100 songs) and Apple Music (public page), review of the doubtful ones, saved as a library playlist; a link pasted in search is recognised | A Spotify playlist link comes over in minutes. _Done 2026-12-10; checked in the app._ |
| **3d.2** | Bring your music, files: Spotify's data download (playlists, liked songs; also playlists over 100), Google Takeout (YouTube Music playlists, likes), Apple Music's export (Library.xml, a playlist as text), any CSV with title and artist (Exportify); chosen with the system's file picker (Slint 1.19 can't take dropped files) | Liked songs from Spotify come over. ✅ checked in the app 2026-12-10 |
| **3e.1** | Optional YouTube Music sign-in: "Sign in with Google" (a WebView2 window on Google's sign-in page, cookies read from its cookie manager; Windows) with a pasted cookie as the collapsed Advanced fallback (kept in the profile's folder, deleted on sign-out, with the window's browsing data); signed-in requests (`SAPISIDHASH`, brand accounts); Home is your own; your likes and library playlists come over through the 3d chooser. Searches and streams stay signed out | Your own YouTube Music library and Home. ✅ checked in the app 2026-12-10 |
| **3e.2** | Spotify for imports by signing in on Spotify's own page in a WebView2 window (Prism's 1.8.7.5 way: `SpotifySession`, `SessionWeb`, `SpotifyWeb`): the page's own token request is answered by Mote, and the library read-only through the web player's GraphQL: liked songs, own and followed playlists, any length, no data download. *Changed 2026-12-10, the owner's choice:* planned as the listener's own developer app (PKCE, loopback); the web-player way needs no setup and reads followed playlists, at the cost of being unofficial and against Spotify's terms (opt-in, warned, read-only) and of codes Spotify changes every few months. Windows only for now | Spotify likes and playlists come over without a download. _Built 2026-12-10; checked in the app by the owner (2026-12-10)._ |
| **3f** (done; checked on a phone 2026-12-10) | Phone remote: a switch in Settings starts a small web page on the home Wi-Fi; the phone opens it (QR code or address), pairs with a 6-digit code, then plays, pauses, skips, seeks, sets volume, edits the queue, searches and plays. Plan below. *Moved up from Phase 10 on 2026-12-10, the owner's request.* | A phone on the same Wi-Fi pairs and controls a song from its browser; switching it off closes the port |

Radio (3b.2) comes early because autoplay (3c) is built on it. Parsing is our own, on the raw answers (ytmapi-rs
only sends the requests): one odd row must never fail a whole page (the "jalebi" search, 2026-12-10).

## Phase 3f plan: phone remote (written 2026-12-10, before any code)

**What:** Prism's "browser remote" (`connect/RemoteServer.kt`, `WebRemote.kt`, `assets/remote/`), re-made in Rust. No app
on the phone: any browser on the same Wi-Fi works. Prism's code is only read; the page and server are written fresh.

**Rules it must pass**
- **B1:** off by default. The server thread, its port and the QR code exist only while the Settings switch is on; off
  closes the port and joins the thread. While on and idle: ~0% CPU (a thread blocked on accept, a long-poll waiting on a
  condition variable, no timers).
- **B2/A7:** no server of ours. It listens only on the user's own network, and only answers private addresses
  (192.168/16, 10/8, 172.16/12, link-local, loopback): anything else is refused before reading the request.
- **B3:** pairing keys are stored only as hashes, in the profile folder. Nothing is sent anywhere.
- **A9:** no service logos in the page. **B5:** new crates are MIT/Apache and listed.

**How (in order)**
1. **Core, `mote-core/src/remote/`** (no UI): `auth.rs` (6-digit code shown in Settings, one code good for one browser,
   32-byte random key in an HttpOnly SameSite=Strict cookie, only its SHA-1/256 hash kept; wrong codes slowed down, 5 misses
   per address then doubling locks, too many in all locks pairing and changes the code; Prism's scheme, our code),
   `server.rs` (blocking `tiny_http` 0.12, MIT/Apache; fixed default port 47320, next free port if taken), `api.rs`
   (routes below). Host and Origin headers must match the address shown, against DNS-rebinding and cross-site posts.
2. **Routes:** `GET /` page; `POST /api/pair`; `GET /api/state` (song, art path, position, duration, playing, shuffle,
   repeat, volume, queue with index); `GET /api/events?seen=N` (long-poll, up to ~25 s, returns when the session's change
   counter moves); `POST /api/control` (play, pause, toggle, next, previous, seek, volume, shuffle, repeat);
   `POST /api/queue` (jump, remove, clear, move); `GET /api/search?q=` (songs only, our own `MusicSource`);
   `POST /api/play` (play now, play next, add to queue, start radio); `GET /api/art?id=` (from the cover cache);
   `POST /api/forget`. All but pair, hello and the page need the cookie.
3. **Change feed:** `Session::set_on_change` has one listener (the screen). Add a small fan-out so the remote can listen
   too; it only bumps a counter and notifies a condvar (no polling, no per-tick work).
4. **The page:** three small files embedded with `include_str!` (target ≤ 30 KB total, no fonts or scripts fetched, works
   offline from the laptop): now playing with cover, a seek bar, transport, volume, queue, search. Colours and spacing in
   CSS variables, so Phase 4 can restyle it in one place. Lyrics come in Phase 5.
5. **Settings UI (Slint):** "Phone remote" switch; when on: the address, a QR code (crate `qrcode` 0.15, MIT/Apache,
   drawn as Slint rectangles, no image decode), the current pairing code, the list of paired browsers with "Forget" and
   "Forget all". Whether it was on is remembered per profile only if the owner turns on "Start with Mote" (default no).
6. **Windows Firewall:** the first listen shows Windows' own allow prompt (private networks only). The Settings text says
   so, and says what to do if the phone can't connect (public network profile, VPN, guest Wi-Fi isolation).
7. **Tests:** auth (right code, wrong codes, lockouts, key hash, one code one browser), routing on an ephemeral port
   (unpaired is refused, paired works, bad Host refused, public-address peer refused), long-poll wakes on a change and times
   out cleanly, server stop frees the port. Then a real phone check by the owner.

**Measure, and put in the README entry:** idle CPU and RAM with the switch off vs on (and with a phone connected and
polling), control latency tap-to-change on the laptop, page size, program size (+KB), against the Phase 3e numbers.

**Done when:** on the same Wi-Fi the phone opens the address (or scans the QR code), pairs, and can pause, skip, seek,
change volume, edit the queue, search and play a song; wrong codes get locked out; a stranger's browser without the key
gets nothing; switching it off makes the page unreachable and the port closed; B1 numbers within targets.

**Not in 3f (and why):** reaching Mote from outside the home network (needs a relay: breaks B2); HTTPS (a LAN page can't
get a trusted certificate, so the code and cookie travel in plain HTTP on the home network: said in Settings, the
cookie holds no account data, and pairing can be turned off); Cast, UPnP, handoff, Listen Together (Phase 10);
lyrics on the phone (after Phase 5); a native phone app (not planned).

**Answered by the owner (2026-12-10):** (1) off at every start, with an opt-in "Start with Mote" per profile;
(2) a phone can't start Mote (B1). *Built:* queue "move" dropped (the queue has no move); pairing keys are hashed with
SHA-1 (the key is 32 random bytes, so a fast hash is enough).

## Phase 3 decisions (2026-12-09)

- **Signed out first.** YouTube Music sign-in is optional and comes last; Prism also streams anonymously first and
  uses the account only as a fallback.
- **Switching must take minutes, not an afternoon.** One "Bring your music" screen, offered on first start and kept in
  the sidebar. Links first (paste or drop a playlist link from YouTube Music, Spotify or Apple Music; it's recognised
  wherever it's pasted), export files second (Google Takeout, Spotify data, Apple Music export, dropped onto the
  window). Songs from Spotify or Apple are matched on YouTube Music (title, artist, length) and only doubtful ones are
  shown for review. Liked songs that can't be shared as a link: the screen shows the shortest way (for Spotify: select
  all liked songs → add to a new playlist → copy link). YouTube Music likes need Takeout or the sign-in. *Changed in 3e.1:*
  the sign-in is kept (with a Sign out that deletes it), since "your own library and Home" needs it; it was planned
  as forgotten after one import.
- **Audio quality:** Auto (default), High, Normal, Low, as in Prism's `AudioPick`. Signed out, High is YouTube's best
  free stream (Opus ~130–160 kbps); 256 kbps AAC needs Premium sign-in. Normal is the biggest stream at most ¾ of
  High's (signed out: Opus ~70 kbps), Low the smallest (~50 kbps). Prism's "nearest 128 kbps" rule for Normal is not
  used: signed out it picks the same stream as High (found 2026-12-10). Auto picks from the measured download speed
  and the read-ahead buffer: the next song drops a level when the buffer runs low, and goes back up when the network
  recovers. A slower network never stops the song playing: if the buffer is about to run dry, it switches mid-song to
  a lower stream at the same spot.
- **Storage stays small and visible.** The library DB holds text only (a song is ~0.5 KB, a play ~50 bytes: a heavy
  listener adds ~5 MB a year; 5,000 songs ~2.5 MB). Covers are a separate file cache with a cap (default 200 MB, oldest
  removed first). History older than a year can be folded into monthly counts. A Storage page shows each part's size
  with a clear button. This is disk, not RAM: SQLite's memory cache is capped at a few MB, and the program itself
  doesn't grow.
- **Local profile.** A name, an optional picture and an accent colour; no email, no password. Shown on creation:
  "Your profile lives only on this computer. No account, no password, nothing is sent anywhere." Several profiles on a
  shared computer, each with its own likes, playlists and history. Moving to another computer is a backup file.


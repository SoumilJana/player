# Mote

A **lightweight desktop music player** for **Windows, macOS and Linux**, written in Rust. It is built to stay out of the
way: you can leave it playing while you game, edit video or compile, and barely notice it's there.

> [!IMPORTANT]
> **Unofficial.** This project is based on the ideas of [Prism](https://github.com/Yigder/Prism) by Yigder, an Android
> music app, but it is **not made or supported by him**. Please report bugs in **this repository's Issues**, never in Prism's.
> It is not affiliated with Google, YouTube, Spotify or Apple.

**Status:** early development, Phase 3 of 11. It searches YouTube Music and plays songs with a queue, media keys
and a tray icon, and keeps a local profile with your likes, playlists and plays. No sign-in, imports or lyrics yet.

**Name:** Mote, said the British way (rhymes with "boat"): a speck of dust drifting in a sunbeam.

---

## Goals

| Goal | Target |
|---|---|
| Light in the background | **≤ 1% CPU and ≤ 150 MB RAM** while playing minimized |
| Fast | A playable window in **≤ 2 seconds** |
| Private | **No server, no telemetry.** Your history and settings stay on your computer |
| Bring your music | Playlists and liked songs from YouTube Music, Spotify and Apple Music |
| Feature-rich | About **85%** of Prism's features (estimate: 58 of 73 fully, 8 partly) |

The full rules are in [RULES.md](RULES.md) and the plan is in [PLAN.md](PLAN.md).

## Progress by phase

| Phase | What it delivers | Status |
|---|---|---|
| 0. Setup | Toolchain, project skeleton, empty window, CI | 🟡 Nearly done (name chosen: Mote; installers next) |
| 1. Audio core | Play files and URLs; meet the background targets | 🟡 Working; 1-hour test to finish |
| 2. MVP | Search → play, queue, media keys, tray | ✅ Done on Windows (tray on macOS/Linux untested) |
| 3. Browse & library | Profiles, library, audio quality; Home and album/artist pages; imports from other apps; optional sign-in | 🟡 3a, 3b and 3c done (profiles, library, quality; search tabs, pages, radio, Home, Explore, cover cache; autoplay; 3d links and export files from other apps; 3e.1 YouTube Music sign-in; 3e.2 Spotify sign-in import; 3f phone remote, checked on a phone) |
| 4. Design | A big UI phase: a cool, polished look in the spirit of Prism and Spotify (cover rows, rich now playing, album-colour themes, motion) | ⚪ |
| 5. Lyrics | Synced word-by-word lyrics | ⚪ |
| 6. Sound | EQ, normalize, crossfade, DJ mode | ⚪ |
| 7. Smart | Mixes, Replay/Rewind, history imports, backup | ⚪ |
| 8. Offline | Downloads, local music folders | ⚪ |
| 9. Integrations | Discord, Last.fm, OS polish | ⚪ |
| 10. Connect | Cast, UPnP, remote, Listen Together | ⚪ |
| 11. Extras | Sing (vocal removal), song recognition | ⚪ |

---

## Phase log

### Before Phase 0: research and decisions (2026-11-14 → 2026-12-07)

**What was done**
- Studied Prism's whole codebase (Android, Kotlin, ~131k lines) as the blueprint. Summary: [PRISM-REFERENCE.md](PRISM-REFERENCE.md).
- Asked Prism's author for his blessing ([Yigder/Prism#505](https://github.com/Yigder/Prism/issues/505)). He approved it
  as a separate, unofficial project with its own name and icon.
- Compared ways to build the app: a web app with a server, Kotlin (Compose Multiplatform), or Rust.
- Researched every library for version compatibility and better options: [TECH-STACK-RESEARCH.md](TECH-STACK-RESEARCH.md).

**What we achieved**
- A clear plan, rules, and permission from the original author.
- A tested set of library versions, including a swap away from a stale YouTube library (RustyPipe → ytmapi-rs).

**Better or worse?**

| Choice | Better | Worse |
|---|---|---|
| **Rust instead of Kotlin** | Estimated ~30–80 MB RAM instead of 200–350 MB; small installers; no Java runtime | Prism's code can't be reused directly; every feature is rewritten, so progress is slower |
| **Desktop app instead of web app** | No server needed (privacy rule), works offline | Doesn't open in a browser |

### Phase 0: Setup (started 2026-12-07) 🟡

**What was done**
- Installed Rust 1.100.1 and the C++ build tools inside the project's `.toolchain/` folder.
- Created the Rust workspace: `crates/core` (player logic, no UI) and `crates/app` (the window, built with Slint).
- Built an empty window, and compared Slint's two renderers.
- Added a CI workflow that builds for Windows, macOS and Linux.

**What we achieved** (empty window, measured on Windows)

| Measure | Target | Result | |
|---|---|---|---|
| RAM, idle | ≤ 150 MB | **24.7 MB** | ✅ 6× under target |
| CPU, open and idle | ~0% | **0.00%** | ✅ |
| CPU, minimized | ≤ 1% | **0.00%** | ✅ |
| Program size | small | **9.7 MB** | ✅ |

**Better or worse?**

| Renderer | RAM | CPU idle | Verdict |
|---|---|---|---|
| GPU (OpenGL) | 95.8 MB | 0.20% | Worse: about 4× the memory |
| **Software (chosen)** | **24.7 MB** | **0.00%** | **Better.** Now the default |

The software renderer may cost more CPU once the app has heavy scrolling or animations. If so, we can switch back.

**Still to do in Phase 0:** installers (need the final name and icon). CI now runs on every push and passes on all three OSes.

**Compared with the previous phase:** none; this is the first build. Its numbers are the baseline the later phases
are measured against.

### Phase 1: Audio core (started 2026-12-08) 🟡

**What was done**
- A new audio engine in `crates/core/src/audio/`: Symphonia decodes, rubato converts the sample rate, cpal plays.
  A 2-second lock-free buffer sits between the engine thread and the sound card.
- Plays **MP3, AAC/M4A, FLAC, Ogg Vorbis, WAV, AIFF, ALAC** from a file or a direct **http(s) link** (streamed with
  range requests, so seeking never downloads the whole file).
- **Gapless** playback into the next track, including across different sample rates; **sample-accurate seek**;
  pause; volume with a smooth ramp (no clicks).
- **Follows device changes**: plugging or unplugging headphones keeps the music playing on the new device. If the
  sound card stops taking audio for 1.5 s, the engine reopens it at the same spot; with no device at all, it waits
  and resumes when one appears.
- A simple test screen in the app: path or link box, Play now / Play next, seek bar, play/pause, stop, volume.
- 10 automated tests, including a gapless check: one tone cut into two MP3s joins back with no gap and no jump.

**What we achieved** (Windows, real 256 kbps MP3s, window minimized)

| Measure | Target | Result | |
|---|---|---|---|
| CPU, playing minimized | ≤ 1% | **0.04–0.15%** (8-minute run, sampled every minute) | ✅ about 10× under |
| RAM, playing | ≤ 150 MB | **27.5 MB** working set, 7.6 MB private | ✅ 5× under |
| CPU, playing with the window open | ~0% | **0.09%** | ✅ |
| Startup to a window | ≤ 2 s | **0.05–0.16 s** | ✅ |
| Underruns (gaps) | 0 | **0** across a 4-format gapless chain, seeks and device changes | ✅ |
| Program size | small | **17.5 MB** (was 9.7 MB) | ⚠️ grew |

**Better or worse?**

| Change | Better | Worse |
|---|---|---|
| Playing music vs. the empty window | Still far under budget: +2.8 MB RAM, +0.1% CPU | — |
| Program size 9.7 → 17.5 MB | — | Mostly the HTTPS stack (reqwest + rustls) for links, which Phase 2 needs anyway |
| Engine wakes 4× a second while playing and sleeps fully when paused; the sound card stream is stopped on pause | Near-zero CPU in the background | A 2-second buffer means a new device or seek starts from a fresh buffer (not noticeable in tests) |

**Compared with Phase 0**

| Measure | Phase 0 (empty window) | Phase 1 (playing) | Change |
|---|---|---|---|
| RAM | 24.7 MB | 27.5 MB | ➖ +2.8 MB for a whole audio engine |
| CPU, minimized | 0.00% (idle) | 0.04–0.15% (playing) | ➖ now doing real work, still 10× under the limit |
| CPU, window open | 0.00% | 0.09% (playing) | ➖ |
| Startup to a window | not measured | 0.05–0.16 s | ✅ first measurement, well under 2 s |
| Program size | 9.7 MB | 17.5 MB | ⚠️ +7.8 MB, mostly HTTPS for links |
| What it can do | an empty window | plays files and links, gapless, seek, device changes | ✅ |

Improved: the app plays music, and playing barely moves the numbers. Fell back: program size, because of the HTTPS
stack that Phase 2 needs for streaming anyway.

**Still to do in Phase 1:** the full 1-hour minimized run (only 8 minutes so far), and checking macOS and Linux
playback by hand. Opus, AAC's encoder lead-in and reading links on their own thread were moved to Phase 2, and are
done there.

### Phase 2: MVP (2026-12-09) ✅

**What was done**
- **Search:** YouTube Music song search through ytmapi-rs, signed out. Every service sits behind our own
  `MusicSource` trait, so a broken library only touches one module.
- **Playable streams:** a port of the first step of Prism's stream resolver: one request as YouTube's visionOS app,
  whose stream links need no signature solving. The best audio is picked the way Prism does (Opus before AAC at the
  same quality).
- **Opus** decoding through libopus, so YouTube's best streams play.
- **Network read-ahead:** a thread of its own fetches the stream in 512 KB range requests, up to 2 MB ahead, the way
  YouTube's servers serve them at full speed. The audio thread no longer waits on the network.
- **AAC lead-in removed:** the MP4 edit list's priming (1600 samples on YouTube's AAC) and end padding are trimmed,
  so lengths and seeks are exact.
- **Queue:** play a list, play next, add to queue, remove, jump, shuffle (songs already heard stay behind the current
  one), repeat off / all / one, like Prism. The next song's stream is looked up ahead and handed to the engine, so
  it starts with no gap. A song that won't play is skipped and the reason shown; a failed stream is looked up afresh
  and retried once from the same spot.
- **New screen:** search results, queue panel, mini player with the cover, a now-playing page, and an About page
  with the unofficial notice and our Issues link.
- **Media keys and the OS's media controls** (Windows media overlay, macOS Now Playing, Linux MPRIS) through souvlaki.
- **Tray:** closing the window keeps the music playing from the tray (Slint's built-in tray icon, which also works
  on Linux). While hidden, the screen isn't updated at all (rule B1).
- 27 automated tests (was 10), including a whole queue played through the real engine with a song that fails.

**What we achieved** (Windows, release build, streaming a 132 kbps Opus song from YouTube Music)

| Measure | Target | Result | |
|---|---|---|---|
| CPU, playing a stream | ≤ 1% | **0.11–0.14%** (3-minute run, sampled every 30 s) | ✅ about 8× under |
| RAM, playing a stream | ≤ 150 MB | **30.4 MB** working set, 10.6 MB private | ✅ 5× under |
| Search answer | | **1.4 s** for 20 songs | ✅ |
| Song looked up to first sound | | **0.4 s + 0.4 s** (stream lookup, then playback) | ✅ |
| Underruns (gaps) | 0 | **0** | ✅ |
| Program size | small | **19.5 MB** | ⚠️ grew |

Those figures are the engine alone (a test program with no window, same streaming code). The **full app**, release
build, playing a 20-song search on repeat with its window closed to the tray, sampled every 5 minutes for 45 minutes:

| Time | CPU | RAM (working set) | Private memory | vs. the mark before |
|---|---|---|---|---|
| Start (20 s) | | 56.1 MB | | |
| 15 min | 0.061% | 59.6 MB | 21.3 MB | |
| 30 min | 0.041% | 59.8 MB | 22.0 MB | ➖ CPU down, RAM +0.2 MB |
| 45 min | 0.044% | 59.2 MB | 23.3 MB | ➖ CPU flat, RAM −0.6 MB |

All nine 5-minute samples stayed within **0.034–0.071% CPU** and **58.7–60.6 MB**; private memory moved between
21.3 and 23.6 MB with no steady climb, so no sign of a leak. Stopped at 45 minutes as the numbers were flat. That is
✅ about 15× under the CPU limit and 2.5× under the RAM limit.

**Checked by hand on Windows:** keyboard media keys (play/pause, next, previous), the Windows media flyout (title,
cover, buttons) and the tray menu all work.

**Compared with Phase 1**

| Measure | Phase 1 (local MP3) | Phase 2 (YouTube stream) | Change |
|---|---|---|---|
| CPU, app playing minimized | 0.04–0.15% (8 min) | **0.034–0.071%** (45 min) | ✅ lower, even with network and Opus |
| RAM, app playing minimized | 27.5 MB (7.6 MB private) | **~60 MB** (~22 MB private) | ⚠️ about 2× (the new screen, covers, search and HTTPS clients) |
| RAM, engine alone | 27.5 MB | 30.4 MB | ➖ +2.9 MB for the read-ahead buffer and Opus |
| Longest minimized run | 8 min | 45 min, flat | ✅ |
| Program size | 17.5 MB | 19.5 MB | ⚠️ +2 MB (libopus, ytmapi-rs) |
| Formats | MP3, AAC, FLAC, Vorbis, WAV, AIFF, ALAC | + **Opus** | ✅ |
| AAC start and length | ~36–46 ms of silent lead-in | **exact** | ✅ |
| Slow network | stalls the audio thread's reads | read on its own thread, 2 MB ahead | ✅ |
| What it can do | play a file or link you paste | **search → play**, queue, media keys, tray | ✅ |
| Automated tests | 10 | 27 | ✅ |

Improved: it's a usable player now, and in the background it uses less CPU than Phase 1 did playing a local file.
Fell back: memory roughly doubled to ~60 MB (still well under 150 MB), mostly the real screen with its models and
cover art, which stays loaded while hidden, plus the search and streaming clients. The program is 2 MB bigger.
Freeing the screen while hidden is an option if memory gets tight in later phases.

**Left open:** the tray on macOS and Linux (CI builds it, untested by hand). Not in this phase: songs YouTube only
plays signed in (they show YouTube's reason) come with sign-in in Phase 3.

### Phase 3: Browse & library (started 2026-12-10) 🟡

Phase 3 is split in parts: **3a** profiles, library and audio quality (done); **3b** browsing, in four steps
(3b.1 search tabs, album and artist pages; 3b.2 playlist pages and song radio; 3b.3 Home and Explore; 3b.4 a cover
cache); **3c** autoplay (similar songs when the queue ends); **3d** bringing your music from other apps (playlist links and
export files, with a review of the matches); **3e** optional sign-in, last. Signed-out comes first so nothing
needs an account.

**What was done (3f, 2026-12-10): phone remote**
- **Settings → Phone remote → On.** Mote serves a small page on your home Wi-Fi; the phone opens the address (or scans
  the QR code), types the 6-digit code shown in Settings, and can then play, pause, skip, seek, set the volume, jump
  in or remove from the queue, clear it, search songs and play one now, next, last or as a radio. No app on the phone.
  It is Prism's "browser remote" idea (`RemoteServer.kt`, `WebRemote.kt`), written fresh in Rust.
- **Off unless you turn it on** (RULES B1): switching it off ends the thread and closes the port (checked: port gone
  after the app closes; the integration test checks it after `stop`). **"Start with Mote"** is per profile, default
  No (the owner chose this). The server lives only while a profile is open; switching profiles stops it.
- **Safe on a home network (B2, B3):** answers only addresses on the owner's own network (192.168, 10, 172.16–31,
  link-local, loopback), and only when the `Host` header is this computer's own private address on our port (against
  DNS rebinding); a POST with a foreign `Origin` is refused. A phone pairs with a code that is good for one phone and
  then changes; wrong codes are slowed (5 misses lock an address a minute, then twice as long; 20 in 10 minutes lock
  pairing and change the code). The key is 32 random bytes in an HttpOnly, SameSite=Strict cookie; only its SHA-1
  is kept, in the profile's `remote.json`. "Forget" and "Forget all" are in Settings. The page can't be asked to
  fetch anything (search results are kept on the server, and a phone names a result by id); covers load from the
  music service's own image host, directly from the phone.
- **Said in the app:** the page is plain HTTP (a home network can't get a trusted certificate), so use it on a
  network you trust; Windows may ask once to allow Mote on private networks.
- **Quiet:** the page waits on the laptop (a long-poll on a condition variable), so nothing runs on a timer while
  nothing happens. The change counter is bumped by the session's own change events and by a cheap check on the
  existing screen refresh (play/pause, volume, queue, shuffle, repeat). The position isn't "a change": the page
  moves its own seek bar.
- **Planned vs. done:** planned `api.rs` as a separate file and a queue "move"; done in `server.rs`, and **move
  dropped**: `Queue` has no move, and jump/remove/clear cover what a phone needs (said so before building).
  Planned a fan-out of `Session::set_on_change`; done with one bump inside the existing listener (smaller). Bind
  address: every address, with the private-peer filter, so a Wi-Fi change doesn't strand the server. The address
  shown is found by asking the system which interface reaches the internet (no packet sent), which skips WSL and
  Hyper-V adapters. The disk filled during the build (D: at 100%), so the debug incremental cache was deleted (it is
  rebuilt by the next build).
- **Checked:** 11 new tests: pairing, lockouts, hash-only storage, address and header checks, and, over a real
  loopback connection with the real session, refusing strangers and a bad `Host`/`Origin`, pairing, control, volume
  hook, search then play by id (an unknown id is refused), long-poll woken by a change, `stop` quick and the port
  closed, a forgotten phone refused. **In the real app** (`MOTE_TEST_REMOTE=loopback`, which listens on this
  computer alone so Windows' firewall isn't asked): the page and script are served, `/api/state` without a key is
  401, a wrong `Host` is 403, a wrong code is 403, the port is closed after exit. Clippy clean.
- **Checked on a real phone by the owner (2026-12-10): works quite well.** Not checked here: pairing with the real code and control from a real phone (the code is only on the Settings
  page), the QR code scanned by a camera, and the Windows firewall prompt on the first real listen.
- **Measured (release, window open and idle, 20 s):** switch off 0.08% CPU, 46 MB; switch on, nothing connected
  0.08% CPU, 46 MB. Not yet measured: playing minimized with a phone connected.

**Compared with Phase 3e**

| Measure | Phase 3e.2 | Phase 3f | Change |
|---|---|---|---|
| CPU, window open and idle | 0.08% (20 s) | **0.08%** (remote off or on, 20 s) | ➖ same |
| RAM, window open and idle | 46 MB | **46 MB** | ➖ same |
| CPU, app playing minimized | not remeasured since 3a | not remeasured | ➖ |
| Startup to a window | under 2 s | not remeasured | ➖ |
| Program size | 22.0 MB | **22.35 MB** | ⚠️ +0.35 MB (tiny_http, qrcode, the page) |
| Listens on the network | never | **only while switched on**, home network only | ⚠️ new, off by default |
| Control from a phone | none | play, queue, search, volume, seek | ✅ |

Improved: Mote can be controlled from a phone with nothing to install. Fell back: it can now listen on the network
(only when switched on, only for your own network, only for paired phones), and the program grew 0.35 MB. The
"playing minimized with a phone connected" number is still to measure.

**What was done (3e.2, 2026-12-10): bringing a Spotify library over by signing in**
- **Bring music → "From my Spotify account"** (Windows). A window opens on Spotify's own sign-in page; you sign in
  there (Mote never sees the password). Mote then reads your **liked songs and every playlist, your own and the ones
  you follow, of any length**, through the same chooser, matching and review as every other import: liked songs go
  into Liked songs, each playlist becomes a playlist. **Forget my Spotify sign-in** deletes what the window kept.
- **How the token is got** (Prism's way, not copied code): a window loads `open.spotify.com`; when the page asks for
  its own token (`/api/token`), Mote sends that one request on itself (the page's headers and the session's cookies,
  read from WebView2's cookie manager), keeps the token (about an hour) and gives the page an empty answer, so the
  page never becomes a player. No script is put into the page. A kept sign-in is checked with a window that is
  never shown; with none, the visible sign-in opens, and it closes by itself when the token comes. Everything that
  isn't Spotify's own host is answered empty while hidden.
- **How the library is read:** the web player's own GraphQL (`libraryV3`, `fetchLibraryTracks`, `fetchPlaylist`,
  `profileAttributes`) with the token, 350 ms between requests, 50 a page. **Read-only, enforced in the code:** only
  those four operations can be sent. A 429 shows Spotify's wait; a refused token means "sign in again"; a code
  Spotify has changed says "Mote needs an update".
- **Planned vs. done:** the plan (and RULES B4) said Spotify through the listener's own developer app (PKCE, loopback).
  **Changed, at the owner's request:** the sign-in way. **Why:** nothing to set up, and it reads followed playlists,
  which the developer-app route can't any more (403 since February 2026). **Cost, said in the app:** it is unofficial
  and against Spotify's terms, and it uses codes Spotify changes every few months (Prism ships a small file to patch
  them from; Mote has none yet, so a change means an update). RULES B4 was amended to say so.
- **Credit:** the built-in codes are Prism's, which credits Meld (GPL-3.0,
  github.com/FrancescoGrazioso/Meld) for them. Mote is GPL-3.0-or-later too.
- **Checked:** 6 new tests (what is Spotify's own request, the headers carried, token answers, read answers, and
  parsing liked songs, playlists and their songs). **In the real app** (lesson from the sign-in crash): the hook
  `MOTE_TEST_SIGNIN=spotify` runs the import's first step; with no sign-in kept, the never-shown window saw the page's
  token request (no session cookie, so nothing was sent to Spotify), and the visible "Sign in to Spotify" window
  opened 4–6 s after the hook fired in three runs, the app staying up (a first run on a cold window profile showed nothing within 20 s; the hidden check gives up after 30 s with a message). **Not checked here:** a real sign-in and a real
  library read: they need your Spotify account. 79 tests; clippy clean. Program 22.0 MB (+0.2 MB).
- **Checked in the app by the owner (2026-12-10):** the Spotify sign-in and library import worked.

**What was done (3e.1, 2026-12-10): signing in to YouTube Music (optional)**
- **Settings → YouTube Music account → "Sign in with Google".** A window opens on Google's own sign-in page
  (continuing to music.youtube.com), like Prism's `LoginScreen.kt`. Mote never sees the password. Once
  music.youtube.com's cookies include `SAPISID`, they are read from WebView2's cookie manager (which includes the
  HttpOnly ones), the window closes by itself, Mote checks the session with YouTube Music's account menu and shows
  who it belongs to. If Google has gone to another page signed in (youtube.com's home), the window is sent to Music
  twice at most so its session cookies get set (Prism does the same).
- **Advanced (collapsed): paste a cookie.** The first way I built, kept as a fallback if Google blocks the embedded
  sign-in: copy the `cookie` header of a request your signed-in browser sends to music.youtube.com (F12 → Network →
  a `browse` request). A cookie without its `SAPISID` part is refused at once. Where there is no WebView2 (macOS,
  Linux for now) this is the only way and is shown open.
- **The window:** the system's WebView2 through `wry` and `tao` (Windows only; Windows 11 has the runtime), on its
  own thread with its own event loop, made when you click and gone when it closes: nothing runs afterwards
  (RULES B1). It sends a plain Chrome user agent, since Google refuses agents that say they are an embedded view
  (Prism strips `; wv` for the same reason). Its browsing data (Google's own sign-in) is in the profile's
  `webview` folder; **Sign out deletes it** along with the saved cookie, retried for a few seconds because the
  browser process lets go of its files a moment after the window closes.
- **Signed in:** requests carry the cookie and a `SAPISIDHASH` header (Prism's and ytmusicapi's scheme), and a brand
  account's id; if YouTube refuses that as "invalid argument", Mote retries without the brand delegation, as Prism
  does. **Home is your own.** "Bring over my likes and playlists" reads Liked music and every library playlist and
  offers them in the 3d.2 chooser; their songs are known by id, so nothing is searched.
- **What stays signed out:** searches (signed in, YouTube keeps each in the account's history; Prism sends them
  signed out too), the import's lookups, and streams (Phase 3's "signed out first"). A page that's "not found" for
  the account is asked again signed out (Prism #18).
- **Where the cookie lives:** only `profiles/<id>/youtube-account.json` (RULES B3), sent only to music.youtube.com.
  Sign out deletes it. It never shows in logs: `Credentials` prints "<N characters, hidden>".
- **Changed after the first check-in (2026-12-10):** the first build only had the pasted cookie ("system browser +
  cookie paste first", as the plan said). **Why changed:** pasting a cookie from DevTools is not something to ask of
  most listeners, and Prism signs in with a one-click window. The window costs 0.3 MB (21.5 → 21.8 MB) and, signed
  out, nothing at run time. **Not changed:** the saved session is the same file, so everything after sign-in
  works as before.
- **Planned vs. done:** the plan's 3e had YouTube Music and Spotify together. **Changed:** split into 3e.1 (YouTube
  Music) and 3e.2 (Spotify, through the listener's own developer app). **Why:** they share nothing, and the Spotify
  sign-in Prism uses now takes the web player's token, which is against Spotify's terms; RULES B4's way (own
  developer app, PKCE) is its own piece of work. **Also changed:** the Phase 3 note said the sign-in would be
  forgotten after one import; it's kept, since "your own Home" needs it. Only the first Google account in a browser
  (`authuser` 0) is used for now.
- **Bug found by the user, fixed:** the first build of the window crashed Mote (access violation `c0000005`) when
  "Sign in with Google" was clicked. `tao` and Slint's `winit` both register the Windows window class named
  "Window Class"; the second to register got the first's window procedure. **Fix:** the sign-in window has its own
  class, `MoteSignIn`. **Why my check missed it:** I tested the window in a standalone example, where Slint's window
  doesn't exist, so there was no second class to clash with. It is now tested inside the real app: `MOTE_TEST_SIGNIN=1`
  opens the window three seconds after start (like `MOTE_AUTOPLAY`, for tests only), and the app stayed up with the
  window open.
- **Checked:** the window opens by itself on Windows (its title seen from outside, WebView2 started) and stays open
  while nobody signs in; I can't sign in for you, so the cookie reading and the close are for you to check. 3 new tests (the `SAPISIDHASH` against a hash worked out apart, reading a pasted cookie, the library
  filter, keeping and deleting the sign-in, the cookie hidden from debug output). Live: a cookie without `SAPISID` is
  refused in 14 µs; a made-up one in 1.3 s ("answered as signed out"); searching and matching still work signed out
  (9 of 10 sure, as before). **A real sign-in can only be checked by you in the app:** the cookie is a password, so
  it never goes through this chat. 77 tests; clippy clean. Program 21.8 MB (+0.5 MB in 3e.1: signing, the account file, the WebView2 window).
- **Checked in the app** by the user (2026-12-10), after the window-class fix above.

**What was done (3d.2, 2026-12-10): bringing your music, from export files**
- **"Choose export files…" or "Choose a folder…"** on the Bring music page. Mote lists every playlist it finds, all
  ticked; untick any, then "Bring N over". Matching and checking work as for links. Each list is saved as its own
  playlist, and liked songs go into **Liked songs**.
- **What it reads** (a zip as it came, or the files from it):

  | From | File | What's in it |
  |---|---|---|
  | Spotify (data download) | `Playlist*.json`, `YourLibrary.json` | every playlist, any length; Liked Songs |
  | Google Takeout | `playlists/<name>-videos.csv` (and the older layout) | YouTube Music playlists, Liked music |
  | Apple Music | `Library.xml` (Export Library), a playlist exported as text | every playlist, the library |
  | Other tools | any CSV with title and artist columns (Exportify…) | one playlist |

- **Takeout lists only video IDs.** Mote looks their details up 50 at a time with the web app's own `get_queue`
  call, which is new in our client. One unknown ID makes YouTube refuse the whole batch, so a refused batch is split
  in half until the unknown ID is found and left out.
- **Planned vs. done:** the plan said "dropped onto the window or chosen". **Changed:** chosen only. **Why:** Slint
  1.19 doesn't pass on files dropped from outside. The system's own file picker (`rfd`) does the job; `zip` reads
  the downloads. Prism reads only Spotify's files and its history files, so the Takeout, Apple and CSV readers are
  new work. **Also:** a song in several lists is looked up once, and liked songs are saved in one transaction.
- **Checked:** 5 new tests (Spotify, both Takeout layouts, an Exportify CSV, Apple's Library.xml and UTF-16 text,
  a zip with files passed over; Prism's own Spotify sample files read the same). Live over a folder with Spotify's
  sample files, a Takeout playlist and an Exportify CSV: 4 lists, 10 songs read in 1 ms, matched in 4.6 s: 9 for
  sure, and 1 not found (a made-up video ID, on purpose). 74 tests in all; clippy clean. Program 21.3 MB (+0.3 MB).
- **Checked in the app** (2026-12-10). Two fixes after the first look: the tick boxes stretched into bars (now fixed 20 px boxes), and a zip packed on Windows named the Takeout list by its whole path (names now split on `\` too).

**What was done (3d.1, 2026-12-10): bringing your music, by link**
- **"Bring music"** in the header opens a page with one box: paste a playlist or album link from YouTube Music,
  Spotify or Apple Music. A link pasted into the search box works too. Mote reads the playlist, finds each song on
  YouTube Music (four at a time), and lists only the doubtful ones to check. Each has up to three choices, Mote's
  best guess picked, or "Leave it out". Then: "Save N songs as a playlist" (it opens in the Library) or "Play".
- **The matcher** is a port of Prism's `TrackMatcher` and `ImportKeys`. It searches for "title main-artist" and holds
  each result to the same artist, the same title (brackets and "feat." aside) and no knock-off (karaoke, cover, sped
  up…). Within 3 s of the length is sure; further off, or another version (live, remix, a re-recording…), needs a
  look. Prism's own test cases pass on it. Left out: ISRC search (no source here gives one) and preferring the
  explicit twin (our search doesn't read the explicit badge yet).
- **How each app is read, signed out:** YouTube Music through our own client, with no matching needed. Spotify
  through its public embed page, the one a website shows, which lists the first 100 songs. Apple Music through its
  public page, which carries the song list as JSON. No tokens are taken from these pages.
- **Planned vs. done:** the plan had links and export files together as 3d. Now 3d.1 is links and 3d.2 is files.
  **Why:** links work on their own and are the quick path; files are a separate reader per app. Also changed:
  Spotify playlists over 100 songs. Reading past 100 without signing in would mean using the anonymous token from
  Spotify's web page with its private API. The permission check blocked that when I tried, and it's right: that
  isn't the user's own access. So longer playlists come with Spotify's export files (3d.2) or sign-in (3e), and the
  page says so.
- **Measured live (release build):**

  | Link | Songs | Read | Matched | Sure | To check | Not found |
  |---|---|---|---|---|---|---|
  | Spotify, Today's Top Hits | 50 | 0.4 s | 8.6 s | 50 | 0 | 0 |
  | Spotify, All Out 80s (100 shown) | 100 | 0.8 s | 16.5 s | 89 | 11 | 0 |
  | Apple Music, Today's Hits | 50 | 0.5 s | 7.5 s | 50 | 0 | 0 |
  | Apple Music, an album (11 songs) | 11 | 0.8 s | 2.5 s | 11 | 0 | 0 |
  | YouTube Music, a 182-song playlist | 182 | 2.0 s | none needed | 182 | 0 | 0 |

  The 11 to check on the 80s list are honest doubts: "Classic Version" re-recordings, or a top result 4–150 s
  off. A wrong song never went in as sure.
- **Background cost:** none. An import is one thread with four helpers while it runs, then nothing. Program 21.0 MB.
- **Checked:** 17 new tests (text keys, Prism's matcher cases, recognising links, reading each page). 69 automated
  tests in all; clippy clean. **Checked in the app** by the user: Spotify, Apple Music and YouTube Music links,
  checking doubtful songs, saving to the Library, and a link pasted in the search box.

**What was done (3c, 2026-12-10)**
- **Autoplay:** when two songs or fewer are left after the one playing, Mote asks YouTube Music's radio for the last
  song in the queue and adds up to 25 similar songs, so the music doesn't stop. It's on by default, with an On/Off
  switch in Settings (saved per profile). Switching it off takes the songs it added, and not yet heard, back out.
  With repeat on, the queue never ends, so nothing is added.
- **Song radio goes on and on:** "Radio" and "Start radio" now use the same top-up, so a radio keeps going past its
  first ~50 songs through the radio's "more" token (3b.2 kept this token for this step). A song's radio carries on
  even with autoplay off, as in Prism.
- **Rules from Prism** (`RadioTopUp.kt`): no song that's already in the queue, none heard in the last four hours, an
  artist at most 3 times a batch and never twice in a row. If too few songs are new, the radio's next page is read
  too (up to 4 requests). **Better than Prism's default:** when a radio has no pages left, Mote moves on to the radio
  of another recent queue song instead of stopping. Prism does that only with "No repeats this session" on.
- **If the queue ends before the songs arrive**, the first song added starts at once. If YouTube can't be reached,
  nothing is lost: the next top-up tries again from the same place.
- **Planned vs. done:** as planned, plus the endless radio. **Left out on purpose:** Prism's "your own music in the
  mix", radio tuning and "No repeats this session". They need listening history and a matcher (Phase 7, Smart).
- **Checked:** 5 new tests: the batch rules, reading on, a radio that runs dry, and no network. A new session test
  plays a one-song queue and hears the radio's song follow it with no gap. Live (`examples/autoplay.rs`, "Yellow"):
  four top-ups in a row added 100 different songs, 0.47–0.65 s each, with no artist twice running. 51 automated tests.
- **Background cost:** none while nothing is asked. A top-up is one short thread when the song changes, with no
  timers (RULES B1). Program size 20.5 MB.
- **Checked in the app:** the Settings switch (off takes the added songs back out), "Start radio" running past 50 songs, and a short queue ending into autoplay.

**What was done (3b.4, 2026-12-10)**
- **Cover cache:** covers are saved on disk (`<data folder>/covers`, shared by all profiles) the first time and
  read from there after. The folder has a 200 MB cap: when it's full, the covers used longest ago go first, down
  to 90% so it isn't trimmed on every new cover. Settings shows the space used and has "Clear saved covers".
- **Planned vs. done:** as planned. **Why it matters later:** Phase 4 (Design) shows covers everywhere (shelves,
  results, pages); with the cache they're downloaded once instead of on every visit.
- **Learned:** the first test caught the folder's size being counted twice the first time a cover was saved;
  fixed before it reached the app.
- **Checked in the app:** a cover saved (28 KB); skipping away and back read it from disk (no new file, its
  "last used" time moved); Settings showed 47 KB of 200 MB after two songs.

**What was done (3b.3, 2026-12-10)**
- **Home and Explore:** buttons in the header, and Mote now opens on Home. Signed out, Home is YouTube Music's
  shelves for where you are (mostly playlists, "Song mixes", "Trending songs for you"…): four parts of it, about
  11 shelves, in ~1.9 s. Explore has New releases, Charts, Moods & genres, Podcasts, new albums, trending songs and
  new videos. Every mood, genre and chart opens its own page; Back goes back through them to Explore or Home.
- **How:** one general "page of shelves" call in the core, shown in 3b.1's page view. The new pieces are grids of
  buttons (moods, genres) and the "more" parts of Home.
- **Planned vs. done:** done as planned. **Not as nice as Prism yet:** shelves are lists, not rows of covers.
  Covers come with the cover cache (3b.4); rows of cover cards and the rest of the look belong to Phase 4 (Design).
- **Checked in the app:** Home on start; Explore → Moods & genres → Chill → Coffee Shop Blend (97 songs) → Back ×3;
  Charts.

**What was done (3b.2, 2026-12-10)**
- **Song radio:** "Radio" on every song (search results, pages) and "Start radio" on the now-playing page. The song
  plays at once; about 0.6 s later the queue fills with ~50 similar songs from YouTube Music's own radio for it
  (the same call Prism uses). The answer also carries a token for more, which autoplay (3c) will use.
- **Long playlists:** pages came 100 songs at a time; now every part is fetched (a 317-song playlist loads whole in
  2.6 s, capped at 5,000).
- **Planned vs. done:** the plan for 3b.2 was "playlist pages and song radio". Playlist pages already came with
  3b.1's page view, so 3b.2 became radio plus long playlists. **Why** long playlists: checking a 150-song playlist
  showed only 100.
- **Learned:** YouTube sometimes sends part of a long list twice (1 load in 5 gave 249 songs for a 150-song list):
  repeats are dropped and a part with nothing new ends the loading. Radio answers still carry their songs directly;
  Prism's "reload" step (needed for a single song's page since late 2026) is kept as a fallback.
- **Checked in the app:** Radio on "Yellow" played it and queued 49 similar songs; "Start radio" while playing kept
  the song going and rebuilt the queue after it; the 317-song playlist opened.
- **Not yet:** greyed-out album tracks are hidden (an album listed as 11 songs showed 3 signed out); Prism swaps in
  the album's playable copies, which we may do later.

**What was done (3b.1, 2026-12-10)**
- **Search tabs:** Songs, Videos, Albums, Artists, Playlists. Albums, artists and playlists open their own page; a
  page lists its songs (with Play and Shuffle) or, for an artist, their shelves (top songs, albums, singles, videos,
  "Fans might also like"…). Back returns page by page to the results.
- **Planned vs. done:** the plan was to keep ytmapi-rs and add calls beside it. Instead we wrote our own small
  YouTube Music client (the web app's own API, signed out) and our own reader, ported from Prism's parser.
  **Why:** ytmapi-rs had already failed a whole search over one odd row, had no album, artist or radio calls we
  could trust the same way, and pulled in tokio for one request. Now ytmapi-rs and tokio are gone, and one odd row
  is skipped instead of failing the page.
- **How it was checked:** the reader was written against answers captured live, and tested on them; in the app,
  "coldplay" → Artists → Coldplay → Moon Music → Play / Shuffle → Back → Back. Each page loads in about 0.4–0.6 s.
- **Also:** "Clear" in the queue (keeps the song playing); the previous/next buttons line up with play.
- **Not yet:** covers on pages and results (they come with the cover cache, 3b.4); people's playlists as a search
  tab; station and mix cards (they need radio, 3b.2).

**What was done (3a)**
- **Name:** the app is now **Mote**. The window, tray, program (`mote.exe`) and data folder use it; data in the old
  `player-working-name` folder is moved over on first start.
- **Icon:** a trail of three motes (design B, `ui/icons/mote.svg`). The tray shows it amber while playing and grey
  otherwise: two still images, swapped only when playback changes, so the tray never wakes the app.
- **Local profiles:** "Who's listening?" on first start: a name and a colour, no account, no password. The screen
  says so: *"Your profile lives only on this computer. No account, no password, nothing is sent anywhere."* Switch,
  rename, recolour or delete from Settings.
- **Library per profile** (SQLite, one file): likes, playlists (create, rename, delete, reorder, remove), and plays.
  A song counts as played after 30 s or half its length (as Last.fm counts). Plays older than 12 months are folded
  into monthly counts, so the file grows slowly. Settings shows its size and has *Clear history* and *Free unused
  space*.
- **Audio quality:** Auto (default), High, Normal, Low. High is the best stream without an account (Opus ~135 kbps);
  Normal about 70 kbps; Low about 50 kbps. Auto measures the download speed while streaming; if playback has to
  wait for the network it drops a level and carries on from the same spot, and goes back up a level per song after
  two calm minutes. Changing the setting mid-song switches stream at the same spot.
- **Screens:** Library (Liked songs and playlists; play, shuffle), Settings (profile, quality, storage), hearts and
  "+ Playlist" on every song.
- **Prism reference updated to 1.8.9** (read-only copy): it gained a Spotify in-app sign-in, noted for 3c/3d.
- 34 automated tests (was 27): profiles, settings, the library database, quality picking, play counting.

**What we achieved** (Windows, release build, streaming Opus from YouTube Music)

| Measure | Target | Result | |
|---|---|---|---|
| CPU, playing minimized | ≤ 1% | **0.056–0.070%** in quiet 5-minute samples | ✅ about 15× under |
| RAM, playing minimized | ≤ 150 MB | **58.4–60.3 MB** working set, 19.9–21.7 MB private | ✅ 2.5× under |
| CPU and RAM while using the window | | 0.106–0.130%, up to 67 MB (70.6 MB peak) | ✅ |
| Startup to a window | ≤ 2 s | **0.06–0.83 s** (6.0 s once, the first start of a new build, when Windows checks the new file) | ✅ |
| Library on disk | small | **100 KB** with 2 songs, 2 playlists, 1 play | ✅ |
| Program size | small | **21.9 MB** | ⚠️ grew |

The minimized numbers come from short runs. Samples taken while other work was running on the computer read
0.12–0.14%, so the quiet samples are the fair ones. A full 45-minute run is left for after the next big upgrade.

**Checked by hand on Windows:** first-start profile screen, the profile being remembered after a restart, likes,
a new playlist, Library play and shuffle, Settings, and switching quality mid-song (High 135 kbps → Low 52 kbps).
Normal picked the same stream as High (Prism's rule does that without an account); fixed so it's ~70 kbps.

**Compared with Phase 2**

| Measure | Phase 2 | Phase 3a | Change |
|---|---|---|---|
| CPU, app playing minimized | 0.034–0.071% (45 min) | **0.056–0.070%** (quiet samples, short runs) | ➖ same range |
| RAM, app playing minimized | ~60 MB (~22 MB private) | **58–60 MB** (20–22 MB private) | ➖ same |
| Startup to a window | not measured for the full app | **0.06–0.83 s** | ✅ first measurement, well under 2 s |
| Program size | 19.5 MB | **21.9 MB** | ⚠️ +2.4 MB (SQLite and the new screens) |
| Data kept on this computer | none | profiles, likes, playlists, plays; 100 KB | ✅ |
| Audio quality | best stream only | Auto, High, Normal, Low | ✅ |
| Automated tests | 27 | 34 | ✅ |

Improved: the app now remembers you: profiles, likes, playlists and plays, all on this computer, plus quality that
follows the network, with no measurable cost in the background. Fell back: the program grew 2.4 MB, mostly SQLite.
Not yet as sure as Phase 2: the background figures come from short runs, not a 45-minute one.

**Left open:** 3b (browsing), 3c (autoplay), 3d (imports), 3e (sign-in); a full 45-minute
minimized run; the Normal fix checked in the app; installers with the new name and icon.

---

## Conclusion so far

**Rust is paying off on the main goal.** With real music playing and the window minimized, the app uses **about
27 MB of RAM and around 0.1% CPU**, roughly a fifth of the memory budget and a tenth of the CPU budget. Playback is
gapless, seeks exactly, and survives headphones being plugged in and out. The cost is still speed of development:
every feature is written from scratch, and the program has grown to 19.5 MB. Phase 2 made it a usable player:
search YouTube Music, queue songs and control them from the keyboard or the tray. Streaming from the internet
costs little: a 45-minute run with the window closed stayed at **about 60 MB and 0.03–0.07% CPU**, flat the whole
time. Phase 3a gave it a name, **Mote**, and a memory: local profiles with likes, playlists and plays, and audio
quality that follows the network, at the same ~60 MB and well under 0.1% CPU in the background. Phase 3b added
browsing (search tabs, album, artist and playlist pages, Home, Explore, song radio, a cover cache), and 3c added
autoplay, so the music keeps going when the queue ends. 3d.1 brings playlists over from YouTube Music, Spotify and
Apple Music by pasting a link: 89–100% of songs matched for sure in tests, in seconds. 3d.2 reads their export files
too (Spotify's data download, Google Takeout, Apple Music's library, CSVs), liked songs included. 3e.1 adds an
optional YouTube Music sign-in: your own Home, and your likes and playlists brought over. 3e.2 brings a Spotify
library over by signing in on Spotify's own page. Phase 3 is then complete; next is Phase 4, Design.

---

## Building from source

You need Rust 1.95 or newer. On Windows you also need Microsoft's C++ build tools. On Linux, install the libraries
listed in [`.github/workflows/build.yml`](.github/workflows/build.yml).

```bash
cargo run --release
```

## Credits and licence

- Based on the ideas and design of **[Prism](https://github.com/Yigder/Prism)** by **Yigder**, GPL-3.0-or-later.
  This project is not made or supported by him.
- The Spotify sign-in import uses the web player's query codes as listed in Prism, which credits
  [Meld](https://github.com/FrancescoGrazioso/Meld) (GPL-3.0) for them.
- Built with [Slint](https://slint.dev) and other open-source libraries. See [TECH-STACK-RESEARCH.md](TECH-STACK-RESEARCH.md).

Licensed under the **GNU General Public License v3.0 or later**.

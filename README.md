# Player _(working name)_

A **lightweight desktop music player** for **Windows, macOS and Linux**, written in Rust. It is built to stay out of the
way: you can leave it playing while you game, edit video or compile, and barely notice it's there.

> [!IMPORTANT]
> **Unofficial.** This project is based on the ideas of [Prism](https://github.com/Yigder/Prism) by Yigder, an Android
> music app, but it is **not made or supported by him**. Please report bugs in **this repository's Issues**, never in Prism's.
> It is not affiliated with Google, YouTube, Spotify or Apple.

**Status:** early development, Phase 2 of 10. It searches YouTube Music and plays songs with a queue, media keys
and a tray icon. No sign-in, library or lyrics yet.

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
| 0. Setup | Toolchain, project skeleton, empty window, CI | 🟡 Nearly done (installers wait for the name) |
| 1. Audio core | Play files and URLs; meet the background targets | 🟡 Working; 1-hour test to finish |
| 2. MVP | Search → play, queue, media keys, tray | ✅ Done on Windows (tray on macOS/Linux untested) |
| 3. Browse & library | Home, Explore, album/artist/playlist pages, sign-in | ⚪ |
| 4. Lyrics & look | Synced word-by-word lyrics, colours from album art | ⚪ |
| 5. Sound | EQ, normalize, crossfade, DJ mode | ⚪ |
| 6. Smart | Mixes, radio, Replay/Rewind, imports, backup | ⚪ |
| 7. Offline | Downloads, local music folders | ⚪ |
| 8. Integrations | Discord, Last.fm, OS polish | ⚪ |
| 9. Connect | Cast, UPnP, remote, Listen Together | ⚪ |
| 10. Extras | Sing (vocal removal), song recognition | ⚪ |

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

---

## Conclusion so far

**Rust is paying off on the main goal.** With real music playing and the window minimized, the app uses **about
27 MB of RAM and around 0.1% CPU**, roughly a fifth of the memory budget and a tenth of the CPU budget. Playback is
gapless, seeks exactly, and survives headphones being plugged in and out. The cost is still speed of development:
every feature is written from scratch, and the program has grown to 19.5 MB. Phase 2 made it a usable player:
search YouTube Music, queue songs and control them from the keyboard or the tray. Streaming from the internet
costs little: a 45-minute run with the window closed stayed at **about 60 MB and 0.03–0.07% CPU**, flat the whole
time. Next up: **Phase 3**: Home, album, artist and playlist pages, and signing in to your own library.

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
- Built with [Slint](https://slint.dev) and other open-source libraries. See [TECH-STACK-RESEARCH.md](TECH-STACK-RESEARCH.md).

Licensed under the **GNU General Public License v3.0 or later**.

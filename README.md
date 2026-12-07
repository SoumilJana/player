# Player _(working name)_

A **lightweight desktop music player** for **Windows, macOS and Linux**, written in Rust. It is built to stay out of the
way: you can leave it playing while you game, edit video or compile, and barely notice it's there.

> [!IMPORTANT]
> **Unofficial.** This project is based on the ideas of [Prism](https://github.com/Yigder/Prism) by Yigder, an Android
> music app, but it is **not made or supported by him**. Please report bugs in **this repository's Issues**, never in Prism's.
> It is not affiliated with Google, YouTube, Spotify or Apple.

**Status:** early development, Phase 0 of 10. Nothing is ready to use yet.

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
| 0. Setup | Toolchain, project skeleton, empty window, CI | 🟡 In progress |
| 1. Audio core | Play files and URLs; meet the background targets | ⚪ Not started |
| 2. MVP | Search → play, queue, media keys, tray | ⚪ |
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

**Still to do in Phase 0:** installers (need the final name and icon), and the first CI run (needs this repository on GitHub).

---

## Conclusion so far

The groundwork is done. **Rust is paying off on the main goal:** the empty app uses **about 25 MB of RAM and no CPU** while
idle, far below the 150 MB budget, which leaves plenty of room for the real player. The cost is speed of development:
because Prism's Android code can't be reused, every feature has to be written from scratch, so reaching Prism's level
will take many phases. Next up: the app's name and icon, then **Phase 1**, the audio engine, where we prove the
background targets hold while music is actually playing.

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

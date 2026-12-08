# Session log

What was done in each working session, newest first. Add an entry at the end of every session.

Format: date · what was done · decisions made · what's left open.

---

## Session 2 · 2026-12-08: Phase 1, audio core

### Done
- Audio engine in `crates/core/src/audio/`: `source` (file, or http(s) link read with range requests), `decode`
  (Symphonia 0.6, sample-accurate seek), `mix` (to stereo, rubato 5 resampling, device channel layout), `output`
  (cpal 0.18 stream fed from an `rtrb` lock-free ring, volume ramp, played-frame counter) and `engine` (`Player`:
  load, queue next gaplessly, play/pause/seek/stop, volume, status).
- Test screen in `ui/main.slint` and `crates/app/src/main.rs`: path/link box, Play now / Play next, seek bar,
  play/pause, stop, volume; the first two command-line arguments play and queue.
- `crates/core/examples/play.rs`: plays from the command line with no UI, for testing and measuring the engine.
- Tests: 9 unit tests, plus `tests/gapless.rs` with two small MP3 fixtures (one tone cut in two must join with no gap).
- CI: added `libasound2-dev` for cpal on Linux. Phase 0's first CI run had passed on all three OSes.
- Checked on Windows: a 4-file gapless chain (MP3 44.1 kHz → AAC 48 kHz → FLAC 96 kHz → Ogg mono) with 0 underruns;
  a link from a local range-capable test server, with a seek to 60 s; headphones plugged in and out (by the user).
- **Measured (B1)**, real 256 kbps MP3s (the user's own files concatenated), Windows, release build:
  minimized CPU **0.04–0.15%** over 8 minutes, RAM **27.5 MB** working set / 7.6 MB private, window open 0.09% CPU,
  startup to a window 51–157 ms, binary **17.5 MB** (was 9.7 MB; mostly reqwest + rustls).

### Decisions
- Engine thread wakes every 250 ms while playing to top up a 2 s buffer; it sleeps without a timeout while paused or
  stopped, and the cpal stream is paused too (rule B1).
- **Device changes (Windows finding):** a stream opened on the *default* device is moved to the new device by
  Windows itself, but cpal still reports `StreamInvalidated`; and opening a new stream fails with
  `RPC_E_CHANGED_MODE` for as long as the headphones are the default. So that report is only a hint: the engine
  keeps the stream and reopens only if the device is gone (`DeviceNotAvailable`) or the card takes no audio for
  1.5 s while playing. Devices are opened on a short-lived helper thread with a 5 s limit, so a hung open can't block
  the engine. On a reopen the track restarts from the same position with a fresh buffer.
- Opus, AAC encoder-delay trimming and a separate network-read thread are deferred to Phase 2 (YouTube streams).
- The 1-hour test was stopped at 8 minutes by the user's choice, to be finished later.
- Volume uses a squared curve (slider 0–100 → gain v²).

### Open
- [ ] Full 1-hour minimized playback measurement (Phase 1's "done when").
- [ ] Check playback by hand on macOS and Linux (CI only builds and tests there).
- [ ] Choose the app's name and icon (still open from Session 1), then installers.
- [ ] Phase 2: Opus, AAC delay trim, network read thread, then search → stream → play.

---

## Session 1 · 2026-11-14 → 2026-12-07

### Done
- **2026-11-14** Created the project folder and cloned `SoumilJana/Prism-Fork-WebApp` (fork of Yigder/Prism, v1.8.5,
  commit `be2035a7`). Read the whole codebase: 477 Kotlin files, about 131k lines.
- Explained the options: a desktop app versus a web app with a server versus Electron/Tauri. **Chose a desktop app** for
  Windows and macOS.
- Wrote the proposal to Prism's author: [PROPOSAL.md](PROPOSAL.md).
- **Posted it as an issue:** [Yigder/Prism#505](https://github.com/Yigder/Prism/issues/505), from @SoumilJana.
- Moved the project from `D:\PrismWebApp` to **`D:\Projects\PrismWebApp`**. The old folder had to be deleted by hand
  (a safety check blocked it).
- **2026-11-15** Yigder replied and closed #505 as answered: **approved** as a separate, unofficial project with its own
  name and icon, in our own repo, with no PRs to his. User d-nukte asked for Linux support.
- **2026-12-07** Wrote [RULES.md](RULES.md): Yigder's conditions A1–A10, our rules B1–B5 (lightweight, no server, no data
  collection, YouTube Music/Spotify/Apple Music import without branding), and a release checklist.
- **Switched to Rust** (from Kotlin/Compose Multiplatform) for rule B1 (≤ 150 MB RAM, ≤ 1% CPU in the background).
  Wrote [PLAN.md](PLAN.md): the Rust architecture, feature map and 11 phases.
- Researched crate versions and compatibility, and found better options. Wrote
  [TECH-STACK-RESEARCH.md](TECH-STACK-RESEARCH.md): pinned versions, RustyPipe replaced by ytmapi-rs plus a port of Prism's
  stream resolver, Opus added, and about 85% of Prism's features portable.
- Wrote [PRISM-REFERENCE.md](PRISM-REFERENCE.md): how Prism works, with a "where to look" index.
- Installed the toolchain **inside `.toolchain/`**:
  - Rust **1.100.1** (stable, MSVC), with rustfmt and clippy. `RUSTUP_HOME` and `CARGO_HOME` are set as user environment
    variables pointing into `.toolchain`, and `.toolchain\cargo\bin` is on the user PATH.
  - Visual Studio **Build Tools 2022** (C++ workload) in `.toolchain\vs-buildtools`. The Windows SDK installs to
    `C:\Program Files (x86)\Windows Kits` (Windows requires that location).

### Decisions
- Language: **Rust**. UI: **Slint**. Audio: **Symphonia + opus + cpal**. YouTube Music: **ytmapi-rs** plus our own port
  of Prism's stream resolver.
- Platforms: **Windows, macOS and Linux**.
- Prism is a **blueprint only**. No Prism code is compiled in.

### Open
- [x] Confirm the Build Tools install finished and a test Rust program builds: `cargo run` printed "Hello, world!".
  Note: an older Build Tools 2022 with C++ was already on the PC at `C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools`
  (installed before this project); Rust can use either.
- [ ] **Choose the app's name** (it can't be "Prism"; RULES A4). The user postponed this; see Phase 0 below
- [x] Create the GitHub repository: created before naming, as https://github.com/SoumilJana/player (2026-12-08)

### Phase 0 (started 2026-12-07, before naming)
- The project root `D:\Projects\PrismWebApp` is now a **git repository** (branch `main`, no commits or remote yet).
  `.gitignore` excludes `target/`, `.toolchain/` and `Prism-Fork-WebApp/`.
- Cargo workspace: `crates/core` (`player-core`, no UI) and `crates/app` (`player`, the Slint UI binary). UI in `ui/main.slint`.
  The placeholder name is **"Player (working name)"**; renaming touches `crates/*/Cargo.toml` and `APP_NAME` in `crates/core/src/lib.rs`.
- The empty Phase 0 window builds and runs on Windows. Release binary: **9.7 MB**.
- **Measured (rule B1)**, idle window, Windows:

  | Renderer | CPU (open / minimized) | Working set | Private |
  |---|---|---|---|
  | GPU (femtovg/OpenGL) | 0.20% / 0.00% | 95.8 MB | 42.1 MB |
  | **Software (chosen default)** | 0.00% / 0.00% | **24.7 MB** | **7.6 MB** |

  **Decision:** Slint's software renderer is the default (`crates/app/src/main.rs: select_renderer`). `SLINT_BACKEND` can
  still pick the GPU renderer. Revisit if scrolling or animations get heavy.
- CI workflow `.github/workflows/build.yml`: format check, clippy, tests and a release build on Windows, macOS and Linux,
  uploading the binaries. It runs once the repo is pushed to GitHub. Format and clippy pass locally.
- **2026-12-08** Wrote `README.md` (public GitHub page: goals, phase table, phase log with measurements and
  better/worse verdicts, conclusion, credits) and added the GPL-3.0 `LICENSE`. CLAUDE.md now requires keeping the
  README's phase log current.
- **Repository decision (user, 2026-12-08):** the app will be published to a **new, separate GitHub repo**, not the fork
  `SoumilJana/Prism-Fork-WebApp`. The fork stays as the reference copy only.
- **2026-12-08** Committed Phase 0 (`38b542c`) and pushed `main` to the new public repo
  **https://github.com/SoumilJana/player**, which is now remote `origin`. The first CI run was started by the push.
  **CI result: all three pass**: Windows ✅, Linux ✅, macOS (Apple Silicon) ✅. The macOS job first failed to start
  because GitHub had no Apple Silicon runners free, and passed when re-run.
- **Not yet done in Phase 0:** installers (MSI/DMG/AppImage) need the final name and icon.

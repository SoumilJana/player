# Session log

What was done in each working session, newest first. Add an entry at the end of every session.

Format: date · what was done · decisions made · what's left open.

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
- [ ] Create the new GitHub repository once named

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
- **Not yet done in Phase 0:** installers (MSI/DMG/AppImage) need the final name and icon. Running CI needs the GitHub repo.

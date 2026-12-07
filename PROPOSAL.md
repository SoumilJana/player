# Proposal: Prism Desktop for Windows and macOS

**To:** Yigder, author of Prism
**From:** Soumil Jana (@SoumilJana)
**Status:** Asking for your blessing and your preferences before any code is written

---

## 1. Summary

I'd like to build a **desktop version of Prism for Windows and macOS**. It would bring as many of Prism's features as
possible to laptops, built from Prism's own Kotlin code and not as a separate clone written from scratch.

The key promises:

- **The Android app is not touched.** All desktop code lives in its own folder and its own Gradle build. Nothing under
  `app/`, `baselineprofile/` or the root Gradle files changes, and the Android build never sees the desktop code.
- **Your new features keep flowing in.** Most of Prism's code is compiled **unchanged** into the desktop app. When you
  ship a release, the desktop app picks up most of it by merging and rebuilding.
- **Same values as Prism.** It has no server, no telemetry and no tracking. The YouTube session stays inside the app. It
  stays unofficial and not affiliated with Google or YouTube. It stays licensed under GPL-3.0-or-later, with full credit to you.

I'm asking for permission first. GPL allows this kind of work anyway, but Prism is your project and your name is on it,
and I'd rather do this with you than around you.

## 2. Why a desktop version

Prism has no counterpart on laptops. People who use it on their phone and TV lose their lyrics, Replay, mixes and Looks the
moment they sit at a computer. Prism already treats other screens as first-class (TV, Android Auto, the browser remote,
Handoff), so a laptop app is the next screen in that line. Handoff and Listen Together already work between devices on
Wi-Fi, so a laptop could join them.

## 3. What I studied

I read through the whole repository at v1.8.5 (commit `be2035a7`): 477 Kotlin files, about 131,000 lines. The findings that
shape this plan:

| Part of Prism | Size | How tied to Android |
|---|---|---|
| `data/innertube`: YouTube Music API, parsing, search ranking | ~3.5k lines | **Not at all.** It can be compiled as-is. |
| `data/lyrics`: 10 providers, TTML/LRC/QRC/YRC/KRC, romanization | ~2.6k lines | Essentially none |
| `data/foryou`, `blend`, `imports`, `seasonal`, Replay/Rewind | ~8k lines | Light: `Log`, `Context`, WorkManager |
| `data/stream`: stream resolving | ~1.4k lines | Light, except `PlayerJsSolver` (androidx.javascriptengine) |
| `playback/*Processor.kt`, `playback/sing`: EQ, normalize, spatial, Sing | ~3k lines | Only the media3 `AudioProcessor` interface |
| `playback/PlaybackService`, `PlayerConnection` | ~4.4k lines | **Heavy:** Media3 session and ExoPlayer |
| `ui/`: screens, player, theme, components | ~60k lines | Mostly Compose, which also runs on desktop. Some `Context`/`Intent` use |
| `ui/tv`, `ui/lockscreen`, `widget`, Android Auto | ~10k lines | Android-only, so not ported |

Across all files, the most common imports are Compose (`foundation`, `material3`, `runtime`, `ui`). These exist almost
identically in **Compose Multiplatform** for desktop, as do Coil 3, Haze, OkHttp, kotlinx.serialization, NewPipe
Extractor, jsoup, kuromoji, zxing and ONNX Runtime.

## 4. The approach

**Technology:** Kotlin and **Compose Multiplatform (Desktop/JVM)**, which is the same language and UI toolkit Prism already uses.
It produces native installers: an `.msi` for Windows and a `.dmg` for macOS.

**Where it lives:** a new top-level `desktop/` folder with its own `settings.gradle.kts`. Opening the project root in
Android Studio, or running `./gradlew :app:assembleDebug`, behaves exactly as today.

```
Prism/
  app/                 ← unchanged
  baselineprofile/     ← unchanged
  desktop/             ← new, separate Gradle build
    shared-files.txt   upstream files compiled as they are
    shims/             tiny stand-ins for the few Android APIs used lightly (Log, SystemClock, …)
    src/               desktop-only code: window, audio engine, sign-in, OS integration
    scripts/           upstream-report: lists upstream changes that need porting
```

### How it stays in step with Prism

Every file used from Prism falls into one of four tiers:

| Tier | What it means | When you release a new version |
|---|---|---|
| **Shared** | Your file, compiled **unchanged** from `app/src/...` | Picked up automatically |
| **Shimmed** | Your file, unchanged, compiled against tiny desktop stand-ins for `android.util.Log`, `SystemClock`, the media3 `AudioProcessor` interface and similar | Picked up automatically. If you start using a new Android API, the desktop build names it and a shim is added |
| **Ported** | A copy with desktop edits, headed `// upstream: <path> @ <commit>` | A script shows exactly what you changed since that commit, so it can be re-applied |
| **Desktop-only** | Window, audio output, OS media keys, sign-in | Not affected |

Some things are generated from your files at build time, so they also update by themselves:
- **All 31 languages:** `R.string.*` and the string tables are generated from `res/values*/strings.xml`, so
  `tr(R.string.x)` works unchanged and translation fixes reach desktop for free.
- **Icons and fonts** from `res/drawable` and `res/font`.

### The audio engine (the biggest piece of new work)

ExoPlayer is Android-only. The desktop engine works as follows:

```
FFmpeg decoder  →  PCM  →  Prism's own AudioProcessors  →  crossfade mixer  →  system audio output
                           (EQ, normalize, AutoEq, speed/pitch,
                            spatial, edge silence, Sing's vocal stem)
```

Because the engine implements the same `AudioProcessor` interface, `ParametricEqProcessor`, `NormalizerProcessor`,
`ShiftProcessor`, `SpatialAudioProcessor`, `EdgeSilenceProcessor`, `Downmix` and `VocalStemProcessor` run **unchanged**.
The engine exposes the same state the UI already reads from `PlayerConnection` (current song, queue, playing, shuffle,
repeat, lyric position…), so the screens need little change.

### Android-only libraries and their desktop replacements

| On Android | On desktop |
|---|---|
| Media3 ExoPlayer | FFmpeg (JavaCV) + `javax.sound` engine, described above |
| Media3 session / notification | Windows media overlay (SMTC), macOS Now Playing, keyboard media keys |
| Room, DataStore | Room and DataStore for JVM, with **the same schema and keys** |
| WorkManager | In-app coroutine scheduler |
| androidx.javascriptengine (EJS solver) | GraalJS, running the same `assets/ejs` scripts |
| WebView sign-in | Embedded Chromium (KCEF). As fallbacks: sign in from Prism on the phone over Wi-Fi (as the TV does), or paste cookies |
| MediaStore (local music) | Folder scan + jaudiotagger |
| AudioRecord (recognition) | `javax.sound` microphone input |
| NsdManager (Together / Handoff) | jmDNS |

Every new library would be GPL-compatible and listed on the open-source licenses page, as `CONTRIBUTING.md` asks.

## 5. Features

**Planned for desktop:** search and ranking; Home, Quick picks, Speed dial, Explore, charts, moods; albums, artists,
playlists, podcasts (YouTube and RSS); library sync, likes, uploads; queue, shuffle, Smart Shuffle, radio, autoplay;
lyrics from all sources in all styles, word by word, with translation, romanization and immersive mode; crossfade, DJ mode,
EQ, headphone correction, normalize, speed and pitch, Sing; Daily Mixes, Release Radar, For You; Replay, Rewind, milestones,
clock, calendar, Finish the lyric; history imports; Blend; Looks, themes, fonts, backgrounds; downloads and smart downloads;
local music; song recognition; music videos; Cast, UPnP and the browser remote; Listen Together and Handoff with phones;
Last.fm, Discord and Spotify; **backup and restore compatible with the phone's backup file**; all 31 languages.

**Not planned** (no laptop equivalent): lock-screen player, Android Auto, home-screen widgets, quick-settings tiles,
Pause when face down, the TV interface, and the in-app APK updater (a desktop update check replaces it).

## 6. Roadmap

Each phase ends with a build that runs.

| Phase | Delivers |
|---|---|
| 0. Setup | `desktop/` build; CI producing an empty-window MSI and DMG |
| 1. Foundation | Shims, string/resource generation, shared files compiling; settings and database |
| 2. Playback MVP | Stream resolving, audio engine, desktop shell, search → play. **First usable app** |
| 3. Browse and library | Home, Explore, album/artist/playlist/podcast pages, library, sign-in |
| 4. Lyrics and player | All lyric sources and styles, player customization, Looks |
| 5. Sound | EQ, normalize, AutoEq, speed/pitch, crossfade, DJ mode, Sing |
| 6. Smart features | Replay, Rewind, mixes, radio, imports, Blend, backup/restore |
| 7. Offline and local | Downloads, smart downloads, local folders, recognition |
| 8. Connect | Media keys, tray, Discord, Last.fm, Spotify, Cast, remote, Together, Handoff |
| 9. Video and polish | Music videos, shortcuts, accessibility, installers, update check |

## 7. Testing

- Your existing pure unit tests in `app/src/test` (parsers, lyrics, search ranking, imports) run against the desktop build
  for the shared files.
- CI builds the Windows installer on a Windows runner and the macOS installer on a macOS runner.
- A check that the work leaves Android alone: `git diff upstream/main -- app/ baselineprofile/ settings.gradle.kts build.gradle.kts`
  must be empty.

## 8. Questions for you

1. **Are you happy for this to exist?** If not, I'll respect that.
2. **Where should it live?**
   (a) in my fork, as an independent unofficial desktop build that credits you;
   (b) as a `desktop/` folder in your repository, reviewed by you one pull request per phase; or
   (c) somewhere else you prefer.
3. **Name and icon:** may it be called "Prism Desktop" and use Prism's icon, or would you prefer a different name so it
   isn't mistaken for your official app?
4. **Releases:** may desktop builds be published on GitHub Releases, and should they say "unofficial"?
5. **Anything to avoid:** features, services or approaches you don't want on desktop.
6. **Small upstream changes:** if a later step ever needs a tiny refactor in `app/` (for example, moving a pure function
   out of an Android-bound file), would you consider that in a separate, isolated pull request? The plan does **not** depend on it.

## 9. Licence and credit

The desktop app stays **GPL-3.0-or-later** and keeps the copyright notice and the credits in Prism's README. Its about
page names you as Prism's author, and nothing in it suggests an affiliation with Google or YouTube.

Thank you for Prism, and for reading this. You can reply on this issue, and I'll get a notification.

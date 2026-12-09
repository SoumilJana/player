# Prism reference: what it is, what it does, how it works

A reference to the Android app we use as our blueprint. Use it to answer "how did Prism do X?" and to find the
file to read for the full details.

- **Source studied:** `Prism-Fork-WebApp/`, v1.8.5, commit `be2035a7` (2026-11-13). **Updated 2026-12-10 to v1.8.9,
  commit `f4d46377` (2026-12-05)**, fast-forwarded from Yigder/Prism (remote `upstream`, fetch only; push disabled).
  Sections below describe 1.8.5 unless they say otherwise.
- **Original project:** <https://github.com/Yigder/Prism> by Yigder, GPL-3.0-or-later
- **Paths below** are relative to `Prism-Fork-WebApp/app/src/main/java/com/prism/music/` unless they start with `app/`.
- Related: [PLAN.md](PLAN.md) · [RULES.md](RULES.md) · [TECH-STACK-RESEARCH.md](TECH-STACK-RESEARCH.md)

---

## 1. What Prism is

**Prism** is a free, unofficial **YouTube Music client for Android phones and Android TV**. Its tagline is *"Your music,
refracted."* It plays YouTube Music's catalogue with no ads and no tracking, and adds features that YouTube Music doesn't
have:

- lyrics from ten sources, word by word;
- mixes and stats worked out on the phone;
- Sing, which takes the voice out of a song;
- DJ mode, Looks, casting, Listen Together and more.

**Its principles** (from its README and `CONTRIBUTING.md`):
- **No Prism server and no telemetry.** History, recommendations, downloads and settings stay on the phone.
- **The YouTube session stays in Prism.** Cookies are never sent to third parties.
- **Unofficial.** No affiliation with Google or YouTube, in its name, icons or wording.
- **An account is optional.** Prism works signed out, with local playlists. Signing in syncs the user's YouTube Music library.

**Facts**

| | |
|---|---|
| Platforms | Android 8.0+ (minSdk 26, targetSdk 36), Android TV / Google TV, Android Auto |
| Size | ~131,000 lines of Kotlin in 477 main files, plus ~420 unit-test and ~110 instrumented-test files |
| Languages | 31 UI languages (translated by Claude, corrections welcome) |
| Distribution | APK from GitHub Releases (not on the Play Store). TV install code via the Downloader app |
| Version history | 35 releases in `CHANGELOG.md`, 1.6.0 → 1.8.5 (git history starts at "Prism 1.0.0", 2026-10-04) |
| Licence | GPL-3.0-or-later |

## 2. Feature overview (as of 1.8.5)

| Area | What Prism does |
|---|---|
| **Browse** | Home (Quick picks, Speed dial, YouTube's shelves plus Prism's own sections), Explore, charts, moods & genres, albums, artists, playlists, podcasts |
| **Search** | Suggestions, Prism's own ranking of top results, 30 recent searches, and **search by a line of lyrics** |
| **Library** | Liked songs, playlists, albums and artists. Works without an account (Prism playlists), syncs when signed in. Uploads, smart playlists, tags, duplicates detection |
| **Playback** | Queue, shuffle, **Smart Shuffle**, repeat, autoplay/radio, sleep timer, **crossfade**, **DJ mode**, speed and pitch, skip silence, music video in one tap |
| **Lyrics** | **10 sources**, word by word, **6 styles**, translation, romanization, immersive full-screen lyric video, lyrics on Android Auto |
| **Sound** | Equalizer, **headphone correction (AutoEq)**, volume normalization, **Prism Spatial**, lossless playback of the user's own files |
| **Sing** | Removes the vocals on the phone (Spleeter model) so the user can sing along |
| **For you** | Daily Mixes, time-of-day mix, Release Radar, Discover (New to you, Deep cuts, On this day), seasonal/holiday mixes, Prism's own radio |
| **Replay / Rewind** | Top songs, artists and genres for any period; listening clock and calendar; milestones; monthly recap; yearly Rewind story; Finish the lyric game; Replay widgets |
| **Offline** | Downloads with lyrics and covers, **Smart Downloads** (predicts what will be played), local music files, offline artist pages |
| **Recognize** | Shazam-style song recognition (only the fingerprint is sent) |
| **Personalize** | **Looks**: colours, fonts, icons, backgrounds, player and lyric layouts. Saved, shared and community Looks. Seasonal designs |
| **Connect** | Chromecast/Google TV, UPnP/DLNA speakers, browser remote, **handoff** between Prism devices, **Listen Together** on the same Wi-Fi, Prism TV paired to the phone |
| **Social** | **Blend**, a shared playlist from two people's tastes swapped by QR code; share cards |
| **Bring your history** | Import plays and playlists from Spotify's data download, YouTube Music (Google Takeout) or Last.fm |
| **Other services** | Last.fm scrobbling, Discord status, Spotify (bring-your-own developer app) |
| **Phone extras** | Lock-screen player, home-screen widgets, quick-settings tiles, Pause when face down, voice search, Performance mode |

## 3. Technology

| Layer | Used in Prism |
|---|---|
| Language | Kotlin 2.4 (JVM 17+) |
| UI | Jetpack Compose + Material 3, Compose adaptive, `androidx.tv` Material for TV |
| Navigation | Navigation Compose (string routes such as `album/{id}`, `artist/{id}`) |
| Audio | **Media3 ExoPlayer** (+ HLS), Media3 Session (notification, Android Auto, media buttons) |
| Network | OkHttp 5, kotlinx.serialization JSON |
| YouTube | Own InnerTube client (`data/innertube`), **NewPipe Extractor** v0.26.5, yt-dlp's EJS solver on **androidx.javascriptengine** |
| Database | **Room** (SQLite) with exported schemas in `app/schemas/` |
| Settings | AndroidX **DataStore** Preferences (`data/prefs/Settings.kt`, ~3,500 lines) |
| Background | Kotlin coroutines, **WorkManager** |
| Images | **Coil 3**, AndroidX Palette (colours from album art), **Haze** (blur/glass) |
| Other | jsoup (HTML), Kuromoji (Japanese), ONNX Runtime (Sing), ZXing + CameraX (QR), Room, Rhino (in NewPipe) |
| Dependency wiring | **By hand** in `AppContainer.kt`. No Hilt or Dagger |
| Build | Gradle (Kotlin DSL), AGP 9.4, baseline profiles (`:baselineprofile`). **R8/minification must stay off** (reflection in NewPipe/Rhino) |

## 4. Code map

| Folder | Lines | What's in it |
|---|---|---|
| `AppContainer.kt`, `MainActivity.kt`, `TvActivity.kt` | ~2.6k | App start-up, dependency wiring, phone and TV entry points, navigation graph |
| `data/innertube/` | 3.5k | YouTube Music API client, response parsing, search ranking, music-video matching |
| `data/stream/` | 1.4k | Finding a playable audio/video URL for a song |
| `data/lyrics/` (+ `roman/`) | 2.6k | Lyric providers, LRC/TTML/QRC/YRC/KRC parsers, word timing checks, translation, romanization |
| `data/foryou/` | 2.4k | Mixes, radio, Release Radar, Discover |
| `data/imports/`, `data/spotify/` | 4.9k | History imports, track matching, Spotify connection |
| `data/db/` | 1.4k | Room database: entities, DAOs, migrations |
| `data/prefs/` | 3.8k | All settings, EQ presets, saved colours |
| `data/looks/` | 1.5k | Looks (themes), seasons, community gallery |
| `data/local/` | 1.8k | Local music files, embedded lyrics, lossless files |
| `data/` (rest) | 8.5k | Library, Replay, Rewind, milestones, backup, account, smart playlists, updates… |
| `download/` | 1.6k | Downloads, smart downloads, cache eviction |
| `playback/` | 12.4k | Playback service, queue, crossfade (Mix), DJ mode, audio processors, video sync, Discord, Android Auto |
| `playback/sing/` | 2.3k | Vocal separation (Spleeter / ONNX) |
| `playback/together/` | 0.8k | Listen Together |
| `connect/` | 6.4k | Cast, UPnP, browser remote, handoff, TV link, local HTTP server, crypto |
| `ui/screens/` (+ `settings/`) | 33.9k | Every screen and the settings pages |
| `ui/player/` | 10.5k | Now playing, lyrics view, mini player, immersive player, queue |
| `ui/components/`, `ui/theme/` | 12.9k | Design kit, colours, icons, glass/blur, backdrops |
| `ui/tv/`, `ui/lockscreen/`, `widget/` | 9.2k | TV screens, lock-screen player, home-screen widgets |
| `app/src/main/res/` | n/a | Strings in 31 languages (5,064 strings each), vector icons, fonts |
| `app/src/main/assets/` | n/a | `ejs/` (yt-dlp solver), `licenses/`, `looks/`, `remote/` (browser remote icon) |
| `app/src/test/` | n/a | Unit tests with fixtures (`resources/`: imports, lyrics tags, match benchmarks) |

## 5. How the main parts work

### 5.1 Talking to YouTube Music: `data/innertube/`
- **`InnerTube.kt`** is a minimal client for YouTube Music's private **InnerTube API** (`https://music.youtube.com/youtubei/v1/`),
  the same API the music.youtube.com website uses.
  - It sends a `WEB_REMIX` client context with a Chrome-on-Windows user agent and the client version, which is refreshed
    from the website at start-up. It also sends the language (`hl`) and country (`gl`).
  - **Signed in:** the browser cookies are sent, plus a **`SAPISIDHASH`** header: `SHA1("<time> <SAPISID> <origin>")`, the same scheme as ytmusicapi.
    Brand accounts use `onBehalfOfUser` from the `DATASYNC_ID`.
  - If YouTube answers "invalid argument", it switches to a **plain context** (no brand delegation, `en`/`US`) for the rest of the session.
  - It also has an Android YouTube Music client (`androidMusicPost`) for synced lyrics, a `webPost` for youtube.com, and a visionOS client for streams.
- **`YouTubeMusic.kt`** holds the higher-level calls: `home`, `explore`, `charts`, `moodsAndGenres`, `search` / `searchTop` /
  `searchSuggestions`, `album`, `playlist` (with continuations), `artist`, `next` (the queue/radio after a song), `related`,
  `lyrics` / `syncedLyrics`, `likedSongs`, `library*`, uploads, `history`, podcasts, `like` / `dislike`, `addToPlaylist`,
  `credits`, `heatmap` ("most replayed"), `accountInfo`.
- **`Parser.kt`** turns YouTube's deeply nested JSON into `data/model/Models.kt` types: `Song`, `SongItem`, `AlbumItem`,
  `PlaylistItem`, `ArtistItem`, `PodcastItem`, `Shelf`, `Episode`…
- **Language-independent detection:** Quick picks and Speed dial are found **by shape** (the first carousel of song rows, or
  the shelf headed with the user's own name), not by English title, so they work in every language (`Models.kt: quickPicks()`, `speedDial()`).
- **`SearchRank.kt`**: Prism's own "Top results". It picks the best single match, then orders each kind of result by how well it matches, using play counts and the listener's taste.
- **`MusicVideoMatch.kt`**: finds a song's official video when YouTube doesn't link one. It must be the artist's channel or VEVO with about the same length,
  and not a cover, live set or lyric video.

### 5.2 Getting a playable stream: `data/stream/`
`StreamResolver.kt` turns a video id into a playable `googlevideo` URL. It tries these in order:
1. **A direct request as YouTube's visionOS app** (`InnerTube.visionOsPlayer`, about 0.2 s).
2. **NewPipe Extractor, anonymously**, if step 1 gives no plain answer.
3. **Signed-in player clients** (`InnerTube.PlayerClient`) for songs YouTube won't play anonymously (age-restricted,
   Premium-only), tried in turn: `TV_SAMSUNG`, `WEB_EMBEDDED`, `TV_OLD`, and others. Notes in the code record which ones
   YouTube has broken and when (for example, the newer TV client only answers with SABR streaming and no links, as of 2026-10).
4. **Cipher solving** (`PlayerJsSolver.kt`): signed-in links carry an `s` signature and an `n` throttling parameter. Prism
   downloads YouTube's player JS and runs **yt-dlp's EJS solver** (`assets/ejs/*.js`, Unlicense, using meriyah and astring) in
   a V8 sandbox to compute them, because NewPipe's regexes no longer find those functions.
- **Choosing audio** (`AudioPick.kt`): Opus (itag 251) is preferred over AAC (itag 140) at the same quality tier, the same
  way YouTube Music chooses. Premium accounts can get 256 kbps.
- Failures are remembered per song and per account (`ForgetOnForbidden.kt`), and live streams play from their HLS manifest.

### 5.3 Playback: `playback/`
- **`PlaybackService.kt`** (3.2k lines) is a Media3 `MediaLibraryService`. It owns the ExoPlayer, the media notification,
  Android Auto's browse tree (`MediaTree.kt`), autoplay (`maybeAutoplay`), and play-history recording.
- **`PlayerConnection.kt`** is what the UI talks to. It exposes `StateFlow`s (current song, queue, index, playing,
  shuffle, repeat, video mode, lyric offset, speed/pitch, sleep timer) and the commands (`playQueue`, seek, next, and so on).
- **Queue rules:**
  - Repeat cycles off → all → one.
  - Shuffle cycles off → shuffle → Smart Shuffle, which mixes recommendations in.
  - `StartKind` (list, single, radio, DJ set, video, spoken) decides how shuffle and autoplay behave.
  - `HistoryShuffleOrder.kt` keeps the songs already heard behind the current one, so Previous works properly.
  - `SessionHeard.kt` powers "No repeats this session".
- **Audio chain:** custom Media3 `AudioProcessor`s, in Prism's own code:
  - `NormalizerProcessor`: per-song loudness gain plus a peak limiter, so it works on every output, offline too.
  - `ParametricEqProcessor` + `ParametricEq` + `data/HeadphoneEq.kt`: the EQ and AutoEq headphone correction (EqualizerAPO-style filters).
  - `SpatialAudioProcessor`: "Prism Spatial", which combines mid/side widening, head-shadow crossfeed and early reflections.
  - `EdgeSilenceProcessor`: trims only the silence before the first sound and after the last sound of a song.
  - `ShiftProcessor`: moves a player's audio by whole frames, so crossfade's second player is exactly in step with the main one.
  - Speed and pitch use ExoPlayer's playback parameters (`PlayerConnection.setMusicSpeed` / `setMusicPitch`, `ui/player/SpeedPitch.kt`).
  - `Downmix` (scans only) turns decoded audio into low-rate mono for analysis and notes the loudest sample.
- **Crossfade** (`Mix.kt`, `MixEngine`): the ending song fades out while the next fades in. In auto mode, the length is
  worked out for each pair of songs from the ending's fade-out, the next song's quiet intro and their tempos (`MixTempo.kt`).
- **Song scans** (`MixTempo.kt`, `QuickScan.kt`) decode audio once to find the **BPM**, beat confidence, first and last sound, **key**
  (`MusicKey.kt`, Camelot wheel), **energy** (`Energy.kt`) and the waveform outline for the progress bar (`data/SongWaves.kt`).
- **DJ mode** (`DjMode.kt`, `DjSequencer.kt`, `DjPrescan.kt`) scans the songs ahead and orders them so keys and tempos
  blend, with an energy flow (level, rising or settling), crossfade and beat matching.
- **Music videos** (`VideoSync.kt`) find how far a video's audio is shifted from the album version, using a 100 Hz energy-rise
  fingerprint in 16 bands, so the lyrics still line up.
- **Discord** (`DiscordPresence.kt`) connects to Discord's gateway as the user and updates only the presence.

### 5.4 Lyrics: `data/lyrics/`
- **Sources** (`data/prefs/Settings.kt: LyricsSource`, in the default order):
  1. Better Lyrics (Apple Music word-by-word)
  2. LyricsPlus (several mirrors)
  3. Bini
  4. QQ Music
  5. LRCLIB (line-by-line)
  6. NetEase
  7. KuGou
  8. Unison
  9. YouTube Music (LyricFind)
  10. Genius (plain text)
  11. The song file's own tags, which are off until turned on

  The provider endpoints are in `Lyrics.kt`.
- **Formats:** LRC, TTML (Apple), QRC, YRC and KRC (Chinese word-timed formats) are all parsed into `LyricWord` timings.
- **`WordTiming.kt`** detects bad word timings (words outside their line, out of order, or all the same length) and falls back to line timing.
- **`LyricSearch.kt`** powers search by a line of lyrics. It searches lyrics saved on the phone first, then Genius's index.
- **`LyricsTranslator.kt`** translates line by line through Google Translate's keyless web endpoints, only when the user turns it on.
  Results are cached, because Google rate-limits.
- **`Romanizer.kt`** picks an engine per line by script: Korean (Revised Romanization, done on the phone), Japanese
  (Kuromoji, with a downloadable dictionary), Cyrillic and Greek on the phone, and Google's romanization for the rest.
- **UI:** `ui/player/PlayerLyrics.kt`, `LyricStyles.kt` (6 styles), `ImmersivePlayer.kt`, `playback/CarLyrics.kt` (Android Auto).

### 5.5 Recommendations: `data/foryou/`, all worked out on the phone
- **Mixes** (`MadeForYou.kt`, `MixMaker.kt`, `Variety.kt`):
  - Groups the listener's artists into **clusters**, then **interleaves** familiar songs with new ones.
  - Familiar songs are picked by weighted chance and **rested** after recent plays, so mixes change day to day.
  - The time-of-day mix is named by `TimeBucket`.
- **Prism's radio** (`LocalRadio.kt`, `YourMusic.kt`) scores songs from the user's own music. It uses **co-listening** (played near the
  seed song before) as the strongest signal, then the same artist, genre, blending keys and so on.
- **Autoplay top-up** (`RadioTopUp.kt`): what's added when the queue nears its end, starting from YouTube's `next` answer.
- **Release Radar** (`ReleaseRadar.kt`):
  - Checks the user's artists' pages every three days and announces releases that weren't there before.
  - The first look at an artist is a silent baseline.
  - Exact release dates come from Deezer.
- **Discover** (`Discover.kt`, `Discovery.kt`): New to you, Deep cuts (weekly, on Mondays) and On this day.
- **Genres** (`data/meta/MetaRepository.kt`): every song gets one of YouTube Music's genre categories, mapped from Deezer and iTunes genres.
- **Seasonal** (`data/seasonal/`): holiday mixes and covers.

### 5.6 History, Replay and Rewind: `data/`
- **Plays** are stored in the `play_events` table. A song counts once it has been heard for **10 seconds** by default (`HistoryRules.kt`).
- **Imported plays** are kept separately (`imported_plays`) and only count when the user chooses. The `counted_plays`
  view merges them (`data/db/Imports.kt`, `data/imports/PlayStats.kt`).
- **Replay:** `ReplayStats.kt` (habits by hour and weekday, streaks), `ReplayBuckets.kt`, `ui/screens/ReplayScreen.kt`, `ReplayCards.kt`.
- **Rewind** (`Rewind.kt`, `RewindParts.kt`, `Rewinds.kt`, `ui/screens/ReplayStory.kt`) is a yearly story that opens on December 1.
- **Milestones** (`Milestones.kt`, `MilestoneWatch.kt`), the **monthly recap** (`Recap.kt`) and **Finish the lyric** (`FinishLyric.kt`).
- **Imports** (`data/imports/`): Spotify's data download (`SpotifyExport.kt`), Google Takeout (`TakeoutHistory.kt`) and
  Last.fm (`LastFmHistory.kt`). `TrackMatcher.kt` finds each song on YouTube Music by title, artist and length, in a background worker.

### 5.7 Storage
- **Room database** (`data/db/Database.kt`; schemas in `app/schemas/com.prism.music.data.db.PrismDatabase/`).
  Main tables: `songs`, `play_events`, `lyrics`, `genres`, `motion_art`, `heatmaps`, `romanized`, `releases`, `mixes`,
  `blends`, `recognitions`, `imported_plays`, `import_matches`, `song_tags`, `song_traits`. It also has the `counted_plays` view.
- **Settings:** DataStore Preferences, one `AppSettings` data class (`data/prefs/Settings.kt`) covering about 1,000 values,
  sign-in cookies and visitor data among them.
- **Files:** downloads, cover art (`ArtworkStore.kt`), waveforms, Sing stems (`playback/sing/StemStore.kt`), canvases and the ONNX model (`ModelStore.kt`).
- **Backup** (`Backup.kt`, `ui/screens/BackupUi.kt`): chosen parts (settings, listening, sign-in…) go into one file.
- **Prism Account** (`PrismAccount.kt`): a local identity on the phone that owns likes, Prism playlists and Replay.
  With YouTube Music signed in, `bringOver` copies that account's library onto the phone.

### 5.8 Offline: `download/`, `data/local/`
- **Downloads** (`Downloads.kt`, `PlaylistDownloads.kt`) save songs together with their lyrics and covers.
- **Smart Downloads** (`SmartDownloads.kt`) use a small **logistic model** of play likelihood. Its inputs are recency-weighted plays,
  finish versus skip, likes, artist affinity and time of day. Everything runs on the phone.
- `SmartCacheEvictor.kt` keeps the cache trimmed. `LosslessSync.kt` matches the user's own lossless files to songs.
- **Local music** (`LocalMusic.kt`) reads files through Android's MediaStore, using their tags, with ids `local:<id>`.
  `EmbeddedLyrics.kt` and `LyricsTags.kt` read and write lyrics inside the files.

### 5.9 Sing: `playback/sing/`
- **Spleeter** (Deezer's model, converted for ONNX Runtime) separates the vocals of the exact copy that's playing.
  Songs are processed one at a time, the playing one first, and the stems are stored.
- `VocalStemProcessor` subtracts the vocals in real time, as much as the Sing level says.
- There are three separation levels: FULL and LIGHT (which need the model download) and QUICK (works anywhere, a few seconds per song).

### 5.10 Recognition: `data/recognize/`
- `Recognizer.kt` listens through the microphone for up to 12 seconds, asking Shazam at 4, 8 and 12 seconds and stopping at the first match.
- **Only a fingerprint is sent**, never the sound. `ShazamSignature.kt` is ported from SongRec (GPL-3.0).
- Offline, the fingerprint is kept and sent later.

### 5.11 Connect: `connect/`, `playback/together/`
- **Google Cast** (`Cast.kt`, `GoogleCast.kt`) speaks the CASTV2 protocol directly. The protobuf is hand-written with
  7 fields, with no Google SDK.
- **UPnP/DLNA** (`Upnp.kt`, `Discovery.kt`): SSDP discovery and AVTransport control. `MediaServer.kt` and `HttpServer.kt` serve audio to the speakers.
- **Browser remote** (`WebRemote.kt`, `RemoteServer.kt`) lets the user control Prism from any browser on the same Wi-Fi.
- **Handoff** (`Handoff.kt`, `HandoffPeer.kt`, `HandoffProtocol.kt`) moves the whole queue, the position, the order and the repeat
  setting to another Prism. It is encrypted with **X25519** (`LinkCrypto.kt`, plain Kotlin).
- **Prism TV** (`TvSync.kt`, `TvCast.kt`, `TvFollower.kt`, `TvInstall.kt`): the phone decides what plays and the TV decides where it's heard.
  The phone can also sign the TV in.
- **Listen Together** (`playback/together/`): phones on the same Wi-Fi play in step, found with Android NSD (mDNS).
- **Blend** (`data/blend/`): each person's **taste code** is swapped by QR code or text, with no server. While the QR code shows,
  the phone listens on the local network so the other phone can send its code back, and both make the same Blend.

### 5.12 Other services
- **Spotify** (`data/spotify/`) uses the user's **own developer app** with Authorization Code + PKCE in a browser and a local loopback
  receiver (`LoopbackReceiver.kt`). No secret or password reaches Prism. It reads likes, playlists, top items and recent plays.
- **Last.fm** (`data/lastfm/LastFm.kt`): scrobbling.
- **Podcasts:** YouTube podcasts (`YouTubeMusic.podcast*`) and RSS feeds (`data/podcast/`, with link and content safety checks in `RssGuard.kt`).
- **Updates** (`Updates.kt`) checks GitHub Releases for a newer APK.

### 5.13 Look and feel: `ui/theme/`, `data/looks/`
- **Looks** (`Looks.kt`, `LookStore.kt`, `LookGallery.kt`) bundle colours, fonts, icon style, shapes, backgrounds and layouts.
  They have an undo history, can be shared as `.prismlook` files (see `themes/` at the repo root), and come from a community gallery.
- Colours come from the album art, using Palette and `CoverGradient.kt`. Glass and blur effects use Haze (`Glass.kt`, `Frosted.kt`).
  Backdrops are in `Backdrops.kt`, and seasonal designs in `SeasonalDesigns.kt`.
- Fonts: Outfit, Manrope, Plus Jakarta Sans, Urbanist, Nunito, Fraunces, Geist Mono, Atkinson Hyperlegible Next and OpenDyslexic.

## 6. Privacy: what leaves the phone
| Goes to | What | When |
|---|---|---|
| YouTube Music | Requests and the signed-in session | Always (it's the music source) |
| Lyric services | Song title, artist, length | When showing lyrics |
| Deezer / iTunes | Artist and album names | Genres and release dates |
| Shazam | An audio fingerprint, never the sound | Recognition |
| Google Translate | Lyric text | Only with translation or some romanization turned on |
| Last.fm, Spotify, Discord, Wikipedia, RSS hosts | What each needs | Only if the user turns them on |
| Other devices on the user's Wi-Fi | Queue and playback state | Listen Together, Blend, handoff, while open |

## 7. Where to look: quick index

| Question | Start here |
|---|---|
| How is a YouTube request signed? | `data/innertube/InnerTube.kt`: `authorization()`, `context()` |
| Why did a song fail to play? | `data/stream/StreamResolver.kt`, `InnerTube.PlayerClient`, `PlayerJsSolver.kt` |
| How are search results ordered? | `data/innertube/SearchRank.kt` |
| How is a Home shelf recognised in any language? | `data/model/Models.kt`: `quickPicks()`, `speedDial()` |
| What plays after the queue ends? | `playback/PlaybackService.kt: maybeAutoplay`, `data/foryou/RadioTopUp.kt` |
| How does crossfade pick its length? | `playback/Mix.kt: autoLengthMs`, `playback/MixTempo.kt` |
| How does DJ mode order songs? | `playback/DjSequencer.kt`, `MusicKey.kt` (Camelot) |
| Which lyric source wins? | `data/prefs/Settings.kt: LyricsSource`, `data/lyrics/Lyrics.kt` |
| How are word timings checked? | `data/lyrics/WordTiming.kt` |
| How are Daily Mixes made? | `data/foryou/MixMaker.kt`, `MadeForYou.kt`, `Variety.kt` |
| What counts as a play? | `data/HistoryRules.kt` |
| How is Replay counted with imports? | `data/imports/PlayStats.kt`, `data/db/Imports.kt` (`counted_plays`) |
| How does normalization work? | `playback/NormalizerProcessor.kt` |
| How are AutoEq presets applied? | `data/HeadphoneEq.kt`, `playback/ParametricEq*.kt` |
| How does Sing remove vocals? | `playback/sing/Sing.kt`, `Spleeter.kt`, `VocalStemProcessor.kt` |
| How does casting work without Google's SDK? | `connect/GoogleCast.kt`, `connect/Cast.kt` |
| How do two devices pair securely? | `connect/LinkCrypto.kt`, `connect/HandoffProtocol.kt` |
| How does Spotify sign-in work without a server? | `data/spotify/SpotifyAuth.kt`, `LoopbackReceiver.kt` |
| What's in a backup? | `data/Backup.kt: BackupPart` |
| What setting controls X? | `data/prefs/Settings.kt` (`AppSettings`), `ui/screens/settings/SettingsMap.kt` |
| How is everything wired together? | `AppContainer.kt` |
| When did a feature arrive, and why? | `CHANGELOG.md` (code comments cite versions such as "1.8.1" and issue numbers such as "#301") |

**Tip:** Prism's code comments are unusually detailed. They explain *why* (often with the GitHub issue number), not only *what*.
To answer a "how did Prism do X?" question, search the code for the feature name or the version, then read the
comment above the class.

## 8. Credits Prism lists
- **Ideas from:** Apple Music, Spotify (Daily Mixes, Release Radar, Smart Shuffle, Blend, Crossfade, Wrapped, Jam) and BitChord.
- **Data:** YouTube Music, iTunes Search API, Deezer.
- **Lyrics:** Better Lyrics, NetEase, KuGou, LyricsPlus, Bini, LRCLIB, Unison, Genius, YouTube Music.
- **Code and models:** yt-dlp EJS (Unlicense), meriyah, astring, SongRec (GPL-3.0), Spleeter (MIT) via sherpa-onnx, AutoEq
  (MIT), NewPipe Extractor, Haze, Coil, Media3, plus the fonts in 5.13 (SIL OFL).

## Added after 1.8.5

### Spotify sign-in inside the app (1.8.7.5, `data/spotify/SpotifySession.kt`, `SessionWeb.kt`, `SpotifyWeb.kt`)
- **Unofficial and against Spotify's terms; Prism says so before the sign-in.** Works with free accounts, reads only.
- The listener signs in on `accounts.spotify.com/login` in a WebView. Then a **hidden** WebView loads
  `open.spotify.com`; when the page asks for its own token (`open.spotify.com/api/token`), Prism sends that one request
  itself (the page's headers and the session cookies), keeps the token (~1 h), and gives the page an empty answer, so
  the page never becomes a player or a Spotify device. No script is injected; non-Spotify hosts get empty answers.
- With that token it reads the library through the web player's GraphQL (`api-partner.spotify.com/pathfinder/v2/query`)
  using persisted-query hashes. Spotify changes a hash every few months: built-in ones first (from Meld, GPL-3.0), then
  a small `spotify/codes.json` in Prism's GitHub repo, fetched only after a hash is refused, so a fix needs no release.
- `SpotifyLibrary.kt`: one interface over both ways (developer-app Web API, or this sign-in). The sign-in can read
  followed playlists' songs (the Web API gets 403 for them since February 2026); it has no snapshot ids, so a playlist's
  song count stands in for one.


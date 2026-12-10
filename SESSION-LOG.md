# Session log

What was done in each working session, newest first. Add an entry at the end of every session.

Format: date · what was done · decisions made · what's left open.

---

## Session 5 · 2026-12-10: Phase 3c autoplay, 3d links and export files, 3e.1 YouTube Music sign-in

### Done
- **3c autoplay (done, checked in the app by the user):**
  - *Planned:* when the queue ends, YouTube's radio for the last songs keeps the music going; on by default, a
    switch in Settings.
  - *Done:* as planned. `core/src/autoplay.rs` holds the batch rules: a port of the parts of Prism's `RadioTopUp.kt`
    that need no history (25 a batch, an artist ≤ 3 times and never twice running, nothing already in the queue or
    heard in the last 4 h, read on while fewer than 8 are new, ≤ 4 requests). The session tops up when ≤ 2 songs are
    left after the current one, on its own short thread. It doesn't add with repeat on, and if the queue ended
    first, the first song added starts at once. Switching autoplay off removes the songs it added and not yet heard.
    Settings has "Autoplay: On / Off" (`settings.autoplay`, default on).
  - *Also done:* song radio moved into the session (`Session::start_radio`) and uses the same top-up, so a radio
    goes past its first ~50 songs (an open item from 3b.2). The app's own radio thread is gone.
  - *Changed from Prism, and why:* when a radio has no pages left, Mote moves on to another recent queue song's
    radio instead of stopping. Prism does that only with "No repeats this session" on. Without it the music would
    stop, which is the one thing 3c is meant to prevent.
  - *Left out on purpose:* "your own music in the mix", tuning, no repeats, and the explicit filter. They need history
    and a matcher (Phase 7).
  - *Learned:* the old session test failed once autoplay was on by default: at the queue's end the test source
    "offers no radio", and that message replaced the one the test checked. The test now switches autoplay off,
    and a second test checks autoplay itself.
  - *Checked:* 51 tests pass (5 new unit tests, 1 new session test with sound); clippy clean. Live, "Yellow": four
    top-ups added 100 different songs, 0.47–0.65 s each. Release build 20.5 MB.

- **Pushed** 3c (`5a55398`) to `origin`.
- **3d.1 "Bring your music" by link (done, checked in the app by the user):**
  - *Planned:* 3d as one step: links (YouTube Music, Spotify, Apple), export files, matching with review.
  - *Done:* split into 3d.1 (links, the matcher, review, save) and 3d.2 (export files). *Why:* links stand alone and
    are the quick path; each export format is its own reader.
  - *Matcher:* `core/src/import/{keys,matcher}.rs` port Prism's `ImportKeys` and `TrackMatcher` (no regex crate;
    `unicode-normalization` added for accents). Prism's `TrackMatcherTest` cases all pass. Left out: ISRC and the
    explicit twin (we don't read the explicit badge).
  - *Links:* `import/links.rs` recognises YouTube (`list=`, `browse/VL…`, `MPREb…`), Spotify (`open.spotify.com`,
    `spotify:` URIs) and Apple Music links. YouTube goes through our client (no matching); Spotify through the public
    embed page (`__NEXT_DATA__`, first 100 songs); Apple through the page's `serialized-server-data`.
  - *Learned:* `RDCLAK…` playlists are YouTube Music's editorial ones (open to all); only other `RD…` ids are
    personal mixes. Spotify's embed joins artists with ", ", which tells them apart from commas in names.
    Apple album tracks carry no artist (the header has it).
  - *Changed, and why:* reading Spotify playlists past 100 would need the embed page's anonymous token with
    Spotify's private API. The permission check blocked that, rightly. Longer playlists come with export files
    (3d.2) or sign-in (3e); the screen says so.
  - *Screen:* "Bring music" in the header (page 6), link box, progress, filters (to check / not found / all),
    choices per doubtful song with the best guess picked, "Save N songs as a playlist", "Play". A link pasted in
    the search box opens it.
  - *Measured live:* Spotify 50 songs 50 sure in 8.6 s; Spotify 100 (80s) 89 sure, 11 to check, 16.5 s; Apple 50 of
    50 in 7.5 s; an Apple album 11 of 11; a YouTube playlist of 182 in 2.0 s. `examples/import.rs` runs it.

- **Pushed** 3d.1 (`f17ffd6`).
- **3d.2 export files (checked in the app):**
  - *Planned:* Spotify's data download, Google Takeout, Apple Music's export, "dropped onto the window or chosen".
  - *Done:* `core/src/import/files.rs` reads Spotify (`Playlist*.json`, `YourLibrary.json`, as Prism's
    `SpotifyExport`), Takeout playlist CSVs (new `-videos.csv` and the older layout with a header block), Apple's
    `Library.xml` (a small plist reader, no XML crate) and text playlists (UTF-16, tab-separated), and any CSV with
    title and artist columns (Exportify). Zips and folders are read whole. The screen lists the lists found (all
    ticked), then matches, checks and saves: each list a playlist, liked songs into Liked songs (`like_many`, one
    transaction).
  - *Changed, and why:* no dropping files onto the window (Slint 1.19 can't take them): a "Choose export files…" /
    "Choose a folder…" picker (`rfd` 0.18) instead. `zip` 9.9 (deflate only) for the downloads.
  - *New in the client:* `MusicSource::songs(ids)`, YouTube Music's `music/get_queue`, 50 ids a call, for Takeout's
    bare video ids. *Learned:* one unknown id makes the whole call answer 404; a refused batch is halved until the
    id at fault is found and left out (4 of 5 in 3.1 s with one bad id; 0.9 s without).
  - *Fixed after the first check in the app:* the list's tick boxes stretched into wide bars (a `Chip` only sets a
    minimum width): now a fixed 20 px box. A zip packed by PowerShell names its entries with `\`, so the Takeout list
    showed its whole path as its name: file names now split on both `/` and `\` (test added).
  - *Also:* a song in several lists is looked up once (keyed by video id, or core title + main artist).
  - *Checked:* 5 new tests; live over a sample folder (Prism's Spotify fixtures, a Takeout CSV, an Exportify CSV): 4
    lists, 10 songs, 9 sure in 4.6 s, the made-up id not found. 74 tests; clippy clean; 21.3 MB.

- **Pushed** 3d.2 (`e4f8304`).
- **3e.1 YouTube Music sign-in (checked in the app):**
  - *Planned:* 3e as one step, YouTube Music and Spotify sign-in; "system browser + cookie paste first".
  - *Done:* cookie paste in Settings (`account.rs` in the app; `store/account.rs` keeps it in the profile folder,
    deletes it on sign-out). `innertube.rs` signs requests (`SAPISIDHASH` via `sha1_smol`, `X-Goog-AuthUser`, the
    brand account's `onBehalfOfUser`, a retry without it on HTTP 400) and has `post_anonymous`. New `MusicSource`
    calls: `sign_in`, `use_credentials`, `account`, `liked_songs` (VLLM), `library_playlists`
    (FEmusic_liked_playlists, 25 at a time). Home reloads on sign-in or out; "From my YouTube Music account" fills
    the 3d.2 chooser.
  - *Changed after the first look (same session):* the sign-in is now a "Sign in with Google" button: a WebView2
    window (`crates/app/src/webview.rs`, `wry` 0.58 + `tao` 0.38, Windows only) on Google's sign-in page continuing to
    music.youtube.com; each page load it asks WebView2's cookie manager for music.youtube.com's cookies, and with
    `SAPISID` among them it closes and signs in as a pasted cookie would. A cookie paste box stays under a
    collapsed "Advanced", and is the only way where there's no window. Sign out also deletes the window's `webview`
    folder. *Why:* the plan said "cookie paste first, embedded webview later"; pasting from DevTools is too much to
    ask of a listener, and Prism uses a window. *Cost:* 0.3 MB; the window exists only while signing in. *Guards:*
    one window at a time; a window finishing after a profile switch is dropped (and its folder cleared). *Not
    checked here:* a real sign-in (only the window opening).
  - *Bug, found by the user:* the sign-in window crashed Mote (`c0000005`). `tao` and Slint's `winit` both register
    the window class "Window Class"; the second got the first's window procedure. Fixed with
    `.with_window_classname("MoteSignIn")`. *Why my test missed it:* I only ran the window in a standalone example,
    with no Slint window to clash with. *Lesson:* a feature that adds a second windowing library has to be tested in the
    real app. `MOTE_TEST_SIGNIN=1` now opens the window three seconds after start; the app stayed up with it open.
  - *Bug, found by the user after the sign-in was checked:* after switching profiles, Settings showed the last
    profile's audio quality (Auto) while playback used the new one's saved High. `open_profile` set the quality on the
    session but never redrew the Settings page, which was only drawn when opened. Fixed: `open_profile` calls
    `show_settings`. *Why it went unseen:* every earlier check opened Settings after switching, or used one profile.
    It was a display bug only. Same fix covers autoplay and the storage text.
  - *Changed, and why:* split into 3e.1 / 3e.2. Spotify goes through the listener's own developer app (RULES B4), not
    Prism's newer web-player-token sign-in (against Spotify's terms; the same private-token route was refused earlier
    this session). The sign-in is kept, not forgotten after one import as the Phase 3 note said: "your own Home"
    needs it.
  - *Fixed before handing over (a review):* switching profiles kept the last one's Home and its lists on the Bring
    music page (one could be saved into the other's library): Home now reloads on every profile change and the
    import is reset when a profile closes. A sign-in check that meets a 5xx or a rate limit no longer counts the
    session as ended (only "signed out", 401, 403 do).
  - *Kept signed out, after Prism:* searches (YouTube keeps signed-in searches in the account's history), the
    import's `get_queue` lookups, streams; a 404 page is asked again signed out.
  - *Checked:* 3 new tests; live refusals (no SAPISID: 14 µs; made-up: 1.3 s). A real sign-in can't be tested from
    here (the cookie never goes through the chat): `examples/account.rs` reads it from `MOTE_COOKIE` for a check by
    hand. 77 tests; clippy clean; 21.8 MB.

- **Pushed** 3e.2 (`c1ecc14`), checked in the app by the owner.
- **3f phone remote, built and checked on a phone by the owner ("works quite well"):** answers to the plan's questions: off at every start with a per-profile opt-in; move dropped. Built in `core/src/remote/` (auth, net, server, page) and `app/src/remote.rs`, with a Settings card and QR code. 11 tests, clippy clean; in the real app: page served, unpaired 401, wrong Host 403, wrong code 403. The disk filled during the build, so the debug incremental cache was deleted. Idle 0.08% CPU / 46 MB with it on or off. Details in the README.
- **(the plan, as first written):** the owner asked for phone control now instead of Phase 10. *Planned:* Phase 10 (Cast/UPnP/remote/Together). *Changed, and why:* the browser remote alone moved up to 3f: it is small, needs no app on the phone, and is cheaper to build before Lyrics and Sound than to rework after. Cast, UPnP, handoff and Together stay in Phase 10. Plan in PLAN.md ("Phase 3f plan"): `tiny_http`, pairing code with hashed keys, private-address-only, long-poll, off by default (B1), page embedded and restylable in Phase 4. Two open questions for the owner are listed there.
- **Pushed** 3e.1 and the Settings fix (`509bec0`, `1de94a8`).
- **3e.2 Spotify by signing in (built and checked in the app by the owner):**
  - *Planned:* the listener's own developer app (PKCE, loopback redirect), RULES B4; I advised against Prism's
    web-player way (against Spotify's terms; the same private-token route was refused earlier this session).
  - *Done, at the owner's request ("we just log in to get the playlists and liked songs so they can switch without
    hesitation"):* the web-player way, opt-in and warned, read-only. `core/src/import/spotify_web.rs` (no window: which
    requests are Spotify's, token answers, the four reads and their parsers, the whole-library read, with Prism's
    codes) and, in `app/src/webview.rs`, a second WebView2 window mode that answers the page's own token request
    through the raw WebView2 `WebResourceRequested` event (`webview2-com`, `windows`, the same versions wry uses).
    `app/src/spotify.rs` runs the flow: hidden check, visible sign-in if none, read, chooser. RULES B4 amended.
  - *Checked:* 6 new tests; the real app's flow up to the sign-in window (the page's token request was seen and
    answered "not signed in" without sending anything to Spotify). I did not fetch a token or read anything from
    Spotify: that needs the owner's account.
  - *Not done:* a file of newer codes to fetch (none exists for Mote); non-Windows (no window there yet).
  - *Learned:* WebView2's `WebResourceRequested` gives the page's request headers without cookies, so the cookies
    are read from the cookie manager on each page load and joined to the carried request.

### Decisions
- Top up at ≤ 2 songs left (Prism's threshold), 25 songs a batch.
- Lists found in files start ticked; a liked list goes into Liked songs rather than a playlist of its own.
- Doubtful songs start with Mote's best guess picked (not left out), so "Save" is one click; the listener can change
  or leave out each one.
- An autoplay failure is shown only if the music has stopped for it. Otherwise it's retried at the next song.

### Open
- [x] Check 3c in the app: the Settings switch (off removes the added songs), "Start radio" past 50 songs, a short
      queue ending into autoplay, gapless into the first added song.
- [ ] A marker in the queue where autoplay's songs begin (Phase 4, Design).
- [x] Check 3f on a phone (owner: "works quite well", 2026-12-10); measuring playing minimized with a phone connected is still open: switch Phone remote on (allow Windows' private-network prompt), scan the QR code or type the address, enter the code, then play/pause, skip, seek, volume, queue, search and play; "New code", "Forget"; switching off makes the page unreachable. Then measure playing minimized with the phone connected.
- [x] Check 3d.1 in the app: paste a Spotify, an Apple Music and a YouTube Music link; check a doubtful song; save
      and open the playlist; paste a link into the search box.
- [x] 3d.2: export files (built, session 5).
- [x] Check 3d.2 in the app (done; two fixes).
- [x] Check 3e.1 in the app (done): "Sign in with Google" (the window closes by itself, name shows; if Google refuses, say
      so: that's what Advanced is for), also the pasted cookie under Advanced, Home is your own, bring over likes and
      playlists, sign out (the file goes, Home goes back to signed out). Switch from a signed-in profile to
      another while on Home: Home and Bring music must show nothing of the first one's.
- [ ] Liked music over 5,000 songs, or with a part that fails to load, shows as if complete (Prism returns a
      `complete` flag): say so in the chooser.
- [x] 3e.2: Spotify by signing in (built, session 5).
- [x] Check 3e.2 in the app: "From my Spotify account": sign in in the window (it closes by itself), the lists
      appear (Liked Songs and playlists, followed ones too); bring a few over; a second time it needs no login;
      "Forget my Spotify sign-in" asks for the login again. Tell me what Spotify's page does in the window (a
      captcha or a block would need a different way).
- [ ] 3e.2: a small file of newer Spotify codes that Mote can fetch (Prism has one), so a change doesn't need a
      release; and the developer-app way (PKCE, loopback) as the safe option beside it.
- [ ] Sign-in: a second Google account in the same browser (`authuser` 1+), and keeping the cookie in the system's
      keychain (DPAPI, Keychain, Secret Service) rather than a plain file.
- [ ] Linux: `rfd` uses the desktop portal there; check the picker when the Linux build is tried by hand.
- [ ] 3e: sign-in.
- [ ] Search results: read the explicit badge, so the matcher can prefer the explicit twin as Prism does.

---

## Session 4 · 2026-12-09 → 2026-12-10: Phase 3 plan, Phase 3a, and the name Mote

### Done
- **Prism reference updated to 1.8.9** (`f4d46377`): fast-forwarded from `upstream` (fetch only; push URL disabled).
  PRISM-REFERENCE.md has a section on what's new: Spotify in-app sign-in (hidden WebView catches the web token,
  then the library through Spotify's pathfinder queries) and the history import (Spotify export, Takeout, Last.fm).
- **PLAN.md:** Phase 3 rewritten (signed out first, imports moved in from Phase 6, quality, storage cap, local
  profiles) with a "Phase 3 decisions" section; the order 3a → 3b → 3c → 3d.
- **Phase 3a:** `store/` in core (profiles.json, settings.json, a SQLite library per profile with likes, playlists,
  plays and monthly folding); quality levels and Auto in the session, driven by the read-ahead's speed and stall
  counts; play counting (30 s or half); Library and Settings screens, the profile screen, hearts and "+ Playlist".
  Checked by hand in the app.
- **Name: Mote.** Crates `mote` / `mote-core`, `mote.exe`, `MOTE_DATA_DIR`, `MOTE_AUTOPLAY`, data folder `Mote`
  (the old folder is moved once), CI artifacts, README title, PLAN name line.
- **Icon:** design B from the user's sunbeam playground (a trail of three motes). Tray PNGs (amber playing, grey
  otherwise), window icon `app.png`, source `ui/icons/mote.svg`. Placeholder icon removed.
- **Fix:** Normal quality picked the same stream as High signed out (Prism's "nearest 128" rule). Now the biggest
  stream at most ¾ of High's: Opus ~70 kbps.
- **Search fix:** ytmapi-rs failed a whole search when one row had an extra byline field ("jalebi"). We now send
  the request with ytmapi-rs but read the answer ourselves (`youtube/search.rs`), skipping only unreadable rows.
- **Live search:** results come up 350 ms after typing pauses (2+ letters); out-of-date searches are skipped.
- **Phase order changed (the user, 2026-12-10):** 3b split into four steps (3b.1 search tabs, album and artist
  pages; 3b.2 playlist pages and song radio; 3b.3 Home and Explore; 3b.4 cover cache); autoplay moved in from
  Phase 6 as **3c**, imports moved to 3d, sign-in stays last (3e). *Why:* autoplay is built on song radio (3b.2), so
  it lands right after browsing; imports need the matcher, which can wait.
- **Queue:** a "Clear" chip keeps only the song playing. Transport buttons centred on the play button (not yet
  checked in the app: the build was blocked while Mote was open).
- **3b.1 (done; core first, then the screens):**
  - *Planned:* keep ytmapi-rs for sending requests and add browse calls beside it.
  - *Done instead:* our own small InnerTube client (`youtube/innertube.rs`, the WEB_REMIX web client, signed out,
    blocking reqwest) and our own reader (`youtube/parse.rs`, a port of Prism's `Parser.kt` rows, cards and shelves,
    plus album, playlist and artist pages). ytmapi-rs and tokio are gone.
  - *Why:* ytmapi-rs already failed one whole search over one odd row; it has no album, artist or radio calls we
    could trust the same way; and it pulled in tokio for a single request. One client for all calls is less code
    and fewer dependencies.
  - *How we checked:* answers were captured live first (search tabs, an album, a playlist, an artist) and the reader
    written against them; `examples/browse.rs` runs it live: "coldplay" gives 20 songs, 20 videos, 20 albums,
    4 artists, 20 playlists; the album, a 43-song playlist and the artist page (8 shelves) each load in 0.4–0.6 s.
  - *Learned:* signed out, album tracks have an empty artist column and no cover; the page's own header fills them in.
  - *Screens:* search tabs as chips; a page view (album, playlist or artist) with Play, Shuffle and Back; artist
    shelves as headings with songs and cards. Checked in the app: "coldplay" → Artists → Coldplay → Moon Music →
    Play / Shuffle → Back → Back; Clear and the aligned transport checked too.
  - *Snag:* the header chips seemed dead at first. It was the invisible window on the right of the screen again
    (the same one as in Phase 3a), not Mote: with the window moved, every chip works.
  - *Left for later, on purpose:* covers on pages wait for the cover cache (3b.4), so pages don't each download
    pictures twice; station and mix cards are hidden until radio (3b.2).
- **3b.2 (done):**
  - *Planned:* playlist pages and song radio.
  - *Done:* playlist pages had already come with 3b.1's page view, so 3b.2 was song radio ("Radio" on songs, "Start
    radio" on now playing: the song plays at once, ~50 similar songs follow ~0.6 s later) plus loading long
    playlists whole (100 songs per part; 317 songs in 2.6 s).
  - *Why the extra work:* a 150-song playlist showed only 100 when checked.
  - *Learned:* YouTube sometimes repeats a part of a long list (249 songs for 150, 1 in 5 loads): repeats dropped.
    Radio answers carry a "more" token, kept in `Radio::more` for autoplay (3c). Greyed-out album tracks are hidden
    (11 listed → 3 shown on one album, signed out); Prism swaps in playable copies, left for later.
- **3b.3 (done):**
  - *Planned:* Home and Explore.
  - *Done:* as planned, plus the pages they lead to (moods, genres, charts, new releases) through one general
    "page of shelves" call; Mote opens on Home. Home loads 4 parts (~11 shelves, ~1.9 s).
  - *Learned:* signed out, Home follows where you are (Indian playlists here even with `gl=US`), and changes
    between loads. Explore's top buttons and moods are "navigation buttons" with their own `params`.
  - *Snag:* link rows sat off-centre (an empty subtitle line); fixed. A Play click failed in the screen's dead zone
    on the right again, not a Mote bug.
  - *Left:* shelves are plain lists; cover rows wait for the cover cache (3b.4). "Song mixes" play as songs, not
    as radios.
- **3b.4 (done):**
  - *Planned:* a cover cache on disk with a 200 MB cap, oldest first, shown on the Storage page.
  - *Done:* as planned (`store/covers.rs`). "Oldest" means used longest ago: a read touches the file's time.
    Shared by all profiles (covers are public pictures). Trims to 90% of the cap. "Clear saved covers" in Settings.
  - *Learned:* a unit test caught the size being counted twice on the first save; fixed.
  - *Checked:* a cover was saved, then read back from disk on return (no new file, time touched); Settings showed
    47 KB of 200 MB.
- **New Phase 4: Design (the user, 2026-12-10).**
  - *Asked:* when does UI design happen? It was spread out: a little with covers (3b.4) and colours and themes in
    Phase 4 "Lyrics & look".
  - *Decided:* a whole separate design phase once the basics are done (after Phase 3). It's a major UI effort to
    make Mote look cool and polished like Prism and Spotify, borrowing the best features from many apps. Lyrics
    became Phase 5, and every later phase moved up one (11 phases now).
  - *Why:* one deliberate design pass over finished screens beats restyling a bit in every phase. Until then,
    screens stay plain and working.
  - *Constraint carried in:* motion and animation only while the window is shown (rule B1); the phase is done
    only if Mote still meets B1.
- Measured (release): playing minimized 0.056–0.070% CPU in quiet samples, 58–60 MB; startup 0.06–0.83 s; 21.9 MB.
  README Phase 3 entry with the "Compared with Phase 2" table.

### Decisions
- Signed out first; sign-in (YouTube Music, optional Spotify) is the last part of Phase 3.
- Profiles have no password and say so on screen; everything stays on this computer.
- Storage stays small by folding old plays into monthly counts, with size shown and a clean-up in Settings.
- Tray icons are still images swapped on play/pause, never animated (background CPU, RULES B1).
- The full 45-minute minimized run waits for the next big upgrade (the user's call).

### Open
- [x] 3b.1: search tabs, album, playlist and artist pages, Back.
- [x] 3b.2: song radio; long playlists load whole (playlist pages came with 3b.1).
- [x] 3b.3: Home and Explore (and moods, genres, charts).
- [x] 3b.4: a capped cover cache (rows of covers and the whole look: Phase 4, Design).
- [ ] Greyed-out album tracks: swap in playable copies, as Prism does (later).
- [ ] Save a YouTube playlist to the library (moved to 3d, with imports).
- [x] Top up a radio past ~50 songs (done with 3c, session 5).
- [x] 3c: autoplay (moved from Phase 6, 2026-12-10). Done in session 5.
- [ ] 3d: playlist links (YouTube Music, Spotify, Apple), export files, matcher and review, "Bring your music".
- [ ] 3e: optional YouTube Music and Spotify sign-in.
- [ ] Phase 4, Design: after Phase 3 (added 2026-12-10).
- [ ] Check the Normal fix in the app (it shows ~70 kbps).
- [ ] A 45-minute minimized run after the next big upgrade.
- [ ] Installers with the Mote name and icon (Phase 0); macOS menu-bar icon as a template image.
- [x] Commit and push this session's work.

---

## Session 3 · 2026-12-09: Phase 2, MVP (search → play)

### Done
- **Engine:** Opus through libopus (`symphonia-adapter-libopus`, built by CMake from the VS Build Tools); a network
  read-ahead thread (`audio/source.rs`, 512 KB range requests, 2 MB ahead, googlevideo's POST + `range=` way);
  AAC priming and padding trimmed from the MP4 edit list (`audio/mp4edit.rs`); a duration hint for WebM; `load_at`;
  engine events (`Advanced`, `Started`, `Failed`, `Ended`).
- **Sources:** `music.rs` (`Song`, `Stream`, `MusicSource` trait); `youtube/` with ytmapi-rs search (signed out) and a
  port of Prism's visionOS stream lookup and `AudioPick`.
- **Queue and session:** `queue.rs` (shuffle keeping heard songs, repeat off/all/one) and `session.rs` (controller
  thread, lookups on short-lived threads, next song queued ahead for gapless, retry once then skip).
- **App:** new Slint screen (search, queue, mini player, now playing, About with notice and Issues link), covers,
  souvlaki media controls, Slint's built-in tray, close-to-tray with no UI updates while hidden.
- Tests: 27 (24 unit, gapless, session through the real engine, cover URL).
- Measured (release, headless engine streaming Opus): 0.11–0.14% CPU, 30.4 MB; first sound 0.4 s after the lookup;
  binary 19.5 MB.
- README: Phase 2 entry, and a "Compared with the previous phase" report added to every phase (the user's request).
- CI fix (macOS failed the session test): a song that won't play is now passed over when the next song is looked
  up ahead, so the one after it still starts with no gap; and the shown song no longer flickers back when the
  engine's "now audible" signal comes after it has moved on.

### Decisions
- **Tray:** Slint 1.19's own `SystemTrayIcon` instead of the `tray-icon` crate (one dependency less, works on Linux).
- **Streams signed out:** only the visionOS step is ported. NewPipe's fallback can't be ported (Java); signed-in clients
  and the EJS solver come with sign-in (Phase 3).
- Playing a search result makes the results the queue, starting at that song (as Prism plays from a list).
- New rule (CLAUDE.md, memory): every phase entry ends with a comparison table against the phase before.
- Placeholder tray icon `ui/icons/placeholder.png` (neutral lavender, equalizer bars) until the real icon.
  (Replaced by the Mote icon in Session 4.)

### Open
- [x] Measure the full release app playing minimized: 45 min, 0.034–0.071% CPU, 58.7–60.6 MB, private 21–24 MB
  with no climb (stopped early, flat). Started with `PLAYER_AUTOPLAY="<search>"`, added for this.
- [x] Media keys, Windows media flyout and tray menu checked by hand: all work.
- [ ] Check the tray on macOS and Linux (CI builds only).
- [x] Long minimized run (45 min, see above). - [ ] Phase 1 leftover: macOS/Linux playback by hand.
- [ ] Name and icon, then installers.
- [ ] Phase 3: sign-in, signed-in stream clients + EJS solver, Home/Explore/album/artist/playlist pages.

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
- [x] Phase 2: Opus, AAC delay trim, network read thread, then search → stream → play (Session 3).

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

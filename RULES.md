# Project rules

The rules this desktop app must follow. Check every release, and any big change, against this list.

- **Part A** holds the conditions Prism's author set. These can't be changed.
- **Part B** holds our own rules. We can change these, but only on purpose, and with a dated note in the changelog at the bottom.

Use the checklist at the end before each release.

---

## Part A: Conditions from Yigder (author of Prism)

Source: Yigder's reply on [Yigder/Prism#505](https://github.com/Yigder/Prism/issues/505), 2026-11-15. The issue is
closed as answered.

| # | Rule | What it means in practice |
|---|---|---|
| A1 | **It is a separate, unofficial project.** | It is our own app, not a version of Prism and not made by Yigder. |
| A2 | **The licence stays GPL-3.0-or-later**, with Prism's copyright notice and credit kept. | Keep `LICENSE`. Credit "Based on Prism by Yigder" in the README and the app's About page. Any code built from Prism stays GPL-3.0-or-later. |
| A3 | **It lives in our own fork or repository**, never as a folder in Prism's repository. | All work happens in `SoumilJana/...` repositories. |
| A4 | **It has its own name and its own icon.** | Never "Prism", "Prism Desktop" or Prism's icon, or anything that could be mistaken for them. |
| A5 | **The release page and the app say clearly that Yigder did not make it and does not support it.** | Put a notice on the README, the release notes and the app's About page, for example: *"Unofficial. Based on Prism by Yigder, but not made or supported by him."* |
| A6 | **Bugs go to our repository.** | Our Issues link appears in the app and the README. Never send users to Prism's issue tracker. |
| A7 | **No server.** | Nothing runs on a server we own or rent. The app talks only to the music services and to devices on the user's own network. |
| A8 | **No telemetry.** | No analytics, crash-reporting services or usage tracking of any kind. |
| A9 | **Nothing suggests a link with Google or YouTube.** | No YouTube or Google logos, colours, names or wording in our name, icon, store text or UI branding. |
| A10 | **No pull requests to Prism's repository for this project.** | We only *read and merge from* Prism. We never ask Yigder to change, build or support anything. |

## Part B: Our own rules

### B1. Lightweight, including in the background
The app must be comfortable to leave playing while the user does heavy work: games, video editing, compiling, many
browser tabs. Targets, measured on a mid-range laptop:

| Situation | Target |
|---|---|
| Playing music, window minimized or closed to the tray | **≤ 1% CPU** on average, and **≤ 150 MB RAM** |
| Window open and idle (nothing animating) | **~0% CPU**, so nothing redraws when nothing changes |
| Installer size | As small as practical. We track it on every release |
| Startup to a playable window | **≤ 2 seconds** |

Rules that follow from this:
- **No work in the background unless it is needed.** When the window is hidden, stop all UI rendering, animations,
  visualizers and lyric scrolling. Keep only audio and media-key handling running.
- Heavy optional features, such as vocal removal ("Sing"), song recognition and smart downloads, run **only when the user
  turns them on**, and never quietly in the background.
- Run background jobs (library sync, cache clean-up) at low priority, and pause them when the laptop is on battery saver.
- Measure CPU and RAM before each release, and record the numbers in the release notes.

### B2. No server
Same as A7. There is no backend of ours, ever. Everything runs on the user's computer.

### B3. No data collection
- Same as A8, plus: listening history, stats, settings and accounts are stored **only on the user's computer**.
- Sign-in sessions and tokens are stored only in the app's own local storage. They are **never** sent anywhere except the service they belong to.
- A feature that sends data to a third party, such as lyric translation or song recognition, has to say so in the app
  and has to be optional.

### B4. Bring your music from other services
Users can bring in their **playlists, liked songs and library** from:
- **YouTube Music**, by signing in to their own account.
- **Spotify**, with the user's own free Spotify developer app, the same way Prism does it. This method needs no server.
  *Amended 2026-12-10 (the owner's choice):* the way Mote builds first is the other one Prism has, signing in on
  Spotify's own page in a window, read-only. It is unofficial and against Spotify's terms, so it is opt-in, says so
  before the sign-in, only ever reads the listener's own playlists and liked songs, and sits beside Spotify's data
  download, which stays the safe way. The developer-app way remains a possible addition.
- **Apple Music**. Note: Apple's API needs an Apple developer token, which means a paid Apple Developer account. As a
  fallback, users can import exported playlist files.

**How B4 fits with A9:** naming a service *as a source* is allowed. For example: "Import from Spotify" or "Sign in to your
YouTube Music account". Prism does this too. What is **not** allowed:
- the service's logo, colours or look in our branding;
- the service's name in our app name or icon;
- any wording suggesting the service made, approves of, or partners with our app.

Each service is shown in plain text in neutral styling, and the About page says the app is not affiliated with any of them.

### B5. Prism's values carry over
- Respect the rights of artists and services. No features built to get around paid tiers or to redistribute content.
- Every library we use has a GPL-compatible licence and is listed on the in-app licences page.

---

## Release checklist

Copy this into each release's notes and tick every box.

- [ ] A1–A6: our name, our icon, "unofficial / not made or supported by Yigder" notice in the README, release notes and About page, and our Issues link
- [ ] A2: LICENSE is GPL-3.0-or-later, and Prism's copyright and credit are present
- [ ] A7 / B2: no new network endpoint other than the music services, lyric sources and the user's own network
- [ ] A8 / B3: no analytics, crash reporting or tracking. User data stays local
- [ ] A9 / B4: no Google, YouTube, Spotify or Apple logos, colours or names in our branding
- [ ] A10: nothing in this release depends on a change to Prism's repository
- [ ] B1: CPU and RAM measured while playing minimized, numbers recorded and within targets
- [ ] B5: new libraries have compatible licences and are listed

## Changes to Part B

| Date | Change | Why |
|---|---|---|
| 2026-12-07 | First version | Written after Yigder's reply on #505 |
| 2026-12-07 | Built in **Rust** (not Kotlin). Prism is a blueprint only; no Prism code is compiled in | B1 targets (≤ 150 MB RAM in the background) are not reliably reachable on the Java runtime. See PLAN.md |

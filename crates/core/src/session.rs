//! A listening session: the queue, the audio engine and a music source, kept in step.
//!
//! One controller thread owns the decisions. It looks up a stream when a song is to play, plays it, looks up the song
//! after it ahead of time and hands it to the engine for a gapless start, and moves the queue on when the engine does.
//! Lookups run on short-lived threads, so the controls never wait on the network.
//!
//! Like Prism's player, a stream that fails is looked up afresh and tried once more from the same place (its URL may
//! have been turned away or expired), and a song that still won't play is skipped.

use std::collections::{HashSet, VecDeque};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::audio::source::net_stats;
use crate::audio::{PlayState, Player, PlayerEvent, Status};
use crate::autoplay::{self, TopUp};
use crate::music::{MusicSource, Quality, Song, SourceError, Stream};
use crate::queue::{Entry, Queue, Repeat};
use crate::store::settings::QualitySetting;

/// Previous goes back to the start of the song instead, after this much of it.
const RESTART_AFTER_SECS: f64 = 3.0;
/// Stream URLs remembered for telling which queue entry is being heard.
const KNOWN_URLS: usize = 6;
/// How often the network is checked while a stream plays on "Auto".
const NET_CHECK: Duration = Duration::from_secs(2);
/// After a stall, "Auto" doesn't go back up for this long.
const CALM_AFTER_STALL: Duration = Duration::from_secs(120);
/// A song counts as played after this much of it, or half of it if shorter (as Last.fm counts a scrobble).
const PLAYED_SECS: f64 = 30.0;
/// Autoplay tops the queue up once this few songs or fewer are left after the one playing (Prism: three with it).
const TOP_UP_AT: usize = 2;
/// Queue songs a dry radio may move on to, newest first.
const OTHER_SEEDS: usize = 3;

/// The quality "Auto" picks for a download speed (kbps): room for the stream at about three times its bitrate.
fn quality_for_speed(kbps: Option<u32>) -> Quality {
    match kbps {
        None => Quality::High,
        Some(k) if k >= 600 => Quality::High,
        Some(k) if k >= 250 => Quality::Normal,
        Some(_) => Quality::Low,
    }
}

/// What the screen shows.
#[derive(Clone, Debug)]
pub struct SessionStatus {
    pub player: Status,
    /// The song being heard (or being looked up to play).
    pub song: Option<Song>,
    /// Its place in the queue.
    pub index: Option<usize>,
    pub shuffle: bool,
    pub repeat: Repeat,
    /// A stream is being looked up for the song to play.
    pub loading: bool,
    /// The last problem, for the status line.
    pub message: Option<String>,
    /// Changes whenever the queue's songs or order change.
    pub queue_version: u64,
    pub quality: QualitySetting,
    /// The stream playing: the quality picked and its bitrate.
    pub stream: Option<(Quality, u32)>,
    /// The queue is a song's radio, which carries on whether or not autoplay is on.
    pub radio: bool,
    /// Songs like the last ones are being looked up to add.
    pub topping_up: bool,
}

enum Msg {
    Play {
        songs: Vec<Song>,
        start: usize,
    },
    StartRadio(Song),
    SetAutoplay(bool),
    ToppedUp {
        generation: u64,
        found: Result<TopUp, SourceError>,
    },
    Jump(usize),
    Next,
    Previous,
    AddNext(Song),
    AddLast(Song),
    Remove(usize),
    Clear,
    Shuffle(bool),
    CycleRepeat,
    SetQuality(QualitySetting),
    Event(PlayerEvent),
    Resolved {
        token: u64,
        uid: u64,
        purpose: Purpose,
        quality: Quality,
        found: Result<Stream, SourceError>,
    },
    Quit,
}

#[derive(Clone, Copy)]
enum Purpose {
    /// To play now, from `at` seconds.
    Load { at: f64, play: bool },
    /// To follow the current song gaplessly.
    Queue,
}

struct Shared {
    queue: Queue,
    /// The entry being heard, once the engine says so.
    audible: Option<u64>,
    loading: bool,
    message: Option<String>,
    version: u64,
    on_change: Option<Arc<dyn Fn() + Send + Sync>>,
    on_played: Option<Arc<dyn Fn(Song, u32) + Send + Sync>>,
    quality: QualitySetting,
    stream: Option<(Quality, u32)>,
    autoplay: bool,
    radio: bool,
    topping_up: bool,
    /// The songs heard in the last hours, for autoplay to leave out.
    heard_lately: Option<Arc<dyn Fn() -> HashSet<String> + Send + Sync>>,
}

fn lock(m: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub struct Session {
    tx: Sender<Msg>,
    player: Arc<Player>,
    shared: Arc<Mutex<Shared>>,
    thread: Option<JoinHandle<()>>,
}

impl Session {
    pub fn new(player: Player, source: Arc<dyn MusicSource>) -> Session {
        let (tx, rx) = mpsc::channel();
        let player = Arc::new(player);
        let events = Mutex::new(tx.clone());
        player.set_listener(Box::new(move |e| {
            let _ = events
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .send(Msg::Event(e));
        }));
        let shared = Arc::new(Mutex::new(Shared {
            queue: Queue::new(),
            audible: None,
            loading: false,
            message: None,
            version: 0,
            on_change: None,
            on_played: None,
            quality: QualitySetting::Auto,
            stream: None,
            autoplay: true,
            radio: false,
            topping_up: false,
            heard_lately: None,
        }));
        let ctl = Controller {
            tx: tx.clone(),
            player: Arc::clone(&player),
            source,
            shared: Arc::clone(&shared),
            token: 0,
            queue_token: 0,
            loaded: None,
            queued: None,
            queued_stream: None,
            urls: VecDeque::new(),
            retried: None,
            unplayable: HashSet::new(),
            level: Quality::High,
            stalls_seen: net_stats().stalls,
            last_stall: None,
            heard: None,
            generation: 0,
            seed: None,
            more: None,
            added: HashSet::new(),
            at_end: false,
        };
        let thread = std::thread::Builder::new()
            .name("session".into())
            .spawn(move || ctl.run(&rx))
            .ok();
        Session {
            tx,
            player,
            shared,
            thread,
        }
    }

    /// The engine, for play/pause, seek and volume, which need no queue decisions.
    pub fn player(&self) -> &Player {
        &self.player
    }

    /// Called from the controller thread whenever what's playing or the queue changes, even with no window shown,
    /// so the OS's media controls can follow.
    pub fn set_on_change(&self, f: impl Fn() + Send + Sync + 'static) {
        lock(&self.shared).on_change = Some(Arc::new(f));
    }

    /// Called from the controller thread when a song has been heard long enough to count as played, with how many
    /// seconds of it were heard.
    pub fn set_on_played(&self, f: impl Fn(Song, u32) + Send + Sync + 'static) {
        lock(&self.shared).on_played = Some(Arc::new(f));
    }

    /// How streams are chosen. A fixed quality applies at once, from where the song is.
    pub fn set_quality(&self, quality: QualitySetting) {
        self.send(Msg::SetQuality(quality));
    }

    /// Replaces the queue with `songs` and plays the one at `start`.
    pub fn play(&self, songs: Vec<Song>, start: usize) {
        self.send(Msg::Play { songs, start });
    }

    /// Plays `song` and songs like it after it, on and on (its radio). A song already playing carries on; only what
    /// follows is replaced.
    pub fn start_radio(&self, song: Song) {
        self.send(Msg::StartRadio(song));
    }

    /// With autoplay on, songs like the last ones keep playing when the queue ends. Switched off, the songs it added
    /// and not yet heard are taken back out.
    pub fn set_autoplay(&self, on: bool) {
        self.send(Msg::SetAutoplay(on));
    }

    /// Where autoplay learns which songs were heard in the last hours, to leave them out.
    pub fn set_heard_lately(&self, f: impl Fn() -> HashSet<String> + Send + Sync + 'static) {
        lock(&self.shared).heard_lately = Some(Arc::new(f));
    }

    /// Plays the queue's song at `index`.
    pub fn jump(&self, index: usize) {
        self.send(Msg::Jump(index));
    }

    pub fn next(&self) {
        self.send(Msg::Next);
    }

    pub fn previous(&self) {
        self.send(Msg::Previous);
    }

    pub fn add_next(&self, song: Song) {
        self.send(Msg::AddNext(song));
    }

    pub fn add_last(&self, song: Song) {
        self.send(Msg::AddLast(song));
    }

    pub fn remove(&self, index: usize) {
        self.send(Msg::Remove(index));
    }

    /// Takes every song but the one playing out of the queue.
    pub fn clear_queue(&self) {
        self.send(Msg::Clear);
    }

    pub fn toggle_shuffle(&self) {
        let on = !lock(&self.shared).queue.shuffle();
        self.send(Msg::Shuffle(on));
    }

    pub fn cycle_repeat(&self) {
        self.send(Msg::CycleRepeat);
    }

    /// Play or pause. With nothing loaded but a queue, starts the current song.
    pub fn toggle(&self) {
        let state = self.player.status().state;
        if matches!(state, PlayState::Idle | PlayState::Error) {
            if let Some(i) = lock(&self.shared).queue.position() {
                self.jump(i);
            }
        } else {
            self.player.toggle();
        }
    }

    pub fn status(&self) -> SessionStatus {
        let player = self.player.status();
        let s = lock(&self.shared);
        let index = s.audible.and_then(|uid| s.queue.find(uid)).or_else(|| {
            s.queue
                .position()
                .filter(|_| s.loading || s.audible.is_none())
        });
        SessionStatus {
            song: index
                .and_then(|i| s.queue.entries().get(i))
                .map(|e| e.song.clone()),
            index,
            shuffle: s.queue.shuffle(),
            repeat: s.queue.repeat(),
            loading: s.loading,
            message: s.message.clone(),
            queue_version: s.version,
            quality: s.quality,
            stream: s.stream,
            radio: s.radio,
            topping_up: s.topping_up,
            player,
        }
    }

    /// The queue's songs in play order.
    pub fn queue(&self) -> Vec<Entry> {
        lock(&self.shared).queue.entries().to_vec()
    }

    fn send(&self, msg: Msg) {
        let _ = self.tx.send(msg);
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.tx.send(Msg::Quit);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

struct Controller {
    tx: Sender<Msg>,
    player: Arc<Player>,
    source: Arc<dyn MusicSource>,
    shared: Arc<Mutex<Shared>>,
    /// Bumped for each song to play, so a lookup that arrives late is ignored.
    token: u64,
    queue_token: u64,
    /// The entry playing (uid, stream URL).
    loaded: Option<(u64, String)>,
    /// The entry handed to the engine to follow.
    queued: Option<(u64, String)>,
    /// Its stream's quality and bitrate.
    queued_stream: Option<(Quality, u32)>,
    /// Recent stream URLs and their entries, to tell which one the engine is playing.
    urls: VecDeque<(String, u64)>,
    /// The entry already tried a second time after a failure.
    retried: Option<u64>,
    /// Entries the source said won't play, passed over when looking ahead.
    unplayable: HashSet<u64>,
    /// The quality "Auto" is at now.
    level: Quality,
    /// Network stalls already acted on.
    stalls_seen: u64,
    last_stall: Option<Instant>,
    /// The song being heard (its entry), for counting it as played when it ends or is left.
    heard: Option<(u64, Song)>,
    /// Bumped when the queue is replaced (or autoplay switched off), so a top-up for the old one is dropped.
    generation: u64,
    /// The radio the next top-up carries on with (a song radio's own song, or the one autoplay moved on to), and
    /// the token for its next page.
    seed: Option<String>,
    more: Option<String>,
    /// Entries autoplay added, taken back out if it is switched off.
    added: HashSet<u64>,
    /// The queue played to its end: songs a top-up brings start at once.
    at_end: bool,
}

impl Controller {
    fn run(mut self, rx: &Receiver<Msg>) {
        loop {
            // Waking every few seconds only while a stream plays on "Auto"; otherwise the thread sleeps (RULES B1).
            let msg = if self.watching_network() {
                match rx.recv_timeout(NET_CHECK) {
                    Ok(m) => m,
                    Err(RecvTimeoutError::Timeout) => {
                        self.check_network();
                        continue;
                    }
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            } else {
                match rx.recv() {
                    Ok(m) => m,
                    Err(_) => return,
                }
            };
            if matches!(msg, Msg::Quit) {
                return;
            }
            self.handle(msg);
        }
    }

    fn watching_network(&self) -> bool {
        self.shared().quality == QualitySetting::Auto
            && self.level > Quality::Low
            && self
                .loaded
                .as_ref()
                .is_some_and(|l| l.1.starts_with("http"))
            && self.player.status().state == PlayState::Playing
    }

    /// The network stalled mid-song on "Auto": step down a quality and carry on from the same place, so the song
    /// keeps playing.
    fn check_network(&mut self) {
        let stats = net_stats();
        if stats.stalls <= self.stalls_seen {
            return;
        }
        self.stalls_seen = stats.stalls;
        self.last_stall = Some(Instant::now());
        let Some(lower) = self.level.lower() else {
            return;
        };
        self.level = lower;
        let at = self.player.status().position_secs;
        self.load_current(at, true);
        self.shared().message = Some(format!(
            "The network is slow: playing at {} quality",
            lower.name()
        ));
        self.changed(false);
    }

    /// The quality to look a stream up at.
    fn quality(&mut self) -> Quality {
        let setting = self.shared().quality;
        match setting {
            QualitySetting::Fixed(q) => q,
            QualitySetting::Auto => {
                let stats = net_stats();
                if stats.stalls > self.stalls_seen {
                    self.stalls_seen = stats.stalls;
                    self.last_stall = Some(Instant::now());
                    self.level = self.level.lower().unwrap_or(self.level);
                }
                let target = quality_for_speed(stats.kbps);
                let calm = self
                    .last_stall
                    .is_none_or(|t| t.elapsed() >= CALM_AFTER_STALL);
                if target < self.level {
                    self.level = target;
                } else if target > self.level && calm {
                    // Back up one step at a time, a song at a time.
                    self.level = self.level.higher().unwrap_or(self.level);
                }
                self.level
            }
        }
    }

    /// The song heard so far is left after `secs` seconds of it: counted as played if that was enough.
    fn finish_heard(&mut self, secs: f64) {
        let Some((_, song)) = self.heard.take() else {
            return;
        };
        let length = song.duration_secs.map(f64::from);
        let enough = secs >= PLAYED_SECS || length.is_some_and(|l| l > 0.0 && secs >= l / 2.0);
        if !enough {
            return;
        }
        let on_played = self.shared().on_played.clone();
        if let Some(f) = on_played {
            f(song, secs.round() as u32);
        }
    }

    /// The length of the song heard, for one that played to its end.
    fn heard_length(&self) -> f64 {
        let status = self.player.status();
        self.heard
            .as_ref()
            .and_then(|(_, s)| s.duration_secs.map(f64::from))
            .or(status.duration_secs)
            .unwrap_or(status.position_secs)
    }

    fn shared(&self) -> MutexGuard<'_, Shared> {
        lock(&self.shared)
    }

    fn changed(&self, queue_changed: bool) {
        let on_change = {
            let mut s = self.shared();
            if queue_changed {
                s.version += 1;
            }
            s.on_change.clone()
        };
        // Called without the lock, so it may ask for the status straight away.
        if let Some(f) = on_change {
            f();
        }
    }

    fn handle(&mut self, msg: Msg) {
        match msg {
            Msg::Play { songs, start } => {
                if songs.is_empty() {
                    return;
                }
                self.shared().queue.replace(songs, start);
                self.new_queue(false, None);
                self.load_current(0.0, true);
                self.changed(true);
            }
            Msg::StartRadio(song) => {
                let status = self.player.status();
                let playing = self
                    .shared()
                    .queue
                    .current()
                    .is_some_and(|e| e.song.id == song.id)
                    && matches!(status.state, PlayState::Playing | PlayState::Paused);
                let seed = song.id.clone();
                if playing {
                    // Already playing: it carries on, and only what follows is replaced.
                    self.shared().queue.clear_others();
                    self.new_queue(true, Some(seed));
                    self.queued = None;
                    self.player.queue_next(None);
                } else {
                    self.shared().queue.replace(vec![song], 0);
                    self.new_queue(true, Some(seed));
                    self.load_current(0.0, true);
                }
                self.maybe_top_up(true);
                self.changed(true);
            }
            Msg::SetAutoplay(on) => {
                let was = std::mem::replace(&mut self.shared().autoplay, on);
                if was == on {
                    return;
                }
                if on {
                    self.maybe_top_up(false);
                    self.changed(false);
                } else if !self.shared().radio {
                    // Its songs not yet heard come back out, and a top-up on its way is dropped.
                    self.generation += 1;
                    self.shared().topping_up = false;
                    self.seed = None;
                    self.more = None;
                    {
                        let mut s = self.shared();
                        let pos = s.queue.position().unwrap_or(0);
                        let mut i = s.queue.entries().len();
                        while i > pos + 1 {
                            i -= 1;
                            if self.added.contains(&s.queue.entries()[i].uid) {
                                s.queue.remove(i);
                            }
                        }
                    }
                    self.added.clear();
                    self.after_edit(false);
                }
            }
            Msg::ToppedUp { generation, found } => self.on_topped_up(generation, found),
            Msg::Jump(i) => {
                if self.shared().queue.jump(i) {
                    self.load_current(0.0, true);
                    self.changed(false);
                }
            }
            Msg::Next => {
                let next = self.shared().queue.next_index();
                if let Some(i) = next {
                    self.shared().queue.jump(i);
                    self.load_current(0.0, true);
                    self.changed(false);
                }
            }
            Msg::Previous => {
                if self.player.status().position_secs > RESTART_AFTER_SECS {
                    self.player.seek(0.0);
                    return;
                }
                let prev = self.shared().queue.previous_index();
                match prev {
                    Some(i) => {
                        self.shared().queue.jump(i);
                        self.load_current(0.0, true);
                        self.changed(false);
                    }
                    None => self.player.seek(0.0),
                }
            }
            Msg::AddNext(song) => {
                let was_empty = self.shared().queue.is_empty();
                self.shared().queue.add_next(song);
                self.after_edit(was_empty);
            }
            Msg::AddLast(song) => {
                let was_empty = self.shared().queue.is_empty();
                self.shared().queue.add_last(song);
                self.after_edit(was_empty);
            }
            Msg::Remove(i) => {
                let current = self.shared().queue.current().map(|e| e.uid);
                let removed = self.shared().queue.remove(i);
                if removed.is_some_and(|e| Some(e.uid) == current) {
                    // The song playing was taken out: the one after it plays, or nothing.
                    let has_current = self.shared().queue.current().is_some();
                    if has_current {
                        self.load_current(0.0, self.player.status().state == PlayState::Playing);
                    } else {
                        self.token += 1;
                        self.player.stop();
                        self.loaded = None;
                        self.queued = None;
                        self.shared().audible = None;
                    }
                    self.changed(true);
                } else {
                    self.after_edit(false);
                }
            }
            Msg::Clear => {
                self.shared().queue.clear_others();
                // Autoplay starts afresh from the song playing; a song radio keeps its own song.
                let radio = self.shared().radio;
                let seed = if radio { self.seed.clone() } else { None };
                self.new_queue(radio, seed);
                self.after_edit(false);
            }
            Msg::Shuffle(on) => {
                self.shared().queue.set_shuffle(on);
                self.after_edit(false);
            }
            Msg::SetQuality(q) => {
                let was = std::mem::replace(&mut self.shared().quality, q);
                if was == q {
                    return;
                }
                if let QualitySetting::Fixed(fixed) = q {
                    self.level = fixed;
                }
                // Applies at once, from where the song is (the stream list is cached: no wait for most songs).
                let playing = self.loaded.is_some()
                    && matches!(
                        self.player.status().state,
                        PlayState::Playing | PlayState::Paused
                    );
                if playing {
                    let status = self.player.status();
                    self.load_current(status.position_secs, status.state == PlayState::Playing);
                } else {
                    self.queue_following();
                }
                self.changed(false);
            }
            Msg::CycleRepeat => {
                let mut s = self.shared();
                let r = s.queue.repeat().cycled();
                s.queue.set_repeat(r);
                drop(s);
                self.after_edit(false);
            }
            Msg::Event(e) => self.on_event(e),
            Msg::Resolved {
                token,
                uid,
                purpose,
                quality,
                found,
            } => self.on_resolved(token, uid, purpose, quality, found),
            Msg::Quit => {}
        }
    }

    /// The queue was edited: the song to follow may be another one now.
    fn after_edit(&mut self, was_empty: bool) {
        if was_empty {
            // A first song added to an empty queue plays.
            self.load_current(0.0, true);
        } else {
            let following = {
                let s = self.shared();
                s.queue.following().map(|i| s.queue.entries()[i].uid)
            };
            if self.queued.as_ref().map(|q| q.0) != following {
                self.queued = None;
                self.player.queue_next(None);
                self.queue_following();
            }
        }
        self.maybe_top_up(false);
        self.changed(true);
    }

    /// A new queue (or the old one cleared): what autoplay was doing for the one before is dropped.
    fn new_queue(&mut self, radio: bool, seed: Option<String>) {
        self.generation += 1;
        self.seed = seed;
        self.more = None;
        self.added.clear();
        self.at_end = false;
        let mut s = self.shared();
        s.radio = radio;
        s.topping_up = false;
    }

    /// Near the end of the queue, with autoplay on or a song radio playing, looks up songs like the last ones to add.
    /// `force` asks even with songs left (a radio just started).
    fn maybe_top_up(&mut self, force: bool) {
        let ask = {
            let s = self.shared();
            let entries = s.queue.entries();
            let Some(pos) = s.queue.position() else {
                return;
            };
            if !(s.autoplay || s.radio) || s.topping_up {
                return;
            }
            // With repeat on, the queue never ends: nothing to add (a song radio goes on regardless).
            if !s.radio && s.queue.repeat() != Repeat::Off {
                return;
            }
            if !force && entries.len() - pos - 1 > TOP_UP_AT {
                return;
            }
            let last = entries.last().map(|e| e.song.id.clone());
            let seed = self.seed.clone().or(last);
            let Some(seed) = seed else {
                return;
            };
            autoplay::Ask {
                more: self.more.clone(),
                other_seeds: entries
                    .iter()
                    .rev()
                    .map(|e| e.song.id.clone())
                    .filter(|id| *id != seed)
                    .take(OTHER_SEEDS)
                    .collect(),
                seed,
                in_queue: entries.iter().map(|e| e.song.id.clone()).collect(),
                heard_lately: HashSet::new(),
            }
        };
        let heard_lately = {
            let mut s = self.shared();
            s.topping_up = true;
            s.heard_lately.clone()
        };
        let source = Arc::clone(&self.source);
        let tx = self.tx.clone();
        let generation = self.generation;
        let spawned = std::thread::Builder::new()
            .name("autoplay".into())
            .spawn(move || {
                let mut ask = ask;
                if let Some(f) = heard_lately {
                    ask.heard_lately = f();
                    // The songs in the queue may have been heard lately, but they're already there.
                    ask.heard_lately.retain(|id| !ask.in_queue.contains(id));
                }
                let found = autoplay::top_up(source.as_ref(), ask);
                let _ = tx.send(Msg::ToppedUp { generation, found });
            });
        if let Err(e) = spawned {
            let mut s = self.shared();
            s.topping_up = false;
            s.message = Some(e.to_string());
        }
    }

    fn on_topped_up(&mut self, generation: u64, found: Result<TopUp, SourceError>) {
        if generation != self.generation {
            return;
        }
        let wanted = {
            let mut s = self.shared();
            s.topping_up = false;
            s.autoplay || s.radio
        };
        if !wanted {
            return;
        }
        match found {
            Ok(top) => {
                self.seed = Some(top.seed);
                self.more = top.more;
                if top.add.is_empty() {
                    self.changed(false);
                    return;
                }
                let radio = self.shared().radio;
                for song in top.add {
                    let uid = self.shared().queue.add_last(song);
                    if !radio {
                        self.added.insert(uid);
                    }
                }
                if self.at_end {
                    // The music had stopped at the end of the queue: it goes on with the first song added.
                    let next = self.shared().queue.next_index();
                    if let Some(i) = next {
                        self.shared().queue.jump(i);
                        self.load_current(0.0, true);
                    }
                    self.changed(true);
                } else {
                    self.after_edit(false);
                }
            }
            Err(e) => {
                // Tried again when the next song starts. Said only if the music has stopped for it.
                if self.at_end {
                    self.shared().message = Some(format!("Autoplay: {e}"));
                }
                self.changed(false);
            }
        }
    }

    /// Looks up the current song's stream, then plays it from `at`.
    fn load_current(&mut self, at: f64, play: bool) {
        // Leaving the song heard so far (not reloading it): count it if enough was heard.
        let current_uid = self.shared().queue.current().map(|e| e.uid);
        if self
            .heard
            .as_ref()
            .is_some_and(|(uid, _)| Some(*uid) != current_uid)
        {
            let secs = self.player.status().position_secs;
            self.finish_heard(secs);
        }
        self.token += 1;
        self.queue_token += 1;
        self.queued = None;
        self.at_end = false;
        let current = self.shared().queue.current().cloned();
        let Some(entry) = current else {
            return;
        };
        self.maybe_top_up(false);
        if self.retried != Some(entry.uid) {
            self.retried = None;
        }
        {
            let mut s = self.shared();
            s.loading = true;
            s.message = None;
            s.audible = None;
        }
        let quality = self.quality();
        self.resolve(entry, self.token, Purpose::Load { at, play }, quality);
    }

    /// Looks up the stream of the song that follows the current one, to hand to the engine ahead of time.
    fn queue_following(&mut self) {
        self.queue_token += 1;
        let following = {
            let s = self.shared();
            let entries = s.queue.entries();
            let mut at = s.queue.following();
            // Pass over songs already known not to play, so the one after them still starts with no gap.
            let mut steps = 0;
            while let Some(i) = at {
                if !self.unplayable.contains(&entries[i].uid) || steps >= entries.len() {
                    break;
                }
                steps += 1;
                at = if i + 1 < entries.len() {
                    Some(i + 1)
                } else if s.queue.repeat() == Repeat::All {
                    Some(0)
                } else {
                    None
                };
                if at == s.queue.position() {
                    at = None; // Back round to the song playing: nothing else will play.
                }
            }
            at.map(|i| entries[i].clone())
                .filter(|e| !self.unplayable.contains(&e.uid))
        };
        if let Some(entry) = following {
            let quality = self.quality();
            self.resolve(entry, self.queue_token, Purpose::Queue, quality);
        }
    }

    fn resolve(&self, entry: Entry, token: u64, purpose: Purpose, quality: Quality) {
        let source = Arc::clone(&self.source);
        let tx = self.tx.clone();
        let spawned = std::thread::Builder::new()
            .name("stream-lookup".into())
            .spawn(move || {
                let found = source.stream(&entry.song.id, quality);
                let _ = tx.send(Msg::Resolved {
                    token,
                    uid: entry.uid,
                    purpose,
                    quality,
                    found,
                });
            });
        if let Err(e) = spawned {
            self.shared().message = Some(e.to_string());
        }
    }

    fn remember(&mut self, url: &str, uid: u64) {
        self.urls.retain(|(u, _)| u != url);
        self.urls.push_back((url.to_owned(), uid));
        while self.urls.len() > KNOWN_URLS {
            self.urls.pop_front();
        }
    }

    fn uid_of(&self, url: &str) -> Option<u64> {
        self.urls
            .iter()
            .rev()
            .find(|(u, _)| u == url)
            .map(|(_, uid)| *uid)
    }

    fn on_resolved(
        &mut self,
        token: u64,
        uid: u64,
        purpose: Purpose,
        quality: Quality,
        found: Result<Stream, SourceError>,
    ) {
        match purpose {
            Purpose::Load { at, play } => {
                if token != self.token {
                    return;
                }
                match found {
                    Ok(stream) => {
                        self.player
                            .load_at(&stream.url, stream.duration_secs, at, play);
                        self.remember(&stream.url, uid);
                        self.loaded = Some((uid, stream.url));
                        {
                            let mut s = self.shared();
                            s.loading = false;
                            s.stream = Some((quality, stream.kbps));
                        }
                        self.queue_following();
                    }
                    Err(e) => {
                        self.shared().loading = false;
                        self.player.stop();
                        self.loaded = None;
                        // A song YouTube won't play is skipped, as Prism does; a network problem stops here.
                        if matches!(e, SourceError::Unplayable(_)) {
                            self.unplayable.insert(uid);
                            self.skip_failed(uid);
                        }
                        // After skipping, which clears the last message.
                        self.shared().message = Some(e.to_string());
                    }
                }
                self.changed(false);
            }
            Purpose::Queue => {
                if token != self.queue_token {
                    return;
                }
                match found {
                    Ok(stream) => {
                        self.player
                            .queue_next_with_duration(Some(&stream.url), stream.duration_secs);
                        self.remember(&stream.url, uid);
                        self.queued = Some((uid, stream.url));
                        self.queued_stream = Some((quality, stream.kbps));
                    }
                    // A song that won't play is passed over now, so the one after it follows with no gap.
                    Err(e @ SourceError::Unplayable(_)) => {
                        self.unplayable.insert(uid);
                        self.shared().message = Some(e.to_string());
                        self.queue_following();
                        self.changed(false);
                    }
                    // A network problem: nothing is queued, and the song is looked up again when this one ends.
                    Err(_) => {}
                }
            }
        }
    }

    /// Moves on from the song `uid`, which won't play, unless it would come straight back to it.
    fn skip_failed(&mut self, uid: u64) {
        let next = {
            let s = self.shared();
            let pos = s.queue.find(uid);
            s.queue
                .next_index()
                .filter(|i| Some(*i) != pos && pos.is_some())
        };
        if let Some(i) = next {
            self.shared().queue.jump(i);
            self.load_current(0.0, true);
        } else {
            // Nothing left to play: what autoplay brings starts at once.
            self.at_end = true;
            self.maybe_top_up(false);
        }
    }

    fn on_event(&mut self, event: PlayerEvent) {
        match event {
            PlayerEvent::Advanced { input } => {
                let Some((uid, url)) = self.queued.take() else {
                    return;
                };
                if url != input {
                    return;
                }
                let before = self.loaded.as_ref().map(|l| l.0);
                let stream = self.queued_stream.take();
                {
                    let mut s = self.shared();
                    if let Some(i) = s.queue.find(uid) {
                        s.queue.jump(i);
                    }
                    // The song before is still in the sound card's buffer: keep showing it until the next is heard,
                    // even when its own `Started` comes late.
                    if s.audible.is_none() {
                        s.audible = before;
                    }
                    s.stream = stream;
                }
                self.loaded = Some((uid, url));
                self.queue_following();
                self.maybe_top_up(false);
                self.changed(false);
            }
            PlayerEvent::Started { input } => {
                let uid = self.uid_of(&input);
                if let Some(uid) = uid
                    && self.heard.as_ref().is_none_or(|(h, _)| *h != uid)
                {
                    // Gaplessly on from the song before, which played to its end.
                    if self.heard.is_some() {
                        let length = self.heard_length();
                        self.finish_heard(length);
                    }
                    let song = {
                        let s = self.shared();
                        s.queue.find(uid).map(|i| s.queue.entries()[i].song.clone())
                    };
                    self.heard = song.map(|song| (uid, song));
                }
                self.shared().audible = uid;
                self.changed(false);
            }
            PlayerEvent::Failed { input, error } => self.on_failed(&input, error),
            PlayerEvent::Ended => {
                let length = self.heard_length();
                self.finish_heard(length);
                // Normally the next song was queued and the engine went on by itself. If its lookup failed or
                // came too late, look it up now.
                let following = self.shared().queue.following();
                if let Some(i) = following {
                    self.shared().queue.jump(i);
                    self.load_current(0.0, true);
                } else {
                    // The end of the queue: what autoplay brings (on its way, or asked for now) starts at once.
                    self.at_end = true;
                    self.maybe_top_up(false);
                }
                self.changed(false);
            }
        }
    }

    fn on_failed(&mut self, input: &str, error: String) {
        let Some(uid) = self.uid_of(input) else {
            return;
        };
        let song_id = {
            let s = self.shared();
            s.queue
                .find(uid)
                .map(|i| s.queue.entries()[i].song.id.clone())
        };
        let Some(song_id) = song_id else {
            return;
        };
        // Try once more with a fresh stream, from where it stopped.
        self.source.forget_stream(&song_id);
        let at = if self.loaded.as_ref().is_some_and(|l| l.0 == uid) {
            self.player.status().position_secs
        } else {
            0.0 // The queued song failed to start: the engine has finished the one before.
        };
        let first_failure = self.retried != Some(uid);
        {
            let mut s = self.shared();
            if let Some(i) = s.queue.find(uid) {
                s.queue.jump(i);
            }
        }
        if first_failure {
            self.retried = Some(uid);
            self.load_current(at, true);
        } else {
            self.skip_failed(uid);
            self.shared().message = Some(error);
        }
        self.changed(false);
    }
}

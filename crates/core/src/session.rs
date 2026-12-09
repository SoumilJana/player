//! A listening session: the queue, the audio engine and a music source, kept in step.
//!
//! One controller thread owns the decisions. It looks up a stream when a song is to play, plays it, looks up the song
//! after it ahead of time and hands it to the engine for a gapless start, and moves the queue on when the engine does.
//! Lookups run on short-lived threads, so the controls never wait on the network.
//!
//! Like Prism's player, a stream that fails is looked up afresh and tried once more from the same place (its URL may
//! have been turned away or expired), and a song that still won't play is skipped.

use std::collections::{HashSet, VecDeque};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;

use crate::audio::{PlayState, Player, PlayerEvent, Status};
use crate::music::{MusicSource, Song, SourceError, Stream};
use crate::queue::{Entry, Queue, Repeat};

/// Previous goes back to the start of the song instead, after this much of it.
const RESTART_AFTER_SECS: f64 = 3.0;
/// Stream URLs remembered for telling which queue entry is being heard.
const KNOWN_URLS: usize = 6;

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
}

enum Msg {
    Play {
        songs: Vec<Song>,
        start: usize,
    },
    Jump(usize),
    Next,
    Previous,
    AddNext(Song),
    AddLast(Song),
    Remove(usize),
    Shuffle(bool),
    CycleRepeat,
    Event(PlayerEvent),
    Resolved {
        token: u64,
        uid: u64,
        purpose: Purpose,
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
            urls: VecDeque::new(),
            retried: None,
            unplayable: HashSet::new(),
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

    /// Replaces the queue with `songs` and plays the one at `start`.
    pub fn play(&self, songs: Vec<Song>, start: usize) {
        self.send(Msg::Play { songs, start });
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
    /// Recent stream URLs and their entries, to tell which one the engine is playing.
    urls: VecDeque<(String, u64)>,
    /// The entry already tried a second time after a failure.
    retried: Option<u64>,
    /// Entries the source said won't play, passed over when looking ahead.
    unplayable: HashSet<u64>,
}

impl Controller {
    fn run(mut self, rx: &Receiver<Msg>) {
        while let Ok(msg) = rx.recv() {
            if matches!(msg, Msg::Quit) {
                return;
            }
            self.handle(msg);
        }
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
                self.load_current(0.0, true);
                self.changed(true);
            }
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
            Msg::Shuffle(on) => {
                self.shared().queue.set_shuffle(on);
                self.after_edit(false);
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
                found,
            } => self.on_resolved(token, uid, purpose, found),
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
        self.changed(true);
    }

    /// Looks up the current song's stream, then plays it from `at`.
    fn load_current(&mut self, at: f64, play: bool) {
        self.token += 1;
        self.queue_token += 1;
        self.queued = None;
        let current = self.shared().queue.current().cloned();
        let Some(entry) = current else {
            return;
        };
        if self.retried != Some(entry.uid) {
            self.retried = None;
        }
        {
            let mut s = self.shared();
            s.loading = true;
            s.message = None;
            s.audible = None;
        }
        self.resolve(entry, self.token, Purpose::Load { at, play });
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
            self.resolve(entry, self.queue_token, Purpose::Queue);
        }
    }

    fn resolve(&self, entry: Entry, token: u64, purpose: Purpose) {
        let source = Arc::clone(&self.source);
        let tx = self.tx.clone();
        let spawned = std::thread::Builder::new()
            .name("stream-lookup".into())
            .spawn(move || {
                let found = source.stream(&entry.song.id);
                let _ = tx.send(Msg::Resolved {
                    token,
                    uid: entry.uid,
                    purpose,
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
                        self.shared().loading = false;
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
                }
                self.loaded = Some((uid, url));
                self.queue_following();
                self.changed(false);
            }
            PlayerEvent::Started { input } => {
                let uid = self.uid_of(&input);
                self.shared().audible = uid;
                self.changed(false);
            }
            PlayerEvent::Failed { input, error } => self.on_failed(&input, error),
            PlayerEvent::Ended => {
                // Normally the next song was queued and the engine went on by itself. If its lookup failed or
                // came too late, look it up now.
                let following = self.shared().queue.following();
                if let Some(i) = following {
                    self.shared().queue.jump(i);
                    self.load_current(0.0, true);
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

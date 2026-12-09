//! The player: one engine thread that decodes, converts and fills the output ring, controlled through a channel.
//!
//! Rule B1: while playing, the engine thread wakes about four times a second to top up a 2-second buffer, and it
//! sleeps without a timeout while paused or stopped. Pausing also stops the device stream.

use std::collections::VecDeque;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use rtrb::Producer;

use super::decode::TrackDecoder;
use super::mix::{self, StereoResampler};
use super::output::{OnDeviceLost, Output, OutputShared};
use super::{AudioError, source};

/// Seconds of audio kept ready in front of the sound card.
const BUFFER_SECS: f32 = 2.0;
/// How long the engine sleeps while the buffer is full.
const REFILL_EVERY: Duration = Duration::from_millis(250);
/// How often it checks whether the last audio has been heard, at the end of the queue.
const DRAIN_CHECK_EVERY: Duration = Duration::from_millis(100);
/// How often it looks for a sound device again when there is none.
const DEVICE_RETRY_EVERY: Duration = Duration::from_secs(2);
/// While playing with audio in the buffer, the device must take some within this time, or the stream is taken
/// as dead and reopened.
const STALL_LIMIT: Duration = Duration::from_millis(1500);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayState {
    /// Nothing loaded.
    Idle,
    Playing,
    Paused,
    /// The queue played to its end.
    Ended,
    /// The last load failed; see [`Status::error`].
    Error,
}

/// A snapshot for the UI.
#[derive(Clone, Debug)]
pub struct Status {
    pub state: PlayState,
    /// The track being heard (a path or URL).
    pub current: Option<String>,
    /// The track that follows gaplessly, if one is queued and not yet started decoding.
    pub next: Option<String>,
    pub position_secs: f64,
    pub duration_secs: Option<f64>,
    pub error: Option<String>,
    /// Times the sound card ran out of audio while playing.
    pub underruns: u64,
}

/// A track to play: a path or URL, and its length when the caller knows it better than the file says (WebM streams
/// carry none).
#[derive(Clone, Debug)]
struct Input {
    path: String,
    duration: Option<f64>,
}

impl Input {
    fn new(path: &str, duration: Option<f64>) -> Option<Self> {
        let path = source::clean_input(path);
        (!path.is_empty()).then(|| Input {
            path: path.to_owned(),
            duration: duration.filter(|d| d.is_finite() && *d > 0.0),
        })
    }

    fn open(&self) -> Result<TrackDecoder, AudioError> {
        let mut dec = TrackDecoder::open(&self.path)?;
        if dec.duration_secs.is_none() {
            dec.duration_secs = self.duration;
        }
        Ok(dec)
    }
}

enum Cmd {
    Load {
        input: Input,
        at: f64,
        play: bool,
    },
    QueueNext(Option<Input>),
    Play,
    Pause,
    Seek(f64),
    Stop,
    /// The device stream of this generation reported a problem; `gone` if the device itself went away.
    DeviceLost {
        generation: u64,
        gone: bool,
    },
    Quit,
}

/// A track's place in the stream of frames sent to the device.
#[derive(Clone)]
struct Segment {
    start_frame: u64,
    start_secs: f64,
    input: String,
    duration: Option<f64>,
}

struct Info {
    state: PlayState,
    next: Option<String>,
    error: Option<String>,
}

/// What the engine tells a listener (the queue), from the engine thread.
#[derive(Clone, Debug, PartialEq)]
pub enum PlayerEvent {
    /// Decoding moved on, with no gap, to the track given to [`Player::queue_next`]. It is heard about
    /// [`BUFFER_SECS`] later, when [`PlayerEvent::Started`] follows.
    Advanced { input: String },
    /// A track began to be heard.
    Started { input: String },
    /// A track couldn't be opened, or stopped part-way with an error (a stream turned away, for example).
    Failed { input: String, error: String },
    /// The last track has been heard to its end.
    Ended,
}

pub type Listener = Box<dyn Fn(PlayerEvent) + Send>;

struct Shared {
    info: Mutex<Info>,
    /// Segments in play order. The first one that has started is the one being heard.
    segments: Mutex<VecDeque<Segment>>,
    listener: Mutex<Option<Listener>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Drops segments that have finished playing and returns the one being heard at `played`.
fn audible(segments: &mut VecDeque<Segment>, played: u64) -> Option<&Segment> {
    while segments.len() >= 2 && segments[1].start_frame <= played {
        segments.pop_front();
    }
    segments.front().filter(|s| s.start_frame <= played)
}

/// Seconds into `segment` after the device has played `played` frames at `rate`.
fn position(segment: &Segment, played: u64, rate: u32) -> f64 {
    let pos = segment.start_secs
        + played.saturating_sub(segment.start_frame) as f64 / f64::from(rate.max(1));
    segment.duration.map_or(pos, |d| pos.min(d))
}

/// Handle to the audio engine. Dropping it stops playback and ends the engine thread.
pub struct Player {
    tx: Sender<Cmd>,
    out: Arc<OutputShared>,
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Player {
    /// Opens the default output device and starts the engine thread.
    pub fn new() -> Result<Player, AudioError> {
        let (tx, rx) = mpsc::channel();
        let (init_tx, init_rx) = mpsc::channel();
        let shared = Arc::new(Shared {
            info: Mutex::new(Info {
                state: PlayState::Idle,
                next: None,
                error: None,
            }),
            segments: Mutex::new(VecDeque::new()),
            listener: Mutex::new(None),
        });
        let engine_shared = Arc::clone(&shared);
        let out = Arc::new(OutputShared::new());
        let engine_out = Arc::clone(&out);
        let lost_tx = Mutex::new(tx.clone());
        let on_lost: OnDeviceLost = Arc::new(move |generation, gone| {
            let _ = lock(&lost_tx).send(Cmd::DeviceLost { generation, gone });
        });
        // The cpal stream isn't `Send` on every OS, so it is created on, and stays on, the engine thread.
        let thread = std::thread::Builder::new()
            .name("audio-engine".into())
            .spawn(
                move || match Output::open(&engine_out, BUFFER_SECS, Arc::clone(&on_lost)) {
                    Ok((device, producer)) => {
                        let _ = init_tx.send(Ok(()));
                        Engine::new(device, producer, engine_shared, on_lost).run(&rx);
                    }
                    Err(e) => {
                        let _ = init_tx.send(Err(e));
                    }
                },
            )
            .map_err(|e| AudioError::Device(e.to_string()))?;
        init_rx
            .recv()
            .map_err(|_| AudioError::Device("audio engine failed to start".into()))??;
        Ok(Player {
            tx,
            out,
            shared,
            thread: Some(thread),
        })
    }

    /// Sets who hears about tracks moving on, failing and ending. It is called on the engine thread, so it should
    /// only pass the event on.
    pub fn set_listener(&self, listener: Listener) {
        *lock(&self.shared.listener) = Some(listener);
    }

    /// Plays `input` (a file path or a direct URL) now, replacing whatever was playing. With `play: false` it
    /// loads paused.
    pub fn load(&self, input: &str, play: bool) {
        self.load_with_duration(input, None, play);
    }

    /// [`Player::load`], with the track's length for when the file doesn't say (YouTube's WebM streams).
    pub fn load_with_duration(&self, input: &str, duration: Option<f64>, play: bool) {
        self.load_at(input, duration, 0.0, play);
    }

    /// [`Player::load_with_duration`], starting `at` seconds in.
    pub fn load_at(&self, input: &str, duration: Option<f64>, at: f64, play: bool) {
        let Some(input) = Input::new(input, duration) else {
            return;
        };
        self.out.paused.store(!play, Ordering::Relaxed);
        self.send(Cmd::Load { input, at, play });
    }

    /// Sets the track that follows the current one with no gap, or clears it with `None`.
    pub fn queue_next(&self, input: Option<&str>) {
        self.queue_next_with_duration(input, None);
    }

    /// [`Player::queue_next`], with the track's length for when the file doesn't say.
    pub fn queue_next_with_duration(&self, input: Option<&str>, duration: Option<f64>) {
        self.send(Cmd::QueueNext(input.and_then(|i| Input::new(i, duration))));
    }

    pub fn play(&self) {
        self.out.paused.store(false, Ordering::Relaxed);
        self.send(Cmd::Play);
    }

    pub fn pause(&self) {
        // Silence at once; the engine then stops the device stream.
        self.out.paused.store(true, Ordering::Relaxed);
        self.send(Cmd::Pause);
    }

    pub fn toggle(&self) {
        match self.status().state {
            PlayState::Playing => self.pause(),
            _ => self.play(),
        }
    }

    pub fn seek(&self, secs: f64) {
        self.send(Cmd::Seek(secs));
    }

    pub fn stop(&self) {
        self.out.paused.store(true, Ordering::Relaxed);
        self.send(Cmd::Stop);
    }

    /// Volume from 0 to 1. A squared curve, so the slider feels even to the ear.
    pub fn set_volume(&self, volume: f32) {
        let v = volume.clamp(0.0, 1.0);
        self.out.set_gain(v * v);
    }

    pub fn volume(&self) -> f32 {
        self.out.gain().sqrt()
    }

    pub fn status(&self) -> Status {
        let info = lock(&self.shared.info);
        let played = self.out.played_frames.load(Ordering::Relaxed);
        let mut segments = lock(&self.shared.segments);
        let rate = self.out.rate.load(Ordering::Relaxed);
        let (current, position_secs, duration_secs) = match audible(&mut segments, played) {
            Some(s) => (Some(s.input.clone()), position(s, played, rate), s.duration),
            None => (None, 0.0, None),
        };
        Status {
            state: info.state,
            current,
            next: info.next.clone(),
            position_secs,
            duration_secs,
            error: info.error.clone(),
            underruns: self.out.underruns.load(Ordering::Relaxed),
        }
    }

    fn send(&self, cmd: Cmd) {
        let _ = self.tx.send(cmd);
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.tx.send(Cmd::Quit);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

struct Current {
    dec: TrackDecoder,
    input: Input,
}

struct Engine {
    out: Output,
    producer: Producer<f32>,
    shared: Arc<Shared>,
    current: Option<Current>,
    next: Option<Input>,
    /// The last track loaded, so Play after the end starts it again.
    last_input: Option<Input>,
    resampler: Option<StereoResampler>,
    stereo: Vec<f32>,
    resampled: Vec<f32>,
    /// Device-layout samples waiting for room in the ring.
    pending: Vec<f32>,
    pending_pos: usize,
    /// Frames produced for the device since the ring was last emptied.
    written_frames: u64,
    /// Decoding finished; waiting for the device to play the rest.
    draining: bool,
    state: PlayState,
    on_lost: OnDeviceLost,
    /// Set while there is no usable output device: what to resume once one appears.
    lost: Option<Resume>,
    /// The played-frame count last seen, and since when it hasn't moved while it should have.
    last_played: u64,
    /// The track last reported as heard ([`PlayerEvent::Started`]).
    last_audible: Option<String>,
    stalled_since: Option<Instant>,
}

/// What was playing when the device went away.
struct Resume {
    /// The track being heard and the position in it.
    track: Option<(Input, f64)>,
    state: PlayState,
}

enum Wait {
    No,
    For(Duration),
    UntilCommand,
}

impl Engine {
    fn new(
        out: Output,
        producer: Producer<f32>,
        shared: Arc<Shared>,
        on_lost: OnDeviceLost,
    ) -> Self {
        Engine {
            out,
            producer,
            shared,
            current: None,
            next: None,
            last_input: None,
            resampler: None,
            stereo: Vec::new(),
            resampled: Vec::new(),
            pending: Vec::new(),
            pending_pos: 0,
            written_frames: 0,
            draining: false,
            state: PlayState::Idle,
            on_lost,
            lost: None,
            last_played: 0,
            stalled_since: None,
            last_audible: None,
        }
    }

    fn run(mut self, rx: &Receiver<Cmd>) {
        loop {
            let cmd = match self.wait() {
                Wait::No => match rx.try_recv() {
                    Ok(c) => Some(c),
                    Err(TryRecvError::Empty) => None,
                    Err(TryRecvError::Disconnected) => return,
                },
                Wait::For(d) => match rx.recv_timeout(d) {
                    Ok(c) => Some(c),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return,
                },
                Wait::UntilCommand => match rx.recv() {
                    Ok(c) => Some(c),
                    Err(_) => return,
                },
            };
            if let Some(cmd) = cmd {
                if !self.handle(cmd) {
                    return;
                }
                continue; // Take every waiting command before doing more work.
            }
            if self.lost.is_some() {
                self.reopen_device();
                continue;
            }
            self.fill();
            self.check_drained();
            self.watch_for_stall();
            self.notice_audible();
        }
    }

    fn wait(&self) -> Wait {
        if self.lost.is_some() {
            return Wait::For(DEVICE_RETRY_EVERY);
        }
        let decoding = self.current.is_some() || self.pending_pos < self.pending.len();
        if decoding && self.producer.slots() > 0 {
            Wait::No
        } else if self.state != PlayState::Playing {
            Wait::UntilCommand
        } else if decoding {
            Wait::For(REFILL_EVERY)
        } else if self.draining {
            Wait::For(DRAIN_CHECK_EVERY)
        } else {
            Wait::UntilCommand
        }
    }

    /// Returns `false` to quit.
    fn handle(&mut self, cmd: Cmd) -> bool {
        match cmd {
            Cmd::Load { input, at, play } => {
                self.next = None;
                self.set_next_info(None);
                self.load(input, at.max(0.0), play);
            }
            Cmd::QueueNext(input) => {
                self.set_next_info(input.as_ref().map(|i| i.path.clone()));
                self.next = input;
                // The queue had already run out but is still playing its tail: carry straight on.
                if self.draining && self.current.is_none() && self.next.is_some() {
                    self.track_finished();
                }
            }
            Cmd::Play => match self.state {
                PlayState::Ended => {
                    if let Some(input) = self.last_input.clone() {
                        self.load(input, 0.0, true);
                    }
                }
                PlayState::Paused => self.set_playing(true),
                _ => {}
            },
            Cmd::Pause => {
                if self.state == PlayState::Playing {
                    self.set_playing(false);
                }
            }
            Cmd::Seek(secs) => self.seek(secs),
            Cmd::Stop => {
                self.reset_output();
                self.current = None;
                self.draining = false;
                self.out.shared.paused.store(true, Ordering::Relaxed);
                self.out.set_running(false);
                self.set_state(PlayState::Idle, None);
            }
            Cmd::DeviceLost { generation, gone } => {
                eprintln!("[audio] stream {generation} reported a device change (gone: {gone})");
                if gone && generation == self.out.generation && self.lost.is_none() {
                    self.device_lost();
                }
                // Otherwise keep playing; `watch_for_stall` reopens the device if audio stops flowing.
            }
            Cmd::Quit => return false,
        }
        true
    }

    /// Reopens the device if it has stopped taking audio while playing: the backstop for device changes that the
    /// stream doesn't survive, whatever the OS reported.
    fn watch_for_stall(&mut self) {
        let played = self.out.shared.played_frames.load(Ordering::Relaxed);
        let expecting = self.state == PlayState::Playing
            && self.lost.is_none()
            && !self.out.shared.expect_gap.load(Ordering::Relaxed);
        if !expecting || played != self.last_played {
            self.last_played = played;
            self.stalled_since = None;
            return;
        }
        let since = *self.stalled_since.get_or_insert_with(Instant::now);
        if since.elapsed() >= STALL_LIMIT {
            eprintln!("[audio] no audio taken for {STALL_LIMIT:?}: reopening the device");
            self.stalled_since = None;
            self.device_lost();
        }
    }

    /// The device went away or stopped working. Note what was playing and where, then move to the current
    /// default device.
    fn device_lost(&mut self) {
        let played = self.out.shared.played_frames.load(Ordering::Relaxed);
        let rate = self.out.rate;
        let track = audible(&mut lock(&self.shared.segments), played).map(|s| {
            let input = Input {
                path: s.input.clone(),
                duration: s.duration,
            };
            (input, position(s, played, rate))
        });
        self.out.set_running(false);
        self.lost = Some(Resume {
            track,
            state: self.state,
        });
        self.reopen_device();
    }

    /// Opens the default output device and resumes what was playing, at the same spot. With no device at all, it
    /// shows a message and is called again every [`DEVICE_RETRY_EVERY`].
    fn reopen_device(&mut self) {
        let Some(resume) = self.lost.as_ref() else {
            return;
        };
        let opened = Output::open(&self.out.shared, BUFFER_SECS, Arc::clone(&self.on_lost));
        if let Err(e) = &opened {
            eprintln!("[audio] reopening the device failed: {e}");
        }
        match opened {
            Ok((out, producer)) => {
                self.out = out; // The old stream is dropped here.
                self.producer = producer;
                // The new device may run at another rate: start the conversion afresh.
                self.resampler = None;
                let resume = self.lost.take().expect("checked above");
                match (resume.track, resume.state) {
                    (Some((input, at)), PlayState::Playing | PlayState::Paused) => {
                        let next = self.next.clone();
                        self.load(input, at, resume.state == PlayState::Playing);
                        self.next = next;
                    }
                    (_, state) => {
                        self.reset_output();
                        self.current = None;
                        self.draining = false;
                        self.set_state(state, None);
                    }
                }
            }
            Err(e) => {
                if resume.state == PlayState::Playing {
                    self.out.shared.paused.store(true, Ordering::Relaxed);
                    self.state = PlayState::Paused;
                }
                let msg = format!("{e}. Waiting for a sound device…");
                self.set_state(self.state, Some(msg));
            }
        }
    }

    fn set_playing(&mut self, play: bool) {
        self.out.shared.paused.store(!play, Ordering::Relaxed);
        self.out.set_running(play);
        self.stalled_since = None;
        self.set_state(
            if play {
                PlayState::Playing
            } else {
                PlayState::Paused
            },
            None,
        );
    }

    fn set_state(&mut self, state: PlayState, error: Option<String>) {
        self.state = state;
        let mut info = lock(&self.shared.info);
        info.state = state;
        if error.is_some() || state != PlayState::Error {
            info.error = error;
        }
    }

    fn set_next_info(&self, next: Option<String>) {
        lock(&self.shared.info).next = next;
    }

    /// Empties the ring and everything waiting for it.
    fn reset_output(&mut self) {
        self.out.shared.clear();
        self.pending.clear();
        self.pending_pos = 0;
        self.written_frames = 0;
        // Silence is expected until the ring has been filled again.
        self.out.shared.expect_gap.store(true, Ordering::Relaxed);
        lock(&self.shared.segments).clear();
        self.last_audible = None;
    }

    /// Opens `input`, seeks to `at` and starts it from an empty buffer.
    fn load(&mut self, input: Input, at: f64, play: bool) {
        self.reset_output();
        self.current = None;
        self.draining = false;
        self.last_input = Some(input.clone());
        let mut dec = match input.open() {
            Ok(d) => d,
            Err(e) => {
                self.out.shared.paused.store(true, Ordering::Relaxed);
                self.out.set_running(false);
                self.set_state(PlayState::Error, Some(e.to_string()));
                self.emit(PlayerEvent::Failed {
                    input: input.path,
                    error: e.to_string(),
                });
                return;
            }
        };
        let start_secs = if at > 0.0 {
            dec.seek(at).unwrap_or(0.0)
        } else {
            0.0
        };
        self.use_resampler_for(dec.sample_rate, true);
        lock(&self.shared.segments).push_back(Segment {
            start_frame: 0,
            start_secs,
            input: input.path.clone(),
            duration: dec.duration_secs,
        });
        self.current = Some(Current { dec, input });
        self.set_playing(play);
    }

    fn seek(&mut self, secs: f64) {
        let played = self.out.shared.played_frames.load(Ordering::Relaxed);
        let heard = audible(&mut lock(&self.shared.segments), played).map(|s| Input {
            path: s.input.clone(),
            duration: s.duration,
        });
        let Some(heard) = heard.or_else(|| self.last_input.clone()) else {
            return;
        };
        let play = matches!(self.state, PlayState::Playing | PlayState::Ended);
        // Decoding may already have moved on to the queued track: put it back in the queue.
        if let Some(cur) = self.current.take()
            && cur.input.path != heard.path
        {
            self.set_next_info(Some(cur.input.path.clone()));
            self.next = Some(cur.input);
        }
        let at = match heard.duration {
            Some(d) => secs.clamp(0.0, (d - 0.05).max(0.0)),
            None => secs.max(0.0),
        };
        // Reopening is cheap for files and is one range request for URLs; it also handles seeking back after
        // the track ended.
        self.load(heard, at, play);
    }

    /// Makes sure the resampler converts from `rate`. A rate change first flushes the old one's tail, so the
    /// previous track ends cleanly. With `reset`, buffered state is dropped instead (new track or seek).
    fn use_resampler_for(&mut self, rate: u32, reset: bool) {
        let out_rate = self.out.rate;
        match self.resampler.as_mut() {
            Some(r) if r.in_rate == rate => {
                if reset {
                    r.reset();
                }
            }
            Some(r) => {
                if !reset {
                    self.resampled.clear();
                    r.flush(&mut self.resampled);
                    self.emit_resampled();
                }
                self.resampler = Some(StereoResampler::new(rate, out_rate));
            }
            None => self.resampler = Some(StereoResampler::new(rate, out_rate)),
        }
    }

    /// Moves pending audio into the ring, decoding more until the ring is full or decoding ends.
    fn fill(&mut self) {
        loop {
            if self.pending_pos < self.pending.len() {
                let n = self
                    .producer
                    .slots()
                    .min(self.pending.len() - self.pending_pos);
                if n > 0
                    && let Ok(mut chunk) = self.producer.write_chunk(n)
                {
                    let src = &self.pending[self.pending_pos..self.pending_pos + n];
                    let (a, b) = chunk.as_mut_slices();
                    a.copy_from_slice(&src[..a.len()]);
                    b.copy_from_slice(&src[a.len()..]);
                    chunk.commit_all();
                    self.pending_pos += n;
                }
                if self.pending_pos < self.pending.len() {
                    // Ring full: from now on, running dry would be a real underrun.
                    self.out.shared.expect_gap.store(false, Ordering::Relaxed);
                    return;
                }
            }
            self.pending.clear();
            self.pending_pos = 0;
            let Some(cur) = self.current.as_mut() else {
                return;
            };
            self.stereo.clear();
            match cur.dec.next_stereo(&mut self.stereo) {
                Ok(true) => {
                    self.resampled.clear();
                    if let Some(r) = self.resampler.as_mut() {
                        r.process(&self.stereo, &mut self.resampled);
                    }
                    self.emit_resampled();
                }
                Ok(false) => self.track_finished(),
                Err(e) => {
                    let input = cur.input.path.clone();
                    lock(&self.shared.info).error = Some(e.to_string());
                    self.track_finished();
                    self.emit(PlayerEvent::Failed {
                        input,
                        error: e.to_string(),
                    });
                }
            }
        }
    }

    /// Converts `self.resampled` (stereo, device rate) to the device layout and queues it.
    fn emit_resampled(&mut self) {
        self.written_frames += (self.resampled.len() / 2) as u64;
        mix::to_device(&self.resampled, self.out.channels, &mut self.pending);
    }

    /// The decoder reached the end: continue gaplessly with the queued track, or finish.
    fn track_finished(&mut self) {
        self.current = None;
        while let Some(input) = self.next.take() {
            self.set_next_info(None);
            match input.open() {
                Ok(dec) => {
                    self.use_resampler_for(dec.sample_rate, false);
                    lock(&self.shared.segments).push_back(Segment {
                        start_frame: self.written_frames,
                        start_secs: 0.0,
                        input: input.path.clone(),
                        duration: dec.duration_secs,
                    });
                    self.last_input = Some(input.clone());
                    self.emit(PlayerEvent::Advanced {
                        input: input.path.clone(),
                    });
                    self.current = Some(Current { dec, input });
                    self.draining = false;
                    return;
                }
                Err(e) => {
                    lock(&self.shared.info).error = Some(e.to_string());
                    self.emit(PlayerEvent::Failed {
                        input: input.path,
                        error: e.to_string(),
                    });
                }
            }
        }
        if let Some(r) = self.resampler.as_mut() {
            self.resampled.clear();
            r.flush(&mut self.resampled);
            self.emit_resampled();
        }
        self.draining = true;
        self.out.shared.expect_gap.store(true, Ordering::Relaxed);
    }

    /// At the end of the queue, stops the device once everything written has been heard.
    fn check_drained(&mut self) {
        if !self.draining || self.pending_pos < self.pending.len() {
            return;
        }
        let played = self.out.shared.played_frames.load(Ordering::Relaxed);
        if played >= self.written_frames {
            self.draining = false;
            self.out.shared.paused.store(true, Ordering::Relaxed);
            self.out.set_running(false);
            self.set_state(PlayState::Ended, None);
            self.emit(PlayerEvent::Ended);
        }
    }

    /// Reports when another track begins to be heard. Runs on each wake while playing, so it costs one lock.
    fn notice_audible(&mut self) {
        let played = self.out.shared.played_frames.load(Ordering::Relaxed);
        let mut segments = lock(&self.shared.segments);
        let now = audible(&mut segments, played).map(|s| s.input.as_str());
        if now == self.last_audible.as_deref() || now.is_none() {
            return;
        }
        let input = now.expect("checked above").to_owned();
        drop(segments);
        self.last_audible = Some(input.clone());
        self.emit(PlayerEvent::Started { input });
    }

    fn emit(&self, event: PlayerEvent) {
        if let Some(listener) = lock(&self.shared.listener).as_ref() {
            listener(event);
        }
    }
}

//! The sound card side: a cpal output stream fed from a lock-free ring buffer.
//!
//! The audio callback never allocates or blocks. It takes the ring's consumer with `try_lock` (the engine holds the
//! lock only to empty the ring on a seek or a new track), applies the volume with a short ramp, and counts the
//! frames it plays so the engine can report the position.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use rtrb::{Consumer, Producer, RingBuffer};

use super::AudioError;

/// State shared between the engine thread, the audio callback and the UI. It outlives any one device stream:
/// when the output device changes, a new stream and ring are plugged into the same `OutputShared`.
pub struct OutputShared {
    /// The ring's read side. `None` until a device has been opened.
    pub consumer: Mutex<Option<Consumer<f32>>>,
    /// Frames the device has played since the ring was last emptied.
    pub played_frames: AtomicU64,
    /// Sample rate of the current device, in Hz.
    pub rate: AtomicU32,
    /// Bumped each time a device stream is opened. A replaced stream sees the change and stays silent.
    generation: AtomicU64,
    /// Linear gain as `f32` bits.
    gain: AtomicU32,
    pub paused: AtomicBool,
    /// Set by the engine while the ring is empty on purpose (just cleared, or the queue has ended), so running dry
    /// then isn't counted as an underrun.
    pub expect_gap: AtomicBool,
    /// Callbacks that found the ring empty while playing (heard as clicks or gaps).
    pub underruns: AtomicU64,
}

impl OutputShared {
    pub fn new() -> Self {
        OutputShared {
            consumer: Mutex::new(None),
            played_frames: AtomicU64::new(0),
            rate: AtomicU32::new(48_000),
            generation: AtomicU64::new(0),
            gain: AtomicU32::new(1.0f32.to_bits()),
            paused: AtomicBool::new(true),
            expect_gap: AtomicBool::new(true),
            underruns: AtomicU64::new(0),
        }
    }

    pub fn gain(&self) -> f32 {
        f32::from_bits(self.gain.load(Ordering::Relaxed))
    }

    pub fn set_gain(&self, gain: f32) {
        self.gain
            .store(gain.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }

    /// Empties the ring and restarts the played-frame count. Holds the consumer lock, so the callback plays
    /// silence for at most one buffer meanwhile.
    pub fn clear(&self) {
        let mut consumer = self.consumer.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(consumer) = consumer.as_mut() {
            let n = consumer.slots();
            if let Ok(chunk) = consumer.read_chunk(n) {
                chunk.commit_all();
            }
        }
        self.played_frames.store(0, Ordering::Relaxed);
    }
}

/// Called from cpal's error callback with the stream's generation and whether the device is gone for good.
///
/// `gone: false` means cpal says the stream "must be rebuilt", which it reports whenever the system's default
/// output changes. On Windows that is not true for a default-device stream: the system moves it to the new device
/// by itself and it keeps playing, while opening a new stream can fail for as long as the new device is the
/// default. So the engine only takes it as a hint and checks that audio is still flowing.
pub type OnDeviceLost = Arc<dyn Fn(u64, bool) + Send + Sync>;

pub struct Output {
    stream: cpal::Stream,
    pub rate: u32,
    pub channels: usize,
    pub shared: Arc<OutputShared>,
    /// This stream's generation; errors from older streams are ignored.
    pub generation: u64,
    running: bool,
}

impl Output {
    /// Opens the default output device with its default format, and plugs a new ring holding `buffer_secs` of
    /// audio into `shared`. The stream starts paused.
    ///
    /// The device is opened on a short-lived helper thread, with a time limit. On Windows, opening the default
    /// device waits for the system to finish an asynchronous activation, which can fail or hang while a device is
    /// being unplugged; a fresh thread (with its own COM setup) and a timeout keep the engine responsive.
    pub fn open(
        shared: &Arc<OutputShared>,
        buffer_secs: f32,
        on_lost: OnDeviceLost,
    ) -> Result<(Output, Producer<f32>), AudioError> {
        let generation = shared.generation.load(Ordering::Relaxed) + 1;
        let (tx, rx) = mpsc::channel();
        let helper_shared = Arc::clone(shared);
        std::thread::Builder::new()
            .name("audio-open".into())
            .spawn(move || {
                // If the engine gave up waiting, this send fails and the stream is dropped here.
                let _ = tx.send(open_stream(&helper_shared, generation, on_lost));
            })
            .map_err(|e| AudioError::Device(e.to_string()))?;
        let (stream, rate, channels) = rx
            .recv_timeout(OPEN_TIMEOUT)
            .map_err(|_| AudioError::Device("the sound device didn't respond".into()))??;

        let capacity = (rate as f32 * buffer_secs) as usize * channels;
        let (producer, consumer) = RingBuffer::<f32>::new(capacity);
        *shared.consumer.lock().unwrap_or_else(|e| e.into_inner()) = Some(consumer);
        shared.played_frames.store(0, Ordering::Relaxed);
        shared.rate.store(rate, Ordering::Relaxed);
        // From here on, only the new stream's callback reads the ring.
        shared.generation.store(generation, Ordering::Relaxed);
        Ok((
            Output {
                stream,
                rate,
                channels,
                shared: Arc::clone(shared),
                generation,
                running: false,
            },
            producer,
        ))
    }

    /// Starts or stops the device stream. A stopped stream costs no CPU (rule B1).
    /// Returns whether the device accepted it.
    pub fn set_running(&mut self, run: bool) -> bool {
        if run == self.running {
            return true;
        }
        let result = if run {
            self.stream.play()
        } else {
            self.stream.pause()
        };
        if result.is_ok() {
            self.running = run;
        }
        result.is_ok()
    }
}

/// Longest wait for the system to open a sound device.
const OPEN_TIMEOUT: Duration = Duration::from_secs(5);

/// Builds a paused stream on the default output device. Runs on the helper thread.
fn open_stream(
    shared: &Arc<OutputShared>,
    generation: u64,
    on_lost: OnDeviceLost,
) -> Result<(cpal::Stream, u32, usize), AudioError> {
    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or_else(|| AudioError::Device("no audio output device".into()))?;
    let config = device
        .default_output_config()
        .map_err(|e| AudioError::Device(e.to_string()))?;
    let format = config.sample_format();
    let config: cpal::StreamConfig = config.into();
    let rate = config.sample_rate;
    let channels = usize::from(config.channels);
    let stream = match format {
        SampleFormat::F32 => build::<f32>(&device, &config, channels, generation, shared, on_lost),
        SampleFormat::I16 => build::<i16>(&device, &config, channels, generation, shared, on_lost),
        SampleFormat::U16 => build::<u16>(&device, &config, channels, generation, shared, on_lost),
        SampleFormat::I32 => build::<i32>(&device, &config, channels, generation, shared, on_lost),
        SampleFormat::F64 => build::<f64>(&device, &config, channels, generation, shared, on_lost),
        other => {
            return Err(AudioError::Device(format!(
                "unsupported sample format {other}"
            )));
        }
    }?;
    // Paused: no callbacks (and no CPU) until something plays.
    let _ = stream.pause();
    Ok((stream, rate, channels))
}

fn build<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    channels: usize,
    generation: u64,
    shared: &Arc<OutputShared>,
    on_lost: OnDeviceLost,
) -> Result<cpal::Stream, AudioError>
where
    T: SizedSample + FromSample<f32>,
{
    let shared = Arc::clone(shared);
    let mut last_gain = shared.gain();
    let callback = move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
        let silence = T::from_sample(0.0f32);
        let mut filled = 0;
        if !shared.paused.load(Ordering::Relaxed)
            && shared.generation.load(Ordering::Relaxed) == generation
            && let Ok(mut guard) = shared.consumer.try_lock()
            && let Some(consumer) = guard.as_mut()
        {
            let want = (consumer.slots().min(data.len()) / channels) * channels;
            if let Ok(chunk) = consumer.read_chunk(want) {
                let target = shared.gain();
                let frames = want / channels;
                let step = if frames > 0 {
                    (target - last_gain) / frames as f32
                } else {
                    0.0
                };
                let (a, b) = chunk.as_slices();
                for (i, (dst, &s)) in data.iter_mut().zip(a.iter().chain(b)).enumerate() {
                    let g = last_gain + step * (i / channels) as f32;
                    *dst = T::from_sample(s * g);
                }
                chunk.commit_all();
                last_gain = target;
                filled = want;
                shared
                    .played_frames
                    .fetch_add(frames as u64, Ordering::Relaxed);
                if want < data.len() && !shared.expect_gap.load(Ordering::Relaxed) {
                    shared.underruns.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
        for s in &mut data[filled..] {
            *s = silence;
        }
    };
    let err_fn = move |err: cpal::Error| {
        use cpal::ErrorKind as K;
        match err.kind() {
            K::DeviceNotAvailable => on_lost(generation, true),
            K::StreamInvalidated => on_lost(generation, false),
            // Rerouted by the backend itself, or a passing glitch: nothing to rebuild.
            _ => eprintln!("audio output: {err}"),
        }
    };
    device
        .build_output_stream(*config, callback, err_fn, None)
        .map_err(|e| AudioError::Device(e.to_string()))
}

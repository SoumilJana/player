//! Channel mapping and sample-rate conversion between decoded tracks and the output device.
//!
//! The pipeline is: decoded (any channels) → stereo → resampled to the device rate → device channel layout.

use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{Fft, FixedSync, Indexing, Resampler};

/// Appends interleaved `input` with `channels` channels to `out` as interleaved stereo.
/// Mono is copied to both sides; with more than two channels the front left and right are kept.
pub fn to_stereo(input: &[f32], channels: usize, out: &mut Vec<f32>) {
    match channels {
        0 => {}
        1 => out.extend(input.iter().flat_map(|&s| [s, s])),
        2 => out.extend_from_slice(input),
        n => out.extend(input.chunks_exact(n).flat_map(|f| [f[0], f[1]])),
    }
}

/// Appends interleaved stereo `input` to `out` in the device's channel layout. A mono device gets the average;
/// channels beyond the first two stay silent.
pub fn to_device(input: &[f32], channels: usize, out: &mut Vec<f32>) {
    match channels {
        0 => {}
        1 => out.extend(input.as_chunks::<2>().0.iter().map(|f| 0.5 * (f[0] + f[1]))),
        2 => out.extend_from_slice(input),
        n => {
            for f in input.as_chunks::<2>().0 {
                out.extend_from_slice(f);
                out.extend(std::iter::repeat_n(0.0, n - 2));
            }
        }
    }
}

const CHUNK: usize = 1024;

/// Stereo resampler from one track rate to the device rate. When the rates match it passes audio through.
///
/// It keeps running across tracks of the same rate, so the join between two gapless tracks stays seamless.
pub struct StereoResampler {
    pub in_rate: u32,
    pub out_rate: u32,
    inner: Option<Fft<f32>>,
    pending: Vec<f32>,
    out_buf: Vec<f32>,
    /// Output frames still to drop: the resampler's own delay at the start.
    drop_frames: usize,
    frames_in: u64,
    frames_out: u64,
}

impl StereoResampler {
    pub fn new(in_rate: u32, out_rate: u32) -> Self {
        let inner = (in_rate != out_rate).then(|| {
            Fft::<f32>::new(
                in_rate as usize,
                out_rate as usize,
                CHUNK,
                2,
                FixedSync::Input,
            )
            .expect("valid resampler settings")
        });
        let drop_frames = inner.as_ref().map_or(0, |r| r.output_delay());
        let out_cap = inner.as_ref().map_or(0, |r| r.output_frames_max() * 2);
        StereoResampler {
            in_rate,
            out_rate,
            inner,
            pending: Vec::with_capacity(CHUNK * 2),
            out_buf: vec![0.0; out_cap],
            drop_frames,
            frames_in: 0,
            frames_out: 0,
        }
    }

    /// Clears all state, as after a seek.
    pub fn reset(&mut self) {
        *self = Self::new(self.in_rate, self.out_rate);
    }

    /// Resamples interleaved stereo `input` and appends the result to `out`.
    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        if self.inner.is_none() {
            out.extend_from_slice(input);
            return;
        }
        self.frames_in += (input.len() / 2) as u64;
        self.pending.extend_from_slice(input);
        while self.pending.len() >= CHUNK * 2 {
            self.run_chunk(None, out);
        }
    }

    /// Pushes out everything still held inside (the last partial chunk and the filter's tail), so the output length
    /// matches the input length times the rate ratio. Call it at the end of the last track of a given rate.
    pub fn flush(&mut self, out: &mut Vec<f32>) {
        let Some(inner) = self.inner.as_ref() else {
            return;
        };
        let expected = (self.frames_in as f64 * inner.resample_ratio()).round() as u64;
        let partial = self.pending.len() / 2;
        self.pending.resize(CHUNK * 2, 0.0);
        self.run_chunk(Some(partial), out);
        while self.frames_out < expected {
            self.pending.resize(CHUNK * 2, 0.0);
            self.run_chunk(Some(0), out);
        }
        let extra = (self.frames_out - expected) as usize;
        out.truncate(out.len() - extra * 2);
        self.frames_out = expected;
        self.reset();
    }

    fn run_chunk(&mut self, partial: Option<usize>, out: &mut Vec<f32>) {
        let inner = self.inner.as_mut().expect("only called when resampling");
        let in_frames = self.pending.len().min(CHUNK * 2) / 2;
        let input = InterleavedSlice::new(&self.pending[..in_frames * 2], 2, in_frames)
            .expect("sizes match");
        let out_frames = self.out_buf.len() / 2;
        let mut output =
            InterleavedSlice::new_mut(&mut self.out_buf, 2, out_frames).expect("sizes match");
        let indexing = Indexing {
            partial_len: partial,
            ..Indexing::new()
        };
        let (used, made) = inner
            .process_into_buffer(&input, &mut output, Some(&indexing))
            .expect("buffers are sized from the resampler");
        self.pending.drain(..used.min(in_frames) * 2);
        let skip = self.drop_frames.min(made);
        self.drop_frames -= skip;
        out.extend_from_slice(&self.out_buf[skip * 2..made * 2]);
        self.frames_out += (made - skip) as u64;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mono_and_surround_become_stereo() {
        let mut out = Vec::new();
        to_stereo(&[0.1, 0.2], 1, &mut out);
        assert_eq!(out, [0.1, 0.1, 0.2, 0.2]);
        out.clear();
        to_stereo(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0], 3, &mut out);
        assert_eq!(out, [1.0, 2.0, 4.0, 5.0]);
    }

    #[test]
    fn stereo_fits_device_layouts() {
        let mut out = Vec::new();
        to_device(&[0.2, 0.4], 1, &mut out);
        assert!((out[0] - 0.3).abs() < 1e-6);
        out.clear();
        to_device(&[0.2, 0.4], 4, &mut out);
        assert_eq!(out, [0.2, 0.4, 0.0, 0.0]);
    }

    #[test]
    fn resampled_length_matches_rate_ratio() {
        let mut r = StereoResampler::new(44_100, 48_000);
        let input = vec![0.25f32; 44_100 * 2 + 2 * 77]; // 1 s plus an odd tail
        let mut out = Vec::new();
        for chunk in input.chunks(2 * 500) {
            r.process(chunk, &mut out);
        }
        r.flush(&mut out);
        let expected = ((44_100 + 77) as f64 * 48_000.0 / 44_100.0).round() as usize;
        assert_eq!(out.len() / 2, expected);
        // A constant signal stays constant once the filter has settled.
        let mid = out[out.len() / 2];
        assert!((mid - 0.25).abs() < 0.01, "got {mid}");
    }

    #[test]
    fn same_rate_passes_through() {
        let mut r = StereoResampler::new(48_000, 48_000);
        let mut out = Vec::new();
        r.process(&[0.5, -0.5], &mut out);
        r.flush(&mut out);
        assert_eq!(out, [0.5, -0.5]);
    }
}

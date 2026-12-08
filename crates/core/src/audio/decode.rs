//! Decoding one track with Symphonia into interleaved stereo `f32` at the track's own sample rate.

use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::{Time, TimeBase, Timestamp};

use super::{AudioError, mix, source};

pub struct TrackDecoder {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track_id: u32,
    time_base: Option<TimeBase>,
    /// Sample rate of the decoded audio, in Hz.
    pub sample_rate: u32,
    /// Length of the track in seconds, when the container says.
    pub duration_secs: Option<f64>,
    /// Frames still to drop after an accurate seek, so playback starts exactly where asked.
    skip_frames: usize,
    scratch: Vec<f32>,
}

impl TrackDecoder {
    /// Opens a file path or a direct URL.
    pub fn open(input: &str) -> Result<Self, AudioError> {
        let (src, hint) = source::open(input)?;
        Self::from_source(src, &hint)
    }

    pub fn from_source(src: Box<dyn MediaSource>, hint: &Hint) -> Result<Self, AudioError> {
        let mss = MediaSourceStream::new(src, Default::default());
        let format = symphonia::default::get_probe()
            .probe(
                hint,
                mss,
                FormatOptions::default(),
                MetadataOptions::default(),
            )
            .map_err(|e| AudioError::Unsupported(e.to_string()))?;
        let track = format
            .default_track(TrackType::Audio)
            .ok_or_else(|| AudioError::Unsupported("no audio track".into()))?;
        let params = track
            .codec_params
            .as_ref()
            .and_then(|p| p.audio())
            .ok_or_else(|| AudioError::Unsupported("unknown audio codec".into()))?;
        let sample_rate = params
            .sample_rate
            .ok_or_else(|| AudioError::Unsupported("unknown sample rate".into()))?;
        // Gapless on (Symphonia's default): MP3 and Vorbis decoders trim encoder delay and padding.
        let decoder = symphonia::default::get_codecs()
            .make_audio_decoder(params, &AudioDecoderOptions::default())
            .map_err(|e| AudioError::Unsupported(e.to_string()))?;
        let time_base = track.time_base;
        let duration_secs = match (time_base, track.duration) {
            (Some(tb), Some(d)) => tb.calc_duration(d).map(|t| t.as_secs_f64()),
            _ => track.num_frames.map(|n| n as f64 / f64::from(sample_rate)),
        };
        let track_id = track.id;
        Ok(TrackDecoder {
            format,
            decoder,
            track_id,
            time_base,
            sample_rate,
            duration_secs,
            skip_frames: 0,
            scratch: Vec::new(),
        })
    }

    /// Decodes the next packet and appends it to `out` as interleaved stereo. Returns `false` at the end of the
    /// track. Damaged packets are skipped, as players usually do.
    pub fn next_stereo(&mut self, out: &mut Vec<f32>) -> Result<bool, AudioError> {
        loop {
            let packet = match self.format.next_packet() {
                Ok(Some(p)) => p,
                Ok(None) => return Ok(false),
                Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                    return Ok(false);
                }
                Err(SymError::ResetRequired) => {
                    self.decoder.reset();
                    continue;
                }
                Err(e) => return Err(AudioError::Decode(e.to_string())),
            };
            if packet.track_id != self.track_id {
                continue;
            }
            let buf = match self.decoder.decode(&packet) {
                Ok(buf) => buf,
                Err(SymError::DecodeError(_)) => continue,
                Err(e) => return Err(AudioError::Decode(e.to_string())),
            };
            if buf.frames() == 0 {
                continue;
            }
            let channels = buf.spec().channels().count();
            self.scratch.resize(buf.samples_interleaved(), 0.0);
            buf.copy_to_slice_interleaved(&mut self.scratch);

            let skip = self.skip_frames.min(buf.frames());
            self.skip_frames -= skip;
            let start = out.len();
            mix::to_stereo(&self.scratch[skip * channels..], channels, out);
            if out.len() > start {
                return Ok(true);
            }
        }
    }

    /// Seeks to `secs` (clamped to the track) and returns where playback will resume.
    pub fn seek(&mut self, secs: f64) -> Result<f64, AudioError> {
        let secs = secs.max(0.0);
        let time =
            Time::try_from_secs_f64(secs).ok_or_else(|| AudioError::Seek("bad time".into()))?;
        let seeked = self
            .format
            .seek(
                SeekMode::Accurate,
                SeekTo::Time {
                    time,
                    track_id: Some(self.track_id),
                },
            )
            .map_err(|e| AudioError::Seek(e.to_string()))?;
        self.decoder.reset();
        let (required, actual) = (seeked.required_ts, seeked.actual_ts);
        self.skip_frames = 0;
        if let Some(tb) = self.time_base {
            let to_secs = |ts: Timestamp| tb.calc_time(ts).map(|t| t.as_secs_f64()).unwrap_or(0.0);
            let gap = (to_secs(required) - to_secs(actual)).max(0.0);
            self.skip_frames = (gap * f64::from(self.sample_rate)).round() as usize;
            return Ok(to_secs(required));
        }
        Ok(secs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::test_util::write_sine_wav;

    #[test]
    fn decodes_whole_wav_as_stereo() {
        let path = write_sine_wav("decode_whole", 44_100, 1, 44_100);
        let mut dec = TrackDecoder::open(path.to_str().unwrap()).unwrap();
        assert_eq!(dec.sample_rate, 44_100);
        assert!((dec.duration_secs.unwrap() - 1.0).abs() < 0.01);
        let mut out = Vec::new();
        while dec.next_stereo(&mut out).unwrap() {}
        assert_eq!(out.len(), 44_100 * 2, "1 s of mono becomes 1 s of stereo");
    }

    #[test]
    fn seek_is_sample_accurate() {
        let path = write_sine_wav("decode_seek", 48_000, 2, 48_000 * 2);
        let mut dec = TrackDecoder::open(path.to_str().unwrap()).unwrap();
        let at = dec.seek(1.5).unwrap();
        assert!((at - 1.5).abs() < 0.001);
        let mut out = Vec::new();
        while dec.next_stereo(&mut out).unwrap() {}
        assert_eq!(
            out.len() / 2,
            24_000,
            "half a second is left after seeking to 1.5 s of 2 s"
        );
    }
}

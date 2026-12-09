//! Decoding one track with Symphonia into interleaved stereo `f32` at the track's own sample rate.

use std::sync::LazyLock;

use std::io::{Read, SeekFrom};

use symphonia::core::codecs::audio::well_known::CODEC_ID_AAC;
use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::codecs::registry::CodecRegistry;
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::{Time, TimeBase, Timestamp};

use super::{AudioError, mix, mp4edit, source};

/// Symphonia's codecs plus Opus through libopus (Symphonia 0.6 has no Opus decoder of its own). YouTube's best
/// audio streams are Opus in WebM.
static CODECS: LazyLock<CodecRegistry> = LazyLock::new(|| {
    let mut registry = CodecRegistry::new();
    symphonia::default::register_enabled_codecs(&mut registry);
    registry.register_audio_decoder::<symphonia_adapter_libopus::OpusDecoder>();
    registry
});

pub struct TrackDecoder {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track_id: u32,
    time_base: Option<TimeBase>,
    /// Sample rate of the decoded audio, in Hz.
    pub sample_rate: u32,
    /// Length of the track in seconds, when the container says.
    pub duration_secs: Option<f64>,
    /// Frames still to drop: AAC priming at the start, or the lead-in after an accurate seek, so playback starts
    /// exactly where asked.
    skip_frames: usize,
    /// AAC priming, which the container's timestamps include (from the MP4 edit list).
    delay_secs: f64,
    /// Where the music ends, in frames, when the edit list says (the rest is padding).
    end_frame: Option<u64>,
    /// The frame `next_stereo` hands out next, counted without priming.
    next_frame: u64,
    scratch: Vec<f32>,
}

impl TrackDecoder {
    /// Opens a file path or a direct URL.
    pub fn open(input: &str) -> Result<Self, AudioError> {
        let (src, hint) = source::open(input)?;
        Self::from_source(src, &hint)
    }

    pub fn from_source(mut src: Box<dyn MediaSource>, hint: &Hint) -> Result<Self, AudioError> {
        let edit = if src.is_seekable() {
            peek_mp4_edit(&mut *src)?
        } else {
            None
        };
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
        let decoder = CODECS
            .make_audio_decoder(params, &AudioDecoderOptions::default())
            .map_err(|e| AudioError::Unsupported(e.to_string()))?;
        let time_base = track.time_base;
        // Only AAC is trimmed: it's what the edit lists of music files are written for.
        let edit = edit.filter(|_| params.codec == CODEC_ID_AAC);
        let duration_secs = match (time_base, track.duration) {
            (Some(tb), Some(d)) => tb.calc_duration(d).map(|t| t.as_secs_f64()),
            _ => track.num_frames.map(|n| n as f64 / f64::from(sample_rate)),
        };
        let duration_secs = edit.and_then(|e| e.duration_secs).or(duration_secs);
        let delay_secs = edit.map_or(0.0, |e| e.delay_secs);
        let to_frames = |secs: f64| (secs * f64::from(sample_rate)).round() as u64;
        let track_id = track.id;
        Ok(TrackDecoder {
            format,
            decoder,
            track_id,
            time_base,
            sample_rate,
            duration_secs,
            skip_frames: to_frames(delay_secs) as usize,
            delay_secs,
            end_frame: edit.and_then(|e| e.duration_secs).map(to_frames),
            next_frame: 0,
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
            let mut take = buf.frames() - skip;
            if let Some(end) = self.end_frame {
                let left = end.saturating_sub(self.next_frame);
                if left == 0 {
                    return Ok(false); // Only end padding is left.
                }
                take = take.min(usize::try_from(left).unwrap_or(usize::MAX));
            }
            self.next_frame += take as u64;
            let start = out.len();
            mix::to_stereo(
                &self.scratch[skip * channels..(skip + take) * channels],
                channels,
                out,
            );
            if out.len() > start {
                return Ok(true);
            }
        }
    }

    /// Seeks to `secs` (clamped to the track) and returns where playback will resume.
    pub fn seek(&mut self, secs: f64) -> Result<f64, AudioError> {
        let secs = secs.max(0.0);
        // The container's clock includes the priming.
        let time = Time::try_from_secs_f64(secs + self.delay_secs)
            .ok_or_else(|| AudioError::Seek("bad time".into()))?;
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
        let rate = f64::from(self.sample_rate);
        let mut at = secs;
        if let Some(tb) = self.time_base {
            let to_secs = |ts: Timestamp| tb.calc_time(ts).map(|t| t.as_secs_f64()).unwrap_or(0.0);
            // Dropping up to where was asked also drops any priming that is still in front.
            let gap = (to_secs(required) - to_secs(actual)).max(0.0);
            self.skip_frames = (gap * rate).round() as usize;
            at = (to_secs(required) - self.delay_secs).max(0.0);
        }
        self.next_frame = (at * rate).round() as u64;
        Ok(at)
    }
}

/// Reads an MP4 file's edit list from its first bytes, then rewinds. `None` for other files, and for MP4 files whose
/// `moov` box isn't near the start.
fn peek_mp4_edit(src: &mut dyn MediaSource) -> Result<Option<mp4edit::Edit>, AudioError> {
    /// YouTube's AAC headers are about 1 KB; a music file's `moov` with its tables can be far larger.
    const PEEK: u64 = 256 * 1024;
    let mut head = Vec::new();
    let read = Read::take(&mut *src, 8).read_to_end(&mut head);
    let mut edit = None;
    if read.is_ok() && head.get(4..8) == Some(b"ftyp") {
        let _ = Read::take(&mut *src, PEEK - 8).read_to_end(&mut head);
        edit = mp4edit::find(&head);
    }
    src.seek(SeekFrom::Start(0))
        .map_err(|e| AudioError::Open(e.to_string()))?;
    Ok(edit)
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

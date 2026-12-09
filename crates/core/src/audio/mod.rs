//! Audio: decode (Symphonia) → stereo → resample (rubato) → device layout → ring buffer → sound card (cpal).

pub mod decode;
mod engine;
pub mod mix;
mod mp4edit;
mod output;
pub mod source;

pub use engine::{Listener, PlayState, Player, PlayerEvent, Status};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AudioError {
    /// The file or URL couldn't be opened.
    Open(String),
    /// The format or codec isn't supported.
    Unsupported(String),
    Decode(String),
    Seek(String),
    /// No usable sound output.
    Device(String),
}

impl std::fmt::Display for AudioError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AudioError::Open(m) => write!(f, "can't open: {m}"),
            AudioError::Unsupported(m) => write!(f, "unsupported: {m}"),
            AudioError::Decode(m) => write!(f, "decode error: {m}"),
            AudioError::Seek(m) => write!(f, "seek error: {m}"),
            AudioError::Device(m) => write!(f, "audio device: {m}"),
        }
    }
}

impl std::error::Error for AudioError {}

/// A short name for a path or URL, for display.
pub fn display_name(input: &str) -> &str {
    let input = source::clean_input(input);
    let path = input.split(['?', '#']).next().unwrap_or(input);
    path.trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or(input)
}

#[cfg(test)]
pub(crate) mod test_util {
    use std::io::Write;
    use std::path::PathBuf;

    /// Writes a 16-bit PCM WAV of a 440 Hz sine to the temp folder and returns its path.
    pub fn write_sine_wav(name: &str, rate: u32, channels: u16, frames: u32) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("player-test-{}-{name}.wav", std::process::id()));
        let data_len = frames * u32::from(channels) * 2;
        let mut bytes = Vec::with_capacity(44 + data_len as usize);
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes()); // PCM
        bytes.extend_from_slice(&channels.to_le_bytes());
        bytes.extend_from_slice(&rate.to_le_bytes());
        bytes.extend_from_slice(&(rate * u32::from(channels) * 2).to_le_bytes());
        bytes.extend_from_slice(&(channels * 2).to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&data_len.to_le_bytes());
        for i in 0..frames {
            let s = (f64::from(i) * 440.0 * std::f64::consts::TAU / f64::from(rate)).sin();
            let v = (s * 0.3 * f64::from(i16::MAX)) as i16;
            for _ in 0..channels {
                bytes.extend_from_slice(&v.to_le_bytes());
            }
        }
        std::fs::File::create(&path)
            .and_then(|mut f| f.write_all(&bytes))
            .expect("write test wav");
        path
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn display_names() {
        assert_eq!(super::display_name("C:\\Music\\song.flac"), "song.flac");
        assert_eq!(super::display_name("https://x.org/a/b.mp3?sig=1"), "b.mp3");
    }
}

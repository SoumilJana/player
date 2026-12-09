//! The edit list of an MP4 file: how many priming frames to drop at the start of an AAC track, and its real length.
//!
//! AAC encoders put silent "priming" frames in front of the music, and pad the end to a whole frame. MP4 files say
//! how much in the edit list (`moov/trak/edts/elst`): YouTube's AAC streams, for example, start 1600 frames
//! (36 ms) late. Symphonia 0.6 reads the box but doesn't apply it, so the decoder does (see `decode.rs`).

/// What the edit list says, in seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edit {
    /// Priming to drop from the start.
    pub delay_secs: f64,
    /// The length of the music without priming and padding.
    pub duration_secs: Option<f64>,
}

/// Finds the first audio-looking track's edit in the start of an MP4 file (`head` holds its first bytes). `None` if
/// there is no plain edit (no `moov` near the start, no `elst`, or an edit list of more than one entry).
pub fn find(head: &[u8]) -> Option<Edit> {
    let moov = children(head).find(|(kind, _)| kind == b"moov")?.1;
    let movie_scale = children(moov)
        .find(|(kind, _)| kind == b"mvhd")
        .and_then(|(_, b)| timescale(b))?;
    for (_, trak) in children(moov).filter(|(kind, _)| kind == b"trak") {
        let Some(elst) = children(trak)
            .find(|(kind, _)| kind == b"edts")
            .and_then(|(_, edts)| children(edts).find(|(kind, _)| kind == b"elst"))
            .map(|(_, b)| b)
        else {
            continue;
        };
        let media_scale = children(trak)
            .find(|(kind, _)| kind == b"mdia")
            .and_then(|(_, mdia)| children(mdia).find(|(kind, _)| kind == b"mdhd"))
            .and_then(|(_, b)| timescale(b))?;
        let (duration, media_time) = single_entry(elst)?;
        if media_time < 0 {
            return None; // An empty edit (a pause before the track), not priming.
        }
        return Some(Edit {
            delay_secs: media_time as f64 / f64::from(media_scale),
            duration_secs: (duration > 0).then(|| duration as f64 / f64::from(movie_scale)),
        });
    }
    None
}

/// The boxes directly inside `data`, as (type, contents).
fn children(data: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
    let mut at = 0usize;
    std::iter::from_fn(move || {
        let header = data.get(at..at + 8)?;
        let mut size = u32::from_be_bytes(header[..4].try_into().ok()?) as usize;
        let kind: [u8; 4] = header[4..8].try_into().ok()?;
        let mut body = at + 8;
        if size == 1 {
            size = usize::try_from(u64::from_be_bytes(
                data.get(at + 8..at + 16)?.try_into().ok()?,
            ))
            .ok()?;
            body = at + 16;
        } else if size == 0 {
            size = data.len() - at;
        }
        // A box that runs past what was read is cut short: its start may still be usable.
        let end = at.checked_add(size)?.min(data.len());
        if size < body - at {
            return None;
        }
        let contents = data.get(body..end)?;
        at += size;
        Some((kind, contents))
    })
}

/// The timescale of an `mvhd` or `mdhd` box.
fn timescale(b: &[u8]) -> Option<u32> {
    let at = if *b.first()? == 1 {
        4 + 8 + 8
    } else {
        4 + 4 + 4
    };
    let scale = u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?);
    (scale > 0).then_some(scale)
}

/// (segment duration, media time) of an edit list with exactly one entry.
fn single_entry(b: &[u8]) -> Option<(u64, i64)> {
    let version = *b.first()?;
    let count = u32::from_be_bytes(b.get(4..8)?.try_into().ok()?);
    if count != 1 {
        return None;
    }
    if version == 1 {
        let duration = u64::from_be_bytes(b.get(8..16)?.try_into().ok()?);
        let media_time = i64::from_be_bytes(b.get(16..24)?.try_into().ok()?);
        Some((duration, media_time))
    } else {
        let duration = u32::from_be_bytes(b.get(8..12)?.try_into().ok()?);
        let media_time = i32::from_be_bytes(b.get(12..16)?.try_into().ok()?);
        Some((u64::from(duration), i64::from(media_time)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boxed(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut v = ((body.len() + 8) as u32).to_be_bytes().to_vec();
        v.extend_from_slice(kind);
        v.extend_from_slice(body);
        v
    }

    fn header_v0(scale: u32) -> Vec<u8> {
        let mut b = vec![0u8; 12];
        b.extend_from_slice(&scale.to_be_bytes());
        b.extend_from_slice(&[0; 8]);
        b
    }

    /// The shape of a YouTube AAC stream's header: 1600 frames of priming at 44.1 kHz.
    fn youtube_like() -> Vec<u8> {
        let mut elst = vec![0, 0, 0, 0];
        elst.extend_from_slice(&1u32.to_be_bytes());
        elst.extend_from_slice(&16_300_536u32.to_be_bytes());
        elst.extend_from_slice(&1600i32.to_be_bytes());
        elst.extend_from_slice(&[0, 1, 0, 0]);
        let trak = [
            boxed(b"tkhd", &[0; 20]),
            boxed(b"edts", &boxed(b"elst", &elst)),
            boxed(b"mdia", &boxed(b"mdhd", &header_v0(44_100))),
        ]
        .concat();
        let moov = [boxed(b"mvhd", &header_v0(44_100)), boxed(b"trak", &trak)].concat();
        [
            boxed(b"ftyp", b"dash0000"),
            boxed(b"moov", &moov),
            boxed(b"sidx", &[0; 30]),
        ]
        .concat()
    }

    #[test]
    fn reads_youtube_priming() {
        let edit = find(&youtube_like()).unwrap();
        assert!((edit.delay_secs - 1600.0 / 44_100.0).abs() < 1e-9);
        assert!((edit.duration_secs.unwrap() - 369.626).abs() < 0.001);
    }

    #[test]
    fn no_edit_without_moov() {
        assert_eq!(find(&boxed(b"ftyp", b"isom0000")), None);
        assert_eq!(find(b"not an mp4 at all"), None);
    }
}

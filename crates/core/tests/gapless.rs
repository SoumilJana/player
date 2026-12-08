//! Gapless decoding: one continuous 441 Hz tone, cut into two 1-second MP3s by LAME (which records the encoder
//! delay and padding). Decoded back to back, they must give back exactly 2 s with no jump at the join.

use player_core::audio::decode::TrackDecoder;

fn decode_all(name: &str) -> Vec<f32> {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    let mut dec = TrackDecoder::open(&path).expect("fixture opens");
    let mut out = Vec::new();
    while dec.next_stereo(&mut out).expect("fixture decodes") {}
    out
}

#[test]
fn two_mp3_halves_join_without_a_gap() {
    let a = decode_all("gapless-1.mp3");
    let b = decode_all("gapless-2.mp3");
    assert_eq!(a.len() / 2, 44_100, "first half keeps exactly 1 s");
    assert_eq!(b.len() / 2, 44_100, "second half keeps exactly 1 s");

    // Left channel across the join. A 441 Hz tone at this level moves at most ~0.008 per sample;
    // a gap or an overlap would show as a much bigger jump.
    let left: Vec<f32> = a.iter().chain(&b).step_by(2).copied().collect();
    let join = 44_100;
    let jump = (left[join] - left[join - 1]).abs();
    assert!(jump < 0.03, "jump at the join is {jump}");
}

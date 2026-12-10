//! How songs from other apps are named and compared: a port of Prism's `ImportKeys.kt` and `SearchRank.norm`.
//!
//! A title's core (without the brackets and tails that don't name the recording), its main artist, and the words that
//! name a different recording (live, acoustic, remix…). No regex crate: the few patterns are walked by hand.

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

/// Lower case, no accents or punctuation, "&" read as "and", single spaces. "AC/DC" is "acdc".
pub fn norm(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut space = false;
    for c in s.to_lowercase().nfd() {
        if c == ' ' {
            space = true;
        } else if c == '&' {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str("and");
            space = true;
        } else if c.is_alphanumeric() && !is_combining_mark(c) {
            if space && !out.is_empty() {
                out.push(' ');
            }
            space = false;
            out.push(c);
        }
        // Anything else goes, without leaving a gap; that includes every combining mark.
    }
    out
}

/// A bracketed group: where it starts (its leading spaces included), where it ends (after the closing bracket), and
/// what's inside. Like Prism's `\s*[(\[][^)\]]*[)\]]`: the first closing bracket of either kind ends it.
fn groups(s: &str) -> Vec<(usize, usize, &str)> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(rel) = s[from..].find(['(', '[']) {
        let open = from + rel;
        let Some(close_rel) = s[open + 1..].find([')', ']']) else {
            break;
        };
        let close = open + 1 + close_rel;
        let start = s[..open].trim_end().len();
        out.push((start.max(from), close + 1, &s[open + 1..close]));
        from = close + 1;
    }
    out
}

/// Whether a bracket's text names who else is on the song ("feat. X", "ft X", "with X").
fn is_feat(inside: &str) -> bool {
    let l = inside.to_lowercase();
    ["featuring", "feat", "ft", "with"].iter().any(|w| {
        l.strip_prefix(w).is_some_and(|rest| {
            let rest = rest.strip_prefix('.').unwrap_or(rest);
            rest.starts_with(char::is_whitespace)
        })
    })
}

/// `s` without the bracketed groups `keep` turns down.
fn without_groups(s: &str, drop: impl Fn(&str) -> bool) -> String {
    let mut out = String::with_capacity(s.len());
    let mut at = 0;
    for (start, end, inside) in groups(s) {
        if drop(inside) {
            out.push_str(&s[at..start]);
            at = end;
        }
    }
    out.push_str(&s[at..]);
    out
}

/// Where a " - tail" starts (its leading spaces included): spaces, a dash (- – —), spaces.
fn tail_start(s: &str) -> Option<usize> {
    let chars: Vec<(usize, char)> = s.char_indices().collect();
    for (i, &(_, c)) in chars.iter().enumerate() {
        if matches!(c, '-' | '–' | '—')
            && i > 0
            && chars[i - 1].1.is_whitespace()
            && chars.get(i + 1).is_some_and(|n| n.1.is_whitespace())
        {
            let mut j = i - 1;
            while j > 0 && chars[j - 1].1.is_whitespace() {
                j -= 1;
            }
            return Some(chars[j].0);
        }
    }
    None
}

/// `s` without its "(feat. X)" groups.
pub fn without_feat(s: &str) -> String {
    without_groups(s, is_feat)
}

/// "A feat. B" / "A ft. B" / "A; B": the artists named. A comma, "&" and "x" stay inside a name (Earth, Wind & Fire).
pub fn artists(credit: &str) -> Vec<String> {
    let mut parts = Vec::new();
    for piece in credit.split(';') {
        let words: Vec<&str> = piece.split_whitespace().collect();
        let mut current: Vec<&str> = Vec::new();
        for w in words {
            let l = w.to_lowercase();
            if matches!(l.as_str(), "feat" | "feat." | "ft" | "ft." | "featuring")
                && !current.is_empty()
            {
                parts.push(current.join(" "));
                current.clear();
            } else {
                current.push(w);
            }
        }
        if !current.is_empty() {
            parts.push(current.join(" "));
        }
    }
    parts.retain(|p| !p.is_empty());
    parts
}

/// The main artist of a credit. A YouTube channel "Artist - Topic" is the artist.
pub fn main_artist(credit: &str) -> String {
    let c = credit.strip_suffix(" - Topic").unwrap_or(credit);
    artists(c)
        .into_iter()
        .next()
        .unwrap_or_else(|| credit.trim().to_owned())
}

/// "Song (feat. X) - Remastered 2011" → "song".
pub fn core(title: &str) -> String {
    let t = without_groups(&without_feat(title), |_| true);
    let t = match tail_start(&t) {
        Some(i) => &t[..i],
        None => &t[..],
    };
    let n = norm(t);
    if n.is_empty() { norm(title) } else { n }
}

/// One key per song: its core title and main artist.
pub fn song_key(title: &str, artist: &str) -> String {
    format!("{}|{}", core(title), norm(&main_artist(artist)))
}

/// The version words and what spells them, in Prism's order. Not "mix" alone: "Original Mix" is the song.
const MARKS: &[(&str, &[&str])] = &[
    (
        "live",
        &[
            "live",
            "en vivo",
            "ao vivo",
            "en directo",
            "live at",
            "concert",
        ],
    ),
    (
        "acoustic",
        &["acoustic", "acustico", "acoustique", "stripped"],
    ),
    (
        "remaster",
        &["remaster", "remastered", "remasterizado", "remasterise"],
    ),
    ("demo", &["demo"]),
    ("remix", &["remix", "rmx", "vip mix", "rework", "flip"]),
    ("edit", &["edit", "radio edit"]),
    ("extended", &["extended", "club mix"]),
    ("instrumental", &["instrumental"]),
    ("unplugged", &["unplugged"]),
    ("acapella", &["acapella", "a cappella"]),
    ("orchestral", &["orchestral", "symphonic"]),
    (
        "rerecorded",
        &["taylors version", "rerecorded", "re recorded"],
    ),
    ("sped up", &["sped up", "speed up", "nightcore"]),
    ("slowed", &["slowed", "reverb"]),
    ("karaoke", &["karaoke", "made famous"]),
    ("cover", &["cover"]),
    ("tribute", &["tribute"]),
    ("8d", &["8d"]),
    ("mono", &["mono"]),
    ("clean", &["clean"]),
];

/// Version marks that are never the song itself: a candidate with one the track hasn't is a knock-off.
pub const KNOCKOFFS: &[&str] = &[
    "karaoke",
    "cover",
    "instrumental",
    "sped up",
    "slowed",
    "tribute",
    "8d",
];

/// The words that make a recording another version, from the brackets and the tail only (a song called "Live
/// Forever" isn't live).
pub fn version_marks(title: &str) -> Vec<&'static str> {
    let nf = without_feat(title);
    let mut extra: Vec<&str> = groups(&nf).into_iter().map(|(s, e, _)| &nf[s..e]).collect();
    let tail = tail_start(title).map(|i| &title[i..]);
    extra.extend(tail);
    let t = format!(" {} ", norm(&extra.join(" ")));
    if t.trim().is_empty() {
        return Vec::new();
    }
    MARKS
        .iter()
        .filter(|(_, words)| words.iter().any(|w| t.contains(&format!(" {w} "))))
        .map(|(k, _)| *k)
        .collect()
}

/// The texts of a title's bracketed groups.
pub fn bracket_texts(title: &str) -> Vec<String> {
    groups(title)
        .into_iter()
        .map(|(_, _, inside)| inside.to_owned())
        .collect()
}

/// The bracketed groups and the tail of a title, as written.
pub fn notes_and_tail(title: &str) -> String {
    let mut parts: Vec<&str> = groups(title)
        .into_iter()
        .map(|(s, e, _)| &title[s..e])
        .collect();
    parts.extend(tail_start(title).map(|i| &title[i..]));
    parts.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn norm_drops_accents_and_punctuation() {
        assert_eq!(norm("Beyoncé"), "beyonce");
        assert_eq!(norm("AC/DC"), "acdc");
        assert_eq!(norm("Simon & Garfunkel"), "simon and garfunkel");
        assert_eq!(norm("  Mr.   Brightside "), "mr brightside");
        assert_eq!(norm("米津玄師"), "米津玄師");
    }

    #[test]
    fn core_titles_and_marks() {
        assert_eq!(
            core("Get Lucky (feat. Pharrell Williams & Nile Rodgers)"),
            "get lucky"
        );
        assert_eq!(
            core("Bohemian Rhapsody - Remastered 2011"),
            "bohemian rhapsody"
        );
        assert_eq!(core("1989 (Taylor's Version)"), "1989");
        assert_eq!(core("(Untitled)"), "untitled");
        assert_eq!(
            version_marks("Hotel California - Live On MTV, 1994"),
            ["live"]
        );
        assert_eq!(version_marks("Blinding Lights (Sped Up)"), ["sped up"]);
        assert!(version_marks("Live Forever").is_empty());
        assert!(version_marks("Song (feat. Live Band)").is_empty());
        assert_eq!(
            version_marks("Shake It Off (Taylor's Version)"),
            ["rerecorded"]
        );
    }

    #[test]
    fn artists_of_a_credit() {
        assert_eq!(
            artists("Daft Punk feat. Pharrell Williams"),
            ["Daft Punk", "Pharrell Williams"]
        );
        assert_eq!(artists("Earth, Wind & Fire"), ["Earth, Wind & Fire"]);
        assert_eq!(artists("A; B"), ["A", "B"]);
        assert_eq!(main_artist("Queen - Topic"), "Queen");
        assert_eq!(song_key("Halo (feat. X)", "Beyoncé"), "halo|beyonce");
    }
}

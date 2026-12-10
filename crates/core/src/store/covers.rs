//! Cover art kept on disk, so a cover is downloaded once (Phase 3b.4).
//!
//! One file per picture, named by a hash of its URL, in `<data dir>/covers/`. The folder has a cap (200 MB by
//! default): when a new cover takes it over, the covers used longest ago are removed first. "Used" is the file's
//! modified time, touched on every read. Covers are shared by all profiles: they're pictures of public albums.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

/// The cap unless a setting says otherwise (PLAN, Phase 3 decisions).
pub const DEFAULT_CAP: u64 = 200 * 1024 * 1024;

pub struct CoverCache {
    dir: PathBuf,
    cap: u64,
    /// The folder's size, counted on first use and kept up to date after.
    total: Mutex<Option<u64>>,
}

/// A stable name for `url` (FNV-1a, 64 bits): the same URL gives the same file on every run and computer.
fn name(url: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in url.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}.img")
}

impl CoverCache {
    pub fn new(dir: impl Into<PathBuf>, cap: u64) -> Self {
        CoverCache {
            dir: dir.into(),
            cap,
            total: Mutex::new(None),
        }
    }

    /// The cache in the app's data folder, with the default cap.
    pub fn open_default() -> Self {
        Self::new(super::data_dir().join("covers"), DEFAULT_CAP)
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn cap(&self) -> u64 {
        self.cap
    }

    /// The picture saved for `url`, marked as just used.
    pub fn get(&self, url: &str) -> Option<Vec<u8>> {
        let path = self.dir.join(name(url));
        let bytes = fs::read(&path).ok()?;
        // Marks it used, so it's among the last to go. Best effort.
        if let Ok(f) = fs::File::options().append(true).open(&path) {
            let _ = f.set_modified(SystemTime::now());
        }
        Some(bytes)
    }

    /// Saves the picture for `url`, then makes room if the folder is over its cap.
    pub fn put(&self, url: &str, bytes: &[u8]) {
        if bytes.is_empty() || bytes.len() as u64 > self.cap {
            return;
        }
        if fs::create_dir_all(&self.dir).is_err() {
            return;
        }
        let path = self.dir.join(name(url));
        // The size is known (or counted) before writing, so the new cover is added once.
        let mut total = self.total.lock().unwrap_or_else(|e| e.into_inner());
        let before = total.unwrap_or_else(|| self.count());
        let old = fs::metadata(&path).map_or(0, |m| m.len());
        // Written beside, then renamed: a half-written file is never read as a cover.
        let tmp = path.with_extension("part");
        let written = fs::File::create(&tmp)
            .and_then(|mut f| f.write_all(bytes))
            .and_then(|()| fs::rename(&tmp, &path));
        if written.is_err() {
            let _ = fs::remove_file(&tmp);
            *total = Some(before);
            return;
        }
        let now = before.saturating_sub(old) + bytes.len() as u64;
        *total = Some(if now > self.cap { self.trim() } else { now });
    }

    /// Bytes the covers take now.
    pub fn size(&self) -> u64 {
        let mut total = self.total.lock().unwrap_or_else(|e| e.into_inner());
        *total.get_or_insert_with(|| self.count())
    }

    /// Removes every cover.
    pub fn clear(&self) {
        let mut total = self.total.lock().unwrap_or_else(|e| e.into_inner());
        for (path, _, _) in self.files() {
            let _ = fs::remove_file(path);
        }
        *total = Some(self.count());
    }

    fn files(&self) -> Vec<(PathBuf, u64, SystemTime)> {
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        entries
            .filter_map(Result::ok)
            .filter(|e| e.path().extension().is_some_and(|x| x == "img"))
            .filter_map(|e| {
                let m = e.metadata().ok()?;
                Some((
                    e.path(),
                    m.len(),
                    m.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                ))
            })
            .collect()
    }

    fn count(&self) -> u64 {
        self.files().iter().map(|(_, len, _)| len).sum()
    }

    /// Removes the covers used longest ago until the folder is down to 90% of its cap (so it isn't trimmed again on
    /// the very next cover). Returns the size left.
    fn trim(&self) -> u64 {
        let mut files = self.files();
        files.sort_by_key(|(_, _, used)| *used);
        let mut total: u64 = files.iter().map(|(_, len, _)| len).sum();
        let goal = self.cap / 10 * 9;
        for (path, len, _) in files {
            if total <= goal {
                break;
            }
            if fs::remove_file(&path).is_ok() {
                total -= len;
            }
        }
        total
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mote-covers-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn keeps_and_returns_covers() {
        let dir = temp("keep");
        let c = CoverCache::new(&dir, 1000);
        assert_eq!(c.get("u1"), None);
        c.put("u1", b"abc");
        assert_eq!(c.get("u1").as_deref(), Some(&b"abc"[..]));
        c.put("u1", b"abcd"); // Replaced, not counted twice.
        assert_eq!(c.size(), 4);
        // A new cache on the same folder sees what's there.
        assert_eq!(CoverCache::new(&dir, 1000).size(), 4);
        c.clear();
        assert_eq!(c.size(), 0);
        assert_eq!(c.get("u1"), None);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_cap_holds_and_the_least_used_go_first() {
        let dir = temp("cap");
        let c = CoverCache::new(&dir, 100);
        let pic = [7u8; 30];
        c.put("a", &pic);
        c.put("b", &pic);
        c.put("c", &pic);
        // Make "a" the oldest, then use it: "b" becomes the one used longest ago.
        let old = SystemTime::now() - Duration::from_secs(60);
        for (n, ago) in [("a", 3), ("b", 2), ("c", 1)] {
            let f = fs::File::options()
                .append(true)
                .open(dir.join(name(n)))
                .expect("file");
            f.set_modified(old - Duration::from_secs(ago))
                .expect("time");
        }
        assert!(c.get("a").is_some());
        c.put("d", &pic); // 120 > 100: trimmed to at most 90.
        assert!(c.size() <= 90);
        assert!(c.get("b").is_none(), "the least used went first");
        assert!(c.get("a").is_some() && c.get("d").is_some());
        // Too big for the cap at all: not kept.
        c.put("huge", &[0u8; 200]);
        assert!(c.get("huge").is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn names_are_stable() {
        assert_eq!(name("https://x/y"), name("https://x/y"));
        assert_ne!(name("https://x/y"), name("https://x/z"));
    }
}

//! Who may use the phone remote. A browser that enters the six-digit code shown in Mote's Settings gets a long random
//! key (a cookie); only the key's hash is kept, in the profile's folder (RULES B3). One code pairs one browser, then a
//! new code is made. Wrong codes are slowed down, and too many from one address, or in all, lock pairing for a while
//! (and, in all, change the code), so the code can't be guessed.

use std::collections::HashMap;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use sha1_smol::Sha1;

/// Misses from one address before it is locked out (a minute, then twice as long each time).
const PER_ADDRESS: u32 = 5;
/// Misses from all addresses within [`WINDOW_MS`] before pairing is locked and the code changes.
const IN_ALL: usize = 20;
const WINDOW_MS: u64 = 10 * 60_000;
const LOCK_MS: u64 = 60_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PairResult {
    /// The key to hand to the browser, once.
    Paired(String),
    Wrong,
    /// Try again in this many seconds.
    Locked(u64),
}

/// A paired browser. `id` is a short, harmless handle (from its key's hash).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Paired {
    pub id: String,
    pub name: String,
    pub since: u64,
    pub last_seen: u64,
    hash: String,
}

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    paired: Vec<Paired>,
}

struct State {
    code: String,
    paired: Vec<Paired>,
    failures: HashMap<IpAddr, (u32, u64)>,
    recent: Vec<u64>,
    locked_until: u64,
    /// Bumped when pairings or the code change, so Settings knows to redraw.
    changes: u64,
}

pub struct Auth {
    file: Option<PathBuf>,
    state: Mutex<State>,
}

fn random_bytes<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    // The system's random source. If it fails there is nothing safe to fall back on, so no key is made.
    getrandom::fill(&mut b).expect("system random numbers");
    b
}

fn new_code() -> String {
    // Rejection sampling, so every code is equally likely.
    loop {
        let n = u32::from_le_bytes(random_bytes::<4>());
        if n < u32::MAX - (u32::MAX % 900_000) {
            return (100_000 + n % 900_000).to_string();
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn hash(token: &str) -> String {
    Sha1::from(token.as_bytes()).digest().to_string()
}

/// Equal without stopping at the first difference.
pub fn same(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut diff = a.len() ^ b.len();
    for i in 0..a.len().max(b.len()) {
        diff |= usize::from(a.get(i).copied().unwrap_or(0) ^ b.get(i).copied().unwrap_or(0));
    }
    diff == 0
}

impl Auth {
    /// Pairings kept in `folder`'s `remote.json` (none for `None`, for tests).
    pub fn open(folder: Option<&Path>) -> Auth {
        let file = folder.map(|f| f.join("remote.json"));
        let paired = file
            .as_ref()
            .and_then(|f| std::fs::read(f).ok())
            .and_then(|b| serde_json::from_slice::<Saved>(&b).ok())
            .map(|s| s.paired)
            .unwrap_or_default();
        Auth {
            file,
            state: Mutex::new(State {
                code: new_code(),
                paired,
                failures: HashMap::new(),
                recent: Vec::new(),
                locked_until: 0,
                changes: 0,
            }),
        }
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn save(&self, s: &State) {
        let Some(file) = &self.file else { return };
        let saved = Saved {
            paired: s.paired.clone(),
        };
        if let Ok(json) = serde_json::to_vec_pretty(&saved) {
            let _ = crate::store::profiles::write_atomic(file, &json);
        }
    }

    pub fn code(&self) -> String {
        self.state().code.clone()
    }

    pub fn changes(&self) -> u64 {
        self.state().changes
    }

    pub fn new_code_now(&self) {
        let mut s = self.state();
        s.code = new_code();
        s.changes += 1;
    }

    pub fn paired(&self) -> Vec<Paired> {
        self.state().paired.clone()
    }

    /// Tries `entered` as the code, from `from`, at `now_ms`.
    pub fn pair(&self, entered: &str, name: &str, from: IpAddr, now_ms: u64) -> PairResult {
        let mut s = self.state();
        if now_ms < s.locked_until {
            return PairResult::Locked((s.locked_until - now_ms).div_ceil(1000));
        }
        if let Some(&(n, until)) = s.failures.get(&from)
            && n >= PER_ADDRESS
            && now_ms < until
        {
            return PairResult::Locked((until - now_ms).div_ceil(1000));
        }
        let digits: String = entered.chars().filter(char::is_ascii_digit).collect();
        if !same(&digits, &s.code) {
            let n = s.failures.get(&from).map_or(0, |f| f.0) + 1;
            let until = if n >= PER_ADDRESS {
                now_ms + LOCK_MS * (1u64 << (n - PER_ADDRESS).min(6))
            } else {
                0
            };
            s.failures.insert(from, (n, until));
            s.recent.push(now_ms);
            s.recent.retain(|&t| t + WINDOW_MS > now_ms);
            if s.recent.len() >= IN_ALL {
                s.recent.clear();
                s.locked_until = now_ms + LOCK_MS;
                s.code = new_code();
                s.changes += 1;
            }
            return PairResult::Wrong;
        }
        s.failures.remove(&from);
        let token = hex(&random_bytes::<32>());
        let h = hash(&token);
        let name: String = name.trim().chars().take(60).collect();
        s.paired.push(Paired {
            id: h[..8].to_owned(),
            name: if name.is_empty() {
                "A browser".to_owned()
            } else {
                name
            },
            since: now_ms,
            last_seen: now_ms,
            hash: h,
        });
        // A code is good for one browser.
        s.code = new_code();
        s.changes += 1;
        self.save(&s);
        PairResult::Paired(token)
    }

    /// Whether `token` belongs to a paired browser.
    pub fn check(&self, token: &str) -> bool {
        if token.len() != 64 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
            return false;
        }
        let h = hash(token);
        let s = self.state();
        // Every entry is compared, so the time doesn't say which one matched.
        s.paired.iter().fold(false, |ok, p| same(&p.hash, &h) | ok)
    }

    /// Forgets the browser holding `token` (the browser's own "forget").
    pub fn forget_token(&self, token: &str) {
        let h = hash(token);
        let mut s = self.state();
        s.paired.retain(|p| !same(&p.hash, &h));
        s.changes += 1;
        self.save(&s);
    }

    pub fn forget(&self, id: &str) {
        let mut s = self.state();
        s.paired.retain(|p| p.id != id);
        s.changes += 1;
        self.save(&s);
    }

    pub fn forget_all(&self) {
        let mut s = self.state();
        s.paired.clear();
        s.code = new_code();
        s.changes += 1;
        self.save(&s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(n: u8) -> IpAddr {
        IpAddr::from([192, 168, 1, n])
    }

    #[test]
    fn the_right_code_pairs_once_and_makes_a_new_code() {
        let a = Auth::open(None);
        let code = a.code();
        assert_eq!(code.len(), 6);
        let PairResult::Paired(token) = a.pair(&code, "Phone", ip(2), 1000) else {
            panic!("should pair");
        };
        assert!(a.check(&token));
        assert_ne!(a.code(), code, "a code is good for one browser");
        assert_eq!(a.pair(&code, "Again", ip(3), 2000), PairResult::Wrong);
        assert!(!a.check("0".repeat(64).as_str()));
        assert!(!a.check("nonsense"));
        assert_eq!(a.paired().len(), 1);
    }

    #[test]
    fn five_misses_lock_an_address_and_the_lock_grows() {
        let a = Auth::open(None);
        let code = a.code();
        for i in 0..5 {
            assert_eq!(a.pair("000000", "x", ip(2), 1000 + i), PairResult::Wrong);
        }
        // Even the right code is refused while locked.
        assert!(matches!(
            a.pair(&code, "x", ip(2), 2000),
            PairResult::Locked(s) if (58..=60).contains(&s)
        ));
        // Another address is not locked.
        assert!(matches!(
            a.pair(&code, "x", ip(3), 2000),
            PairResult::Paired(_)
        ));
        // After the minute, a sixth miss locks for two.
        assert_eq!(a.pair("000000", "x", ip(2), 70_000), PairResult::Wrong);
        assert!(matches!(
            a.pair("000000", "x", ip(2), 70_001),
            PairResult::Locked(s) if s > 100
        ));
    }

    #[test]
    fn many_misses_from_many_addresses_lock_pairing_and_change_the_code() {
        let a = Auth::open(None);
        let code = a.code();
        for i in 0..20u8 {
            let _ = a.pair("000000", "x", ip(10 + i), 1000 + u64::from(i));
        }
        assert_ne!(a.code(), code);
        assert!(matches!(
            a.pair(&a.code(), "x", ip(99), 2000),
            PairResult::Locked(_)
        ));
    }

    #[test]
    fn only_hashes_are_kept_and_pairings_survive_a_restart() {
        let dir = std::env::temp_dir().join(format!("mote-test-remote-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = Auth::open(Some(&dir));
        let PairResult::Paired(token) = a.pair(&a.code(), "Phone", ip(2), 5) else {
            panic!()
        };
        let text = std::fs::read_to_string(dir.join("remote.json")).unwrap();
        assert!(!text.contains(&token), "the key itself must not be saved");
        let b = Auth::open(Some(&dir));
        assert!(b.check(&token));
        let id = b.paired()[0].id.clone();
        b.forget(&id);
        assert!(!Auth::open(Some(&dir)).check(&token));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn same_compares_whole_strings() {
        assert!(same("abc", "abc"));
        assert!(!same("abc", "abd"));
        assert!(!same("abc", "abcd"));
        assert!(!same("", "a"));
    }
}

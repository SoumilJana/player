//! The play queue: songs in play order, where we are in it, shuffle and repeat.
//!
//! Follows Prism's rules (`playback/PlayerConnection.kt`, `QueueState.kt`, `HistoryShuffleOrder.kt`): repeat cycles
//! off → all → one, and shuffling keeps the songs already heard behind the current one, so Previous still goes back
//! through them. Smart Shuffle (which mixes recommendations in) comes with radio in Phase 6.

use crate::music::Song;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

impl Repeat {
    /// Off → all → one → off, as Prism cycles it.
    pub fn cycled(self) -> Self {
        match self {
            Repeat::Off => Repeat::All,
            Repeat::All => Repeat::One,
            Repeat::One => Repeat::Off,
        }
    }
}

/// A song in the queue. `uid` tells two copies of the same song apart.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub uid: u64,
    pub song: Song,
}

#[derive(Default)]
pub struct Queue {
    /// In play order.
    entries: Vec<Entry>,
    /// The order before shuffling, by uid, to go back to when shuffle is turned off.
    unshuffled: Vec<u64>,
    pos: usize,
    shuffle: bool,
    repeat: Repeat,
    next_uid: u64,
    rng: u64,
}

impl Queue {
    pub fn new() -> Self {
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(1, |d| d.as_nanos() as u64);
        Queue {
            rng: seed | 1,
            ..Default::default()
        }
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Where the current song is in [`Queue::entries`].
    pub fn position(&self) -> Option<usize> {
        (self.pos < self.entries.len()).then_some(self.pos)
    }

    pub fn current(&self) -> Option<&Entry> {
        self.entries.get(self.pos)
    }

    pub fn shuffle(&self) -> bool {
        self.shuffle
    }

    pub fn repeat(&self) -> Repeat {
        self.repeat
    }

    pub fn set_repeat(&mut self, repeat: Repeat) {
        self.repeat = repeat;
    }

    pub fn find(&self, uid: u64) -> Option<usize> {
        self.entries.iter().position(|e| e.uid == uid)
    }

    fn entry(&mut self, song: Song) -> Entry {
        self.next_uid += 1;
        Entry {
            uid: self.next_uid,
            song,
        }
    }

    /// Replaces the queue with `songs`, starting at `start`. With shuffle on, the rest is shuffled behind it.
    pub fn replace(&mut self, songs: Vec<Song>, start: usize) {
        self.entries = songs.into_iter().map(|s| self.entry(s)).collect();
        self.unshuffled = self.entries.iter().map(|e| e.uid).collect();
        self.pos = start.min(self.entries.len().saturating_sub(1));
        if self.shuffle {
            self.shuffle_rest(true);
        }
    }

    /// Plays `song` right after the current one.
    pub fn add_next(&mut self, song: Song) {
        let entry = self.entry(song);
        let at = if self.entries.is_empty() {
            0
        } else {
            self.pos + 1
        };
        let after = self.current().map(|e| e.uid);
        self.entries.insert(at, entry.clone());
        let at = after
            .and_then(|uid| self.unshuffled.iter().position(|u| *u == uid))
            .map_or(self.unshuffled.len(), |i| i + 1);
        self.unshuffled.insert(at, entry.uid);
    }

    /// Adds `song` at the end. Returns its uid.
    pub fn add_last(&mut self, song: Song) -> u64 {
        let entry = self.entry(song);
        let uid = entry.uid;
        self.unshuffled.push(uid);
        self.entries.push(entry);
        uid
    }

    /// Removes the song at `index`. Removing the current song makes the one after it current.
    pub fn remove(&mut self, index: usize) -> Option<Entry> {
        if index >= self.entries.len() {
            return None;
        }
        let entry = self.entries.remove(index);
        self.unshuffled.retain(|u| *u != entry.uid);
        if index < self.pos {
            self.pos -= 1;
        }
        Some(entry)
    }

    /// Takes out every song but the one playing, which carries on; with nothing current, empties the queue.
    pub fn clear_others(&mut self) {
        match self.entries.get(self.pos).cloned() {
            Some(current) => {
                self.unshuffled = vec![current.uid];
                self.entries = vec![current];
            }
            None => {
                self.entries.clear();
                self.unshuffled.clear();
            }
        }
        self.pos = 0;
    }

    /// Makes the song at `index` current.
    pub fn jump(&mut self, index: usize) -> bool {
        if index < self.entries.len() {
            self.pos = index;
            true
        } else {
            false
        }
    }

    /// Where playback goes on its own when the current song ends: the same song with repeat one, back to the start
    /// with repeat all, nowhere at the end otherwise.
    pub fn following(&self) -> Option<usize> {
        if self.entries.is_empty() {
            return None;
        }
        match self.repeat {
            Repeat::One => Some(self.pos),
            _ if self.pos + 1 < self.entries.len() => Some(self.pos + 1),
            Repeat::All => Some(0),
            Repeat::Off => None,
        }
    }

    /// Where the Next button goes: on to the next song even with repeat one, wrapping only with repeat all.
    pub fn next_index(&self) -> Option<usize> {
        if self.pos + 1 < self.entries.len() {
            Some(self.pos + 1)
        } else if self.repeat != Repeat::Off && !self.entries.is_empty() {
            Some(0)
        } else {
            None
        }
    }

    /// Where the Previous button goes.
    pub fn previous_index(&self) -> Option<usize> {
        if self.pos > 0 {
            Some(self.pos - 1)
        } else if self.repeat != Repeat::Off && !self.entries.is_empty() {
            Some(self.entries.len() - 1)
        } else {
            None
        }
    }

    pub fn set_shuffle(&mut self, on: bool) {
        if on == self.shuffle {
            return;
        }
        self.shuffle = on;
        if on {
            self.shuffle_rest(false);
        } else {
            // Back to the original order, staying on the current song.
            let current = self.current().map(|e| e.uid);
            let mut by_uid: std::collections::HashMap<u64, Entry> =
                self.entries.drain(..).map(|e| (e.uid, e)).collect();
            self.entries = self
                .unshuffled
                .iter()
                .filter_map(|u| by_uid.remove(u))
                .collect();
            self.pos = current.and_then(|u| self.find(u)).unwrap_or(0);
        }
    }

    /// Shuffles the songs after the current one; with `all`, the songs before it too (a new queue: nothing has been
    /// heard yet), moving the current one to the front.
    fn shuffle_rest(&mut self, all: bool) {
        if all && !self.entries.is_empty() {
            let current = self.entries.remove(self.pos);
            self.entries.insert(0, current);
            self.pos = 0;
        }
        let from = (self.pos + 1).min(self.entries.len());
        let rest = &mut self.entries[from..];
        // Fisher–Yates with xorshift: good enough to shuffle songs, and no extra crate.
        for i in (1..rest.len()).rev() {
            self.rng ^= self.rng << 13;
            self.rng ^= self.rng >> 7;
            self.rng ^= self.rng << 17;
            let j = (self.rng % (i as u64 + 1)) as usize;
            rest.swap(i, j);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(id: &str) -> Song {
        Song {
            id: id.into(),
            title: id.into(),
            artists: String::new(),
            album: None,
            duration_secs: None,
            thumbnail: None,
        }
    }

    fn ids(q: &Queue) -> Vec<&str> {
        q.entries().iter().map(|e| e.song.id.as_str()).collect()
    }

    fn songs(ids: &[&str]) -> Vec<Song> {
        ids.iter().map(|i| song(i)).collect()
    }

    #[test]
    fn clear_keeps_only_the_song_playing() {
        let mut q = Queue::new();
        q.replace(songs(&["a", "b", "c"]), 1);
        q.clear_others();
        assert_eq!(ids(&q), ["b"]);
        assert_eq!(q.position(), Some(0));
        assert_eq!(q.following(), None);
        q.add_last(song("d"));
        assert_eq!(ids(&q), ["b", "d"]);
        let mut empty = Queue::new();
        empty.clear_others();
        assert!(empty.is_empty());
    }

    #[test]
    fn repeat_cycles_like_prism() {
        assert_eq!(Repeat::Off.cycled(), Repeat::All);
        assert_eq!(Repeat::All.cycled(), Repeat::One);
        assert_eq!(Repeat::One.cycled(), Repeat::Off);
    }

    #[test]
    fn following_respects_repeat() {
        let mut q = Queue::new();
        q.replace(songs(&["a", "b"]), 1);
        assert_eq!(q.following(), None);
        q.set_repeat(Repeat::All);
        assert_eq!(q.following(), Some(0));
        q.set_repeat(Repeat::One);
        assert_eq!(q.following(), Some(1));
        // The Next button still moves on with repeat one.
        assert_eq!(q.next_index(), Some(0));
    }

    #[test]
    fn add_next_goes_after_the_current_song() {
        let mut q = Queue::new();
        q.replace(songs(&["a", "b", "c"]), 1);
        q.add_next(song("x"));
        q.add_last(song("z"));
        assert_eq!(ids(&q), ["a", "b", "x", "c", "z"]);
        assert_eq!(q.current().unwrap().song.id, "b");
    }

    #[test]
    fn removing_before_the_current_song_keeps_it_current() {
        let mut q = Queue::new();
        q.replace(songs(&["a", "b", "c"]), 2);
        q.remove(0);
        assert_eq!(q.current().unwrap().song.id, "c");
        q.remove(1); // The current one: the next takes its place (none here).
        assert_eq!(q.current(), None);
    }

    #[test]
    fn shuffle_keeps_heard_songs_and_unshuffles_back() {
        let mut q = Queue::new();
        let all: Vec<String> = (0..20).map(|i| i.to_string()).collect();
        q.replace(all.iter().map(|i| song(i)).collect(), 5);
        q.set_shuffle(true);
        assert_eq!(&ids(&q)[..6], ["0", "1", "2", "3", "4", "5"]);
        assert_eq!(q.current().unwrap().song.id, "5");
        let mut shuffled = ids(&q);
        shuffled.sort_by_key(|s| s.parse::<u32>().unwrap());
        assert_eq!(shuffled, all.iter().map(String::as_str).collect::<Vec<_>>());
        q.jump(10);
        let at = q.current().unwrap().song.id.clone();
        q.set_shuffle(false);
        assert_eq!(ids(&q), all.iter().map(String::as_str).collect::<Vec<_>>());
        assert_eq!(q.current().unwrap().song.id, at);
    }

    #[test]
    fn a_new_shuffled_queue_starts_with_the_chosen_song() {
        let mut q = Queue::new();
        q.set_shuffle(true);
        q.replace(songs(&["a", "b", "c", "d"]), 2);
        assert_eq!(q.position(), Some(0));
        assert_eq!(q.current().unwrap().song.id, "c");
    }
}

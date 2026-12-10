//! A profile's library: liked songs, playlists and plays, in one SQLite file.
//!
//! Text only, so it stays small: a song is about half a kilobyte, a play about 50 bytes (a heavy listener adds a few
//! MB a year). Plays older than the profile's setting are folded into one row per song and month
//! ([`Library::fold_plays`]). Covers aren't kept here. SQLite's memory cache is held to 2 MB.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, params};

use crate::music::Song;

pub use rusqlite::Error;
pub type Result<T> = std::result::Result<T, Error>;

const SCHEMA_VERSION: i64 = 1;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS songs (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    artists TEXT NOT NULL,
    album TEXT,
    duration INTEGER,
    thumbnail TEXT
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS likes (
    song_id TEXT PRIMARY KEY,
    liked_at INTEGER NOT NULL
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS playlists (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    -- Where it was brought in from (a service and its id), for imports later.
    source TEXT,
    source_id TEXT
);
CREATE TABLE IF NOT EXISTS playlist_songs (
    playlist_id INTEGER NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
    pos INTEGER NOT NULL,
    song_id TEXT NOT NULL,
    added_at INTEGER NOT NULL,
    PRIMARY KEY (playlist_id, pos)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS plays (
    song_id TEXT NOT NULL,
    at INTEGER NOT NULL,
    secs INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS plays_at ON plays(at);
CREATE TABLE IF NOT EXISTS plays_monthly (
    song_id TEXT NOT NULL,
    month INTEGER NOT NULL,
    count INTEGER NOT NULL,
    secs INTEGER NOT NULL,
    PRIMARY KEY (song_id, month)
) WITHOUT ROWID;
";

/// One of the profile's playlists, as listed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaylistInfo {
    pub id: i64,
    pub name: String,
    pub count: u32,
}

/// What the library holds, for the Storage page.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub songs: u64,
    pub likes: u64,
    pub playlists: u64,
    pub plays: u64,
    /// Months of folded plays.
    pub folded: u64,
    /// The file's size on disk, with SQLite's journal.
    pub bytes: u64,
}

pub struct Library {
    db: Connection,
    path: PathBuf,
}

impl Library {
    /// Opens (or makes) the library at `path`.
    pub fn open(path: &Path) -> Result<Library> {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let db = Connection::open(path)?;
        db.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA foreign_keys = ON;
             PRAGMA cache_size = -2000;",
        )?;
        let version: i64 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version < SCHEMA_VERSION {
            db.execute_batch(SCHEMA)?;
            db.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        }
        Ok(Library {
            db,
            path: path.to_owned(),
        })
    }

    /// Keeps a song's details, so library pages show it without asking the service.
    pub fn keep_song(&self, song: &Song) -> Result<()> {
        self.db.execute(
            "INSERT INTO songs (id, title, artists, album, duration, thumbnail) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(id) DO UPDATE SET title = ?2, artists = ?3, album = ?4,
                 duration = COALESCE(?5, duration), thumbnail = COALESCE(?6, thumbnail)",
            params![
                song.id,
                song.title,
                song.artists,
                song.album,
                song.duration_secs,
                song.thumbnail
            ],
        )?;
        Ok(())
    }

    // ---- Likes

    pub fn like(&self, song: &Song) -> Result<()> {
        self.keep_song(song)?;
        self.db.execute(
            "INSERT OR IGNORE INTO likes (song_id, liked_at) VALUES (?1, ?2)",
            params![song.id, super::now_secs()],
        )?;
        Ok(())
    }

    /// Likes many songs at once (an import), in one transaction; the first one ends up the newest like.
    pub fn like_many(&mut self, songs: &[Song]) -> Result<()> {
        let now = super::now_secs();
        let tx = self.db.transaction()?;
        for (i, song) in songs.iter().enumerate() {
            keep_song_in(&tx, song)?;
            tx.execute(
                "INSERT OR IGNORE INTO likes (song_id, liked_at) VALUES (?1, ?2)",
                params![song.id, now - i as i64],
            )?;
        }
        tx.commit()
    }

    pub fn unlike(&self, song_id: &str) -> Result<()> {
        self.db
            .execute("DELETE FROM likes WHERE song_id = ?1", [song_id])?;
        Ok(())
    }

    pub fn is_liked(&self, song_id: &str) -> Result<bool> {
        self.db
            .query_row("SELECT 1 FROM likes WHERE song_id = ?1", [song_id], |_| {
                Ok(())
            })
            .optional()
            .map(|r| r.is_some())
    }

    pub fn liked_ids(&self) -> Result<HashSet<String>> {
        let mut q = self.db.prepare("SELECT song_id FROM likes")?;
        q.query_map([], |r| r.get(0))?.collect()
    }

    /// Liked songs, newest first.
    pub fn liked(&self) -> Result<Vec<Song>> {
        self.songs(
            "SELECT s.id, s.title, s.artists, s.album, s.duration, s.thumbnail
             FROM likes l JOIN songs s ON s.id = l.song_id ORDER BY l.liked_at DESC, s.title",
            [],
        )
    }

    // ---- Playlists

    pub fn playlists(&self) -> Result<Vec<PlaylistInfo>> {
        let mut q = self.db.prepare(
            "SELECT p.id, p.name, (SELECT COUNT(*) FROM playlist_songs WHERE playlist_id = p.id)
             FROM playlists p ORDER BY p.updated_at DESC, p.id DESC",
        )?;
        q.query_map([], |r| {
            Ok(PlaylistInfo {
                id: r.get(0)?,
                name: r.get(1)?,
                count: r.get(2)?,
            })
        })?
        .collect()
    }

    pub fn create_playlist(&self, name: &str) -> Result<i64> {
        let now = super::now_secs();
        self.db.execute(
            "INSERT INTO playlists (name, created_at, updated_at) VALUES (?1, ?2, ?2)",
            params![clean(name, "New playlist"), now],
        )?;
        Ok(self.db.last_insert_rowid())
    }

    pub fn rename_playlist(&self, id: i64, name: &str) -> Result<()> {
        self.db.execute(
            "UPDATE playlists SET name = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, clean(name, "Playlist"), super::now_secs()],
        )?;
        Ok(())
    }

    pub fn delete_playlist(&self, id: i64) -> Result<()> {
        self.db
            .execute("DELETE FROM playlists WHERE id = ?1", [id])?;
        Ok(())
    }

    /// A playlist's songs in order.
    pub fn playlist(&self, id: i64) -> Result<Vec<Song>> {
        self.songs(
            "SELECT s.id, s.title, s.artists, s.album, s.duration, s.thumbnail
             FROM playlist_songs p JOIN songs s ON s.id = p.song_id
             WHERE p.playlist_id = ?1 ORDER BY p.pos",
            [id],
        )
    }

    /// Adds songs at the end.
    pub fn add_to_playlist(&mut self, id: i64, songs: &[Song]) -> Result<()> {
        let now = super::now_secs();
        let tx = self.db.transaction()?;
        let first: i64 = tx.query_row(
            "SELECT COALESCE(MAX(pos) + 1, 0) FROM playlist_songs WHERE playlist_id = ?1",
            [id],
            |r| r.get(0),
        )?;
        for (pos, song) in (first..).zip(songs) {
            keep_song_in(&tx, song)?;
            tx.execute(
                "INSERT INTO playlist_songs (playlist_id, pos, song_id, added_at) VALUES (?1, ?2, ?3, ?4)",
                params![id, pos, song.id, now],
            )?;
        }
        tx.execute(
            "UPDATE playlists SET updated_at = ?2 WHERE id = ?1",
            params![id, now],
        )?;
        tx.commit()
    }

    /// Removes the song at `index` (its place in the list).
    pub fn remove_from_playlist(&mut self, id: i64, index: usize) -> Result<()> {
        self.reorder(id, |ids| {
            if index < ids.len() {
                ids.remove(index);
            }
        })
    }

    /// Moves the song at `from` to `to`.
    pub fn move_in_playlist(&mut self, id: i64, from: usize, to: usize) -> Result<()> {
        self.reorder(id, |ids| {
            if from < ids.len() {
                let song = ids.remove(from);
                ids.insert(to.min(ids.len()), song);
            }
        })
    }

    /// Rewrites a playlist's order (playlists are small: a few thousand rows at most).
    fn reorder(&mut self, id: i64, change: impl FnOnce(&mut Vec<(String, i64)>)) -> Result<()> {
        let tx = self.db.transaction()?;
        let mut rows: Vec<(String, i64)> = {
            let mut q = tx.prepare(
                "SELECT song_id, added_at FROM playlist_songs WHERE playlist_id = ?1 ORDER BY pos",
            )?;
            q.query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<Result<_>>()?
        };
        change(&mut rows);
        tx.execute("DELETE FROM playlist_songs WHERE playlist_id = ?1", [id])?;
        for (pos, (song, added)) in rows.iter().enumerate() {
            tx.execute(
                "INSERT INTO playlist_songs (playlist_id, pos, song_id, added_at) VALUES (?1, ?2, ?3, ?4)",
                params![id, pos as i64, song, added],
            )?;
        }
        tx.execute(
            "UPDATE playlists SET updated_at = ?2 WHERE id = ?1",
            params![id, super::now_secs()],
        )?;
        tx.commit()
    }

    // ---- Plays

    /// A song was heard for `secs` seconds, ending at `at` (seconds since 1970).
    pub fn record_play(&self, song: &Song, secs: u32, at: i64) -> Result<()> {
        self.keep_song(song)?;
        self.db.execute(
            "INSERT INTO plays (song_id, at, secs) VALUES (?1, ?2, ?3)",
            params![song.id, at, secs],
        )?;
        Ok(())
    }

    /// The songs played at `since` (seconds since 1970) or later.
    pub fn played_since(&self, since: i64) -> Result<HashSet<String>> {
        let mut stmt = self
            .db
            .prepare("SELECT DISTINCT song_id FROM plays WHERE at >= ?1")?;
        let ids = stmt.query_map([since], |r| r.get::<_, String>(0))?;
        ids.collect()
    }

    /// How many times a song was played, folded months included.
    pub fn play_count(&self, song_id: &str) -> Result<u64> {
        self.db.query_row(
            "SELECT (SELECT COUNT(*) FROM plays WHERE song_id = ?1)
                  + (SELECT COALESCE(SUM(count), 0) FROM plays_monthly WHERE song_id = ?1)",
            [song_id],
            |r| r.get::<_, i64>(0).map(|n| n.max(0) as u64),
        )
    }

    /// Folds plays from before `before` into one row per song and month. Returns how many plays were folded.
    pub fn fold_plays(&mut self, before: i64) -> Result<usize> {
        let tx = self.db.transaction()?;
        tx.execute(
            "INSERT INTO plays_monthly (song_id, month, count, secs)
             SELECT song_id, CAST(strftime('%Y%m', at, 'unixepoch') AS INTEGER), COUNT(*), SUM(secs)
             FROM plays WHERE at < ?1 GROUP BY 1, 2
             ON CONFLICT(song_id, month) DO UPDATE SET count = count + excluded.count, secs = secs + excluded.secs",
            [before],
        )?;
        let folded = tx.execute("DELETE FROM plays WHERE at < ?1", [before])?;
        tx.commit()?;
        Ok(folded)
    }

    /// Forgets every play (likes and playlists stay).
    pub fn clear_plays(&self) -> Result<()> {
        self.db
            .execute_batch("DELETE FROM plays; DELETE FROM plays_monthly;")
    }

    /// Drops songs nothing refers to any more and gives the freed space back to the disk.
    pub fn compact(&self) -> Result<()> {
        self.db.execute_batch(
            "DELETE FROM songs WHERE id NOT IN (SELECT song_id FROM likes)
                AND id NOT IN (SELECT song_id FROM playlist_songs)
                AND id NOT IN (SELECT song_id FROM plays)
                AND id NOT IN (SELECT song_id FROM plays_monthly);
             PRAGMA wal_checkpoint(TRUNCATE);
             VACUUM;",
        )
    }

    pub fn counts(&self) -> Result<Counts> {
        let count = |table: &str| -> Result<u64> {
            self.db
                .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| {
                    r.get::<_, i64>(0).map(|n| n.max(0) as u64)
                })
        };
        let wal = PathBuf::from(format!("{}-wal", self.path.display()));
        Ok(Counts {
            songs: count("songs")?,
            likes: count("likes")?,
            playlists: count("playlists")?,
            plays: count("plays")?,
            folded: count("plays_monthly")?,
            bytes: super::disk_size(&self.path) + super::disk_size(&wal),
        })
    }

    fn songs(&self, sql: &str, args: impl rusqlite::Params) -> Result<Vec<Song>> {
        let mut q = self.db.prepare_cached(sql)?;
        q.query_map(args, |r| {
            Ok(Song {
                id: r.get(0)?,
                title: r.get(1)?,
                artists: r.get(2)?,
                album: r.get(3)?,
                duration_secs: r.get(4)?,
                thumbnail: r.get(5)?,
            })
        })?
        .collect()
    }
}

fn keep_song_in(db: &Connection, song: &Song) -> Result<()> {
    db.execute(
        "INSERT INTO songs (id, title, artists, album, duration, thumbnail) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(id) DO UPDATE SET title = ?2, artists = ?3, album = ?4,
             duration = COALESCE(?5, duration), thumbnail = COALESCE(?6, thumbnail)",
        params![
            song.id,
            song.title,
            song.artists,
            song.album,
            song.duration_secs,
            song.thumbnail
        ],
    )?;
    Ok(())
}

fn clean(name: &str, empty: &str) -> String {
    let name: String = name
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(100)
        .collect();
    if name.is_empty() { empty.into() } else { name }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(id: &str) -> Song {
        Song {
            id: id.into(),
            title: format!("Song {id}"),
            artists: "Artist".into(),
            album: None,
            duration_secs: Some(200),
            thumbnail: None,
        }
    }

    fn temp(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("player-test-lib-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("library.db")
    }

    #[test]
    fn likes_and_playlists() {
        let path = temp("lists");
        let mut lib = Library::open(&path).unwrap();
        lib.like(&song("a")).unwrap();
        lib.like(&song("b")).unwrap();
        lib.like(&song("a")).unwrap(); // Twice is once.
        assert!(lib.is_liked("a").unwrap());
        assert_eq!(lib.liked().unwrap().len(), 2);
        lib.unlike("a").unwrap();
        assert_eq!(lib.liked_ids().unwrap(), HashSet::from(["b".to_string()]));

        let p = lib.create_playlist("  Road trip ").unwrap();
        lib.add_to_playlist(p, &[song("x"), song("y"), song("z")])
            .unwrap();
        lib.move_in_playlist(p, 2, 0).unwrap();
        let ids = |lib: &Library| -> Vec<String> {
            lib.playlist(p).unwrap().into_iter().map(|s| s.id).collect()
        };
        assert_eq!(ids(&lib), ["z", "x", "y"]);
        lib.remove_from_playlist(p, 1).unwrap();
        assert_eq!(ids(&lib), ["z", "y"]);
        // The same song can be in a playlist twice.
        lib.add_to_playlist(p, &[song("z")]).unwrap();
        assert_eq!(ids(&lib), ["z", "y", "z"]);
        let info = &lib.playlists().unwrap()[0];
        assert_eq!((info.name.as_str(), info.count), ("Road trip", 3));
        lib.rename_playlist(p, "Drive").unwrap();
        lib.delete_playlist(p).unwrap();
        assert!(lib.playlists().unwrap().is_empty());
        assert!(lib.playlist(p).unwrap().is_empty());
        drop(lib);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn plays_fold_into_months_and_count_the_same() {
        let path = temp("plays");
        let mut lib = Library::open(&path).unwrap();
        let jan_2025 = 1_736_000_000; // 2025-01-04
        for i in 0..5 {
            lib.record_play(&song("a"), 180, jan_2025 + i * 3600)
                .unwrap();
        }
        lib.record_play(&song("a"), 60, jan_2025 + 40 * 86_400)
            .unwrap(); // February
        lib.record_play(&song("b"), 200, super::super::now_secs())
            .unwrap();
        assert_eq!(lib.play_count("a").unwrap(), 6);

        let folded = lib.fold_plays(jan_2025 + 300 * 86_400).unwrap();
        assert_eq!(folded, 6);
        assert_eq!(lib.play_count("a").unwrap(), 6);
        let c = lib.counts().unwrap();
        assert_eq!((c.plays, c.folded), (1, 2));
        assert!(c.bytes > 0);

        lib.clear_plays().unwrap();
        assert_eq!(lib.play_count("a").unwrap(), 0);
        lib.compact().unwrap();
        assert_eq!(
            lib.counts().unwrap().songs,
            0,
            "songs nothing refers to are dropped"
        );
        drop(lib);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn reopens_with_its_data() {
        let path = temp("reopen");
        Library::open(&path).unwrap().like(&song("a")).unwrap();
        let lib = Library::open(&path).unwrap();
        assert_eq!(lib.liked().unwrap()[0].title, "Song a");
        drop(lib);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}

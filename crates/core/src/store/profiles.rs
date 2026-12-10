//! Local profiles: a name and a colour, kept only on this computer. No email, no password, nothing sent anywhere.
//! Several can share a computer, each with its own library and settings (Prism's "Prism Account" does the same on the
//! phone: `data/PrismAccount.kt`).

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// What the profile screen says, so nobody wonders what a profile is for.
pub const PROFILE_PROMISE: &str =
    "Your profile lives only on this computer. No account, no password, nothing is sent anywhere.";

/// Colours offered for a profile (the first is the app's own accent).
pub const ACCENTS: [u32; 8] = [
    0x8c7cf0, 0x4fa3f7, 0x3cc0a0, 0x7cc24a, 0xf2b33d, 0xf2784b, 0xe5578c, 0xb46be0,
];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    /// A short random id, also the profile folder's name.
    pub id: String,
    pub name: String,
    /// RGB, for example `0x8c7cf0`.
    pub accent: u32,
    /// When it was made (seconds since 1970).
    pub created: i64,
}

impl Profile {
    /// What stands in for a picture: the name's first letter.
    pub fn initial(&self) -> String {
        self.name
            .chars()
            .find(|c| c.is_alphanumeric())
            .map(|c| c.to_uppercase().collect())
            .unwrap_or_else(|| "?".into())
    }
}

#[derive(Default, Serialize, Deserialize)]
struct File {
    profiles: Vec<Profile>,
    /// The profile used last, opened at start.
    last: Option<String>,
}

/// The profiles in a data folder.
pub struct Profiles {
    dir: PathBuf,
    file: File,
}

impl Profiles {
    /// Reads `<dir>/profiles.json`; none yet is an empty list. A damaged file is kept aside, not lost.
    pub fn open(dir: &Path) -> io::Result<Self> {
        std::fs::create_dir_all(dir)?;
        let path = dir.join("profiles.json");
        let file = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|_| {
                let _ = std::fs::rename(&path, dir.join("profiles.damaged.json"));
                File::default()
            }),
            Err(e) if e.kind() == io::ErrorKind::NotFound => File::default(),
            Err(e) => return Err(e),
        };
        Ok(Profiles {
            dir: dir.to_owned(),
            file,
        })
    }

    pub fn list(&self) -> &[Profile] {
        &self.file.profiles
    }

    pub fn get(&self, id: &str) -> Option<&Profile> {
        self.file.profiles.iter().find(|p| p.id == id)
    }

    /// The profile used last, or the first one.
    pub fn last(&self) -> Option<&Profile> {
        self.file
            .last
            .as_deref()
            .and_then(|id| self.get(id))
            .or_else(|| self.file.profiles.first())
    }

    /// The folder a profile's library and settings are kept in.
    pub fn folder(&self, id: &str) -> PathBuf {
        self.dir.join("profiles").join(id)
    }

    pub fn create(&mut self, name: &str, accent: u32) -> io::Result<Profile> {
        let profile = Profile {
            id: new_id(&self.file.profiles),
            name: clean_name(name),
            accent,
            created: super::now_secs(),
        };
        std::fs::create_dir_all(self.folder(&profile.id))?;
        self.file.profiles.push(profile.clone());
        self.file.last = Some(profile.id.clone());
        self.save()?;
        Ok(profile)
    }

    pub fn edit(&mut self, id: &str, name: &str, accent: u32) -> io::Result<()> {
        if let Some(p) = self.file.profiles.iter_mut().find(|p| p.id == id) {
            p.name = clean_name(name);
            p.accent = accent;
        }
        self.save()
    }

    pub fn set_last(&mut self, id: &str) -> io::Result<()> {
        if self.get(id).is_some() {
            self.file.last = Some(id.to_owned());
        }
        self.save()
    }

    /// Removes a profile and everything kept for it.
    pub fn delete(&mut self, id: &str) -> io::Result<()> {
        self.file.profiles.retain(|p| p.id != id);
        if self.file.last.as_deref() == Some(id) {
            self.file.last = None;
        }
        self.save()?;
        match std::fs::remove_dir_all(self.folder(id)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    fn save(&self) -> io::Result<()> {
        let json = serde_json::to_vec_pretty(&self.file).map_err(io::Error::other)?;
        write_atomic(&self.dir.join("profiles.json"), &json)
    }
}

/// Writes through a temporary file, so a crash never leaves half a file.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

fn clean_name(name: &str) -> String {
    let name: String = name
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(40)
        .collect();
    if name.is_empty() { "Me".into() } else { name }
}

/// Eight hex digits from the clock, different from the ids already used.
fn new_id(used: &[Profile]) -> String {
    let mut seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(1)
        ^ u64::from(std::process::id()) << 32;
    loop {
        // xorshift: mixes the clock's low digits into all eight.
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        let id = format!("{:08x}", seed as u32);
        if !used.iter().any(|p| p.id == id) {
            return id;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("player-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn profiles_are_kept_and_reopened() {
        let dir = temp("profiles");
        let mut p = Profiles::open(&dir).unwrap();
        assert!(p.last().is_none());
        let a = p.create("  Soumil ", ACCENTS[0]).unwrap();
        let b = p.create("", ACCENTS[3]).unwrap();
        assert_eq!(a.name, "Soumil");
        assert_eq!(b.name, "Me");
        assert_ne!(a.id, b.id);
        assert!(p.folder(&a.id).is_dir());
        p.set_last(&a.id).unwrap();

        let mut p = Profiles::open(&dir).unwrap();
        assert_eq!(p.list().len(), 2);
        assert_eq!(p.last().unwrap().id, a.id);
        assert_eq!(p.last().unwrap().initial(), "S");
        p.delete(&a.id).unwrap();
        assert!(!p.folder(&a.id).exists());
        assert_eq!(p.last().unwrap().id, b.id);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_damaged_file_is_set_aside() {
        let dir = temp("damaged");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("profiles.json"), b"{not json").unwrap();
        let p = Profiles::open(&dir).unwrap();
        assert!(p.list().is_empty());
        assert!(dir.join("profiles.damaged.json").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

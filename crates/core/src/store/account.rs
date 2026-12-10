//! A profile's YouTube Music sign-in, kept in its folder as `youtube-account.json` (RULES B3: in the app's own data
//! only, sent nowhere but music.youtube.com). Signing out deletes the file.

use std::io;
use std::path::{Path, PathBuf};

use crate::music::Credentials;

fn path(folder: &Path) -> PathBuf {
    folder.join("youtube-account.json")
}

/// The kept session, if any (an unreadable file counts as none).
pub fn load(folder: &Path) -> Option<Credentials> {
    let bytes = std::fs::read(path(folder)).ok()?;
    serde_json::from_slice::<Credentials>(&bytes)
        .ok()
        .filter(|c| !c.cookie.is_empty())
}

pub fn save(folder: &Path, c: &Credentials) -> io::Result<()> {
    let json = serde_json::to_vec_pretty(c).map_err(io::Error::other)?;
    let p = path(folder);
    super::profiles::write_atomic(&p, &json)?;
    // Readable by this user only, where the system has such a thing (on Windows the profile folder already is).
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

/// Signs out: the file is deleted.
pub fn forget(folder: &Path) -> io::Result<()> {
    match std::fs::remove_file(path(folder)) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_and_forgets_a_sign_in() {
        let dir = std::env::temp_dir().join(format!("mote-test-account-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(load(&dir).is_none());
        let c = Credentials {
            cookie: "SAPISID=x".into(),
            auth_user: 0,
            data_sync_id: "a||b".into(),
        };
        save(&dir, &c).unwrap();
        assert_eq!(load(&dir), Some(c.clone()));
        assert!(
            !format!("{c:?}").contains("SAPISID"),
            "the cookie never shows in debug output"
        );
        forget(&dir).unwrap();
        assert!(load(&dir).is_none());
        forget(&dir).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}

//! The user's profile folder: discovery, a real single-instance lock, and a
//! verified backup before the engine writes anything.
//!
//! The folder and file names match the Python app (`~/.bdo-vision`,
//! `loot-history.sqlite3`, `item-catalog.sqlite3`, `instance.lock`), so a user
//! can move between the two readers without migrating or copying data.

use crate::{StoreError, verified_backup};
use chrono::Local;
use fs2::FileExt;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

/// `BDO_VISION_DATA_DIR`, else `%USERPROFILE%\.bdo-vision`.
pub fn data_root() -> PathBuf {
    if let Some(override_dir) = std::env::var_os("BDO_VISION_DATA_DIR") {
        return PathBuf::from(override_dir);
    }
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".bdo-vision")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    pub root: PathBuf,
}

impl Profile {
    pub fn at(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn discover() -> Self {
        Self::at(data_root())
    }

    pub fn ledger(&self) -> PathBuf {
        self.root.join("loot-history.sqlite3")
    }

    pub fn catalog(&self) -> PathBuf {
        self.root.join("item-catalog.sqlite3")
    }

    pub fn settings(&self) -> PathBuf {
        self.root.join("settings.json")
    }

    pub fn recordings(&self) -> PathBuf {
        self.root.join("recordings")
    }

    pub fn backups(&self) -> PathBuf {
        self.root.join("backups")
    }

    /// Create the folder and the recordings directory. Idempotent.
    pub fn ensure(&self) -> Result<(), StoreError> {
        std::fs::create_dir_all(&self.root)?;
        std::fs::create_dir_all(self.recordings())?;
        Ok(())
    }

    pub fn exists(&self) -> bool {
        self.root.is_dir()
    }

    /// Copy the ledger with SQLite's backup API before this session writes to it.
    /// Returns the new folder, or `None` when there is no ledger yet.
    pub fn backup_before_write(&self, label: &str) -> Result<Option<PathBuf>, StoreError> {
        let ledger = self.ledger();
        if !ledger.is_file() {
            return Ok(None);
        }
        let stamp = Local::now().format("%Y%m%d-%H%M%S-%3f").to_string();
        let folder = self.backups().join(format!("{stamp}-{label}"));
        std::fs::create_dir_all(&folder)?;
        let target = folder.join("loot-history.sqlite3");
        verified_backup(&ledger, &target)?;
        let mut readme = File::create(folder.join("README.txt"))?;
        writeln!(
            readme,
            "Verified BDO Vision history backup taken before the Rust engine wrote to this profile.\nOriginal data is retained."
        )?;
        Ok(Some(folder))
    }
}

/// Advisory, crash-safe single-instance lock on the shared `instance.lock`.
///
/// The OS releases it when the process exits, so a stale handle can never make
/// the profile permanently unusable. The same file is locked by the Python app
/// (one byte, offset 0); this whole-file exclusive lock conflicts with it.
#[derive(Debug)]
pub struct ProfileLock {
    file: File,
    path: PathBuf,
}

impl ProfileLock {
    pub fn acquire(root: &Path) -> Result<Self, StoreError> {
        std::fs::create_dir_all(root)?;
        let path = root.join("instance.lock");
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)?;
        file.try_lock_exclusive()
            .map_err(|_| StoreError::AlreadyRunning(path.clone()))?;
        Ok(Self { file, path })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for ProfileLock {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn paths_match_the_python_profile() {
        let profile = Profile::at("C:/Users/example/.bdo-vision");
        assert_eq!(
            profile.ledger().file_name().unwrap(),
            "loot-history.sqlite3"
        );
        assert_eq!(
            profile.catalog().file_name().unwrap(),
            "item-catalog.sqlite3"
        );
        assert_eq!(profile.settings().file_name().unwrap(), "settings.json");
    }

    #[test]
    fn ensure_creates_the_profile_once() {
        let folder = tempdir().unwrap();
        let profile = Profile::at(folder.path().join("profile"));
        profile.ensure().unwrap();
        profile.ensure().unwrap();
        assert!(profile.recordings().is_dir());
    }

    #[test]
    fn a_backup_is_taken_only_when_a_ledger_exists() {
        let folder = tempdir().unwrap();
        let profile = Profile::at(folder.path().join("profile"));
        profile.ensure().unwrap();
        assert!(profile.backup_before_write("capture").unwrap().is_none());

        let mut store = crate::Store::open(profile.ledger()).unwrap();
        store
            .add("Black Stone", 7, "OCR", "", "Drop", None)
            .unwrap();
        let backup = profile.backup_before_write("capture").unwrap().unwrap();
        assert!(backup.join("loot-history.sqlite3").is_file());
        assert!(backup.join("README.txt").is_file());
        let copy = crate::Store::open(backup.join("loot-history.sqlite3")).unwrap();
        assert_eq!(copy.count().unwrap(), 1);
    }

    #[test]
    fn the_lock_is_exclusive_and_released_on_drop() {
        let folder = tempdir().unwrap();
        let first = ProfileLock::acquire(folder.path()).unwrap();
        let second = ProfileLock::acquire(folder.path());
        assert!(
            matches!(second, Err(StoreError::AlreadyRunning(_))),
            "a second reader must not share the capture owner"
        );
        drop(first);
        let third = ProfileLock::acquire(folder.path());
        assert!(third.is_ok(), "the OS lock is released with the handle");
    }
}

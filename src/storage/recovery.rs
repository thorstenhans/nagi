//! Snapshots of unsaved work. Each window holds a locked slot; a snapshot
//! whose lock is free belongs to a Nagi that did not exit cleanly.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::file::write_atomically;

const SLOTS: usize = 100;

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub path: Option<PathBuf>,
    /// Hash of the file text the draft started from.
    pub base: Option<u64>,
    pub text: String,
}

pub struct Slot {
    snapshot: PathBuf,
    /// Held, and so locked, for as long as the slot is.
    _lock: File,
}

/// `NAGI_STATE_DIR`, or Application Support.
pub fn directory() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("NAGI_STATE_DIR") {
        return Some(dir.into());
    }
    let home = std::env::var_os("HOME")?;
    Some(Path::new(&home).join("Library/Application Support/Nagi/recovery"))
}

impl Slot {
    fn lock(dir: &Path, index: usize) -> io::Result<Option<Self>> {
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join(format!("draft-{index}.lock")))?;
        match lock.try_lock() {
            Ok(()) => Ok(Some(Self {
                snapshot: dir.join(format!("draft-{index}.json")),
                _lock: lock,
            })),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(e)) => Err(e),
        }
    }

    /// An unused slot.
    pub fn empty(dir: &Path) -> io::Result<Self> {
        fs::create_dir_all(dir)?;
        for index in 0..SLOTS {
            if let Some(slot) = Self::lock(dir, index)?
                && !slot.snapshot.exists()
            {
                return Ok(slot);
            }
        }
        Err(io::Error::other("every recovery slot is taken"))
    }

    /// Every draft left behind by a Nagi that is gone.
    pub fn orphans(dir: &Path) -> Vec<(Self, Snapshot)> {
        (0..SLOTS)
            .filter(|i| dir.join(format!("draft-{i}.json")).exists())
            .filter_map(|i| {
                let slot = Self::lock(dir, i).ok()??;
                let json = fs::read(&slot.snapshot).ok()?;
                // An unreadable snapshot is left in place for a person to
                // look at; its slot is never reused.
                let snapshot = serde_json::from_slice(&json).ok()?;
                Some((slot, snapshot))
            })
            .collect()
    }

    pub fn write(&self, snapshot: &Snapshot) -> io::Result<()> {
        // Waiting for the disk would stall typing. Without it the snapshot
        // still survives the app crashing or being killed.
        write_atomically(&self.snapshot, &serde_json::to_vec(snapshot)?, false)
    }

    /// Only for work that has been saved or deliberately discarded.
    pub fn clear(&self) {
        if let Err(e) = fs::remove_file(&self.snapshot)
            && e.kind() != io::ErrorKind::NotFound
        {
            eprintln!("nagi: could not remove a recovery snapshot: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::file::tests::Dir;

    #[test]
    fn a_draft_comes_back_only_after_its_owner_is_gone() {
        let dir = Dir::new();
        let snapshot = Snapshot {
            path: None,
            base: None,
            text: "unsaved ü".to_owned(),
        };
        let first = Slot::empty(&dir.0).unwrap();
        first.write(&snapshot).unwrap();
        assert!(Slot::orphans(&dir.0).is_empty(), "its window is alive");

        // A second window neither takes the slot nor sees the draft.
        let second = Slot::empty(&dir.0).unwrap();
        assert_ne!(second.snapshot, first.snapshot);

        drop(first);
        let found = Slot::orphans(&dir.0);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].1, snapshot);
        // While claimed it is not handed out twice.
        assert!(Slot::orphans(&dir.0).is_empty());
        found[0].0.clear();
        drop(found);
        assert!(Slot::orphans(&dir.0).is_empty());
    }

    #[test]
    fn an_unreadable_snapshot_is_never_overwritten() {
        let dir = Dir::new();
        dir.file("draft-0.json", "{half");
        assert!(Slot::orphans(&dir.0).is_empty());
        let slot = Slot::empty(&dir.0).unwrap();
        assert!(!slot.snapshot.ends_with("draft-0.json"));
    }
}

//! The two-rename switch shared by every install kind (macOS bundle folder, Windows `.exe`).
//!
//! `target` moves to `kept`, then `staged` moves to `target`. If the second rename fails the
//! first is undone, so the installed path is never left empty after an error. The rename
//! function is a parameter so tests can fail the second step on purpose.

use std::io;
use std::path::Path;

pub type Rename<'a> = &'a dyn Fn(&Path, &Path) -> io::Result<()>;

/// The real filesystem rename.
pub fn fs_rename(from: &Path, to: &Path) -> io::Result<()> {
    std::fs::rename(from, to)
}

pub fn swap(target: &Path, kept: &Path, staged: &Path, rename: Rename) -> io::Result<()> {
    rename(target, kept)?;
    if let Err(e) = rename(staged, target) {
        // Best effort; if this also fails the caller still reports the original error.
        let _ = rename(kept, target);
        return Err(e);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::test_support::temp;
    use std::cell::Cell;

    fn read(p: &Path) -> String {
        std::fs::read_to_string(p).unwrap()
    }

    #[test]
    fn switches_both_files() {
        let dir = temp("swap-ok");
        let (target, kept, staged) = (dir.join("t.exe"), dir.join("kept.exe"), dir.join("s.exe"));
        std::fs::write(&target, "old").unwrap();
        std::fs::write(&staged, "new").unwrap();
        swap(&target, &kept, &staged, &fs_rename).unwrap();
        assert_eq!((read(&target), read(&kept)), ("new".into(), "old".into()));
        assert!(!staged.exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_failed_second_rename_puts_the_old_file_back() {
        let dir = temp("swap-fail");
        let (target, kept, staged) = (dir.join("t.exe"), dir.join("kept.exe"), dir.join("s.exe"));
        std::fs::write(&target, "old").unwrap();
        std::fs::write(&staged, "new").unwrap();
        let calls = Cell::new(0);
        let failing = |from: &Path, to: &Path| {
            calls.set(calls.get() + 1);
            if calls.get() == 2 { Err(io::Error::other("locked")) } else { std::fs::rename(from, to) }
        };
        let err = swap(&target, &kept, &staged, &failing).unwrap_err();
        assert_eq!(err.to_string(), "locked");
        assert_eq!(read(&target), "old", "the installed file must survive a failed swap");
        assert_eq!(read(&staged), "new");
        assert!(!kept.exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_failed_first_rename_changes_nothing() {
        let dir = temp("swap-first");
        let (target, staged) = (dir.join("t.exe"), dir.join("s.exe"));
        std::fs::write(&target, "old").unwrap();
        std::fs::write(&staged, "new").unwrap();
        let failing = |_: &Path, _: &Path| Err(io::Error::other("denied"));
        assert!(swap(&target, &dir.join("kept.exe"), &staged, &failing).is_err());
        assert_eq!((read(&target), read(&staged)), ("old".into(), "new".into()));
        let _ = std::fs::remove_dir_all(dir);
    }
}

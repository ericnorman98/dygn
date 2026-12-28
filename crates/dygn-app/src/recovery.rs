//! A copy of unsaved work, so that a crash or a restart of Windows doesn't take it.

use std::fs::{self, File, TryLockError};
use std::io::{self, Read as _, Seek as _, Write as _};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use dygn_core::file::{self, EXTENSION};
use dygn_core::model::Project;

/// The copy that belongs to one running window. While the program runs it keeps the file locked,
/// so a copy that isn't locked was left behind by a program that never got to close.
pub struct Copy {
    path: PathBuf,
    file: Option<File>,
}

/// Where copies are kept for this user.
pub fn folder() -> Option<PathBuf> {
    let base = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .or_else(|| Some(std::env::home_dir()?.join(".local/state")))
    };
    Some(base?.join("Dygn").join("recovery"))
}

impl Copy {
    pub fn new(folder: &Path) -> Self {
        // Windows and Linux use the number of a process again, so it isn't enough of a name.
        let started = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let name = format!("{}-{}.{EXTENSION}", started.as_millis(), std::process::id());
        Self {
            path: folder.join(name),
            file: None,
        }
    }

    pub fn write(&mut self, text: &str) -> io::Result<()> {
        let file = match &mut self.file {
            Some(file) => file,
            none => {
                if let Some(folder) = self.path.parent() {
                    fs::create_dir_all(folder)?;
                }
                let file = File::options()
                    .read(true)
                    .write(true)
                    .create(true)
                    .truncate(false)
                    .open(&self.path)?;
                file.lock()?;
                none.insert(file)
            }
        };
        file.set_len(0)?;
        file.rewind()?;
        file.write_all(text.as_bytes())?;
        file.sync_data()
    }

    /// The work is saved, or the user doesn't want it.
    pub fn discard(&mut self) {
        if self.file.take().is_some() {
            // A copy that can't be removed is offered at the next start, which does no harm.
            let _ = fs::remove_file(&self.path);
        }
    }
}

impl Drop for Copy {
    fn drop(&mut self) {
        self.discard();
    }
}

/// Work that a stopped program left behind. Its file stays until somebody has decided about it, and
/// is locked meanwhile so that another window doesn't offer it too.
pub struct LeftBehind {
    pub project: Project,
    path: PathBuf,
    file: File,
}

impl LeftBehind {
    /// The work is safe somewhere else, or the user doesn't want it.
    pub fn remove(self) {
        drop(self.file);
        // A copy that can't be removed is offered at the next start, which does no harm.
        let _ = fs::remove_file(self.path);
    }
}

/// Everything that stopped programs left behind, the newest first. A file that can't be read as a
/// project is left alone.
pub fn left_behind(folder: &Path) -> Vec<LeftBehind> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut found: Vec<(Option<SystemTime>, LeftBehind)> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if path.extension()? != EXTENSION {
                return None;
            }
            let mut file = File::options().read(true).write(true).open(&path).ok()?;
            if matches!(file.try_lock(), Err(TryLockError::WouldBlock)) {
                return None;
            }
            let mut text = String::new();
            file.read_to_string(&mut text).ok()?;
            let project = file::from_text(&text).ok()?;
            let written = entry.metadata().and_then(|about| about.modified()).ok();
            Some((
                written,
                LeftBehind {
                    project,
                    path,
                    file,
                },
            ))
        })
        .collect();
    found.sort_by_key(|(written, _)| std::cmp::Reverse(*written));
    found.into_iter().map(|(_, work)| work).collect()
}

#[cfg(test)]
mod tests {
    use dygn_core::library::example_house;

    use super::*;

    #[test]
    fn work_is_found_after_a_crash_but_not_while_the_program_runs() {
        let folder = tempfile::tempdir().unwrap();
        let project = example_house();
        let text = file::to_text(&project).unwrap();
        let mut copy = Copy::new(folder.path());
        copy.write("something longer that was there before, and must be gone")
            .unwrap();
        copy.write(&text).unwrap();
        assert!(left_behind(folder.path()).is_empty(), "still running");
        // A crash lets go of the lock without cleaning up.
        copy.file = None;
        // Nobody answered: it is offered again, but not in two windows at once.
        for _ in 0..2 {
            let mut found = left_behind(folder.path());
            assert_eq!(found.len(), 1);
            assert_eq!(found.remove(0).project, project);
        }
        let mut found = left_behind(folder.path());
        assert!(left_behind(folder.path()).is_empty(), "offered elsewhere");
        found.remove(0).remove();
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 0);
    }

    #[test]
    fn saved_work_leaves_nothing_behind() {
        let folder = tempfile::tempdir().unwrap();
        let mut copy = Copy::new(folder.path());
        copy.write(&file::to_text(&example_house()).unwrap())
            .unwrap();
        copy.discard();
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 0);
        copy.write("damaged").unwrap();
        copy.file = None;
        assert!(left_behind(folder.path()).is_empty());
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);
    }
}

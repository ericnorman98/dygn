//! A copy of unsaved work, so that a crash or a restart of Windows doesn't take it.

use std::fs::{self, File, TryLockError};
use std::io::{self, Read as _, Seek as _, Write as _};
use std::path::{Path, PathBuf};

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
        let name = format!("{}.{EXTENSION}", std::process::id());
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

/// Takes the newest copy that a stopped program left behind, and removes them all.
pub fn take_left_behind(folder: &Path) -> Option<Project> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder).ok()?.flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|ending| ending != EXTENSION) {
            continue;
        }
        let Ok(mut file) = File::options().read(true).write(true).open(&path) else {
            continue;
        };
        if matches!(file.try_lock(), Err(TryLockError::WouldBlock)) {
            continue;
        }
        let mut text = String::new();
        let written = entry.metadata().and_then(|about| about.modified()).ok();
        if file.read_to_string(&mut text).is_ok()
            && let Ok(project) = file::from_text(&text)
        {
            found.push((written, project));
        }
        drop(file);
        let _ = fs::remove_file(&path);
    }
    found.sort_by_key(|(written, _)| *written);
    found.pop().map(|(_, project)| project)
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
        assert_eq!(take_left_behind(folder.path()), None, "still running");
        // A crash lets go of the lock without cleaning up.
        copy.file = None;
        assert_eq!(take_left_behind(folder.path()), Some(project));
        assert_eq!(take_left_behind(folder.path()), None, "offered once");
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
        assert_eq!(take_left_behind(folder.path()), None);
    }
}

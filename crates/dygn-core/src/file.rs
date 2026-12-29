//! Project files: JSON with a version, so that later versions can still read them.

use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::model::Project;

pub const EXTENSION: &str = "dygn";
/// Raise this with every new field or choice. An older Dygn then says that it is too old,
/// instead of dropping what it doesn't know.
const VERSION: u32 = 4;
/// A project with thousands of surfaces takes a few megabytes. Anything larger is another file.
const LARGEST_FILE_BYTES: u64 = 64 << 20;

#[derive(Debug, Error)]
pub enum FileError {
    #[error("{path}: {source}")]
    Io { path: PathBuf, source: io::Error },
    #[error("the file isn't a Dygn project: {0}")]
    NotAProject(serde_json::Error),
    #[error("the file was saved by a newer Dygn (format {0})")]
    TooNew(u32),
}

#[derive(Serialize)]
struct Saved<'a> {
    format: u32,
    project: &'a Project,
}

#[derive(Deserialize)]
struct Header {
    format: u32,
}

#[derive(Deserialize)]
struct Opened {
    project: Project,
}

pub fn to_text(project: &Project) -> Result<String, FileError> {
    serde_json::to_string_pretty(&Saved {
        format: VERSION,
        project,
    })
    .map_err(FileError::NotAProject)
}

pub fn from_text(text: &str) -> Result<Project, FileError> {
    let header: Header = serde_json::from_str(text).map_err(FileError::NotAProject)?;
    if header.format > VERSION {
        return Err(FileError::TooNew(header.format));
    }
    serde_json::from_str::<Opened>(text)
        .map(|o| o.project)
        .map_err(FileError::NotAProject)
}

pub fn read(path: &Path) -> Result<String, FileError> {
    let text = fs::metadata(path).and_then(|about| {
        if about.len() > LARGEST_FILE_BYTES {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        fs::read_to_string(path)
    });
    text.map_err(|source| FileError::Io {
        path: path.to_owned(),
        source,
    })
}

/// Writes beside the old file and then swaps them, so that a crash never leaves half a project.
pub fn write(text: &str, path: &Path) -> Result<(), FileError> {
    let temporary = path.with_extension(format!("{EXTENSION}.tmp"));
    let written = fs::File::create(&temporary)
        .and_then(|mut file| {
            file.write_all(text.as_bytes())?;
            file.sync_all()
        })
        .and_then(|()| fs::rename(&temporary, path));
    written.map_err(|source| {
        // What went wrong is worth more to the user than a file that couldn't be cleaned up.
        let _ = fs::remove_file(&temporary);
        FileError::Io {
            path: path.to_owned(),
            source,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::example_house;

    #[test]
    fn a_project_is_the_same_after_saving_and_opening() {
        let project = example_house();
        assert_eq!(from_text(&to_text(&project).unwrap()).unwrap(), project);
    }

    #[test]
    fn opens_a_project_from_before_windows_could_be_opened() {
        let mut project = example_house();
        let older: String = to_text(&project)
            .unwrap()
            .lines()
            .filter(|line| !line.contains("air_out_above_c"))
            .collect();
        project.operating_cases[0].air_out_above_c = None;
        assert_eq!(from_text(&older).unwrap(), project);
    }

    #[test]
    fn opens_a_project_from_before_windows_had_shades() {
        let project = example_house();
        let text = to_text(&project).unwrap();
        // Version 0.4.0 knew nothing of shades, and wrote format 3.
        assert!(!text.contains("shade\"") && !text.contains("shades\""));
        let older = text.replace("\"format\": 4", "\"format\": 3");
        assert_ne!(older, text);
        assert_eq!(from_text(&older).unwrap(), project);
    }

    #[test]
    fn a_failed_save_leaves_neither_a_half_file_nor_a_trace() {
        let folder = std::env::temp_dir().join(format!("dygn-save-{}", std::process::id()));
        // A folder with the name of the project can't be replaced by a file.
        let occupied = folder.join("a.dygn");
        fs::create_dir_all(occupied.join("inside")).unwrap();
        assert!(write("text", &occupied).is_err());
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);

        let free = folder.join("b.dygn");
        write("text", &free).unwrap();
        assert_eq!(read(&free).unwrap(), "text");
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 2);
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn refuses_newer_files_and_other_files() {
        let newer = to_text(&example_house())
            .unwrap()
            .replace("\"format\": 4", "\"format\": 5");
        assert!(matches!(from_text(&newer), Err(FileError::TooNew(5))));
        assert!(matches!(from_text("{}"), Err(FileError::NotAProject(_))));
        assert!(matches!(
            from_text("not json"),
            Err(FileError::NotAProject(_))
        ));
    }
}

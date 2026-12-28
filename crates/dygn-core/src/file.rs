//! Project files: JSON with a version, so that later versions can still read them.

use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::model::Project;

pub const EXTENSION: &str = "dygn";
const VERSION: u32 = 1;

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

pub fn open(path: &Path) -> Result<Project, FileError> {
    let text = fs::read_to_string(path).map_err(|source| FileError::Io {
        path: path.to_owned(),
        source,
    })?;
    from_text(&text)
}

/// Writes beside the old file and then swaps them, so that a crash never leaves half a project.
pub fn save(project: &Project, path: &Path) -> Result<(), FileError> {
    let text = to_text(project)?;
    let failed = |source| FileError::Io {
        path: path.to_owned(),
        source,
    };
    let temporary = path.with_extension(format!("{EXTENSION}.tmp"));
    let mut file = fs::File::create(&temporary).map_err(failed)?;
    file.write_all(text.as_bytes())
        .and_then(|()| file.sync_all())
        .map_err(failed)?;
    fs::rename(&temporary, path).map_err(failed)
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
    fn refuses_newer_files_and_other_files() {
        let newer = to_text(&example_house())
            .unwrap()
            .replace("\"format\": 1", "\"format\": 2");
        assert!(matches!(from_text(&newer), Err(FileError::TooNew(2))));
        assert!(matches!(from_text("{}"), Err(FileError::NotAProject(_))));
        assert!(matches!(
            from_text("not json"),
            Err(FileError::NotAProject(_))
        ));
    }
}

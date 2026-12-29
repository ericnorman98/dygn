//! The open project: its edits, its file and its latest calculation.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use dygn_core::climate::{Climate, LibraryPlace};
use dygn_core::compliance::{Compliance, ComplianceError, Level, check};
use dygn_core::doubts::{Doubt, doubts};
use dygn_core::file::{self, FileError};
use dygn_core::library::example_house;
use dygn_core::model::{ClimateChoice, Project};
use dygn_core::resolve::resolved;
use dygn_core::results::{Results, calculate};
use dygn_core::validate::{Finding, validate};
use gpui_kit::{AppContext as _, Context, EntityId, SharedString, Task};

use crate::recovery;
use crate::text;

const MOST_UNDO_STEPS: usize = 200;
/// Waits for a pause in the typing before calculating.
const PAUSE: Duration = Duration::from_millis(120);
/// How often unsaved work is copied, at most.
const COPY_PAUSE: Duration = Duration::from_secs(5);

/// A finished year with everything the views need, for the project as it was then.
pub struct Calculation {
    /// With the areas and thermal bridges that had to be worked out.
    pub project: Project,
    /// As it was typed in.
    pub entered: Project,
    pub climate: Climate,
    pub results: Results,
    pub rules: Result<Compliance, ComplianceError>,
    pub doubts: Vec<Doubt>,
}

pub enum Status {
    Calculating,
    Ready,
    /// The project can't be calculated until these are put right.
    Invalid(Vec<Finding>),
    Failed(SharedString),
}

pub struct Session {
    project: Project,
    saved: Project,
    /// What the file held when it was last read or written here.
    on_disk: String,
    pub path: Option<PathBuf>,
    undo: Vec<Project>,
    redo: Vec<Project>,
    /// Which field the last edit was in, so that typing in it is undone as one step.
    last_field: Option<EntityId>,
    pub status: Status,
    /// The latest finished calculation. Kept while a new one runs, so that figures don't flicker.
    pub calculation: Option<Arc<Calculation>>,
    /// Goes up when the project was replaced or rows came and went, so that forms are rebuilt.
    pub layout_version: u64,
    running: Option<Task<()>>,
    copy: Option<recovery::Copy>,
    copying: Option<Task<()>>,
}

/// Reads a weather file. When the project has moved to another computer, the file is looked for
/// beside the project.
fn read_weather(path: &str, project_file: Option<&Path>) -> Result<Vec<u8>, SharedString> {
    let error = match std::fs::read(path) {
        Ok(content) => return Ok(content),
        Err(error) => error,
    };
    // The path may have been written on another kind of system.
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let beside = project_file
        .and_then(Path::parent)
        .and_then(|folder| std::fs::read(folder.join(name)).ok());
    beside.ok_or_else(|| text::io_error("error.read_file", Path::new(path), &error))
}

fn load_climate(
    choice: &ClimateChoice,
    project_file: Option<&Path>,
) -> Result<Climate, SharedString> {
    match choice {
        ClimateChoice::Library(id) => Climate::from_library(id),
        ClimateChoice::File(path) => Climate::from_file(&read_weather(path, project_file)?),
    }
    .map_err(|error| text::climate_error(&error))
}

fn work(project: Project, project_file: Option<&Path>) -> Result<Calculation, SharedString> {
    let climate = load_climate(&project.site.climate, project_file)?;
    let entered = project;
    let project = resolved(&entered).map_err(|error| text::simulation_error(&error))?;
    let results = calculate(&project, &climate).map_err(|error| text::simulation_error(&error))?;
    let rules = check(&project, &climate, project.level);
    let doubts = doubts(&entered, &results);
    Ok(Calculation {
        project,
        entered,
        climate,
        results,
        rules,
        doubts,
    })
}

impl Session {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let project = example_house();
        let mut session = Self {
            saved: project.clone(),
            project,
            on_disk: String::new(),
            path: None,
            undo: Vec::new(),
            redo: Vec::new(),
            last_field: None,
            status: Status::Calculating,
            calculation: None,
            layout_version: 0,
            running: None,
            copy: None,
            copying: None,
        };
        session.recalculate(cx);
        session
    }

    pub fn project(&self) -> &Project {
        &self.project
    }

    pub fn has_unsaved_changes(&self) -> bool {
        self.project != self.saved
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Keeps a copy of unsaved work in this folder from now on.
    pub fn keep_copies_in(&mut self, folder: &Path) {
        self.copy = Some(recovery::Copy::new(folder));
    }

    /// Changes one field. Further changes to the same field join the same undo step, until the
    /// user leaves it.
    pub fn edit_field(
        &mut self,
        field: EntityId,
        change: impl FnOnce(&mut Project),
        cx: &mut Context<Self>,
    ) {
        let joins = self.last_field == Some(field) && !self.undo.is_empty();
        if self.apply(change, !joins, cx) {
            self.last_field = Some(field);
        }
    }

    pub fn leave_field(&mut self) {
        self.last_field = None;
    }

    /// Adds, removes or swaps something, so that the forms have to be rebuilt.
    pub fn edit_layout(&mut self, change: impl FnOnce(&mut Project), cx: &mut Context<Self>) {
        if self.apply(change, true, cx) {
            self.last_field = None;
            self.layout_version += 1;
        }
    }

    fn apply(
        &mut self,
        change: impl FnOnce(&mut Project),
        new_step: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut changed = self.project.clone();
        change(&mut changed);
        // The weather follows the building to its municipality. A file of the engineer's own stays.
        let site = &mut changed.site;
        if site.municipality != self.project.site.municipality
            && let ClimateChoice::Library(id) = &mut site.climate
            && let Some(place) = LibraryPlace::nearest_to(&site.municipality)
        {
            place.id.clone_into(id);
        }
        if changed == self.project {
            return false;
        }
        let before = std::mem::replace(&mut self.project, changed);
        if new_step {
            self.undo.push(before);
            if self.undo.len() > MOST_UNDO_STEPS {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        self.recalculate(cx);
        true
    }

    pub fn undo(&mut self, cx: &mut Context<Self>) {
        if let Some(earlier) = self.undo.pop() {
            self.redo
                .push(std::mem::replace(&mut self.project, earlier));
            self.project_replaced(cx);
        }
    }

    pub fn redo(&mut self, cx: &mut Context<Self>) {
        if let Some(later) = self.redo.pop() {
            self.undo.push(std::mem::replace(&mut self.project, later));
            self.project_replaced(cx);
        }
    }

    fn project_replaced(&mut self, cx: &mut Context<Self>) {
        self.last_field = None;
        self.layout_version += 1;
        self.recalculate(cx);
    }

    fn start_with(
        &mut self,
        project: Project,
        file: Option<(PathBuf, String)>,
        cx: &mut Context<Self>,
    ) {
        let (path, on_disk) = file.unzip();
        self.saved = project.clone();
        self.project = project;
        self.path = path;
        self.on_disk = on_disk.unwrap_or_default();
        self.undo.clear();
        self.redo.clear();
        self.calculation = None;
        self.project_replaced(cx);
    }

    pub fn start_new(&mut self, cx: &mut Context<Self>) {
        self.start_with(example_house(), None, cx);
    }

    /// Opens work that a stopped program left behind. It counts as unsaved. Returns whether this
    /// window has a copy of its own now, so that the old one isn't needed.
    pub fn recover(&mut self, project: Project, cx: &mut Context<Self>) -> bool {
        self.start_with(project, None, cx);
        self.saved = example_house();
        self.write_copy()
    }

    pub fn open(&mut self, path: &Path, cx: &mut Context<Self>) -> Result<(), FileError> {
        let text = file::read(path)?;
        let project = file::from_text(&text)?;
        self.start_with(project, Some((path.to_owned(), text)), cx);
        Ok(())
    }

    pub fn save(&mut self, path: &Path, cx: &mut Context<Self>) -> Result<(), FileError> {
        let text = file::to_text(&self.project)?;
        file::write(&text, path)?;
        self.saved = self.project.clone();
        self.on_disk = text;
        self.path = Some(path.to_owned());
        self.last_field = None;
        self.copy_unsaved_work(cx);
        cx.notify();
        Ok(())
    }

    /// Whether somebody else has changed the open file since it was read or written here.
    pub fn is_changed_on_disk(&self) -> bool {
        let text = self.path.as_deref().map(file::read);
        matches!(text, Some(Ok(text)) if text != self.on_disk)
    }

    pub fn set_level(&mut self, level: Level, cx: &mut Context<Self>) {
        if self.apply(|project| project.level = Some(level), true, cx) {
            self.last_field = None;
        }
    }

    fn copy_unsaved_work(&mut self, cx: &mut Context<Self>) {
        let Some(copy) = &mut self.copy else { return };
        if self.project == self.saved {
            self.copying = None;
            copy.discard();
        } else if self.copying.is_none() {
            self.copying = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(COPY_PAUSE).await;
                let _ = this.update(cx, |session, _| {
                    session.copying = None;
                    // The copy is a safety net. Without it, the program works as well.
                    session.write_copy();
                });
            }));
        }
    }

    fn write_copy(&mut self) -> bool {
        let Some(copy) = &mut self.copy else {
            return false;
        };
        file::to_text(&self.project).is_ok_and(|text| copy.write(&text).is_ok())
    }

    /// The user has saved, or chosen not to.
    pub fn discard_copy(&mut self) {
        self.copying = None;
        if let Some(copy) = &mut self.copy {
            copy.discard();
        }
    }

    pub fn recalculate(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        self.copy_unsaved_work(cx);
        let findings = validate(&self.project);
        if !findings.is_empty() {
            self.running = None;
            self.status = Status::Invalid(findings);
            return;
        }
        self.status = Status::Calculating;
        let (project, path) = (self.project.clone(), self.path.clone());
        // Replacing the task drops the one before it, so an old answer never lands on a new project.
        self.running = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PAUSE).await;
            let outcome = cx
                .background_spawn(async move { work(project, path.as_deref()) })
                .await;
            // The window can have closed in the meantime; then nobody needs the answer.
            let _ = this.update(cx, |session, cx| {
                match outcome {
                    Ok(calculation) => {
                        session.calculation = Some(Arc::new(calculation));
                        session.status = Status::Ready;
                    }
                    Err(message) => {
                        session.calculation = None;
                        session.status = Status::Failed(message);
                    }
                }
                cx.notify();
            });
        }));
    }
}

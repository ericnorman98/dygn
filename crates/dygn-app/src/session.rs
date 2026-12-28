//! The open project: its edits, its file and its latest calculation.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use dygn_core::climate::{Climate, LibraryPlace};
use dygn_core::compliance::{Compliance, ComplianceError, Level, check};
use dygn_core::file::{self, FileError};
use dygn_core::library::example_house;
use dygn_core::model::{ClimateChoice, Project};
use dygn_core::results::{Results, calculate};
use dygn_core::validate::{Finding, validate};
use gpui_kit::{AppContext as _, Context, SharedString, Task};

use crate::text;

const MOST_UNDO_STEPS: usize = 200;
/// Waits for a pause in the typing before calculating.
const PAUSE: Duration = Duration::from_millis(120);

/// A finished year with everything the views need, for the project as it was then.
pub struct Calculation {
    pub project: Project,
    pub climate: Climate,
    pub results: Results,
    pub rules: Result<Compliance, ComplianceError>,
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
    pub path: Option<PathBuf>,
    undo: Vec<Project>,
    redo: Vec<Project>,
    /// Which field the last edit was in, so that typing in it is undone as one step.
    last_field: Option<String>,
    pub status: Status,
    /// The latest finished calculation. Kept while a new one runs, so that figures don't flicker.
    pub calculation: Option<Arc<Calculation>>,
    /// Goes up when the project was replaced or rows came and went, so that forms are rebuilt.
    pub layout_version: u64,
    running: Option<Task<()>>,
}

fn load_climate(choice: &ClimateChoice) -> Result<Climate, SharedString> {
    match choice {
        ClimateChoice::Library(id) => Climate::from_library(id),
        ClimateChoice::File(path) => {
            let content = std::fs::read_to_string(path)
                .map_err(|error| text::io_error("error.read_file", Path::new(path), &error))?;
            Climate::from_epw(&content)
        }
    }
    .map_err(|error| text::climate_error(&error))
}

fn work(project: Project) -> Result<Calculation, SharedString> {
    let climate = load_climate(&project.site.climate)?;
    let results = calculate(&project, &climate).map_err(|_| text::tr("error.simulation"))?;
    let rules = check(&project, &climate, project.level);
    Ok(Calculation {
        project,
        climate,
        results,
        rules,
    })
}

impl Session {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let project = example_house();
        let mut session = Self {
            saved: project.clone(),
            project,
            path: None,
            undo: Vec::new(),
            redo: Vec::new(),
            last_field: None,
            status: Status::Calculating,
            calculation: None,
            layout_version: 0,
            running: None,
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

    /// Changes one field. Further changes to the same field join the same undo step.
    pub fn edit_field(
        &mut self,
        field: &str,
        change: impl FnOnce(&mut Project),
        cx: &mut Context<Self>,
    ) {
        let joins = self.last_field.as_deref() == Some(field) && !self.undo.is_empty();
        if self.apply(change, !joins, cx) {
            self.last_field = Some(field.to_owned());
        }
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

    fn start_with(&mut self, project: Project, path: Option<PathBuf>, cx: &mut Context<Self>) {
        self.saved = project.clone();
        self.project = project;
        self.path = path;
        self.undo.clear();
        self.redo.clear();
        self.calculation = None;
        self.project_replaced(cx);
    }

    pub fn start_new(&mut self, cx: &mut Context<Self>) {
        self.start_with(example_house(), None, cx);
    }

    pub fn open(&mut self, path: &Path, cx: &mut Context<Self>) -> Result<(), FileError> {
        let project = file::open(path)?;
        self.start_with(project, Some(path.to_owned()), cx);
        Ok(())
    }

    pub fn save(&mut self, path: &Path, cx: &mut Context<Self>) -> Result<(), FileError> {
        file::save(&self.project, path)?;
        self.saved = self.project.clone();
        self.path = Some(path.to_owned());
        cx.notify();
        Ok(())
    }

    pub fn set_level(&mut self, level: Level, cx: &mut Context<Self>) {
        if self.apply(|project| project.level = Some(level), true, cx) {
            self.last_field = None;
        }
    }

    fn recalculate(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let findings = validate(&self.project);
        if !findings.is_empty() {
            self.running = None;
            self.status = Status::Invalid(findings);
            return;
        }
        self.status = Status::Calculating;
        let project = self.project.clone();
        // Replacing the task drops the one before it, so an old answer never lands on a new project.
        self.running = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PAUSE).await;
            let outcome = cx.background_spawn(async move { work(project) }).await;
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

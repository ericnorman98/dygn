//! The open project: its edits, its file and its latest calculation.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use dygn_core::climate::{Climate, LibraryPlace};
use dygn_core::compliance::{Compliance, ComplianceError, Level, check};
use dygn_core::doubts::{Doubt, doubts};
use dygn_core::file::{self, FileError};
use dygn_core::library::{Start, example_house};
use dygn_core::model::{ClimateChoice, Exposure, Part, Project};
use dygn_core::resolve::resolved;
use dygn_core::results::{Results, calculate};
use dygn_core::validate::{Finding, Problem, validate};
use gpui_kit::{AppContext as _, Context, SharedString, Task};

use crate::nav::{Page, Target};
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

/// The project before or after an edit.
struct Step {
    project: Project,
    /// Where the edit was made, so that undoing it can show what changed.
    at: Option<Target>,
    /// What going back does to the rows of a table.
    rows: Option<(Page, String, RowChange)>,
}

/// What happened to the rows of a table.
#[derive(Clone, Copy)]
pub enum RowChange {
    Removed(usize),
    /// It changed places with the one above.
    Raised(usize),
    /// A row that was removed is back.
    Returned(usize),
}

impl RowChange {
    fn reversed(self) -> Self {
        match self {
            Self::Removed(index) => Self::Returned(index),
            Self::Returned(index) => Self::Removed(index),
            Self::Raised(index) => Self::Raised(index),
        }
    }

    /// Where a row is afterwards. `None` when it is gone.
    fn moved(self, row: usize) -> Option<usize> {
        match self {
            Self::Removed(index) if row == index => None,
            Self::Removed(index) if row > index => Some(row - 1),
            Self::Raised(index) if row == index => Some(row - 1),
            Self::Raised(index) if row + 1 == index => Some(row + 1),
            Self::Returned(index) if row >= index => Some(row + 1),
            Self::Removed(_) | Self::Raised(_) | Self::Returned(_) => Some(row),
        }
    }
}

pub struct Session {
    project: Project,
    saved: Project,
    /// What the file held when it was last read or written here.
    on_disk: String,
    pub path: Option<PathBuf>,
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// Which field the last edit was in, so that typing in it is undone as one step.
    last_field: Option<Target>,
    /// What was typed that is no value. It stays until the user has put it right.
    unreadable: Vec<(Target, String)>,
    /// Where the window goes next. It is kept here since the page that asks may be gone by then.
    next: Option<Target>,
    pub status: Status,
    /// The latest finished calculation. Kept while a new one runs, so that figures don't flicker.
    pub calculation: Option<Arc<Calculation>>,
    /// The first calculation since the project was opened or saved, to compare with.
    pub baseline: Option<Arc<Calculation>>,
    /// Whether the project has been a whole building since it was opened or saved. One that is
    /// typed in from nothing has no earlier result worth comparing with.
    is_comparable: bool,
    /// Goes up when the project was replaced or rows came and went, so that forms are rebuilt.
    pub layout_version: u64,
    running: Option<Task<()>>,
    copy: Option<recovery::Copy>,
    copying: Option<Task<()>>,
}

/// Turns windows along with the wall or roof that they sit in. `start` is the project before the
/// user came to the field, and tells which windows faced the same way as their wall. What a
/// half-typed number passes on the way there says nothing about that.
fn turn_windows(start: &Project, before: &Project, changed: &mut Project) {
    let facing = |part: Option<&Part>| match part.map(|part| part.exposure) {
        Some(Exposure::Outdoor(orientation)) => Some(orientation),
        _ => None,
    };
    if start.zones.len() != changed.zones.len() || before.zones.len() != changed.zones.len() {
        return;
    }
    let zones = start.zones.iter().zip(&before.zones);
    for ((start, before), zone) in zones.zip(&mut changed.zones) {
        let count = zone.parts.len();
        if start.parts.len() != count || before.parts.len() != count {
            continue;
        }
        for (window, at_start) in zone.windows.iter_mut().zip(&start.windows) {
            let Some(wall) = window
                .sits_in
                .filter(|_| window.sits_in == at_start.sits_in)
            else {
                continue;
            };
            let followed = facing(start.parts.get(wall)) == Some(at_start.orientation);
            let new = facing(zone.parts.get(wall));
            if followed
                && let Some(new) = new
                && facing(before.parts.get(wall)) != Some(new)
            {
                window.orientation = new;
            }
        }
    }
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
            unreadable: Vec::new(),
            next: None,
            status: Status::Calculating,
            calculation: None,
            baseline: None,
            is_comparable: true,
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
        let mut steps = self.undo.iter().rev();
        steps.any(|step| step.project != self.project)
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
        field: &Target,
        change: impl FnOnce(&mut Project),
        cx: &mut Context<Self>,
    ) {
        let joins = self.is_editing(field) && !self.undo.is_empty();
        if self.apply(change, !joins, Some(field.clone()), cx) {
            self.last_field = Some(field.clone());
        }
    }

    /// Asks the window to show a place.
    pub fn go_to(&mut self, target: impl Into<Target>, cx: &mut Context<Self>) {
        self.next = Some(target.into());
        cx.notify();
    }

    pub fn take_next(&mut self) -> Option<Target> {
        self.next.take()
    }

    /// What was typed in fields without being a value, and where.
    pub fn unreadable(&self) -> &[(Target, String)] {
        &self.unreadable
    }

    pub fn unreadable_at(&self, field: &Target) -> Option<&str> {
        let mut texts = self.unreadable.iter();
        texts
            .find(|(at, _)| at == field)
            .map(|(_, text)| text.as_str())
    }

    /// Remembers a text that is no value, or forgets it when the field holds one again.
    pub fn set_unreadable(&mut self, field: &Target, text: Option<String>, cx: &mut Context<Self>) {
        if self.unreadable_at(field) == text.as_deref() {
            return;
        }
        self.unreadable.retain(|(at, _)| at != field);
        self.unreadable
            .extend(text.map(|text| (field.clone(), text)));
        cx.notify();
    }

    /// Forgets a text that is no value, and has the field show the project again.
    pub fn forget_unreadable(&mut self, field: &Target, cx: &mut Context<Self>) {
        self.unreadable.retain(|(at, _)| at != field);
        self.layout_version += 1;
        cx.notify();
    }

    /// Forgets texts in fields that the page no longer has.
    pub fn keep_unreadable_in(&mut self, page: Page, has_field: impl Fn(&str) -> bool) {
        self.unreadable.retain(|(at, _)| {
            at.page != page || at.field.as_ref().is_some_and(|field| has_field(field))
        });
    }

    /// Every place with something wrong, first the texts that are no values.
    pub fn faults(&self) -> impl Iterator<Item = Target> {
        let findings = match &self.status {
            Status::Invalid(findings) => findings.as_slice(),
            _ => &[],
        };
        let unreadable = self.unreadable.iter().map(|(at, _)| at.clone());
        unreadable.chain(findings.iter().map(Target::of))
    }

    /// Whether nothing is wrong, except that something hasn't been filled in yet.
    pub fn is_incomplete(&self) -> bool {
        let Status::Invalid(findings) = &self.status else {
            return false;
        };
        let is_missing = |finding: &Finding| {
            matches!(finding.problem, Problem::Missing(_) | Problem::NoEnvelope)
        };
        self.unreadable.is_empty() && findings.iter().all(is_missing)
    }

    pub fn first_fault(&self) -> Option<Target> {
        self.faults().next()
    }

    /// What is wrong with the value in a field.
    pub fn finding_at(&self, field: &Target) -> Option<&Finding> {
        let Status::Invalid(findings) = &self.status else {
            return None;
        };
        findings
            .iter()
            .find(|finding| Target::of(finding) == *field)
    }

    /// Whether the next change of the field joins the step before it.
    pub fn is_editing(&self, field: &Target) -> bool {
        self.last_field.as_ref() == Some(field)
    }

    pub fn leave_field(&mut self) {
        self.last_field = None;
    }

    /// Adds, removes or swaps something, so that the forms have to be rebuilt.
    pub fn edit_layout(&mut self, change: impl FnOnce(&mut Project), cx: &mut Context<Self>) {
        self.edit_layout_at(None, change, cx);
    }

    /// The same, for a change that undo can show the place of.
    pub fn edit_layout_at(
        &mut self,
        at: Option<Target>,
        change: impl FnOnce(&mut Project),
        cx: &mut Context<Self>,
    ) {
        if self.apply(change, true, at, cx) {
            self.last_field = None;
            self.layout_version += 1;
        }
    }

    /// Changes something and shows it.
    pub fn edit_then_go(
        &mut self,
        target: impl Into<Target>,
        change: impl FnOnce(&mut Project),
        cx: &mut Context<Self>,
    ) {
        let target = target.into();
        self.edit_layout_at(Some(target.clone()), change, cx);
        self.go_to(target, cx);
    }

    /// Removes or moves a row of a table on a page. What was typed in the other rows goes along.
    pub fn edit_rows(
        &mut self,
        page: Page,
        table: &str,
        column: Option<&str>,
        moved: RowChange,
        change: impl FnOnce(&mut Project),
        cx: &mut Context<Self>,
    ) {
        self.move_unreadable(page, table, moved);
        let index = match moved {
            RowChange::Removed(index) | RowChange::Returned(index) => index,
            RowChange::Raised(index) => index.saturating_sub(1),
        };
        let target = column.map_or_else(
            || Target::row(page, table, index),
            |column| Target::field(page, format!("{table}-{index}-{column}")),
        );
        let version = self.layout_version;
        self.edit_then_go(target, change, cx);
        if self.layout_version != version
            && let Some(step) = self.undo.last_mut()
        {
            step.rows = Some((page, table.to_owned(), moved.reversed()));
        }
    }

    /// Lets the texts that are no values follow their rows.
    fn move_unreadable(&mut self, page: Page, table: &str, moved: RowChange) {
        let texts = std::mem::take(&mut self.unreadable).into_iter();
        let texts = texts.filter_map(|(at, text)| {
            let field = at.field.as_deref().unwrap_or_default();
            let mut names = field.splitn(3, '-');
            let row = match (names.next(), names.next(), names.next()) {
                (Some(name), Some(row), Some(rest)) if at.page == page && name == table => {
                    row.parse().ok().map(|row: usize| (row, rest))
                }
                _ => None,
            };
            let Some((row, rest)) = row else {
                return Some((at, text));
            };
            let field = format!("{table}-{}-{rest}", moved.moved(row)?);
            Some((Target::field(page, field), text))
        });
        self.unreadable = texts.collect();
    }

    fn apply(
        &mut self,
        change: impl FnOnce(&mut Project),
        new_step: bool,
        at: Option<Target>,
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
        let start = self.undo.last().filter(|_| !new_step);
        let start = start.map_or(&self.project, |step| &step.project);
        turn_windows(start, &self.project, &mut changed);
        if changed == self.project {
            return false;
        }
        let before = std::mem::replace(&mut self.project, changed);
        if new_step {
            self.undo.push(Step {
                project: before,
                at,
                rows: None,
            });
            if self.undo.len() > MOST_UNDO_STEPS {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        self.recalculate(cx);
        true
    }

    pub fn undo(&mut self, cx: &mut Context<Self>) {
        // What was typed and taken back again left a step that changes nothing.
        while let Some(step) = self.undo.pop() {
            if step.project != self.project {
                let step = self.exchange(step, cx);
                self.redo.push(step);
                return;
            }
        }
    }

    pub fn redo(&mut self, cx: &mut Context<Self>) {
        if let Some(step) = self.redo.pop() {
            let step = self.exchange(step, cx);
            self.undo.push(step);
        }
    }

    /// Puts the project of a step in place, shows where it differs, and returns the way back.
    fn exchange(&mut self, step: Step, cx: &mut Context<Self>) -> Step {
        let project = std::mem::replace(&mut self.project, step.project);
        self.next = step.at.clone();
        // A text elsewhere that is no value is still there to be put right.
        if let Some((page, table, moved)) = &step.rows {
            self.move_unreadable(*page, table, *moved);
        }
        self.unreadable
            .retain(|(at, _)| Some(at) != step.at.as_ref());
        self.project_replaced(cx);
        Step {
            project,
            at: step.at,
            rows: step
                .rows
                .map(|(page, table, moved)| (page, table, moved.reversed())),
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
        self.unreadable.clear();
        self.calculation = None;
        self.baseline = None;
        self.is_comparable = true;
        self.project_replaced(cx);
    }

    pub fn start_new(&mut self, start: Start, cx: &mut Context<Self>) {
        self.start_with(start.project(), None, cx);
        self.is_comparable = matches!(start, Start::Example);
        self.next = Some(match start {
            Start::Example => Page::Project.into(),
            _ => Target::field(Page::Project, "project_name"),
        });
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
        let is_current = matches!(self.status, Status::Ready);
        self.baseline = self.calculation.clone().filter(|_| is_current);
        self.is_comparable = true;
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
        if self.apply(
            |project| project.level = Some(level),
            true,
            Some(Page::Rules.into()),
            cx,
        ) {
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
                        let calculation = Arc::new(calculation);
                        if session.is_comparable {
                            session.baseline.get_or_insert_with(|| calculation.clone());
                        }
                        session.calculation = Some(calculation);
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

#[cfg(test)]
mod tests {
    use dygn_core::solar::Orientation;

    use super::*;

    #[test]
    fn a_row_is_found_again_after_the_others_have_moved() {
        let after = |change: RowChange| [0, 1, 2, 3].map(|row| change.moved(row));
        assert_eq!(
            after(RowChange::Removed(1)),
            [Some(0), None, Some(1), Some(2)]
        );
        assert_eq!(
            after(RowChange::Raised(2)),
            [Some(0), Some(2), Some(1), Some(3)]
        );
        assert_eq!(
            after(RowChange::Returned(1)),
            [Some(0), Some(2), Some(3), Some(4)]
        );
        for change in [
            RowChange::Removed(1),
            RowChange::Raised(2),
            RowChange::Returned(1),
        ] {
            let there_and_back = change.moved(3).and_then(|row| change.reversed().moved(row));
            assert_eq!(there_and_back, Some(3));
        }
    }

    #[test]
    fn windows_turn_with_the_wall_they_sit_in() {
        let mut start = example_house();
        let zone = &mut start.zones[0];
        let facing = |azimuth_deg| Orientation {
            azimuth_deg,
            tilt_deg: 90.0,
        };
        zone.parts[0].exposure = Exposure::Outdoor(facing(180.0));
        zone.parts[1].exposure = Exposure::Outdoor(facing(180.0));
        zone.windows.truncate(4);
        for (window, (sits_in, azimuth_deg)) in zone.windows.iter_mut().zip([
            (Some(0), 180.0),
            // Turned on purpose, to what the user passes on the way to 170.
            (Some(0), 17.0),
            (Some(1), 180.0),
            (None, 180.0),
        ]) {
            window.sits_in = sits_in;
            window.orientation = facing(azimuth_deg);
        }
        let azimuths = |project: &Project| {
            let windows = project.zones[0].windows.iter();
            windows
                .map(|window| window.orientation.azimuth_deg)
                .collect::<Vec<_>>()
        };
        let mut now = start.clone();
        for typed in [1.0, 17.0, 170.0] {
            let mut changed = now.clone();
            changed.zones[0].parts[0].exposure = Exposure::Outdoor(facing(typed));
            turn_windows(&start, &now, &mut changed);
            assert_eq!(azimuths(&changed), [typed, 17.0, 180.0, 180.0]);
            now = changed;
        }
        // Another change leaves the windows alone, also one that turns a window by itself.
        let mut changed = now.clone();
        changed.zones[0].windows[0].orientation = facing(90.0);
        turn_windows(&now, &now, &mut changed);
        assert_eq!(azimuths(&changed), [90.0, 17.0, 180.0, 180.0]);
    }
}

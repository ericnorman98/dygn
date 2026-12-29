//! Forms: sections of fields and tables, built from the project by `pages`.

use std::cell::Cell as Flag;
use std::rc::Rc;

use dygn_core::model::Project;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{
    Disableable as _, IconName, Sizable as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Action, AnyElement, AnyView, App, AppContext as _, Bounds, Context, Entity, FocusHandle,
    Focusable, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    Render, RenderOnce, ScrollHandle, SharedString, Styled as _, Subscription, Window, canvas, div,
    px,
};
use rust_i18n::t;

use crate::fields::{ChoiceField, Description, Lens, Numeric, Options, TextField, label, lens};
use crate::nav::{Page, Target};
use crate::session::{RowChange, Session, Status};
use crate::text::{self, tr};
use crate::theme::palette;

pub type Edit = Rc<dyn Fn(&mut Project)>;
type Shown = Rc<dyn Fn(&Project) -> String>;
type Switch = Rc<dyn Fn(&mut Project, bool)>;

pub enum Cell {
    Field {
        view: AnyView,
        /// Text fields have notes about what is wrong.
        text: Option<Entity<TextField>>,
        reveal: Rc<Flag<bool>>,
    },
    /// Worked out from the other fields.
    Computed {
        name: SharedString,
        value: Shown,
        is_in_table: bool,
    },
    /// Turns an optional part of the project on or off.
    Toggle {
        key: SharedString,
        name: SharedString,
        focus: FocusHandle,
        reveal: Rc<Flag<bool>>,
        is_on: Rc<dyn Fn(&Project) -> bool>,
        set: Switch,
    },
    Empty,
    /// The cell before it in the row reaches over this column too.
    Covered,
}

pub struct Column {
    title: SharedString,
    weight: f32,
}

pub struct Row {
    pub cells: Vec<Cell>,
    pub up: Option<Edit>,
    /// Adds the same thing again, last in the table.
    pub copy: Option<Edit>,
    pub remove: Edit,
}

/// Something on a page that can have the focus. What the toolkit gives a focus of its own stands in
/// a box, and the box hands the focus on.
pub struct Stop {
    pub key: SharedString,
    pub focus: FocusHandle,
    text: Option<Entity<TextField>>,
    reveal: Rc<Flag<bool>>,
}

impl Stop {
    /// Gives it the focus, in sight and with its text selected.
    pub fn enter(&self, window: &mut Window, cx: &mut App) {
        self.reveal.set(true);
        window.focus(&self.focus, cx);
        if let Some(text) = &self.text {
            let text = text.clone();
            text.update(cx, |text, cx| text.select_all(window, cx));
        }
    }

    /// The table, the row and the column of a field in a table.
    pub fn in_table(&self) -> Option<(&str, usize, &str)> {
        let mut names = self.key.splitn(3, '-');
        let (table, row) = (names.next()?, names.next()?.parse().ok()?);
        Some((table, row, names.next()?))
    }
}

pub enum Section {
    Fields {
        title: SharedString,
        hint: Option<SharedString>,
        cells: Vec<Cell>,
    },
    Table {
        key: &'static str,
        hint: SharedString,
        columns: Vec<Column>,
        rows: Vec<Row>,
        add: Edit,
        add_focus: FocusHandle,
        reveal: Rc<Flag<bool>>,
    },
    /// Where something is used, with ways there.
    Links {
        title: SharedString,
        links: Vec<(SharedString, Target)>,
    },
    /// Other ways to fill in what is above.
    Actions(Vec<(SharedString, Box<dyn Action>)>),
    /// Something that isn't a field, such as a drawing.
    View {
        title: SharedString,
        hint: SharedString,
        view: AnyView,
    },
}

/// Makes the cells of a form. Everything it makes reads and writes through the session.
pub struct Builder<'a> {
    pub page: Page,
    pub session: &'a Entity<Session>,
    pub window: &'a mut Window,
    pub cx: &'a mut App,
    pub sections: Vec<Section>,
    /// What can have the focus, so that it can be given back when the form is built again.
    pub stops: Vec<Stop>,
    /// Set while making a table row. Rows have no labels, and their fields need keys of their own.
    row: Option<TableRow>,
}

struct TableRow {
    table: &'static str,
    index: usize,
    /// The columns by name, with the unit of each one once it is known.
    columns: Vec<(String, SharedString)>,
}

impl<'a> Builder<'a> {
    pub fn new(
        page: Page,
        session: &'a Entity<Session>,
        window: &'a mut Window,
        cx: &'a mut App,
    ) -> Self {
        Self {
            page,
            session,
            window,
            cx,
            sections: Vec::new(),
            stops: Vec::new(),
            row: None,
        }
    }

    fn describe(&mut self, key: &str, unit: &str) -> Description {
        let mut full_key = key.to_owned();
        let mut spoken_row = None;
        let mut shows_unit = true;
        if let Some(row) = &mut self.row {
            full_key = format!("{}-{}-{key}", row.table, row.index);
            spoken_row = Some(
                t!("problem.row", number = row.index + 1)
                    .to_lowercase()
                    .into(),
            );
            // The heading of the column has the unit, so that there is room for the figures.
            if let Some((_, heading)) = row.columns.iter_mut().find(|(name, _)| name == key) {
                *heading = unit.to_owned().into();
                shows_unit = false;
            }
        }
        Description {
            at: Target::field(self.page, full_key),
            name: tr(&format!("field.{key}")),
            row: spoken_row,
            unit: (!unit.is_empty()).then(|| unit.to_owned().into()),
            shows_unit,
            reveal: Rc::default(),
        }
    }

    fn field<V: Focusable + Render>(
        &mut self,
        key: SharedString,
        reveal: Rc<Flag<bool>>,
        field: &Entity<V>,
        text: Option<Entity<TextField>>,
    ) -> Cell {
        self.stops.push(Stop {
            key,
            focus: field.focus_handle(self.cx),
            text: text.clone(),
            reveal: reveal.clone(),
        });
        Cell::Field {
            view: field.clone().into(),
            text,
            reveal,
        }
    }

    /// Makes a text field of one of the kinds.
    fn text_field(
        &mut self,
        key: &str,
        unit: &str,
        make: impl FnOnce(Description, &Entity<Session>, &mut Window, &mut App) -> Entity<TextField>,
    ) -> Cell {
        let description = self.describe(key, unit);
        let (key, reveal) = (description.key(), description.reveal.clone());
        let field = make(description, self.session, self.window, self.cx);
        self.field(key, reveal, &field, Some(field.clone()))
    }

    pub fn number<N, F>(&mut self, key: &str, unit: &str, scale: f64, find: F) -> Cell
    where
        N: Numeric,
        F: for<'x> Fn(&'x mut Project) -> Option<&'x mut N> + 'static,
    {
        self.text_field(key, unit, |description, session, window, cx| {
            TextField::number(description, scale, lens(find), session, window, cx)
        })
    }

    /// A size that has to be typed in. Until then the field is empty.
    pub fn size<F>(&mut self, key: &str, unit: &str, scale: f64, find: F) -> Cell
    where
        F: for<'x> Fn(&'x mut Project) -> Option<&'x mut f64> + 'static,
    {
        self.text_field(key, unit, |description, session, window, cx| {
            TextField::size(description, scale, lens(find), session, window, cx)
        })
    }

    pub fn direction<F>(&mut self, key: &str, find: F) -> Cell
    where
        F: for<'x> Fn(&'x mut Project) -> Option<&'x mut f64> + 'static,
    {
        self.text_field(key, "", |description, session, window, cx| {
            TextField::direction(description, lens(find), session, window, cx)
        })
    }

    pub fn text<F>(&mut self, key: &str, find: F) -> Cell
    where
        F: for<'x> Fn(&'x mut Project) -> Option<&'x mut String> + 'static,
    {
        self.text_field(key, "", |description, session, window, cx| {
            TextField::text(description, lens(find), session, window, cx)
        })
    }

    pub fn day<F>(&mut self, key: &str, find: F) -> Cell
    where
        F: for<'x> Fn(&'x mut Project) -> Option<&'x mut u16> + 'static,
    {
        self.text_field(key, "", |description, session, window, cx| {
            TextField::day(description, lens(find), session, window, cx)
        })
    }

    pub fn hour<F>(&mut self, key: &str, find: F) -> Cell
    where
        F: for<'x> Fn(&'x mut Project) -> Option<&'x mut u8> + 'static,
    {
        self.text_field(key, "", |description, session, window, cx| {
            TextField::hour(description, lens(find), session, window, cx)
        })
    }

    pub fn choice<T, F>(&mut self, key: &str, options: Options<T>, find: F) -> Cell
    where
        T: Clone + 'static,
        F: for<'x> Fn(&'x mut Project) -> Option<&'x mut T> + 'static,
    {
        let description = self.describe(key, "");
        let (key, reveal) = (description.key(), description.reveal.clone());
        let field = ChoiceField::build(
            description,
            options,
            lens(find),
            self.session,
            self.window,
            self.cx,
        );
        self.field(key, reveal, &field, None)
    }

    pub fn computed(&mut self, key: &str, value: impl Fn(&Project) -> String + 'static) -> Cell {
        Cell::Computed {
            name: tr(&format!("field.{key}")),
            value: Rc::new(value),
            is_in_table: self.row.is_some(),
        }
    }

    /// A choice between yes and no that is made up of other values.
    pub fn toggle(
        &mut self,
        key: &str,
        is_on: impl Fn(&Project) -> bool + 'static,
        set: impl Fn(&mut Project, bool) + 'static,
    ) -> Cell {
        let description = self.describe(key, "");
        let (key, reveal) = (description.key(), description.reveal);
        Cell::Toggle {
            focus: self.boxed(key.clone(), reveal.clone()),
            reveal,
            key,
            name: description.name,
            is_on: Rc::new(is_on),
            set: Rc::new(set),
        }
    }

    /// Makes a stop of something that the toolkit gives a focus of its own.
    fn boxed(&mut self, key: SharedString, reveal: Rc<Flag<bool>>) -> FocusHandle {
        let focus = self.cx.focus_handle();
        self.stops.push(Stop {
            key,
            focus: focus.clone(),
            text: None,
            reveal,
        });
        focus
    }

    /// Turns an optional value on, starting at `initial`, or off.
    pub fn optional<T, F>(&mut self, key: &str, initial: T, find: F) -> Cell
    where
        T: Clone + 'static,
        F: for<'x> Fn(&'x mut Project) -> Option<&'x mut Option<T>> + 'static,
    {
        let description = self.describe(key, "");
        let (key, name, reveal) = (description.key(), description.name, description.reveal);
        let find: Lens<Option<T>> = lens(find);
        let current = find.clone();
        Cell::Toggle {
            focus: self.boxed(key.clone(), reveal.clone()),
            reveal,
            key,
            name,
            is_on: Rc::new(move |project| {
                current(&mut project.clone()).is_some_and(|value| value.is_some())
            }),
            set: Rc::new(move |project, on| {
                if let Some(value) = find(project) {
                    *value = on.then(|| initial.clone());
                }
            }),
        }
    }

    pub fn fields(&mut self, title: &str, cells: Vec<Cell>) {
        self.sections.push(Section::Fields {
            title: tr(&format!("section.{title}")),
            hint: None,
            cells,
        });
    }

    pub fn fields_with_hint(&mut self, title: &str, cells: Vec<Cell>) {
        self.sections.push(Section::Fields {
            title: tr(&format!("section.{title}")),
            hint: Some(tr(&format!("hint.{title}"))),
            cells,
        });
    }

    pub fn actions(&mut self, actions: Vec<(SharedString, Box<dyn Action>)>) {
        self.sections.push(Section::Actions(actions));
    }

    pub fn links(&mut self, title: &str, links: Vec<(SharedString, Target)>) {
        self.sections.push(Section::Links {
            title: tr(&format!("section.{title}")),
            links,
        });
    }

    pub fn view(&mut self, title: &str, view: impl Into<AnyView>) {
        self.sections.push(Section::View {
            title: tr(&format!("section.{title}")),
            hint: tr(&format!("hint.{title}")),
            view: view.into(),
        });
    }

    /// `make_row` gets the position of each row in turn.
    pub fn table(
        &mut self,
        key: &'static str,
        columns: &[(&str, f32)],
        count: usize,
        add: Edit,
        mut make_row: impl FnMut(&mut Self, usize) -> Row,
    ) {
        let names = columns.iter().map(|(name, _)| (*name).to_owned());
        let mut units: Vec<_> = names.map(|name| (name, SharedString::default())).collect();
        let mut rows = Vec::new();
        for index in 0..count {
            self.row = Some(TableRow {
                table: key,
                index,
                columns: units,
            });
            rows.push(make_row(self, index));
            units = self.row.take().map_or(Vec::new(), |row| row.columns);
        }
        let columns = columns.iter().zip(units);
        let columns = columns.map(|((name, weight), (_, unit))| {
            let title = tr(&format!("field.{name}"));
            Column {
                title: if unit.is_empty() {
                    title
                } else {
                    // The unit goes along to the next line with the word before it.
                    format!("{title},\u{a0}{unit}").into()
                },
                weight: *weight,
            }
        });
        let columns = columns.collect();
        let reveal: Rc<Flag<bool>> = Rc::default();
        let add_focus = self.boxed(format!("{key}-add").into(), reveal.clone());
        self.sections.push(Section::Table {
            key,
            add_focus,
            reveal,
            hint: tr(&format!("hint.{key}")),
            columns,
            rows,
            add,
        });
    }
}

/// Shows the sections of one page.
pub struct FormView {
    page: Page,
    session: Entity<Session>,
    sections: Vec<Section>,
    /// What the page scrolls with.
    scroll: ScrollHandle,
    _changes: Subscription,
}

/// What can be done with a row from the keyboard as well as with its buttons.
#[derive(Clone, Copy)]
pub enum RowEdit {
    Raise,
    Copy,
    Remove,
}

/// There is one message about what was removed at a time.
struct Removed;

/// Takes the message away when it no longer holds.
pub fn forget_removed(window: &mut Window, cx: &mut App) {
    window.remove_notification::<Removed>(cx);
}

const FIELD_WIDTH: f32 = 210.0;
const ROW_BUTTON_WIDTH: f32 = 26.0;
/// How wide a column is at least, for each part of its weight. A table that gets no more room than
/// this scrolls sideways by itself.
const LEAST_COLUMN: f32 = 68.0;
const COLUMN_GAP: f32 = 8.0;
/// Room kept between a field that is scrolled to and the edge of the page.
const MARGIN: Pixels = px(56.0);

/// Scrolls the page until something on it can be seen.
fn scroll_to(bounds: Bounds<Pixels>, scroll: &ScrollHandle, window: &mut Window) {
    let page = scroll.bounds();
    let (above, below) = (
        page.top() - (bounds.top() - MARGIN),
        bounds.bottom() + MARGIN - page.bottom(),
    );
    let mut offset = scroll.offset();
    if above > px(0.0) {
        offset.y += above;
    } else if below > px(0.0) {
        offset.y -= below;
    } else {
        return;
    }
    offset.y = offset.y.clamp(-scroll.max_offset().y, px(0.0));
    scroll.set_offset(offset);
    window.refresh();
}

/// Says what was removed, and how to get it back.
pub fn tell_removed(what: &str, window: &mut Window, cx: &mut App) {
    let message = t!("action.removed", what = what).into_owned();
    let message = Notification::info(message).id::<Removed>();
    window.push_notification(message, cx);
}

impl FormView {
    pub fn new(
        page: Page,
        session: Entity<Session>,
        sections: Vec<Section>,
        scroll: ScrollHandle,
        cx: &mut App,
    ) -> Entity<Self> {
        cx.new(|cx| Self {
            // The worked out cells follow every change.
            _changes: cx.observe(&session, |_, _, cx| cx.notify()),
            page,
            session,
            sections,
            scroll,
        })
    }

    fn cell(&self, cell: &Cell, cx: &App) -> AnyElement {
        let project = self.session.read(cx).project();
        match cell {
            Cell::Field { view, reveal, .. } => div()
                .relative()
                .child(view.clone())
                .child(self.finder(reveal))
                .into_any_element(),
            Cell::Computed {
                name,
                value,
                is_in_table,
            } => v_flex()
                .w_full()
                .gap_1()
                .when(!is_in_table, |field| field.child(label(name.clone(), cx)))
                .child(
                    h_flex()
                        .h(px(24.0))
                        .text_size(px(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .child(div().truncate().child(value(project))),
                )
                .into_any_element(),
            Cell::Toggle {
                key,
                name,
                focus,
                reveal,
                is_on,
                set,
            } => {
                let (session, set) = (self.session.clone(), set.clone());
                let at = Target::field(self.page, key.clone());
                self.focus_box(focus, reveal)
                    .flex()
                    .h_full()
                    .items_end()
                    .pb_1()
                    .child(
                        Checkbox::new(key.clone())
                            .label(name.clone())
                            .checked(is_on(project))
                            .on_click(move |on, _, cx| {
                                let (set, on, at) = (set.clone(), *on, at.clone());
                                session.update(cx, |session, cx| {
                                    let change = move |project: &mut Project| set(project, on);
                                    session.edit_layout_at(Some(at), change, cx);
                                });
                            }),
                    )
                    .into_any_element()
            }
            Cell::Empty | Cell::Covered => div().into_any_element(),
        }
    }

    /// Scrolls to what it lies over when the page is asked to show that.
    fn finder(&self, reveal: &Rc<Flag<bool>>) -> impl IntoElement + use<> {
        let (reveal, scroll) = (reveal.clone(), self.scroll.clone());
        canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                if reveal.take() {
                    // The page knows its size after this frame.
                    window.on_next_frame(move |window, _| {
                        scroll_to(bounds, &scroll, window);
                    });
                }
            },
        )
        .absolute()
        .size_full()
    }

    /// Something with a focus of its own, such as a checkbox. The box can be told to take the
    /// focus, and gives it to what is in it.
    fn focus_box(&self, focus: &FocusHandle, reveal: &Rc<Flag<bool>>) -> gpui_kit::Div {
        let handle = focus.clone();
        let hand_on = canvas(
            |_, _, _| {},
            move |_, (), window, cx| {
                if handle.is_focused(window) {
                    // Several frames may be drawn before this is done, and once is enough.
                    let handle = handle.clone();
                    window.defer(cx, move |window, cx| {
                        if handle.is_focused(window) {
                            window.focus_next(cx);
                        }
                    });
                }
            },
        );
        div()
            .relative()
            .track_focus(&focus.clone().tab_stop(false))
            .child(hand_on.absolute().size_full())
            .child(self.finder(reveal))
    }

    /// Does something with a row, if it is possible there. The user goes on in the same column.
    pub fn edit_row(
        &self,
        table: &str,
        index: usize,
        column: Option<&str>,
        edit: RowEdit,
        window: &mut Window,
        cx: &mut App,
    ) {
        let rows = self.sections.iter().find_map(|section| match section {
            Section::Table { key, rows, .. } if *key == table => Some(rows),
            _ => None,
        });
        let Some((rows, row)) = rows.and_then(|rows| Some((rows, rows.get(index)?))) else {
            return;
        };
        let change = match edit {
            RowEdit::Raise => row.up.clone(),
            RowEdit::Copy => row.copy.clone(),
            RowEdit::Remove => Some(row.remove.clone()),
        };
        let Some(change) = change else { return };
        let (page, last) = (self.page, rows.len());
        let change = move |project: &mut Project| change(project);
        self.session.update(cx, |session, cx| match edit {
            RowEdit::Raise => {
                let moved = RowChange::Raised(index);
                session.edit_rows(page, table, column, moved, change, cx);
            }
            RowEdit::Copy => {
                let copy = column.map_or_else(
                    || Target::row(page, table, last),
                    |column| Target::field(page, format!("{table}-{last}-{column}")),
                );
                session.edit_then_go(copy, change, cx);
            }
            RowEdit::Remove => {
                let moved = RowChange::Removed(index);
                session.edit_rows(page, table, column, moved, change, cx);
            }
        });
        if matches!(edit, RowEdit::Remove) {
            let table = tr(&format!("section.{table}"));
            let row = t!("problem.row_in", table = table, number = index + 1);
            tell_removed(&row, window, cx);
        }
    }

    fn row_button(
        &self,
        (table, index): (&'static str, usize),
        edit: RowEdit,
        is_possible: bool,
        cx: &Context<Self>,
    ) -> Button {
        let (name, icon, tip) = match edit {
            RowEdit::Raise => ("up", IconName::ArrowUp, "action.move_up"),
            RowEdit::Copy => ("copy", IconName::Copy, "action.copy_row"),
            RowEdit::Remove => ("remove", IconName::Close, "action.remove_row"),
        };
        let tip = tr(tip);
        let row = t!("problem.row", number = index + 1).to_lowercase();
        Button::new(SharedString::from(format!("{table}-{index}-{name}")))
            .ghost()
            .small()
            .icon(icon)
            .accessibility_label(format!("{tip}, {row}"))
            .tooltip(tip)
            // Tab goes from field to field. The keys in the tips do the same as the buttons.
            .tab_stop(false)
            .disabled(!is_possible)
            .on_click(
                cx.listener(move |view, event: &gpui_kit::ClickEvent, window, cx| {
                    // The second click of two would hit the row that came in the place of this one.
                    if event.click_count() < 2 {
                        view.edit_row(table, index, None, edit, window, cx);
                    }
                }),
            )
    }

    /// What is wrong in a row, each thing with the name of its column.
    fn notes(&self, table: &str, index: usize, row: &Row, cx: &App) -> Vec<SharedString> {
        let mut notes = Vec::new();
        for cell in &row.cells {
            if let Cell::Field {
                text: Some(field), ..
            } = cell
            {
                let field = field.read(cx);
                notes.extend(field.note(cx).map(|note| field.named(&note)));
            }
        }
        let at = Target::row(self.page, table, index);
        if let Status::Invalid(findings) = &self.session.read(cx).status {
            let of_row = findings.iter().filter(|finding| Target::of(finding) == at);
            notes.extend(of_row.map(|finding| text::problem(&finding.problem)));
        }
        notes
    }

    fn table(
        &self,
        key: &'static str,
        columns: &[Column],
        rows: &[Row],
        (add, add_focus, reveal): (&Edit, &FocusHandle, &Rc<Flag<bool>>),
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = palette(cx);
        let cell_box = |weight: f32| div().flex_basis(px(0.0)).flex_grow(weight).min_w(px(0.0));
        let has_order = rows.iter().any(|row| row.up.is_some());
        let has_copies = rows.iter().any(|row| row.copy.is_some());
        let buttons = 1 + usize::from(has_order) + usize::from(has_copies);
        let buttons_width = px(ROW_BUTTON_WIDTH * buttons as f32);
        let header = h_flex()
            .gap(px(COLUMN_GAP))
            .pb_1()
            .items_end()
            .border_b_1()
            .border_color(p.line)
            .children(
                columns
                    .iter()
                    .map(|c| cell_box(c.weight).child(label(c.title.clone(), cx))),
            )
            .child(div().w(buttons_width).flex_shrink_0());
        let body = rows.iter().enumerate().map(|(index, row)| {
            let cells = row.cells.iter().zip(columns).enumerate();
            let cells = cells.filter(|(_, (cell, _))| !matches!(cell, Cell::Covered));
            let cells = cells.map(|(i, (cell, column))| {
                let after = row.cells.iter().zip(columns).skip(i + 1);
                let covered = after.take_while(|(cell, _)| matches!(cell, Cell::Covered));
                let covered: Vec<f32> = covered.map(|(_, column)| column.weight).collect();
                cell_box(column.weight + covered.iter().sum::<f32>())
                    .flex_basis(px(COLUMN_GAP * covered.len() as f32))
                    .child(self.cell(cell, cx))
            });
            let at = (key, index);
            let buttons = h_flex()
                .w(buttons_width)
                .flex_shrink_0()
                .justify_end()
                .when(has_order, |buttons| {
                    buttons.child(self.row_button(at, RowEdit::Raise, row.up.is_some(), cx))
                })
                .when(has_copies, |buttons| {
                    buttons.child(self.row_button(at, RowEdit::Copy, row.copy.is_some(), cx))
                })
                .child(self.row_button(at, RowEdit::Remove, true, cx));
            let notes = self.notes(key, index, row, cx).into_iter();
            v_flex()
                .py_1()
                .gap_1()
                .child(h_flex().gap(px(COLUMN_GAP)).children(cells).child(buttons))
                .children(notes.map(|note| div().text_size(px(12.0)).text_color(p.bad).child(note)))
        });
        let least_width = columns.iter().map(|c| c.weight * LEAST_COLUMN).sum::<f32>();
        let (session, add) = (self.session.clone(), add.clone());
        let new_row = Target::row(self.page, key, rows.len());
        v_flex()
            .w_full()
            .children((!rows.is_empty()).then(|| {
                div()
                    .w_full()
                    .overflow_x_scrollbar()
                    .id(SharedString::from(format!("{key}-rows")))
                    .child(
                        v_flex()
                            .w_full()
                            .min_w(px(least_width) + buttons_width)
                            // The scrollbar needs a place of its own, below the last row.
                            .pb_4()
                            .child(header)
                            .children(body),
                    )
            }))
            .child(
                h_flex().child(
                    self.focus_box(add_focus, reveal).child(
                        Button::new(SharedString::from(format!("{key}-add")))
                            .small()
                            .outline()
                            .icon(IconName::Plus)
                            .label(tr(&format!("add.{key}")))
                            .on_click(move |_, _, cx| {
                                let (add, new_row) = (add.clone(), new_row.clone());
                                session.update(cx, |session, cx| {
                                    session.edit_then_go(new_row, move |project| add(project), cx);
                                });
                            }),
                    ),
                ),
            )
            .into_any_element()
    }
}

/// An explanation. The first sentence is always there, and the rest when the user asks for it.
#[derive(gpui_kit::IntoElement)]
struct Hint(SharedString);

/// Shorter than this, all of an explanation fits on a line.
const SHORT_HINT: usize = 130;

/// The first sentence, and what follows it.
fn split_hint(text: &str) -> (&str, &str) {
    if text.chars().count() <= SHORT_HINT {
        return (text, "");
    }
    // A full stop in "kap. 10" ends no sentence.
    let ends = text.match_indices(". ").map(|(at, _)| at + 1);
    let mut ends = ends.filter(|end| text[*end..].trim_start().starts_with(char::is_uppercase));
    ends.next()
        .map_or((text, ""), |end| (&text[..end], text[end..].trim_start()))
}

impl RenderOnce for Hint {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = SharedString::from(format!("hint-{}", self.0));
        let is_open = window.use_keyed_state(id.clone(), cx, |_, _| false);
        let shows_all = *is_open.read(cx);
        let (first, rest) = split_hint(&self.0);
        let (first, rest) = (first.to_owned(), rest.to_owned());
        let action = if shows_all {
            "action.less"
        } else {
            "action.more"
        };
        let has_more = !rest.is_empty();
        let more = has_more.then(|| {
            let button = Button::new(id).link().xsmall().label(tr(action));
            button.on_click(move |_, _, cx| {
                is_open.update(cx, |is_open, cx| {
                    *is_open = !*is_open;
                    cx.notify();
                });
            })
        });
        v_flex()
            .max_w(px(760.0))
            .items_start()
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_x_2()
                    .child(label(first.into(), cx))
                    .children(more),
            )
            .when(has_more && shows_all, |hint| {
                hint.child(label(rest.into(), cx))
            })
    }
}

pub fn heading(title: SharedString, hint: Option<SharedString>) -> impl IntoElement {
    v_flex()
        .gap_1()
        .child(
            div()
                .text_size(px(15.0))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
        .children(hint.map(Hint))
}

impl Render for FormView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sections = self.sections.iter().map(|section| match section {
            Section::Fields { title, hint, cells } => v_flex()
                .gap_3()
                .child(heading(title.clone(), hint.clone()))
                .child(
                    h_flex()
                        .flex_wrap()
                        .items_stretch()
                        .gap_x_4()
                        .gap_y_3()
                        .children(
                            cells
                                .iter()
                                .map(|cell| div().w(px(FIELD_WIDTH)).child(self.cell(cell, cx))),
                        ),
                ),
            Section::Table {
                key,
                hint,
                columns,
                rows,
                add,
                add_focus,
                reveal,
            } => v_flex()
                .gap_3()
                .child(heading(tr(&format!("section.{key}")), Some(hint.clone())))
                .child(self.table(key, columns, rows, (add, add_focus, reveal), cx)),
            Section::Actions(actions) => {
                let buttons = actions.iter().enumerate().map(|(index, (name, action))| {
                    let action = action.boxed_clone();
                    Button::new(("action", index))
                        .outline()
                        .small()
                        .label(name.clone())
                        .on_click(move |_, window, cx| {
                            window.dispatch_action(action.boxed_clone(), cx);
                        })
                });
                v_flex().child(h_flex().flex_wrap().gap_2().children(buttons))
            }
            Section::Links { title, links } => {
                let links = links.iter().enumerate().map(|(index, (name, target))| {
                    let (session, target) = (self.session.clone(), target.clone());
                    Button::new(("link", index))
                        .link()
                        .small()
                        .label(name.clone())
                        .on_click(move |_, _, cx| {
                            let target = target.clone();
                            session.update(cx, |session, cx| session.go_to(target, cx));
                        })
                });
                let is_empty = links.len() == 0;
                v_flex()
                    .gap_2()
                    .child(heading(title.clone(), None))
                    .child(h_flex().flex_wrap().gap_3().children(links))
                    .children(is_empty.then(|| label(tr("list.not_used"), cx)))
            }
            Section::View { title, hint, view } => v_flex()
                .gap_3()
                .child(heading(title.clone(), Some(hint.clone())))
                .child(view.clone()),
        });
        let sections: Vec<_> = sections.collect();
        v_flex().w_full().gap_8().children(sections)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_explanation_starts_with_its_first_sentence() {
        let rest = "Och sedan en andra mening. ".repeat(6);
        let long = format!("Enligt 1 kap. 10 § gäller det här. {rest}");
        let (first, after) = split_hint(&long);
        assert_eq!(first, "Enligt 1 kap. 10 § gäller det här.");
        assert_eq!(after, rest);
        assert_eq!(split_hint("Kort. Och bra."), ("Kort. Och bra.", ""));
    }
}

//! Forms: sections of fields and tables, built from the project by `pages`.

use std::rc::Rc;

use dygn_core::model::Project;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::{Disableable as _, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AnyView, App, AppContext as _, Context, Entity, FocusHandle, Focusable, FontWeight,
    IntoElement, ParentElement as _, Render, SharedString, Styled as _, Subscription, Window, div,
    px,
};

use crate::fields::{ChoiceField, Description, Lens, Numeric, Options, TextField, label, lens};
use crate::session::Session;
use crate::text::tr;
use crate::theme::palette;

pub type Edit = Rc<dyn Fn(&mut Project)>;
type Shown = Rc<dyn Fn(&Project) -> String>;
type Switch = Rc<dyn Fn(&mut Project, bool)>;

pub enum Cell {
    View(AnyView),
    /// Worked out from the other fields.
    Computed {
        name: SharedString,
        value: Shown,
        shows_label: bool,
    },
    /// Turns an optional part of the project on or off.
    Toggle {
        key: SharedString,
        name: SharedString,
        is_on: Rc<dyn Fn(&Project) -> bool>,
        set: Switch,
    },
    Empty,
}

pub struct Column {
    title: SharedString,
    weight: f32,
}

pub struct Row {
    pub cells: Vec<Cell>,
    pub up: Option<Edit>,
    pub remove: Edit,
}

pub enum Section {
    Fields {
        title: SharedString,
        hint: Option<SharedString>,
        cells: Vec<Cell>,
    },
    Table {
        key: &'static str,
        hint: Option<SharedString>,
        columns: Vec<Column>,
        rows: Vec<Row>,
        add: Edit,
    },
    /// Something that isn't a field, such as a drawing.
    View {
        title: SharedString,
        hint: SharedString,
        view: AnyView,
    },
}

/// Makes the cells of a form. Everything it makes reads and writes through the session.
pub struct Builder<'a> {
    pub session: &'a Entity<Session>,
    pub window: &'a mut Window,
    pub cx: &'a mut App,
    pub sections: Vec<Section>,
    /// What can have the focus, so that it can be given back when the form is built again.
    pub focusable: Vec<(SharedString, FocusHandle)>,
    /// Set while making a table row. Rows have no labels, and their fields need keys of their own.
    row: Option<String>,
}

impl<'a> Builder<'a> {
    pub fn new(session: &'a Entity<Session>, window: &'a mut Window, cx: &'a mut App) -> Self {
        Self {
            session,
            window,
            cx,
            sections: Vec::new(),
            focusable: Vec::new(),
            row: None,
        }
    }

    fn describe(&self, key: &str, unit: &str) -> Description {
        let full_key = self
            .row
            .as_ref()
            .map_or_else(|| key.to_owned(), |row| format!("{row}-{key}"));
        Description {
            key: full_key.into(),
            name: tr(&format!("field.{key}")),
            shows_label: self.row.is_none(),
            unit: (!unit.is_empty()).then(|| unit.to_owned().into()),
        }
    }

    fn field<V: Focusable + Render>(&mut self, key: SharedString, field: &Entity<V>) -> Cell {
        self.focusable.push((key, field.focus_handle(self.cx)));
        Cell::View(field.clone().into())
    }

    pub fn number<N, F>(&mut self, key: &str, unit: &str, scale: f64, find: F) -> Cell
    where
        N: Numeric,
        F: for<'x> Fn(&'x mut Project) -> Option<&'x mut N> + 'static,
    {
        let description = self.describe(key, unit);
        let key = description.key.clone();
        let field = TextField::number(
            description,
            scale,
            lens(find),
            self.session,
            self.window,
            self.cx,
        );
        self.field(key, &field)
    }

    pub fn text<F>(&mut self, key: &str, find: F) -> Cell
    where
        F: for<'x> Fn(&'x mut Project) -> Option<&'x mut String> + 'static,
    {
        let description = self.describe(key, "");
        let key = description.key.clone();
        let field = TextField::text(description, lens(find), self.session, self.window, self.cx);
        self.field(key, &field)
    }

    pub fn day<F>(&mut self, key: &str, find: F) -> Cell
    where
        F: for<'x> Fn(&'x mut Project) -> Option<&'x mut u16> + 'static,
    {
        let description = self.describe(key, "");
        let key = description.key.clone();
        let field = TextField::day(description, lens(find), self.session, self.window, self.cx);
        self.field(key, &field)
    }

    pub fn hour<F>(&mut self, key: &str, find: F) -> Cell
    where
        F: for<'x> Fn(&'x mut Project) -> Option<&'x mut u8> + 'static,
    {
        let description = self.describe(key, "");
        let key = description.key.clone();
        let field = TextField::hour(description, lens(find), self.session, self.window, self.cx);
        self.field(key, &field)
    }

    pub fn choice<T, F>(&mut self, key: &str, options: Options<T>, find: F) -> Cell
    where
        T: Clone + 'static,
        F: for<'x> Fn(&'x mut Project) -> Option<&'x mut T> + 'static,
    {
        let description = self.describe(key, "");
        let key = description.key.clone();
        let field = ChoiceField::build(
            description,
            options,
            lens(find),
            self.session,
            self.window,
            self.cx,
        );
        self.field(key, &field)
    }

    pub fn computed(&self, key: &str, value: impl Fn(&Project) -> String + 'static) -> Cell {
        let Description {
            name, shows_label, ..
        } = self.describe(key, "");
        Cell::Computed {
            name,
            value: Rc::new(value),
            shows_label,
        }
    }

    /// Turns an optional value on, starting at `initial`, or off.
    pub fn optional<T, F>(&self, key: &str, initial: T, find: F) -> Cell
    where
        T: Clone + 'static,
        F: for<'x> Fn(&'x mut Project) -> Option<&'x mut Option<T>> + 'static,
    {
        let Description { key, name, .. } = self.describe(key, "");
        let find: Lens<Option<T>> = lens(find);
        let current = find.clone();
        Cell::Toggle {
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
        has_hint: bool,
        add: Edit,
        mut make_row: impl FnMut(&mut Self, usize) -> Row,
    ) {
        let rows = (0..count)
            .map(|index| {
                self.row = Some(format!("{key}-{index}"));
                make_row(self, index)
            })
            .collect();
        self.row = None;
        let columns = columns
            .iter()
            .map(|(name, weight)| Column {
                title: tr(&format!("field.{name}")),
                weight: *weight,
            })
            .collect();
        let hint = has_hint.then(|| tr(&format!("hint.{key}")));
        self.sections.push(Section::Table {
            key,
            hint,
            columns,
            rows,
            add,
        });
    }
}

/// Shows the sections of one page.
pub struct FormView {
    session: Entity<Session>,
    sections: Vec<Section>,
    _changes: Subscription,
}

const FIELD_WIDTH: f32 = 210.0;
const ROW_BUTTONS_WIDTH: f32 = 60.0;

impl FormView {
    pub fn new(session: Entity<Session>, sections: Vec<Section>, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| Self {
            // The worked out cells follow every change.
            _changes: cx.observe(&session, |_, _, cx| cx.notify()),
            session,
            sections,
        })
    }

    fn cell(&self, cell: &Cell, cx: &App) -> AnyElement {
        let project = self.session.read(cx).project();
        match cell {
            Cell::View(view) => view.clone().into_any_element(),
            Cell::Computed {
                name,
                value,
                shows_label,
            } => v_flex()
                .w_full()
                .gap_1()
                .when(*shows_label, |field| field.child(label(name.clone(), cx)))
                .child(
                    h_flex()
                        .h(px(24.0))
                        .px_2()
                        .rounded(px(4.0))
                        .bg(palette(cx).sunken)
                        .text_size(px(13.0))
                        .child(value(project)),
                )
                .into_any_element(),
            Cell::Toggle {
                key,
                name,
                is_on,
                set,
            } => {
                let (session, set) = (self.session.clone(), set.clone());
                h_flex()
                    .h_full()
                    .items_end()
                    .pb_1()
                    .child(
                        Checkbox::new(key.clone())
                            .label(name.clone())
                            .checked(is_on(project))
                            .on_click(move |on, _, cx| {
                                let (set, on) = (set.clone(), *on);
                                session.update(cx, |session, cx| {
                                    session.edit_layout(move |project| set(project, on), cx);
                                });
                            }),
                    )
                    .into_any_element()
            }
            Cell::Empty => div().into_any_element(),
        }
    }

    fn edit_button(&self, id: String, icon: IconName, tip: &str, edit: Option<Edit>) -> Button {
        let session = self.session.clone();
        let is_missing = edit.is_none();
        Button::new(SharedString::from(id))
            .ghost()
            .xsmall()
            .icon(icon)
            .tooltip(tr(tip))
            .accessibility_label(tr(tip))
            .disabled(is_missing)
            .on_click(move |_, _, cx| {
                if let Some(edit) = edit.clone() {
                    session.update(cx, |session, cx| {
                        session.edit_layout(move |project| edit(project), cx);
                    });
                }
            })
    }

    fn table(
        &self,
        key: &str,
        columns: &[Column],
        rows: &[Row],
        add: &Edit,
        cx: &App,
    ) -> AnyElement {
        let p = palette(cx);
        let cell_box = |weight: f32| div().flex_basis(px(0.0)).flex_grow(weight).min_w(px(0.0));
        let header = h_flex()
            .gap_2()
            .pb_1()
            .border_b_1()
            .border_color(p.line)
            .children(
                columns
                    .iter()
                    .map(|c| cell_box(c.weight).child(label(c.title.clone(), cx))),
            )
            .child(div().w(px(ROW_BUTTONS_WIDTH)));
        let has_order = rows.iter().any(|row| row.up.is_some());
        let body = rows.iter().enumerate().map(|(index, row)| {
            h_flex()
                .gap_2()
                .py_1()
                .children(
                    row.cells
                        .iter()
                        .zip(columns)
                        .map(|(cell, column)| cell_box(column.weight).child(self.cell(cell, cx))),
                )
                .child(
                    h_flex()
                        .w(px(ROW_BUTTONS_WIDTH))
                        .justify_end()
                        .when(has_order, |buttons| {
                            let id = format!("{key}-{index}-up");
                            buttons.child(self.edit_button(
                                id,
                                IconName::ArrowUp,
                                "action.move_up",
                                row.up.clone(),
                            ))
                        })
                        .child(self.edit_button(
                            format!("{key}-{index}-remove"),
                            IconName::Close,
                            "action.remove",
                            Some(row.remove.clone()),
                        )),
                )
        });
        let (session, add) = (self.session.clone(), add.clone());
        v_flex()
            .w_full()
            .child(header)
            .children(body)
            .child(
                h_flex().pt_2().child(
                    Button::new(SharedString::from(format!("{key}-add")))
                        .small()
                        .outline()
                        .icon(IconName::Plus)
                        .label(tr(&format!("add.{key}")))
                        .on_click(move |_, _, cx| {
                            let add = add.clone();
                            session.update(cx, |session, cx| {
                                session.edit_layout(move |project| add(project), cx);
                            });
                        }),
                ),
            )
            .into_any_element()
    }
}

pub fn heading(title: SharedString, hint: Option<SharedString>, cx: &App) -> impl IntoElement {
    v_flex()
        .gap_1()
        .child(
            div()
                .text_size(px(15.0))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
        .children(hint.map(|hint| label(hint, cx)))
}

impl Render for FormView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app: &App = cx;
        v_flex()
            .w_full()
            .gap_8()
            .children(self.sections.iter().map(|section| {
                match section {
                    Section::Fields { title, hint, cells } => v_flex()
                        .gap_3()
                        .child(heading(title.clone(), hint.clone(), app))
                        .child(
                            h_flex()
                                .flex_wrap()
                                .items_stretch()
                                .gap_x_4()
                                .gap_y_3()
                                .children(cells.iter().map(|cell| {
                                    div().w(px(FIELD_WIDTH)).child(self.cell(cell, app))
                                })),
                        ),
                    Section::Table {
                        key,
                        hint,
                        columns,
                        rows,
                        add,
                    } => v_flex()
                        .gap_3()
                        .child(heading(tr(&format!("section.{key}")), hint.clone(), app))
                        .child(self.table(key, columns, rows, add, app)),
                    Section::View { title, hint, view } => v_flex()
                        .gap_3()
                        .child(heading(title.clone(), Some(hint.clone()), app))
                        .child(view.clone()),
                }
            }))
    }
}

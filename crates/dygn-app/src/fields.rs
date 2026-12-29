//! Form fields that show and change one value in the project.

use std::cell::Cell;
use std::rc::Rc;

use dygn_core::model::Project;
use gpui_kit::base::input::{Copy, Cut, Paste, SelectAll};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::component::searchable_list::{SearchableListItem, SearchableVec};
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{IndexPath, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, FocusHandle, Focusable, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, div, px,
};
use rust_i18n::t;

use crate::form::Edit;
use crate::format;
use crate::nav::Target;
use crate::session::Session;
use crate::text::{self, tr};
use crate::theme::palette;

/// Finds a value in the project. `None` when its row no longer exists.
pub type Lens<T> = Rc<dyn for<'a> Fn(&'a mut Project) -> Option<&'a mut T>>;

pub fn lens<T, F>(find: F) -> Lens<T>
where
    F: for<'a> Fn(&'a mut Project) -> Option<&'a mut T> + 'static,
{
    Rc::new(find)
}

fn read<T: Clone>(find: &Lens<T>, project: &Project) -> Option<T> {
    find(&mut project.clone()).cloned()
}

/// A value that is typed as a number. `None` is an empty field.
pub trait Numeric: Clone + 'static {
    fn to_number(&self) -> Option<f64>;
    fn from_number(number: Option<f64>) -> Option<Self>;
}

impl Numeric for f64 {
    fn to_number(&self) -> Option<f64> {
        Some(*self)
    }
    fn from_number(number: Option<f64>) -> Option<Self> {
        number
    }
}

impl Numeric for Option<f64> {
    fn to_number(&self) -> Option<f64> {
        *self
    }
    fn from_number(number: Option<f64>) -> Option<Self> {
        Some(number)
    }
}

macro_rules! whole_number {
    ($($kind:ty),*) => {$(
        impl Numeric for $kind {
            fn to_number(&self) -> Option<f64> {
                Some(f64::from(*self))
            }
            fn from_number(number: Option<f64>) -> Option<Self> {
                let number = number?;
                let whole = number.fract() == 0.0
                    && (0.0..=f64::from(<$kind>::MAX)).contains(&number);
                whole.then_some(number as $kind)
            }
        }
    )*};
}
whole_number!(u8, u16);

type Change = Box<dyn Fn(&mut Project)>;
type Read = Box<dyn Fn(&str) -> Option<Change>>;

/// How a value is shown as text, and what a typed text changes. `None` means the text is no value.
struct Conversion {
    show: Box<dyn Fn(&Project) -> String>,
    change: Read,
    /// Said after the text, when it depends on the value.
    remark: Option<fn(&str) -> SharedString>,
}

impl Conversion {
    fn simple<T: Clone + 'static>(
        find: Lens<T>,
        show: fn(T) -> String,
        parse: fn(&str) -> Option<T>,
    ) -> Self {
        let shown = find.clone();
        Self {
            show: Box::new(move |project| read(&shown, project).map_or_else(String::new, show)),
            change: Box::new(move |text| {
                let (new, find) = (parse(text)?, find.clone());
                Some(Box::new(move |project: &mut Project| {
                    if let Some(value) = find(project) {
                        *value = new.clone();
                    }
                }))
            }),
            remark: None,
        }
    }
}

pub struct TextField {
    description: Description,
    input: Entity<InputState>,
    session: Entity<Session>,
    conversion: Conversion,
    /// What the field held when the user came to it.
    before: String,
    /// The whole window lost the focus while the user was in the field.
    was_left_with_window: bool,
    _subscriptions: [Subscription; 2],
}

/// The key context of a text field in a table. There, the arrow keys go between the rows.
pub const TABLE_FIELD: &str = "TableField";

/// What a field is called and how it is drawn.
#[derive(Clone)]
pub struct Description {
    /// The page and the key of the field.
    pub at: Target,
    pub name: SharedString,
    /// Which row of a table the field is in, for those who can't see it. There, the heading of the
    /// column is the label.
    pub row: Option<SharedString>,
    pub unit: Option<SharedString>,
    /// The heading of a column can have the unit instead.
    pub shows_unit: bool,
    /// Set to have the page scroll until the field can be seen.
    pub reveal: Rc<Cell<bool>>,
}

impl Description {
    pub fn key(&self) -> SharedString {
        self.at.field.clone().unwrap_or_default()
    }

    fn label(&self, cx: &App) -> Option<impl IntoElement> {
        self.row.is_none().then(|| label(self.name.clone(), cx))
    }

    /// The name with the row, since nothing else on the field tells the rows apart.
    pub fn spoken(&self) -> SharedString {
        self.row.as_ref().map_or_else(
            || self.name.clone(),
            |row| format!("{}, {row}", self.name).into(),
        )
    }
}

impl TextField {
    fn build(
        description: Description,
        conversion: Conversion,
        session: &Entity<Session>,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        let (before, shown) = {
            let session = session.read(cx);
            let before = (conversion.show)(session.project());
            let unreadable = session.unreadable_at(&description.at);
            let shown = unreadable.map_or_else(|| before.clone(), str::to_owned);
            (before, shown)
        };
        cx.new(|cx| {
            let input = cx.new(|cx| InputState::new(window, cx).default_value(shown));
            let events = cx.subscribe_in(&input, window, Self::on_input);
            // The marks for what is wrong follow every calculation.
            let changes = cx.observe(session, |_, _, cx| cx.notify());
            Self {
                description,
                input,
                session: session.clone(),
                conversion,
                before,
                was_left_with_window: false,
                _subscriptions: [events, changes],
            }
        })
    }

    pub fn text(
        description: Description,
        find: Lens<String>,
        session: &Entity<Session>,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        let shown = find.clone();
        let conversion = Conversion {
            show: Box::new(move |project| read(&shown, project).unwrap_or_default()),
            change: Box::new(move |text| {
                let (find, text) = (find.clone(), text.to_owned());
                Some(Box::new(move |project: &mut Project| {
                    if let Some(value) = find(project) {
                        value.clone_from(&text);
                    }
                }))
            }),
            remark: None,
        };
        Self::build(description, conversion, session, window, cx)
    }

    /// A size that a new row starts without. Zero is shown as an empty field, and the other way
    /// around.
    pub fn size(
        description: Description,
        scale: f64,
        find: Lens<f64>,
        session: &Entity<Session>,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        let unit = description.unit.clone().unwrap_or_default();
        let shown = find.clone();
        let conversion = Conversion {
            show: Box::new(move |project| {
                read(&shown, project)
                    .filter(|size| *size != 0.0)
                    .map_or_else(String::new, |size| format::editable(size * scale))
            }),
            change: Box::new(move |text| {
                let size = match text.trim() {
                    "" => 0.0,
                    text => format::parse_with_unit(text, &unit)? / scale,
                };
                let find = find.clone();
                Some(Box::new(move |project: &mut Project| {
                    if let Some(value) = find(project) {
                        *value = size;
                    }
                }))
            }),
            remark: None,
        };
        Self::build(description, conversion, session, window, cx)
    }

    /// A direction in degrees from the north, or as a point of the compass.
    pub fn direction(
        description: Description,
        find: Lens<f64>,
        session: &Entity<Session>,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        let conversion = Conversion {
            remark: Some(|text| {
                let azimuth_deg = format::parse_direction(text);
                let point = azimuth_deg.map(format::compass_point);
                point.map_or_else(
                    || "°".into(),
                    |point| format!("° {}", tr(&format!("compass.{point}"))).into(),
                )
            }),
            ..Conversion::simple(find, format::editable, format::parse_direction)
        };
        Self::build(description, conversion, session, window, cx)
    }

    /// `scale` turns the stored SI value into the unit on screen: 1000 for metres to millimetres.
    pub fn number<N: Numeric>(
        description: Description,
        scale: f64,
        find: Lens<N>,
        session: &Entity<Session>,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        let shown = find.clone();
        let unit = description.unit.clone().unwrap_or_default();
        let conversion = Conversion {
            show: Box::new(move |project| {
                read(&shown, project)
                    .and_then(|value| value.to_number())
                    .map_or_else(String::new, |number| format::editable(number * scale))
            }),
            change: Box::new(move |text| {
                let number = format::parse_with_unit(text, &unit).map(|number| number / scale);
                if number.is_none() && !text.trim().is_empty() {
                    return None;
                }
                let new = N::from_number(number)?;
                let find = find.clone();
                Some(Box::new(move |project: &mut Project| {
                    if let Some(value) = find(project) {
                        *value = new.clone();
                    }
                }))
            }),
            remark: None,
        };
        Self::build(description, conversion, session, window, cx)
    }

    /// A day of the year, written as day/month.
    pub fn day(
        description: Description,
        find: Lens<u16>,
        session: &Entity<Session>,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        let conversion = Conversion::simple(find, format::day, format::parse_day);
        Self::build(description, conversion, session, window, cx)
    }

    /// A whole hour of the day.
    pub fn hour(
        description: Description,
        find: Lens<u8>,
        session: &Entity<Session>,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        let conversion = Conversion::simple(find, |hour| hour.to_string(), format::parse_hour);
        Self::build(description, conversion, session, window, cx)
    }

    fn apply(&self, text: &str, cx: &mut Context<Self>) -> bool {
        let Some(change) = (self.conversion.change)(text) else {
            return false;
        };
        let field = &self.description.at;
        self.session
            .update(cx, |session, cx| session.edit_field(field, change, cx));
        true
    }

    fn is_unreadable(&self, cx: &App) -> bool {
        let session = self.session.read(cx);
        session.unreadable_at(&self.description.at).is_some()
    }

    fn on_input(
        &mut self,
        input: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Focus => {
                if !self.is_unreadable(cx) {
                    self.before = (self.conversion.show)(self.session.read(cx).project());
                }
                // Typing after Tab replaces the value, as in other programs. A click puts the
                // cursor where the user wants it, and coming back to the window changes nothing.
                let came_back = std::mem::take(&mut self.was_left_with_window);
                if window.last_input_was_keyboard() && !came_back {
                    self.select_all(window, cx);
                    self.description.reveal.set(true);
                }
            }
            InputEvent::Change => {
                let text = input.read(cx).value();
                // The value may have been saved since the user came here.
                if !self.session.read(cx).is_editing(&self.description.at)
                    && !self.is_unreadable(cx)
                {
                    self.before = (self.conversion.show)(self.session.read(cx).project());
                }
                let is_value = self.apply(&text, cx);
                if !is_value {
                    // Half a number on the way here was no choice of value. What the user typed
                    // stays in the field, with a note about what counts instead.
                    let before = self.before.clone();
                    self.apply(&before, cx);
                }
                let at = &self.description.at;
                self.session.update(cx, |session, cx| {
                    let text = (!is_value).then(|| text.to_string());
                    session.set_unreadable(at, text, cx);
                });
                cx.notify();
            }
            InputEvent::Blur => {
                self.was_left_with_window = input.focus_handle(cx).is_focused(window);
                self.session.update(cx, |session, _| session.leave_field());
                if !self.was_left_with_window && !self.is_unreadable(cx) {
                    self.show_value(window, cx);
                }
            }
            InputEvent::PressEnter { .. } => {}
        }
    }

    /// Writes the value the usual way, in the place of a sum or a unit that was typed.
    fn show_value(&self, window: &mut Window, cx: &mut Context<Self>) {
        let shown = (self.conversion.show)(self.session.read(cx).project());
        if self.input.read(cx).value() != shown.as_str() {
            self.input
                .update(cx, |input, cx| input.set_value(shown, window, cx));
        }
    }

    pub fn select_all(&self, window: &mut Window, cx: &mut App) {
        self.input
            .update(cx, |input, cx| input.select_all(window, cx));
    }

    /// A note with the name of the field, where that can't be seen beside it.
    pub fn named(&self, note: &str) -> SharedString {
        let name = &self.description.name;
        if note.contains(name.as_ref()) {
            note.to_owned().into()
        } else {
            format!("{name}: {note}").into()
        }
    }

    /// What is wrong with the value, or what the project counts with while the field holds
    /// something else.
    pub fn note(&self, cx: &App) -> Option<SharedString> {
        let session = self.session.read(cx);
        let finding = session.finding_at(&self.description.at);
        if !self.is_unreadable(cx) {
            return finding.map(|finding| text::problem(&finding.problem));
        }
        let value = (self.conversion.show)(session.project());
        let unit = self.description.unit.clone().unwrap_or_default();
        let value = format!("{value} {unit}");
        let value = value.trim();
        Some(if value.is_empty() {
            tr("problem.unreadable_without_value")
        } else {
            let note = t!("problem.unreadable", value = value);
            note.into_owned().into()
        })
    }
}

impl Focusable for TextField {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.input.focus_handle(cx)
    }
}

pub fn label(text: SharedString, cx: &App) -> impl IntoElement {
    div()
        .text_size(px(12.0))
        .text_color(palette(cx).quiet)
        .child(text)
}

impl Render for TextField {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let note = self.note(cx);
        let unit = self.description.unit.clone();
        let unit = unit.filter(|_| self.description.shows_unit);
        let unit = match self.conversion.remark {
            Some(remark) => Some(remark(&self.input.read(cx).value())),
            None => unit,
        };
        let is_in_table = self.description.row.is_some();
        v_flex()
            .w_full()
            .gap_1()
            .children(self.description.label(cx))
            .child(
                h_flex()
                    .w_full()
                    .rounded(px(4.0))
                    .when(is_in_table, |field| field.key_context(TABLE_FIELD))
                    .child(
                        Input::new(&self.input)
                            .small()
                            .id(self.description.key())
                            .aria_label(self.description.spoken())
                            .context_menu(edit_menu)
                            .when(note.is_some(), |input| input.border_color(p.bad))
                            .when_some(unit, |input, unit| {
                                input.suffix(
                                    div().text_size(px(12.0)).text_color(p.quiet).child(unit),
                                )
                            }),
                    ),
            )
            // In a table the note is written under the whole row, where there is room for it.
            .children(
                note.filter(|_| !is_in_table)
                    .map(|note| div().text_size(px(12.0)).text_color(p.bad).child(note)),
            )
    }
}

/// One line in a dropdown. Two lines may have the same title, so the position tells them apart.
#[derive(Clone)]
pub struct Line {
    title: SharedString,
    index: usize,
}

impl SearchableListItem for Line {
    type Value = usize;

    fn title(&self) -> SharedString {
        self.title.clone()
    }

    fn value(&self) -> &usize {
        &self.index
    }
}

/// The toolkit only searches in this kind of list. A plain one ignores what is typed.
fn lines(titles: &[SharedString]) -> SearchableVec<Line> {
    let titles = titles.iter().cloned().enumerate();
    let lines: Vec<_> = titles.map(|(index, title)| Line { title, index }).collect();
    lines.into()
}

/// Picks one of a list of values.
pub struct ChoiceField {
    description: Description,
    titles: Vec<SharedString>,
    select: Entity<SelectState<SearchableVec<Line>>>,
    _subscriptions: Vec<Subscription>,
}

type Titles = Box<dyn Fn(&Project) -> Vec<SharedString>>;

pub struct Options<T> {
    pub values: Vec<(SharedString, T)>,
    /// Tells which line the current value belongs to.
    pub same: fn(&T, &T) -> bool,
    /// Puts the chosen value in the place of the current one.
    pub put: fn(&mut T, T),
    /// What else the choice changes.
    pub then: Option<Edit>,
    /// Whether the choice changes which fields the form has.
    pub rebuilds: bool,
    /// Reads the titles again after a change, when they are names that the same page can change.
    pub titles: Option<Titles>,
}

impl<T> Options<T> {
    pub fn new(values: Vec<(SharedString, T)>, same: fn(&T, &T) -> bool) -> Self {
        Self {
            values,
            same,
            put: |current, new| *current = new,
            then: None,
            rebuilds: false,
            titles: None,
        }
    }
}

/// More lines than this get a search field.
const MOST_WITHOUT_SEARCH: usize = 12;
/// How wide the lines of a dropdown in a table are. The columns are too narrow for the names.
const TABLE_MENU_WIDTH: f32 = 320.0;

/// Without a search field, a space chooses the marked line. So where a name has a space, typing it
/// could choose something else.
fn needs_search(titles: &[SharedString]) -> bool {
    titles.len() > MOST_WITHOUT_SEARCH || titles.iter().any(|title| title.trim().contains(' '))
}

impl ChoiceField {
    pub fn build<T: Clone + 'static>(
        description: Description,
        options: Options<T>,
        find: Lens<T>,
        session: &Entity<Session>,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        let Options {
            values,
            same,
            put,
            then,
            rebuilds,
            titles: read_titles,
        } = options;
        let selected = read(&find, session.read(cx).project())
            .and_then(|current| values.iter().position(|(_, value)| same(value, &current)))
            .map(IndexPath::new);
        let titles: Vec<_> = values.iter().map(|(title, _)| title.clone()).collect();
        let at = description.at.clone();
        let session = session.clone();
        cx.new(|cx: &mut Context<Self>| {
            let select = cx.new(|cx| {
                // A name that can change here may get a space later.
                let searchable = read_titles.is_some() || needs_search(&titles);
                SelectState::new(lines(&titles), selected, window, cx).searchable(searchable)
            });
            let renaming = read_titles.map(|read_titles| {
                cx.observe_in(&session, window, move |field, session, window, cx| {
                    let titles = read_titles(session.read(cx).project());
                    field.rename(titles, window, cx);
                })
            });
            let events = cx.subscribe(
                &select,
                move |_, _, event: &SelectEvent<SearchableVec<Line>>, cx| {
                    let SelectEvent::Confirm(Some(index)) = event else {
                        return;
                    };
                    let Some((_, new)) = values.get(*index) else {
                        return;
                    };
                    // Choosing what is chosen already must not undo what was changed in it since.
                    let current = read(&find, session.read(cx).project());
                    if current.is_some_and(|current| same(new, &current)) {
                        return;
                    }
                    let (find, new, then) = (find.clone(), new.clone(), then.clone());
                    let change = move |project: &mut Project| {
                        if let Some(value) = find(project) {
                            put(value, new);
                        }
                        if let Some(then) = then {
                            then(project);
                        }
                    };
                    session.update(cx, |session, cx| {
                        if rebuilds {
                            session.edit_layout_at(Some(at.clone()), change, cx);
                        } else {
                            session.edit_field(&at, change, cx);
                        }
                    });
                },
            );
            Self {
                description,
                titles,
                select,
                _subscriptions: [events].into_iter().chain(renaming).collect(),
            }
        })
    }

    /// Shows new names for the same values. With other values, the form is built again anyway.
    fn rename(&mut self, titles: Vec<SharedString>, window: &mut Window, cx: &mut Context<Self>) {
        if titles == self.titles || titles.len() != self.titles.len() {
            return;
        }
        self.select.update(cx, |select, cx| {
            let selected = select.selected_index(cx);
            select.set_items(lines(&titles), window, cx);
            select.set_selected_index(selected, window, cx);
        });
        self.titles = titles;
    }
}

impl Focusable for ChoiceField {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.select.focus_handle(cx)
    }
}

impl Render for ChoiceField {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_in_table = self.description.row.is_some();
        let chosen = self.select.read(cx).selected_index(cx);
        let chosen = chosen.and_then(|index| self.titles.get(index.row)).cloned();
        let tip = chosen.filter(|_| is_in_table);
        v_flex()
            .id(SharedString::from(format!(
                "choice-{}",
                self.description.key()
            )))
            .w_full()
            .gap_1()
            // The column may be too narrow for the whole name.
            .when_some(tip, |field, tip| {
                field.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            })
            .children(self.description.label(cx))
            .child(
                Select::new(&self.select)
                    .id(self.description.key())
                    .small()
                    .when(is_in_table, |select| {
                        select.menu_width(px(TABLE_MENU_WIDTH))
                    })
                    .w_full()
                    .placeholder(tr("action.select"))
                    .search_placeholder(tr("action.search"))
                    .empty(|_, cx| {
                        div()
                            .p_2()
                            .text_color(palette(cx).quiet)
                            .child(tr("action.nothing_found"))
                    })
                    .accessibility_label(self.description.spoken()),
            )
    }
}

/// The toolkit has no Swedish texts, so the menu for a right click in a field is written here.
fn edit_menu(menu: NativeMenu, _: &mut Window, _: &mut App) -> NativeMenu {
    menu.menu(tr("action.cut"), Box::new(Cut))
        .menu(tr("action.copy_text"), Box::new(Copy))
        .menu(tr("action.paste"), Box::new(Paste))
        .separator()
        .menu(tr("action.select_all"), Box::new(SelectAll))
}

//! Form fields that show and change one value in the project.

use std::rc::Rc;

use dygn_core::model::Project;
use gpui_kit::base::input::{Copy, Cut, Paste, SelectAll};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::component::searchable_list::SearchableListItem;
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::{IndexPath, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, FocusHandle, Focusable, IntoElement, ParentElement as _,
    Render, SharedString, Styled as _, Subscription, Window, div, px,
};

use rust_i18n::t;

use crate::format;
use crate::session::Session;
use crate::text::tr;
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
        }
    }
}

pub struct TextField {
    key: SharedString,
    name: SharedString,
    shows_label: bool,
    unit: Option<SharedString>,
    input: Entity<InputState>,
    session: Entity<Session>,
    conversion: Conversion,
    /// What the field held when the user came to it.
    before: String,
    wrong: bool,
    _events: Subscription,
}

/// What a field is called and how it is drawn.
#[derive(Clone)]
pub struct Description {
    pub key: SharedString,
    pub name: SharedString,
    pub shows_label: bool,
    pub unit: Option<SharedString>,
}

impl TextField {
    fn build(
        description: Description,
        conversion: Conversion,
        session: &Entity<Session>,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        let shown = (conversion.show)(session.read(cx).project());
        let Description {
            key,
            name,
            shows_label,
            unit,
        } = description;
        cx.new(|cx| {
            let before = shown.clone();
            let input = cx.new(|cx| InputState::new(window, cx).default_value(shown));
            let events = cx.subscribe_in(&input, window, Self::on_input);
            Self {
                key,
                name,
                shows_label,
                unit,
                input,
                session: session.clone(),
                conversion,
                before,
                wrong: false,
                _events: events,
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
        let field = cx.entity_id();
        self.session
            .update(cx, |session, cx| session.edit_field(field, change, cx));
        true
    }

    fn on_input(
        &mut self,
        input: &Entity<InputState>,
        event: &InputEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Focus if !self.wrong => {
                self.before = (self.conversion.show)(self.session.read(cx).project());
            }
            InputEvent::Change => {
                let text = input.read(cx).value();
                self.wrong = !self.apply(&text, cx);
                if self.wrong {
                    // Half a number on the way here was no choice of value. What the user typed
                    // stays in the field, with a note about what counts instead.
                    let before = self.before.clone();
                    self.apply(&before, cx);
                }
                cx.notify();
            }
            InputEvent::Blur => self.session.update(cx, |session, _| session.leave_field()),
            InputEvent::Focus | InputEvent::PressEnter { .. } => {}
        }
    }

    /// What the project counts with while the field holds something else.
    fn note(&self, cx: &App) -> Option<SharedString> {
        self.wrong.then(|| {
            let value = (self.conversion.show)(self.session.read(cx).project());
            let unit = self.unit.clone().unwrap_or_default();
            let value = format!("{value} {unit}");
            t!("problem.unreadable", value = value.trim())
                .into_owned()
                .into()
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
        v_flex()
            .w_full()
            .gap_1()
            .when(self.shows_label, |field| {
                field.child(label(self.name.clone(), cx))
            })
            .child(
                h_flex()
                    .w_full()
                    .when(self.wrong, |row| row.border_b_2().border_color(p.bad))
                    .child(
                        Input::new(&self.input)
                            .small()
                            .id(self.key.clone())
                            .aria_label(self.name.clone())
                            .context_menu(edit_menu)
                            .when_some(self.unit.clone(), |input, unit| {
                                input.suffix(
                                    div().text_size(px(12.0)).text_color(p.quiet).child(unit),
                                )
                            }),
                    ),
            )
            .children(
                self.note(cx)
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

fn lines(titles: &[SharedString]) -> Vec<Line> {
    let titles = titles.iter().cloned().enumerate();
    titles.map(|(index, title)| Line { title, index }).collect()
}

/// Picks one of a list of values.
pub struct ChoiceField {
    key: SharedString,
    name: SharedString,
    shows_label: bool,
    titles: Vec<SharedString>,
    select: Entity<SelectState<Vec<Line>>>,
    _subscriptions: Vec<Subscription>,
}

type Titles = Box<dyn Fn(&Project) -> Vec<SharedString>>;

pub struct Options<T> {
    pub values: Vec<(SharedString, T)>,
    /// Tells which line the current value belongs to.
    pub same: fn(&T, &T) -> bool,
    /// Puts the chosen value in the place of the current one.
    pub put: fn(&mut T, T),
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
            rebuilds: false,
            titles: None,
        }
    }
}

/// More lines than this get a search field.
const MOST_WITHOUT_SEARCH: usize = 12;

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
            rebuilds,
            titles: read_titles,
        } = options;
        let selected = read(&find, session.read(cx).project())
            .and_then(|current| values.iter().position(|(_, value)| same(value, &current)))
            .map(IndexPath::new);
        let titles: Vec<_> = values.iter().map(|(title, _)| title.clone()).collect();
        let Description {
            key,
            name,
            shows_label,
            ..
        } = description;
        let session = session.clone();
        cx.new(|cx: &mut Context<Self>| {
            let field = cx.entity_id();
            let searchable = titles.len() > MOST_WITHOUT_SEARCH;
            let select = cx.new(|cx| {
                SelectState::new(lines(&titles), selected, window, cx).searchable(searchable)
            });
            let renaming = read_titles.map(|read_titles| {
                cx.observe_in(&session, window, move |field, session, window, cx| {
                    let titles = read_titles(session.read(cx).project());
                    field.rename(titles, window, cx);
                })
            });
            let events = cx.subscribe(&select, move |_, _, event: &SelectEvent<Vec<Line>>, cx| {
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
                let (find, new) = (find.clone(), new.clone());
                let change = move |project: &mut Project| {
                    if let Some(value) = find(project) {
                        put(value, new);
                    }
                };
                session.update(cx, |session, cx| {
                    if rebuilds {
                        session.edit_layout(change, cx);
                    } else {
                        session.edit_field(field, change, cx);
                    }
                });
            });
            Self {
                key,
                name,
                shows_label,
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
        v_flex()
            .w_full()
            .gap_1()
            .when(self.shows_label, |field| {
                field.child(label(self.name.clone(), cx))
            })
            .child(
                Select::new(&self.select)
                    .id(self.key.clone())
                    .small()
                    .w_full()
                    .placeholder(tr("action.select"))
                    .search_placeholder(tr("action.search"))
                    .empty(|_, cx| {
                        div()
                            .p_2()
                            .text_color(palette(cx).quiet)
                            .child(tr("action.nothing_found"))
                    })
                    .accessibility_label(self.name.clone()),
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

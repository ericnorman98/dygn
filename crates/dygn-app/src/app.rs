//! The window: menu, navigation, page and key figures.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use dygn_core::climate::{Climate, DesignWinter};
use dygn_core::file::EXTENSION;
use dygn_core::library::Start;
use dygn_core::model::{ClimateChoice, Id};
use dygn_smhi::year::{FIRST_YEAR, actual_year};
use dygn_smhi::{Client, Position, SmhiError};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::command::{Command, CommandItem, CommandState};
use gpui_kit::component::list::ListItem;
use gpui_kit::component::menu::AppMenuBar;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::status_bar::StatusBar;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::tree::{TreeState, tree};
use gpui_kit::component::{
    Disableable as _, IconName, Sizable as _, ThemeMode, TitleBar, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Action, AnyView, App, AppContext as _, AsyncWindowContext, Context, Entity, FocusHandle,
    Focusable as _, FontWeight, InteractiveElement as _, IntoElement, KeyBinding, Menu, MenuItem,
    ParentElement as _, PathPromptOptions, Pixels, PromptLevel, Render, ScrollHandle,
    ScrollStrategy, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Task,
    WeakEntity, Window, WindowOptions, actions, div, px, size,
};
use rust_i18n::t;

use crate::export;
use crate::fields::{TABLE_FIELD, label};
use crate::figures::{Figures, OLDER_OPACITY};
use crate::form::{Builder, FormView, RowEdit, Stop, forget_removed};
use crate::format::number;
use crate::lists::ListView;
use crate::nav::{self, List, Page, Target, ZonePart};
use crate::pages;
use crate::recovery;
use crate::results::ResultView;
use crate::session::{Session, Status};
use crate::text::{self, tr};
use crate::theme::{self, palette};

actions!(
    dygn,
    [
        NewProject,
        OpenProject,
        Save,
        SaveAs,
        ChooseClimate,
        FetchYear,
        ExportReport,
        ExportHours,
        Undo,
        Redo,
        ToggleTheme,
        ToggleFigures,
        FocusNavigation,
        EnterPage,
        Find,
        NextPart,
        PreviousPart,
        PageUp,
        PageDown,
        ScrollUp,
        ScrollDown,
        ScrollToStart,
        ScrollToEnd,
        RowAbove,
        RowBelow,
        RaiseRow,
        CopyRow,
        RemoveRow,
        About,
        Quit
    ]
);

const CONTEXT: &str = "Dygn";
/// The key context of the page in the middle.
const PAGE: &str = "Page";
const NAVIGATION_WIDTH: f32 = 236.0;
/// In a narrower window the tables need the place of the key figures.
const ROOM_FOR_FIGURES: f32 = 1300.0;
const FIGURES_WIDTH: f32 = 290.0;
/// Wider than this, the eye loses the line from a name to its figure.
const WIDEST_PAGE: f32 = 1280.0;
/// How far an arrow key scrolls.
const SCROLL_STEP: Pixels = px(60.0);
/// A name in the navigation with more letters than this may be cut off.
const LONGEST_SEEN: usize = 22;
/// The key context that the toolkit gives the navigation.
const TREE: &str = "Tree";

pub struct MainWindow {
    session: Entity<Session>,
    page: Page,
    view: AnyView,
    figures: Entity<Figures>,
    menu: Entity<AppMenuBar>,
    tree: Entity<TreeState>,
    tree_pages: Vec<(SharedString, Page)>,
    open_lists: Vec<List>,
    /// The part of a zone that was shown last. The navigation leads to the same part of a zone.
    zone_part: Option<ZonePart>,
    /// The version of the project's layout that the page was built for.
    built_for: u64,
    focus: FocusHandle,
    /// The page itself has the focus until the user goes to a field in it with Tab.
    page_focus: FocusHandle,
    scroll: ScrollHandle,
    form: Option<Entity<FormView>>,
    /// What the user has chosen. Until then, the width of the window decides.
    shows_figures: Option<bool>,
    /// Where Tab enters the navigation. The tree itself can't be a stop.
    navigation_focus: FocusHandle,
    /// The fields of the page that is shown.
    stops: Vec<Stop>,
    /// A file is being chosen, read or written. One at a time.
    is_busy: bool,
    /// The weather of a year is on its way. Dropping the task gives it up.
    fetching: Option<(i32, Task<()>)>,
    _subscriptions: Vec<Subscription>,
}

/// There is one message about why nothing can be exported at a time.
struct ExportProblem;

/// Sets up everything a window needs. Call once, before the first window.
pub fn init(cx: &mut App) {
    gpui_kit::init(cx);
    rust_i18n::set_locale("sv");
    theme::apply(ThemeMode::Light, cx);
    cx.bind_keys([
        KeyBinding::new("ctrl-n", NewProject, Some(CONTEXT)),
        KeyBinding::new("ctrl-o", OpenProject, Some(CONTEXT)),
        KeyBinding::new("ctrl-s", Save, Some(CONTEXT)),
        KeyBinding::new("ctrl-shift-s", SaveAs, Some(CONTEXT)),
        KeyBinding::new("ctrl-p", ExportReport, Some(CONTEXT)),
        KeyBinding::new("ctrl-z", Undo, Some(CONTEXT)),
        KeyBinding::new("ctrl-y", Redo, Some(CONTEXT)),
        KeyBinding::new("ctrl-q", Quit, Some(CONTEXT)),
        KeyBinding::new("f6", FocusNavigation, Some(CONTEXT)),
        KeyBinding::new("f7", ToggleFigures, Some(CONTEXT)),
        KeyBinding::new("ctrl-k", Find, Some(CONTEXT)),
        KeyBinding::new("ctrl-f", Find, Some(CONTEXT)),
        KeyBinding::new("ctrl-pagedown", NextPart, Some(CONTEXT)),
        KeyBinding::new("ctrl-pageup", PreviousPart, Some(CONTEXT)),
        KeyBinding::new("up", ScrollUp, Some(PAGE)),
        KeyBinding::new("down", ScrollDown, Some(PAGE)),
        KeyBinding::new("home", ScrollToStart, Some(PAGE)),
        KeyBinding::new("end", ScrollToEnd, Some(PAGE)),
        KeyBinding::new("enter", EnterPage, Some(TREE)),
    ]);
    // The toolkit binds some of these to editing of long texts, and there are none here.
    let in_fields = format!("{CONTEXT} > Input");
    let in_tables = format!("{TABLE_FIELD} > Input");
    for context in [PAGE, in_fields.as_str()] {
        cx.bind_keys([
            KeyBinding::new("pageup", PageUp, Some(context)),
            KeyBinding::new("pagedown", PageDown, Some(context)),
        ]);
    }
    cx.bind_keys([
        KeyBinding::new("ctrl-p", ExportReport, Some(&in_fields)),
        KeyBinding::new("ctrl-z", Undo, Some(&in_fields)),
        KeyBinding::new("ctrl-y", Redo, Some(&in_fields)),
        KeyBinding::new("ctrl-shift-z", Redo, Some(&in_fields)),
        KeyBinding::new("ctrl-n", NewProject, Some(&in_fields)),
        KeyBinding::new("ctrl-k", Find, Some(&in_fields)),
        KeyBinding::new("ctrl-f", Find, Some(&in_fields)),
        KeyBinding::new("up", RowAbove, Some(&in_tables)),
        KeyBinding::new("down", RowBelow, Some(&in_tables)),
        KeyBinding::new("enter", RowBelow, Some(&in_tables)),
        KeyBinding::new("alt-up", RaiseRow, Some(&in_tables)),
        KeyBinding::new("ctrl-d", CopyRow, Some(&in_tables)),
        KeyBinding::new("ctrl-delete", RemoveRow, Some(&in_tables)),
        // The dropdowns of a table are on the page too.
        KeyBinding::new("alt-up", RaiseRow, Some(PAGE)),
        KeyBinding::new("ctrl-d", CopyRow, Some(PAGE)),
        KeyBinding::new("ctrl-delete", RemoveRow, Some(PAGE)),
    ]);
    let menu = |name: &str, items: Vec<MenuItem>| Menu {
        name: tr(name),
        items,
        disabled: false,
    };
    let menus = || {
        vec![
            menu(
                "menu.file",
                vec![
                    MenuItem::action(tr("menu.new"), NewProject),
                    MenuItem::action(tr("menu.open"), OpenProject),
                    MenuItem::separator(),
                    MenuItem::action(tr("menu.save"), Save),
                    MenuItem::action(tr("menu.save_as"), SaveAs),
                    MenuItem::separator(),
                    MenuItem::action(tr("menu.report"), ExportReport),
                    MenuItem::action(tr("menu.hours"), ExportHours),
                    MenuItem::separator(),
                    MenuItem::action(tr("menu.quit"), Quit),
                ],
            ),
            menu(
                "menu.edit",
                vec![
                    MenuItem::action(tr("menu.undo"), Undo),
                    MenuItem::action(tr("menu.redo"), Redo),
                    MenuItem::separator(),
                    MenuItem::action(tr("menu.climate"), ChooseClimate),
                    MenuItem::action(tr("menu.fetch_year"), FetchYear),
                ],
            ),
            menu(
                "menu.view",
                vec![
                    MenuItem::action(tr("menu.find"), Find),
                    MenuItem::action(tr("menu.navigation"), FocusNavigation),
                    MenuItem::action(tr("menu.figures"), ToggleFigures),
                    MenuItem::action(tr("menu.theme"), ToggleTheme),
                ],
            ),
            menu("menu.help", vec![MenuItem::action(tr("menu.about"), About)]),
        ]
    };
    cx.set_menus(menus());
    gpui_kit::base::GlobalState::global_mut(cx)
        .set_app_menus(menus().into_iter().map(Menu::owned).collect());
}

pub fn window_options() -> WindowOptions {
    WindowOptions {
        window_min_size: Some(size(px(1100.0), px(640.0))),
        ..TitleBar::window_options()
    }
}

/// The pages of a zone, in the order of their tabs.
fn zone_pages(id: Id) -> [Page; 6] {
    let [surfaces, windows, bridges, ventilation, operation] =
        ZonePart::ALL.map(|part| Page::ZonePart(part, id));
    let general = Page::Item(List::Zones, id);
    [general, surfaces, windows, bridges, ventilation, operation]
}

/// The path with the ending, unless it has it already. Some dialogs leave that to the program, and
/// in a name such as "Kv. Eken 1.2" the last part is no ending.
fn with_ending(path: PathBuf, ending: &str) -> PathBuf {
    let has_ending = path
        .extension()
        .is_some_and(|other| other.eq_ignore_ascii_case(ending));
    if has_ending {
        return path;
    }
    let mut name = path.into_os_string();
    name.push(".");
    name.push(ending);
    name.into()
}

/// What the user picked in a file dialog. A dialog that couldn't open is reported.
fn picked<T>(
    answer: Result<gpui_kit::Result<Option<T>>, impl std::error::Error>,
) -> Result<Option<T>, SharedString> {
    match answer {
        Ok(Ok(choice)) => Ok(choice),
        Ok(Err(error)) => Err(t!("error.dialog", cause = error).into_owned().into()),
        // The window closed while the dialog was open.
        Err(_) => Ok(None),
    }
}

impl MainWindow {
    pub fn new(window: &mut Window, cx: &mut App) -> Entity<Self> {
        let view = cx.new(|cx| {
            let session = cx.new(Session::new);
            let figures = Figures::new(session.clone(), cx);
            let tree = cx.new(|cx| TreeState::new(cx));
            let navigation_focus = cx.focus_handle();
            let subscriptions = vec![
                cx.on_focus(&navigation_focus, window, |this: &mut Self, window, cx| {
                    this.focus_navigation(window, cx);
                }),
                cx.observe_in(&session, window, Self::on_session_changed),
                cx.observe_in(&tree, window, Self::on_tree_changed),
            ];
            let mut this = Self {
                page: Page::Project,
                view: figures.clone().into(),
                figures,
                menu: AppMenuBar::new(cx),
                tree,
                tree_pages: Vec::new(),
                open_lists: vec![List::Zones],
                zone_part: None,
                built_for: 0,
                focus: cx.focus_handle(),
                page_focus: cx.focus_handle(),
                scroll: ScrollHandle::new(),
                form: None,
                shows_figures: None,
                navigation_focus,
                stops: Vec::new(),
                is_busy: false,
                fetching: None,
                _subscriptions: subscriptions,
                session,
            };
            this.show(Page::Project, window, cx);
            this
        });
        let handle = view.downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            handle
                .update(cx, |this, cx| this.may_close(window, cx))
                .unwrap_or(true)
        });
        view
    }

    pub fn session(&self) -> &Entity<Session> {
        &self.session
    }

    pub fn page(&self) -> Page {
        self.page
    }

    /// Opens a page. Tab goes to its first field, and the arrow keys scroll it.
    pub fn show(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.build(page, window, cx);
        self.enter(None, window, cx);
    }

    /// Makes the form or the view of a page anew, and leaves the focus where it is.
    fn build(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        let session = self.session.clone();
        self.built_for = session.read(cx).layout_version;
        let is_new_page = page != self.page;
        if is_new_page {
            self.scroll = ScrollHandle::new();
        }
        self.page = page;
        match page {
            Page::ZonePart(part, _) => self.zone_part = Some(part),
            Page::Item(List::Zones, _) => self.zone_part = None,
            _ => {}
        }
        self.stops.clear();
        self.form = None;
        self.view = match page {
            Page::List(list) => ListView::new(session, list, cx).into(),
            page if page.is_result() => ResultView::new(session, page, cx).into(),
            page => {
                let mut builder = Builder::new(page, &session, window, cx);
                pages::build(page, &mut builder);
                let sections = builder.sections;
                self.stops = builder.stops;
                let scroll = self.scroll.clone();
                let form = FormView::new(page, session.clone(), sections, scroll, cx);
                self.form = Some(form.clone());
                // A field that is gone can't be put right.
                let has_field = |field: &str| self.stops.iter().any(|stop| stop.key == field);
                session.update(cx, |session, _| session.keep_unreadable_in(page, has_field));
                form.into()
            }
        };
        if let Page::Item(list, _) = page.in_navigation()
            && !self.open_lists.contains(&list)
        {
            self.open_lists.push(list);
        }
        self.update_tree(cx);
        if is_new_page {
            self.tree.update(cx, |tree, _| {
                if let Some(index) = tree.selected_index() {
                    tree.scroll_to_item(index, ScrollStrategy::Nearest);
                }
            });
        }
        cx.notify();
    }

    /// The field with a key, or what comes nearest: the same column in the row above when the row
    /// was the last one and is gone, the first field of the row, or the button that adds one to an
    /// empty table.
    fn stop(&self, key: &str) -> Option<&Stop> {
        let find = |key: &str| self.stops.iter().find(|stop| stop.key == key);
        if let Some(stop) = find(key) {
            return Some(stop);
        }
        let mut names = key.splitn(3, '-');
        let table = names.next()?;
        let row: usize = names.next()?.parse().ok()?;
        let column = names.next().unwrap_or_default();
        let first_in = |row: usize| {
            self.stops.iter().find(|stop| {
                stop.in_table()
                    .is_some_and(|(other, index, _)| other == table && index == row)
            })
        };
        let above = || {
            let above = row.checked_sub(1)?;
            find(&format!("{table}-{above}-{column}")).or_else(|| first_in(above))
        };
        first_in(row)
            .or_else(above)
            .or_else(|| find(&format!("{table}-add")))
    }

    /// Goes on in a field, or on the page when it has no such field. Shortcuts and menus reach the
    /// window through what has the focus, so it is never left on something that is gone.
    fn enter(&self, field: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        match field.and_then(|field| self.stop(field)) {
            Some(stop) => stop.enter(window, cx),
            None => window.focus(&self.page_focus, cx),
        }
    }

    fn update_tree(&mut self, cx: &mut Context<Self>) {
        let (items, pages) = nav::tree(self.session.read(cx).project(), &self.open_lists);
        self.tree_pages = pages;
        let selected = self.page.in_navigation().id();
        self.tree.update(cx, |tree, cx| {
            tree.set_items(items, cx);
            let index = tree.index_of(&selected);
            tree.set_selected_index(index, cx);
        });
    }

    fn on_session_changed(
        &mut self,
        session: Entity<Session>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let next = session.update(cx, |session, _| session.take_next());
        let (version, page) = {
            let session = session.read(cx);
            let wanted = next.as_ref().map_or(self.page, |target| target.page);
            (session.layout_version, wanted.or_list(session.project()))
        };
        let has_new_layout = version != self.built_for;
        let was_in = self.stops.iter();
        let mut was_in = was_in.filter(|stop| stop.focus.contains_focused(window, cx));
        let was_in = was_in.next().map(|stop| stop.key.clone());
        let was_on_page = self.page_focus.contains_focused(window, cx);
        let is_new_page = page != self.page;
        if has_new_layout || is_new_page {
            self.build(page, window, cx);
        } else {
            // A name may have changed.
            self.update_tree(cx);
        }
        if let Some(target) = next {
            self.enter(target.field.as_deref(), window, cx);
        } else if is_new_page {
            self.enter(None, window, cx);
        } else if has_new_layout && was_on_page {
            // The form was built anew. Go on in the same field.
            match was_in.and_then(|was_in| self.stop(&was_in)) {
                Some(stop) => window.focus(&stop.focus, cx),
                None => self.enter(None, window, cx),
            }
        }
        cx.notify();
    }

    fn on_tree_changed(
        &mut self,
        tree: Entity<TreeState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tree = tree.read(cx);
        let page_of = |id: &SharedString| {
            self.tree_pages
                .iter()
                .find(|(other, _)| other == id)
                .map(|(_, page)| *page)
        };
        // What the user opened and closed in the tree stays so when it is built again.
        let mut open_lists = Vec::new();
        for index in 0.. {
            let Some(entry) = tree.entry(index) else {
                break;
            };
            if entry.is_expanded()
                && let Some(Page::List(list)) = page_of(&entry.item().id)
            {
                open_lists.push(list);
            }
        }
        let selected = tree.selected_item().and_then(|item| page_of(&item.id));
        self.open_lists = open_lists;
        if let Some(page) = selected.filter(|page| *page != self.page.in_navigation()) {
            let page = match (page, self.zone_part) {
                (Page::Item(List::Zones, id), Some(part)) => Page::ZonePart(part, id),
                _ => page,
            };
            // The arrow keys go on in the navigation.
            let stays = self.tree.read(cx).focus_handle(cx).is_focused(window);
            self.build(page, window, cx);
            if !stays {
                self.enter(None, window, cx);
            }
        }
    }

    fn on_undo(&mut self, _: &Undo, window: &mut Window, cx: &mut Context<Self>) {
        let mut stops = self.stops.iter();
        let current = stops.find(|stop| stop.focus.contains_focused(window, cx));
        let field = current.map(|stop| Target::field(self.page, stop.key.clone()));
        let field = field.filter(|field| self.session.read(cx).unreadable_at(field).is_some());
        self.session.update(cx, |session, cx| match field {
            // The text never reached the project, so there is no step to take back.
            Some(field) => session.forget_unreadable(&field, cx),
            None => session.undo(cx),
        });
        forget_removed(window, cx);
    }

    /// Goes from the navigation to the first field of the page, or to the page itself.
    fn enter_page(&mut self, _: &EnterPage, window: &mut Window, cx: &mut Context<Self>) {
        match self.stops.first() {
            Some(stop) => stop.enter(window, cx),
            None => window.focus(&self.page_focus, cx),
        }
    }

    /// Goes to the same column in another row of a table.
    fn go_to_row(&self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        let mut stops = self.stops.iter();
        let current = stops.find(|stop| stop.focus.contains_focused(window, cx));
        let Some((table, row, column)) = current.and_then(Stop::in_table) else {
            return;
        };
        let Some(row) = row.checked_add_signed(step) else {
            return;
        };
        let key = format!("{table}-{row}-{column}");
        let add = format!("{table}-add");
        let find = |key: &str| self.stops.iter().find(|stop| stop.key == key);
        // Below the last row is the button that adds another.
        if let Some(stop) = find(&key).or_else(|| find(&add)) {
            stop.enter(window, cx);
        }
    }

    /// Does something with the row that has the focus.
    fn edit_row(&self, edit: RowEdit, window: &mut Window, cx: &mut Context<Self>) {
        let mut stops = self.stops.iter();
        let current = stops.find(|stop| stop.focus.contains_focused(window, cx));
        if let Some((table, row, column)) = current.and_then(Stop::in_table)
            && let Some(form) = self.form.clone()
        {
            form.update(cx, |form, cx| {
                form.edit_row(table, row, Some(column), edit, window, cx);
            });
        }
    }

    fn shows_figures(&self, window: &Window) -> bool {
        self.shows_figures
            .unwrap_or_else(|| window.viewport_size().width >= px(ROOM_FOR_FIGURES))
    }

    fn scroll_by(&self, step: Pixels, cx: &mut Context<Self>) {
        let mut offset = self.scroll.offset();
        offset.y = (offset.y - step).clamp(-self.scroll.max_offset().y, px(0.0));
        self.scroll.set_offset(offset);
        cx.notify();
    }

    /// Most of what is seen, so that a line of the old remains to go on from.
    fn page_step(&self) -> Pixels {
        self.scroll.bounds().size.height * 0.85
    }

    /// Goes to the next or the previous part of a zone, round and round.
    fn go_to_part(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Page::Item(List::Zones, id) = self.page.in_navigation() else {
            return;
        };
        let pages = zone_pages(id);
        let current = pages.iter().position(|page| *page == self.page);
        let count = pages.len() as isize;
        let next = (current.unwrap_or(0) as isize + step).rem_euclid(count);
        if let Some(page) = pages.get(next as usize) {
            self.show(*page, window, cx);
        }
    }

    /// Lets the user look for a page or something on one.
    fn find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let session = self.session.clone();
        let finds = nav::finds(session.read(cx).project(), self.page);
        let state = cx.new(|cx| CommandState::new(window, cx));
        let field = state.clone();
        window.open_dialog(cx, move |dialog, _, cx| {
            // The toolkit looks for the whole text. Here the words may stand in any order.
            let finds = nav::found(&finds, &state.read(cx).query(cx));
            let items = finds
                .iter()
                .map(|find| CommandItem::new().label(find.title.clone()));
            let targets: Vec<_> = finds.iter().map(|find| find.target.clone()).collect();
            let session = session.clone();
            let command = Command::new(&state)
                .items(items)
                .filterable(false)
                .on_query(|_, window, _| window.refresh())
                .bordered(false)
                .placeholder(tr("find.placeholder"))
                .aria_label(tr("menu.find"))
                .empty(|_, _, cx| {
                    div()
                        .p_3()
                        .text_color(palette(cx).quiet)
                        .child(tr("action.nothing_found"))
                })
                .on_confirm(move |index, window, cx| {
                    window.close_dialog(cx);
                    if let Some(target) = targets.get(index.row) {
                        let target = target.clone();
                        session.update(cx, |session, cx| session.go_to(target, cx));
                    }
                })
                .on_cancel(|window, cx| window.close_dialog(cx));
            dialog
                .title(tr("menu.find_title"))
                .width(px(560.0))
                .child(command)
        });
        field.update(cx, |field, cx| field.focus(window, cx));
    }

    /// Says why there is nothing to export, in the place of what it said before.
    fn refuse_export(reason: SharedString, window: &mut Window, cx: &mut App) {
        window.push_notification(Notification::warning(reason).id::<ExportProblem>(), cx);
    }

    fn report_error(message: SharedString, window: &mut Window, cx: &mut App) {
        window.push_notification(Notification::error(message).autohide(false), cx);
    }

    fn focus_navigation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.tree.update(cx, |tree, cx| tree.focus(window, cx));
        cx.notify();
    }

    /// Runs a file operation that may ask the user something, and shows what went wrong.
    fn run<F>(&mut self, window: &mut Window, cx: &mut Context<Self>, work: F)
    where
        F: AsyncFnOnce(WeakEntity<Self>, &mut AsyncWindowContext) -> Result<(), SharedString>
            + 'static,
    {
        if std::mem::replace(&mut self.is_busy, true) {
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            let outcome = work(this.clone(), cx).await;
            // Nobody is left to tell when the window has closed.
            let _ = this.update_in(cx, |this, window, cx| {
                this.is_busy = false;
                if let Err(message) = outcome {
                    Self::report_error(message, window, cx);
                }
            });
        })
        .detach();
    }

    /// Asks a question with a safe answer first. Returns whether the user chose the other one.
    async fn confirms(
        question: SharedString,
        detail: SharedString,
        yes: &str,
        cx: &mut AsyncWindowContext,
    ) -> bool {
        let answers = [tr("unsaved.cancel"), tr(yes)];
        let Ok(answer) = cx.update(|window, cx| {
            let answers = answers.each_ref().map(|answer| answer.as_ref());
            window.prompt(PromptLevel::Warning, &question, Some(&detail), &answers, cx)
        }) else {
            return false;
        };
        matches!(answer.await, Ok(1))
    }

    /// Asks where a new file should be. `None` when the user changes their mind.
    async fn ask_where(
        this: &WeakEntity<Self>,
        name: Option<String>,
        ending: &str,
        cx: &mut AsyncWindowContext,
    ) -> Result<Option<PathBuf>, SharedString> {
        let Ok(answer) = this.update(cx, |this, cx| {
            let session = this.session.read(cx);
            let directory = session
                .path
                .as_deref()
                .and_then(Path::parent)
                .map(Path::to_owned);
            let directory = directory.or_else(std::env::home_dir).unwrap_or_default();
            let name: String = name
                .unwrap_or_else(|| session.project().info.name.clone())
                .chars()
                .map(|c| {
                    if r#"\/:*?"<>|"#.contains(c) || c.is_control() {
                        '-'
                    } else {
                        c
                    }
                })
                .collect();
            let name = match name.trim() {
                "" => tr("section.project").to_string(),
                name => name.to_owned(),
            };
            cx.prompt_for_new_path(&directory, Some(&format!("{name}.{ending}")))
        }) else {
            return Ok(None);
        };
        let Some(chosen) = picked(answer.await)? else {
            return Ok(None);
        };
        let path = with_ending(chosen.clone(), ending);
        // The dialog has asked about the name it was given, but not about the one with an ending.
        if path != chosen && path.exists() {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let question = t!("replace.exists", name = name).into_owned().into();
            if !Self::confirms(question, tr("replace.exists_detail"), "replace.replace", cx).await {
                return Ok(None);
            }
        }
        Ok(Some(path))
    }

    /// Returns whether the project was saved.
    async fn save(
        this: &WeakEntity<Self>,
        asks: bool,
        cx: &mut AsyncWindowContext,
    ) -> Result<bool, SharedString> {
        let known = this
            .update(cx, |this, cx| {
                let session = this.session.read(cx);
                let path = session.path.clone().filter(|_| !asks)?;
                Some((path, session.is_changed_on_disk()))
            })
            .unwrap_or(None);
        let path = match known {
            Some((path, is_changed)) => {
                let question = tr("replace.changed");
                let detail = tr("replace.changed_detail");
                if is_changed && !Self::confirms(question, detail, "replace.replace", cx).await {
                    return Ok(false);
                }
                path
            }
            None => match Self::ask_where(this, None, EXTENSION, cx).await? {
                Some(path) => path,
                None => return Ok(false),
            },
        };
        this.update(cx, |this, cx| {
            this.session
                .update(cx, |session, cx| session.save(&path, cx))
        })
        .unwrap_or(Ok(()))
        .map_err(|error| text::file_error(&error, "error.write_file"))?;
        // Nobody is left to tell when the window has closed.
        let _ = this.update_in(cx, |this, window, cx| {
            let count = this.session.read(cx).unreadable().len();
            if count > 0 {
                let message = t!("status.not_all_saved", count = count).into_owned();
                window.push_notification(Notification::warning(message), cx);
            }
        });
        Ok(true)
    }

    /// Lets the user save before the project is replaced. Returns whether to go on.
    async fn settle(
        this: &WeakEntity<Self>,
        cx: &mut AsyncWindowContext,
    ) -> Result<bool, SharedString> {
        let has_changes = this
            .update(cx, |this, cx| this.session.read(cx).has_unsaved_changes())
            .unwrap_or(false);
        if !has_changes {
            return Ok(true);
        }
        let answers = [
            tr("unsaved.save"),
            tr("unsaved.discard"),
            tr("unsaved.cancel"),
        ];
        let Ok(answer) = cx.update(|window, cx| {
            let answers = answers.each_ref().map(|answer| answer.as_ref());
            let (question, detail) = (tr("unsaved.question"), tr("unsaved.detail"));
            window.prompt(PromptLevel::Warning, &question, Some(&detail), &answers, cx)
        }) else {
            return Ok(false);
        };
        match answer.await {
            Ok(0) => Self::save(this, false, cx).await,
            Ok(1) => {
                let _ = this.update(cx, |this, cx| {
                    this.session.update(cx, |session, _| session.discard_copy());
                });
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    fn may_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.session.read(cx).has_unsaved_changes() {
            return true;
        }
        self.run(window, cx, async |this, cx| {
            if Self::settle(&this, cx).await? {
                let _ = cx.update(|window, _| window.remove_window());
            }
            Ok(())
        });
        false
    }

    /// Asks what the new building is like, and only then about the work that it replaces.
    fn ask_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        window.open_dialog(cx, move |dialog, _, cx| {
            let starts = Start::ALL.map(|start| {
                let this = this.clone();
                let key = match start {
                    Start::House => "house",
                    Start::Apartments => "apartments",
                    Start::Office => "office",
                    Start::Example => "example",
                };
                h_flex()
                    .gap_3()
                    .child(
                        Button::new(SharedString::from(format!("start-{key}")))
                            .outline()
                            .w(px(170.0))
                            .label(tr(&format!("start.{key}")))
                            .on_click(move |_, window, cx| {
                                window.close_dialog(cx);
                                let _ = this.update(cx, |this, cx| this.start(start, window, cx));
                            }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .child(label(tr(&format!("start.{key}_detail")), cx)),
                    )
            });
            dialog
                .title(tr("start.question"))
                .width(px(560.0))
                .child(v_flex().gap_3().children(starts))
        });
    }

    fn start(&mut self, start: Start, window: &mut Window, cx: &mut Context<Self>) {
        self.run(window, cx, async move |this, cx| {
            if Self::settle(&this, cx).await? {
                let _ = this.update(cx, |this, cx| {
                    this.fetching = None;
                    this.session
                        .update(cx, |session, cx| session.start_new(start, cx));
                });
            }
            Ok(())
        });
    }

    /// Keeps a copy of unsaved work in a folder, and offers what an earlier Dygn left there when
    /// it was stopped.
    pub fn keep_copies_in(&mut self, folder: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let left_behind = recovery::left_behind(folder);
        self.session
            .update(cx, |session, _| session.keep_copies_in(folder));
        if left_behind.is_empty() {
            return;
        }
        self.run(window, cx, async move |this, cx| {
            for work in left_behind {
                let answers = [tr("recovery.open"), tr("recovery.discard")];
                let question = t!("recovery.question", name = work.project.info.name);
                let Ok(answer) = cx.update(|window, cx| {
                    let answers = answers.each_ref().map(|answer| answer.as_ref());
                    let detail = tr("recovery.detail");
                    window.prompt(PromptLevel::Info, &question, Some(&detail), &answers, cx)
                }) else {
                    return Ok(());
                };
                match answer.await {
                    Ok(1) => work.remove(),
                    // The others are offered at the next start.
                    Ok(_) => {
                        let is_safe = this.update(cx, |this, cx| {
                            this.session
                                .update(cx, |session, cx| session.recover(work.project.clone(), cx))
                        });
                        if is_safe.unwrap_or(false) {
                            work.remove();
                        }
                        return Ok(());
                    }
                    // The window closed without an answer.
                    Err(_) => return Ok(()),
                }
            }
            Ok(())
        });
    }

    fn on_about(&mut self, _: &About, window: &mut Window, cx: &mut Context<Self>) {
        let title = t!("about.title", version = env!("CARGO_PKG_VERSION"));
        let (detail, close) = (tr("about.detail"), tr("about.close"));
        // There is one answer, so nobody needs to wait for it.
        drop(window.prompt(
            PromptLevel::Info,
            &title,
            Some(&detail),
            &[close.as_ref()],
            cx,
        ));
    }

    fn pick_file(
        cx: &App,
        title: &str,
    ) -> impl Future<Output = Result<Option<PathBuf>, SharedString>> + use<> {
        let answer = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(tr(title)),
        });
        async move { Ok(picked(answer.await)?.and_then(|paths| paths.into_iter().next())) }
    }

    fn on_open(&mut self, _: &OpenProject, window: &mut Window, cx: &mut Context<Self>) {
        self.run(window, cx, async |this, cx| {
            if !Self::settle(&this, cx).await? {
                return Ok(());
            }
            let Ok(answer) = cx.update(|_, cx| Self::pick_file(cx, "menu.open")) else {
                return Ok(());
            };
            let Some(path) = answer.await? else {
                return Ok(());
            };
            this.update(cx, |this, cx| {
                this.session
                    .update(cx, |session, cx| session.open(&path, cx))?;
                // It was for the building before.
                this.fetching = None;
                Ok(())
            })
            .unwrap_or(Ok(()))
            .map_err(|error| text::file_error(&error, "error.read_file"))
        });
    }

    fn on_choose_climate(
        &mut self,
        _: &ChooseClimate,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run(window, cx, async |this, cx| {
            let Ok(answer) = cx.update(|_, cx| Self::pick_file(cx, "menu.climate")) else {
                return Ok(());
            };
            let Some(path) = answer.await? else {
                return Ok(());
            };
            let _ = this.update(cx, |this, cx| this.use_climate(&path, cx));
            Ok(())
        });
    }

    fn use_climate(&mut self, path: &Path, cx: &mut Context<Self>) {
        let climate = ClimateChoice::File(path.to_string_lossy().into_owned());
        self.session.update(cx, |session, cx| {
            session.edit_layout(|project| project.site.climate = climate, cx);
            // The same file can hold something else now.
            session.recalculate(cx);
        });
    }

    /// Asks which year. The measured use of a building is compared with the weather it had.
    fn ask_year(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((year, _)) = &self.fetching {
            let message = t!("fetch.already", year = year).into_owned();
            Self::report_error(message.into(), window, cx);
            return;
        }
        let this = cx.weak_entity();
        let last_year = i32::from(jiff::Zoned::now().year()) - 1;
        window.open_dialog(cx, move |dialog, _, cx| {
            let years = (FIRST_YEAR..=last_year).rev().map(|year| {
                let this = this.clone();
                Button::new(("year", year as u32))
                    .label(year.to_string())
                    .outline()
                    .on_click(move |_, window, cx| {
                        window.close_dialog(cx);
                        let _ = this.update(cx, |this, cx| this.fetch_year(year, window, cx));
                    })
            });
            dialog.title(tr("fetch.question")).width(px(460.0)).child(
                v_flex()
                    .gap_4()
                    .child(label(tr("fetch.detail"), cx))
                    .child(h_flex().flex_wrap().gap_2().children(years)),
            )
        });
    }

    /// Asks where the file should be, and then fetches the year while the user goes on working.
    fn fetch_year(&mut self, year: i32, window: &mut Window, cx: &mut Context<Self>) {
        let municipality = self.session.read(cx).project().site.municipality.clone();
        let Some(winter) = DesignWinter::of(&municipality) else {
            Self::report_error(tr("error.select_municipality"), window, cx);
            return;
        };
        let place = Position {
            latitude_deg: winter.latitude_deg,
            longitude_deg: winter.longitude_deg,
        };
        self.run(window, cx, async move |this, cx| {
            let name = format!("{municipality} {year}");
            let Some(path) = Self::ask_where(&this, Some(name), "csv", cx).await? else {
                return Ok(());
            };
            let _ = this.update_in(cx, |this, window, cx| {
                let task = cx.spawn_in(window, async move |this, cx| {
                    let name = municipality.clone();
                    let fetched = cx
                        .background_spawn(
                            async move { actual_year(&Client::new(), &name, place, year) },
                        )
                        .await;
                    let _ = this.update_in(cx, |this, window, cx| {
                        this.fetching = None;
                        this.year_arrived(year, &municipality, fetched, &path, window, cx);
                    });
                });
                this.fetching = Some((year, task));
                cx.notify();
            });
            Ok(())
        });
    }

    fn year_arrived(
        &mut self,
        year: i32,
        municipality: &str,
        fetched: Result<Climate, SmhiError>,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let written = fetched
            .map_err(|error| text::weather_error(&error, year))
            .and_then(|climate| {
                std::fs::write(path, climate.to_library_csv([year; 12]))
                    .map_err(|error| text::io_error("error.write_file", path, &error))
            });
        let is_still_there = self.session.read(cx).project().site.municipality == municipality;
        match written {
            Ok(()) if is_still_there => self.use_climate(path, cx),
            Ok(()) => {
                let path = path.display();
                let message = t!("fetch.moved", name = municipality, year = year, path = path);
                Self::report_error(message.into_owned().into(), window, cx);
            }
            Err(message) => Self::report_error(message, window, cx),
        }
        cx.notify();
    }

    fn on_save(&mut self, _: &Save, window: &mut Window, cx: &mut Context<Self>) {
        self.run(window, cx, async |this, cx| {
            Self::save(&this, false, cx).await.map(|_| ())
        });
    }

    fn on_save_as(&mut self, _: &SaveAs, window: &mut Window, cx: &mut Context<Self>) {
        self.run(window, cx, async |this, cx| {
            Self::save(&this, true, cx).await.map(|_| ())
        });
    }

    /// Writes a file made from the finished calculation and opens it.
    fn export(
        &mut self,
        ending: &'static str,
        make: fn(&crate::session::Calculation) -> String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let session = self.session.read(cx);
        // What the user has typed must count, or be seen not to.
        if let Some(first) = session.first_fault() {
            Self::refuse_export(tr("error.export_invalid"), window, cx);
            self.session
                .update(cx, |session, cx| session.go_to(first, cx));
            return;
        }
        // An older calculation must never be handed over as the current one.
        let (content, open_questions) = match (&session.status, &session.calculation) {
            (Status::Ready, Some(calculation)) => (make(calculation), calculation.doubts.len()),
            (status, _) => {
                let message = match status {
                    Status::Calculating => "error.export_pending",
                    _ => "error.nothing_to_export",
                };
                Self::refuse_export(tr(message), window, cx);
                return;
            }
        };
        self.run(window, cx, async move |this, cx| {
            if open_questions > 0 {
                let question = t!("doubt.before_export", count = open_questions);
                let question = question.into_owned().into();
                let detail = tr("doubt.before_export_detail");
                if !Self::confirms(question, detail, "doubt.export_anyway", cx).await {
                    // The questions stand beside the key figures, which may be hidden.
                    let _ = this.update(cx, |this, cx| {
                        this.shows_figures = Some(true);
                        cx.notify();
                    });
                    return Ok(());
                }
            }
            let Some(path) = Self::ask_where(&this, None, ending, cx).await? else {
                return Ok(());
            };
            std::fs::write(&path, content)
                .map_err(|error| text::io_error("error.write_file", &path, &error))?;
            let _ = cx.update(|_, cx| cx.open_with_system(&path));
            Ok(())
        });
    }

    fn on_export_report(&mut self, _: &ExportReport, window: &mut Window, cx: &mut Context<Self>) {
        self.export(
            "html",
            |calculation| {
                let date = jiff::Zoned::now().strftime("%Y-%m-%d").to_string();
                export::report(calculation, &date)
            },
            window,
            cx,
        );
    }

    fn on_export_hours(&mut self, _: &ExportHours, window: &mut Window, cx: &mut Context<Self>) {
        self.export("csv", export::hours, window, cx);
    }

    fn title_bar(&self, window: &Window, cx: &App) -> impl IntoElement {
        let session = self.session.read(cx);
        let button = |id: &'static str, icon: IconName, tip: &str, action: Box<dyn Action>| {
            Button::new(id)
                .ghost()
                .small()
                .icon(icon)
                .tooltip_with_action(tr(tip), action.as_ref(), Some(CONTEXT))
                .accessibility_label(tr(tip))
                .on_click(move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx))
        };
        let name = match session.project().info.name.trim() {
            "" => tr("problem.unnamed"),
            name => name.to_owned().into(),
        };
        let marker = if session.has_unsaved_changes() {
            format!(" – {}", tr("status.changed"))
        } else {
            String::new()
        };
        let (can_undo, can_redo) = (session.can_undo(), session.can_redo());
        TitleBar::new().child(
            h_flex()
                .w_full()
                .pr_2()
                .gap_3()
                .child(
                    div()
                        .font_weight(FontWeight::BOLD)
                        .text_color(palette(cx).accent)
                        .child(tr("app.name")),
                )
                .child(div().flex_none().child(self.menu.clone()))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .truncate()
                        .text_center()
                        .child(format!("{name}{marker}")),
                )
                .child(
                    h_flex()
                        .gap_1()
                        .child(button(
                            "find",
                            IconName::Search,
                            "menu.find",
                            Box::new(Find),
                        ))
                        .child(
                            button("undo", IconName::Undo2, "menu.undo", Box::new(Undo))
                                .disabled(!can_undo),
                        )
                        .child(
                            button("redo", IconName::Redo2, "menu.redo", Box::new(Redo))
                                .disabled(!can_redo),
                        )
                        .child(
                            button(
                                "figures",
                                IconName::PanelRight,
                                "menu.figures",
                                Box::new(ToggleFigures),
                            )
                            .toggled(self.shows_figures(window)),
                        )
                        .child(button(
                            "theme",
                            IconName::Moon,
                            "menu.theme",
                            Box::new(ToggleTheme),
                        ))
                        .child(
                            Button::new("report")
                                .primary()
                                .small()
                                .icon(IconName::FileText)
                                .label(tr("menu.report_short"))
                                .tooltip_with_action(
                                    tr("menu.report"),
                                    &ExportReport,
                                    Some(CONTEXT),
                                )
                                .on_click(|_, window, cx| {
                                    window.dispatch_action(Box::new(ExportReport), cx);
                                }),
                        ),
                ),
        )
    }

    fn navigation(&self, window: &Window, cx: &App) -> impl IntoElement {
        // Inside the tree, Shift+Tab goes on to what comes before the navigation.
        let is_inside = self.tree.read(cx).focus_handle(cx).is_focused(window);
        let focus = self.navigation_focus.clone().tab_stop(!is_inside);
        let p = palette(cx);
        let faulty = self.faulty(cx);
        let state = self.tree.clone();
        let rows = tree(&self.tree, move |index, entry, is_selected, _, _| {
            let item = entry.item();
            if item.is_disabled() {
                return ListItem::new(index).pt_3().pb_1().bg(p.night).child(
                    div()
                        .pl_1()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.quiet_on_night)
                        .child(item.label.clone()),
                );
            }
            let is_faulty = faulty.contains(&item.id);
            let state = state.clone();
            // The building's own zones stand out from what they are put together of.
            let is_in_library = !entry.is_root() && !item.id.starts_with(List::Zones.key());
            let full_name = item.label.clone();
            let may_be_cut = full_name.chars().count() > LONGEST_SEEN;
            let icon = if entry.is_expanded() {
                IconName::ChevronDown
            } else {
                IconName::ChevronRight
            };
            ListItem::new(index)
                // Low enough for the results to stay in view on a laptop with a list open.
                .py(px(2.0))
                .rounded(px(4.0))
                .text_color(if is_selected || !is_in_library {
                    p.on_night
                } else {
                    p.quiet_on_night
                })
                .bg(if is_selected { p.night_raised } else { p.night })
                .border_l_2()
                .border_color(if is_selected { p.accent } else { p.night })
                .text_size(px(13.5))
                .child(
                    h_flex()
                        .gap_1()
                        .pl(px(14.0 * entry.depth() as f32))
                        .child(
                            div().w(px(16.0)).children(
                                entry
                                    .is_folder()
                                    .then(|| gpui_kit::component::Icon::new(icon).xsmall()),
                            ),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("name-{}", item.id)))
                                .flex_1()
                                .min_w(px(0.0))
                                .truncate()
                                .when(may_be_cut, |name| {
                                    name.tooltip(move |window, cx| {
                                        Tooltip::new(full_name.clone()).build(window, cx)
                                    })
                                })
                                // A click on the name of a list shows the list. The arrow folds
                                // it and opens it.
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    state.update(cx, |tree, cx| {
                                        tree.set_selected_index(Some(index), cx);
                                    });
                                })
                                .child(item.label.clone()),
                        )
                        .children(is_faulty.then(|| {
                            div()
                                .id(SharedString::from(format!("fault-{}", item.id)))
                                .role(gpui_kit::Role::Image)
                                .aria_label(tr("status.invalid"))
                                .size(px(8.0))
                                .rounded_full()
                                .flex_shrink_0()
                                .bg(p.bad_on_night)
                        })),
                )
        });
        div()
            .w(px(NAVIGATION_WIDTH))
            .h_full()
            .flex_shrink_0()
            .p_2()
            .track_focus(&focus)
            .border_2()
            .border_color(if is_inside && window.last_input_was_keyboard() {
                p.accent
            } else {
                p.night
            })
            .bg(p.night)
            .child(rows)
    }

    /// The lines in the navigation that lead to something wrong.
    fn faulty(&self, cx: &App) -> HashSet<SharedString> {
        let session = self.session.read(cx);
        let mut faulty = HashSet::new();
        for target in session.faults() {
            let page = target.page.in_navigation();
            faulty.insert(page.id());
            // A folded list has to say it for its items.
            if let Page::Item(list, _) = page
                && !self.open_lists.contains(&list)
            {
                faulty.insert(Page::List(list).id());
            }
        }
        faulty
    }

    /// The parts of a zone, each on a page of its own.
    fn zone_tabs(&self, id: Id, cx: &Context<Self>) -> impl IntoElement {
        let session = self.session.read(cx);
        let pages = zone_pages(id);
        let selected = pages.iter().position(|page| *page == self.page);
        let faults: Vec<_> = session.faults().map(|target| target.page).collect();
        let tabs = pages.map(|page| {
            let mut title = match page {
                Page::ZonePart(part, id) => {
                    let count = part.count(session.project(), id);
                    count.map_or_else(
                        || part.title().to_string(),
                        |count| format!("{} ({count})", part.title()),
                    )
                }
                _ => tr("zone_part.general").to_string(),
            };
            if faults.contains(&page) {
                title = format!("{title} – {}", tr("zone_part.fault"));
            }
            Tab::new().label(title)
        });
        TabBar::new("zone-parts")
            .underline()
            .selected_index(selected.unwrap_or(0))
            .children(tabs)
            .on_click(cx.listener(move |this, index: &usize, window, cx| {
                if let Some(page) = zone_pages(id).get(*index) {
                    this.show(*page, window, cx);
                }
            }))
    }

    fn status_bar(&self, cx: &Context<Self>) -> impl IntoElement {
        let session = self.session.read(cx);
        let doubts = session.calculation.as_ref().map_or(0, |c| c.doubts.len());
        let state = match &session.status {
            Status::Failed(_) => tr("status.failed"),
            _ if session.is_incomplete() => tr("status.to_fill_in"),
            _ if session.first_fault().is_some() => tr("status.invalid"),
            Status::Calculating => tr("status.calculating"),
            _ if doubts > 0 => t!("status.ready_with_doubts", count = doubts)
                .into_owned()
                .into(),
            _ => tr("status.ready"),
        };
        // What there is to put right or look at stands beside the key figures, which may be hidden.
        let has_more = doubts > 0 || session.first_fault().is_some();
        let state = if has_more {
            let button = Button::new("status").link().small().label(state);
            button
                .on_click(cx.listener(|this, _, _, cx| {
                    this.shows_figures = Some(true);
                    cx.notify();
                }))
                .into_any_element()
        } else {
            label(state, cx).into_any_element()
        };
        let fetching = self
            .fetching
            .as_ref()
            .map(|(year, _)| SharedString::from(t!("status.fetching", year = year).into_owned()));
        let climate = session.calculation.as_ref().map(|c| {
            let mean = number(c.climate.mean_temperature_c(), 1);
            SharedString::from(
                t!("status.climate", name = c.climate.name, mean = mean).into_owned(),
            )
        });
        let file = session.path.as_ref().map_or_else(
            || tr("status.not_saved"),
            |path| {
                let state = tr(if session.has_unsaved_changes() {
                    "status.changed"
                } else {
                    "status.saved"
                });
                format!("{} – {state}", path.display()).into()
            },
        );
        StatusBar::new()
            .left(state)
            .left(label(climate.unwrap_or_default(), cx))
            .left(label(fetching.unwrap_or_default(), cx))
            .right(label(file, cx))
    }
}

impl Render for MainWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let title = self.page.title(self.session.read(cx).project());
        let session = self.session.read(cx);
        let is_stale = self.page.is_result()
            && session.calculation.is_some()
            && matches!(session.status, Status::Invalid(_) | Status::Failed(_));
        let tabs = match self.page.in_navigation() {
            Page::Item(List::Zones, id) => Some(self.zone_tabs(id, cx)),
            _ => None,
        };
        // The name and the parts of the page stay in sight while the rest scrolls.
        let header = v_flex()
            .px_6()
            .pt_6()
            .pb_3()
            .gap_4()
            .max_w(px(WIDEST_PAGE))
            .child(
                div()
                    .text_size(px(24.0))
                    .line_height(px(30.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .children(tabs)
            .children(is_stale.then(|| {
                let to_fault = session.first_fault().map(|fault| {
                    let button = Button::new("to-fault").link().small();
                    button.label(tr("status.show_fault")).on_click(cx.listener(
                        move |this, _, _, cx| {
                            let fault = fault.clone();
                            this.session
                                .update(cx, |session, cx| session.go_to(fault, cx));
                        },
                    ))
                });
                h_flex()
                    .p_3()
                    .gap_3()
                    .rounded(px(4.0))
                    .bg(p.accent_soft)
                    .child(tr("status.stale"))
                    .children(to_fault)
            }));
        let content = div()
            .px_6()
            .pt_3()
            .pb_6()
            .max_w(px(WIDEST_PAGE))
            .opacity(if is_stale { OLDER_OPACITY } else { 1.0 })
            .child(self.view.clone());
        let scrolled = div()
            .id(self.page.id())
            .flex_1()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(content)
            .vertical_scrollbar(&self.scroll);
        // A result page may have nothing else that Tab can stop at.
        let focus = self.page_focus.clone().tab_stop(self.page.is_result());
        let page = v_flex()
            .key_context(PAGE)
            .track_focus(&focus)
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .on_action(cx.listener(|this, _: &PageUp, _, cx| {
                this.scroll_by(-this.page_step(), cx);
            }))
            .on_action(cx.listener(|this, _: &PageDown, _, cx| {
                this.scroll_by(this.page_step(), cx);
            }))
            .on_action(cx.listener(|this, _: &ScrollUp, _, cx| this.scroll_by(-SCROLL_STEP, cx)))
            .on_action(cx.listener(|this, _: &ScrollDown, _, cx| this.scroll_by(SCROLL_STEP, cx)))
            .on_action(cx.listener(|this, _: &ScrollToStart, _, cx| {
                this.scroll_by(-this.scroll.max_offset().y, cx);
            }))
            .on_action(cx.listener(|this, _: &ScrollToEnd, _, cx| {
                this.scroll_by(this.scroll.max_offset().y, cx);
            }))
            .on_action(cx.listener(|this, _: &RowAbove, window, cx| {
                this.go_to_row(-1, window, cx);
            }))
            .on_action(cx.listener(|this, _: &RowBelow, window, cx| {
                this.go_to_row(1, window, cx);
            }))
            .on_action(cx.listener(|this, _: &RaiseRow, window, cx| {
                this.edit_row(RowEdit::Raise, window, cx);
            }))
            .on_action(cx.listener(|this, _: &CopyRow, window, cx| {
                this.edit_row(RowEdit::Copy, window, cx);
            }))
            .on_action(cx.listener(|this, _: &RemoveRow, window, cx| {
                this.edit_row(RowEdit::Remove, window, cx);
            }))
            .child(header)
            .child(scrolled);
        v_flex()
            .size_full()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .bg(p.surface)
            .text_color(p.ink)
            // A menu gives the focus back when it closes. A dialog opens after that, and keeps it.
            .on_action(cx.listener(|_, _: &NewProject, window, cx| {
                cx.defer_in(window, Self::ask_start);
            }))
            .on_action(cx.listener(Self::on_open))
            .on_action(cx.listener(Self::on_save))
            .on_action(cx.listener(Self::on_save_as))
            .on_action(cx.listener(Self::on_choose_climate))
            .on_action(cx.listener(|_, _: &FetchYear, window, cx| {
                cx.defer_in(window, Self::ask_year);
            }))
            .on_action(cx.listener(Self::on_export_report))
            .on_action(cx.listener(Self::on_export_hours))
            .on_action(cx.listener(Self::on_undo))
            .on_action(cx.listener(|this, _: &Redo, window, cx| {
                this.session.update(cx, Session::redo);
                forget_removed(window, cx);
            }))
            .on_action(cx.listener(Self::enter_page))
            .on_action(cx.listener(|_, _: &ToggleTheme, _, cx| theme::toggle(cx)))
            .on_action(cx.listener(|this, _: &FocusNavigation, window, cx| {
                this.focus_navigation(window, cx);
            }))
            .on_action(cx.listener(|_, _: &Find, window, cx| {
                cx.defer_in(window, Self::find);
            }))
            .on_action(cx.listener(|this, _: &ToggleFigures, window, cx| {
                this.shows_figures = Some(!this.shows_figures(window));
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &NextPart, window, cx| {
                this.go_to_part(1, window, cx);
            }))
            .on_action(cx.listener(|this, _: &PreviousPart, window, cx| {
                this.go_to_part(-1, window, cx);
            }))
            .on_action(cx.listener(Self::on_about))
            .on_action(cx.listener(|this, _: &Quit, window, cx| {
                if this.may_close(window, cx) {
                    window.remove_window();
                }
            }))
            .child(self.title_bar(window, cx))
            .child(
                h_flex()
                    .flex_1()
                    .min_h(px(0.0))
                    .items_stretch()
                    .child(self.navigation(window, cx))
                    .child(page)
                    .children(self.shows_figures(window).then(|| {
                        div()
                            .w(px(FIGURES_WIDTH))
                            .h_full()
                            .flex_shrink_0()
                            .child(self.figures.clone())
                    })),
            )
            .child(self.status_bar(cx))
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::base::Root;
    use gpui_kit::{AnyWindowHandle, TestAppContext};

    use super::*;

    /// A window with the example in it.
    fn opened(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<MainWindow>) {
        cx.update(init);
        let mut view = None;
        let window = cx.open_window(size(px(1440.0), px(900.0)), |window, cx| {
            let main = MainWindow::new(window, cx);
            view = Some(main.clone());
            Root::new(main, window, cx)
        });
        (window.into(), view.unwrap())
    }

    /// Lets the weather of a library place arrive as that of the building's municipality.
    fn arrive(
        (window, view): &(AnyWindowHandle, Entity<MainWindow>),
        place: &str,
        municipality: &str,
        path: &Path,
        cx: &mut TestAppContext,
    ) {
        let weather = Climate::from_library(place).unwrap();
        cx.update_window(*window, |_, window, cx| {
            view.update(cx, |view, cx| {
                view.year_arrived(2024, municipality, Ok(weather), path, window, cx);
            });
        })
        .unwrap();
        cx.executor().allow_parking();
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
    }

    fn messages(window: AnyWindowHandle, cx: &mut TestAppContext) -> usize {
        cx.update_window(window, |_, window, cx| window.notifications(cx).len())
            .unwrap()
    }

    #[gpui_kit::test]
    fn everything_that_can_be_looked_for_is_there(cx: &mut TestAppContext) {
        let (window, view) = opened(cx);
        let session = view.read_with(cx, |view, _| view.session.clone());
        let starts = [
            Start::Example,
            Start::House,
            Start::Apartments,
            Start::Office,
        ];
        for start in starts {
            session.update(cx, |session, cx| session.start_new(start, cx));
            cx.run_until_parked();
            let finds = session.read_with(cx, |session, _| {
                nav::finds(session.project(), Page::Balance)
            });
            for find in finds {
                let (page, field) = (find.target.page, find.target.field.clone());
                session.update(cx, |session, cx| session.go_to(find.target, cx));
                cx.run_until_parked();
                cx.update_window(window, |_, window, cx| {
                    let view = view.read(cx);
                    assert_eq!(view.page, page, "{}", find.title);
                    let Some(field) = field else {
                        return;
                    };
                    let stop = view.stop(&field);
                    let stop = stop.unwrap_or_else(|| panic!("{}: {field}", find.title));
                    // An empty table has the button that adds a row instead.
                    let table = field.split('-').next().unwrap();
                    let first_in_row = format!("{field}-");
                    let is_there = stop.key == field
                        || stop.key.starts_with(&first_in_row)
                        || stop.key == format!("{table}-add");
                    assert!(is_there, "{}: {} for {field}", find.title, stop.key);
                    assert!(stop.focus.contains_focused(window, cx), "{}", find.title);
                })
                .unwrap();
            }
        }
    }

    #[gpui_kit::test]
    fn weather_that_replaces_a_file_is_read_again(cx: &mut TestAppContext) {
        let main = opened(cx);
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("2024.csv");
        let session = main.1.read_with(cx, |view, _| view.session.clone());
        let mean_c = |cx: &mut TestAppContext| {
            session.read_with(cx, |session, _| {
                let calculation = session.calculation.as_ref().unwrap();
                calculation.climate.mean_temperature_c()
            })
        };
        let place = session.read_with(cx, |s, _| s.project().site.municipality.clone());
        arrive(&main, "malmo", &place, &path, cx);
        let warm_c = mean_c(cx);
        arrive(&main, "kiruna", &place, &path, cx);
        assert!(mean_c(cx) < warm_c - 5.0);
        assert_eq!(messages(main.0, cx), 0);
    }

    #[gpui_kit::test]
    fn weather_for_another_place_is_kept_but_not_used(cx: &mut TestAppContext) {
        let main = opened(cx);
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("2024.csv");
        let session = main.1.read_with(cx, |view, _| view.session.clone());
        let before = session.read_with(cx, |session, _| session.project().clone());
        assert_ne!(before.site.municipality, "Kiruna");
        arrive(&main, "kiruna", "Kiruna", &path, cx);
        assert!(path.exists());
        session.read_with(cx, |session, _| assert_eq!(session.project(), &before));
        assert_eq!(messages(main.0, cx), 1);
    }

    #[gpui_kit::test]
    fn a_running_fetch_is_never_dropped_silently(cx: &mut TestAppContext) {
        let (window, view) = opened(cx);
        let year = |cx: &mut TestAppContext| {
            view.read_with(cx, |view, _| view.fetching.as_ref().map(|(year, _)| *year))
        };
        cx.update_window(window, |_, window, cx| {
            view.update(cx, |view, cx| {
                view.fetching = Some((2024, Task::ready(())));
                view.ask_year(window, cx);
                assert!(!window.has_active_dialog(cx));
                view.on_open(&OpenProject, window, cx);
            });
        })
        .unwrap();
        assert_eq!(messages(window, cx), 1);

        // A file that can't be opened leaves the building as it is, with its fetch.
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("villa.dygn");
        std::fs::write(&path, "inte json").unwrap();
        cx.run_until_parked();
        cx.simulate_path_prompt_response(|_| Some(vec![path.clone()]));
        cx.run_until_parked();
        assert_eq!(messages(window, cx), 2);
        assert_eq!(year(cx), Some(2024));

        let project = dygn_core::library::example_house();
        std::fs::write(&path, dygn_core::file::to_text(&project).unwrap()).unwrap();
        cx.update_window(window, |_, window, cx| {
            view.update(cx, |view, cx| view.on_open(&OpenProject, window, cx));
        })
        .unwrap();
        cx.run_until_parked();
        cx.simulate_path_prompt_response(|_| Some(vec![path.clone()]));
        cx.run_until_parked();
        assert_eq!(year(cx), None);
    }

    #[test]
    fn a_name_gets_its_ending_even_with_points_in_it() {
        for (typed, expected) in [
            ("villa", "villa.dygn"),
            ("Kv. Eken 1.2", "Kv. Eken 1.2.dygn"),
            ("villa.DYGN", "villa.DYGN"),
            ("villa.dygn", "villa.dygn"),
        ] {
            assert_eq!(with_ending(typed.into(), "dygn"), Path::new(expected));
        }
    }
}

//! The window: menu, navigation, page and key figures.

use std::path::{Path, PathBuf};

use dygn_core::climate::{Climate, DesignWinter};
use dygn_core::file::EXTENSION;
use dygn_core::model::ClimateChoice;
use dygn_smhi::year::{FIRST_YEAR, actual_year};
use dygn_smhi::{Client, Position, SmhiError};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::list::ListItem;
use gpui_kit::component::menu::AppMenuBar;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::status_bar::StatusBar;
use gpui_kit::component::tree::{TreeState, tree};
use gpui_kit::component::{
    IconName, Sizable as _, ThemeMode, TitleBar, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::{
    Action, AnyView, App, AppContext as _, AsyncWindowContext, Context, Entity, FocusHandle,
    Focusable as _, FontWeight, InteractiveElement as _, IntoElement, KeyBinding, Menu, MenuItem,
    ParentElement as _, PathPromptOptions, PromptLevel, Render, SharedString, Styled as _,
    Subscription, Task, WeakEntity, Window, WindowOptions, actions, div, px, size,
};
use rust_i18n::t;

use crate::export;
use crate::fields::label;
use crate::figures::Figures;
use crate::form::{Builder, FormView};
use crate::format::number;
use crate::lists::{ListView, Open};
use crate::nav::{self, List, Page};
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
        FocusNavigation,
        About,
        Quit
    ]
);

const CONTEXT: &str = "Dygn";
const NAVIGATION_WIDTH: f32 = 250.0;
const FIGURES_WIDTH: f32 = 290.0;
/// Narrower than this, the figures in a wide table would run into each other.
const WIDE_TABLE: f32 = 860.0;

pub struct MainWindow {
    session: Entity<Session>,
    page: Page,
    view: AnyView,
    figures: Entity<Figures>,
    menu: Entity<AppMenuBar>,
    tree: Entity<TreeState>,
    tree_pages: Vec<(SharedString, Page)>,
    open_lists: Vec<List>,
    /// The version of the project's layout that the page was built for.
    built_for: u64,
    focus: FocusHandle,
    /// Where Tab enters the navigation. The tree itself can't be a stop.
    navigation_focus: FocusHandle,
    /// The fields of the page that is shown.
    focusable: Vec<(SharedString, FocusHandle)>,
    /// A file is being chosen, read or written. One at a time.
    is_busy: bool,
    /// The weather of a year is on its way. Dropping the task gives it up.
    fetching: Option<(i32, Task<()>)>,
    _subscriptions: Vec<Subscription>,
    page_subscription: Option<Subscription>,
}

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
                    MenuItem::action(tr("menu.navigation"), FocusNavigation),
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
                cx.subscribe_in(&figures, window, |this, _, Open(page), window, cx| {
                    this.show(*page, window, cx);
                }),
            ];
            let mut this = Self {
                page: Page::Project,
                view: figures.clone().into(),
                figures,
                menu: AppMenuBar::new(cx),
                tree,
                tree_pages: Vec::new(),
                open_lists: vec![List::Constructions, List::Zones],
                built_for: 0,
                focus: cx.focus_handle(),
                navigation_focus,
                focusable: Vec::new(),
                is_busy: false,
                fetching: None,
                _subscriptions: subscriptions,
                page_subscription: None,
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

    /// Opens a page, building its form or view anew.
    pub fn show(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        let session = self.session.clone();
        self.built_for = session.read(cx).layout_version;
        self.page = page;
        self.page_subscription = None;
        self.focusable.clear();
        self.view = match page {
            Page::List(list) => {
                let view = ListView::new(session, list, cx);
                self.page_subscription =
                    Some(
                        cx.subscribe_in(&view, window, |this, _, Open(page), window, cx| {
                            this.show(*page, window, cx);
                        }),
                    );
                view.into()
            }
            page if page.is_result() => ResultView::new(session, page, cx).into(),
            page => {
                let mut builder = Builder::new(&session, window, cx);
                pages::build(page, &mut builder);
                let sections = builder.sections;
                self.focusable = builder.focusable;
                FormView::new(session.clone(), sections, cx).into()
            }
        };
        if let Page::Item(list, _) = page
            && !self.open_lists.contains(&list)
        {
            self.open_lists.push(list);
        }
        self.update_tree(cx);
        // Shortcuts and menus reach the window through what has the focus, and a field that had
        // it is gone now.
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn update_tree(&mut self, cx: &mut Context<Self>) {
        let (items, pages) = nav::tree(self.session.read(cx).project(), &self.open_lists);
        self.tree_pages = pages;
        let selected = self.page.id();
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
        let (version, exists) = {
            let session = session.read(cx);
            (session.layout_version, self.page.exists(session.project()))
        };
        if version != self.built_for {
            let page = if exists { self.page } else { Page::Project };
            let mut fields = self.focusable.iter();
            let focused = fields.find(|(_, field)| field.contains_focused(window, cx));
            let focused = focused.map(|(key, _)| key.clone());
            self.show(page, window, cx);
            // The form was built anew. Go on in the same field.
            let mut fields = self.focusable.iter();
            if let Some((_, field)) = fields.find(|(key, _)| Some(key) == focused.as_ref()) {
                window.focus(field, cx);
            }
        } else {
            // A name may have changed.
            self.update_tree(cx);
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
        if let Some(page) = selected.filter(|page| *page != self.page) {
            self.show(page, window, cx);
        }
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

    fn on_new(&mut self, _: &NewProject, window: &mut Window, cx: &mut Context<Self>) {
        self.run(window, cx, async |this, cx| {
            if Self::settle(&this, cx).await? {
                let _ = this.update(cx, |this, cx| {
                    this.fetching = None;
                    this.session.update(cx, Session::start_new);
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
    fn on_fetch_year(&mut self, _: &FetchYear, window: &mut Window, cx: &mut Context<Self>) {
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
        let content = {
            let session = self.session.read(cx);
            // An older calculation must never be handed over as the current one.
            match (&session.status, &session.calculation) {
                (Status::Ready, Some(calculation)) => make(calculation),
                (status, _) => {
                    let message = match status {
                        Status::Calculating => "error.export_pending",
                        Status::Invalid(_) => "error.export_invalid",
                        Status::Failed(_) | Status::Ready => "error.nothing_to_export",
                    };
                    Self::report_error(tr(message), window, cx);
                    return;
                }
            }
        };
        self.run(window, cx, async move |this, cx| {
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

    fn title_bar(&self, cx: &App) -> impl IntoElement {
        let session = self.session.read(cx);
        let button = |id: &'static str, icon: IconName, tip: &str, action: Box<dyn Action>| {
            Button::new(id)
                .ghost()
                .small()
                .icon(icon)
                .tooltip(tr(tip))
                .accessibility_label(tr(tip))
                .on_click(move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx))
        };
        let name = session.project().info.name.clone();
        let marker = if session.has_unsaved_changes() {
            " •"
        } else {
            ""
        };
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
                        .child(button("undo", IconName::Undo2, "menu.undo", Box::new(Undo)))
                        .child(button("redo", IconName::Redo2, "menu.redo", Box::new(Redo)))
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
        let rows = tree(&self.tree, move |index, entry, is_selected, _, _| {
            let item = entry.item();
            let icon = if entry.is_expanded() {
                IconName::ChevronDown
            } else {
                IconName::ChevronRight
            };
            ListItem::new(index)
                .py_1()
                .rounded(px(4.0))
                .text_color(if is_selected || entry.is_root() {
                    p.on_night
                } else {
                    p.quiet_on_night
                })
                .bg(if is_selected { p.night_raised } else { p.night })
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
                        .child(div().truncate().child(item.label.clone())),
                )
        });
        div()
            .w(px(NAVIGATION_WIDTH))
            .h_full()
            .flex_shrink_0()
            .p_2()
            .track_focus(&focus)
            .border_2()
            .border_color(if is_inside { p.accent } else { p.night })
            .bg(p.night)
            .child(rows)
    }

    fn status_bar(&self, cx: &App) -> impl IntoElement {
        let session = self.session.read(cx);
        let state = match &session.status {
            Status::Calculating => tr("status.calculating"),
            Status::Ready => tr("status.ready"),
            Status::Invalid(_) => tr("status.invalid"),
            Status::Failed(_) => tr("status.failed"),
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
            |path| path.display().to_string().into(),
        );
        StatusBar::new()
            .left(label(state, cx))
            .left(label(climate.unwrap_or_default(), cx))
            .left(label(fetching.unwrap_or_default(), cx))
            .right(label(file, cx))
    }
}

impl Render for MainWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let title = self.page.title(self.session.read(cx).project());
        let has_wide_table = matches!(
            self.page,
            Page::Flows
                | Page::Plant
                | Page::Item(List::Zones | List::Constructions | List::Details, _)
        );
        let session = self.session.read(cx);
        let is_stale = self.page.is_result()
            && session.calculation.is_some()
            && matches!(session.status, Status::Invalid(_));
        let content = v_flex()
            .p_6()
            .gap_6()
            .child(
                div()
                    .text_size(px(24.0))
                    .line_height(px(30.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .children(is_stale.then(|| {
                div()
                    .p_3()
                    .rounded(px(4.0))
                    .bg(p.accent_soft)
                    .child(tr("status.stale"))
            }))
            .child(self.view.clone());
        let page = div().flex_1().min_w(px(0.0)).h_full();
        let room = window.viewport_size().width - px(NAVIGATION_WIDTH + FIGURES_WIDTH);
        let page = if has_wide_table && room < px(WIDE_TABLE) {
            page.overflow_scrollbar()
                .id(self.page.id())
                .child(content.w(px(WIDE_TABLE)))
                .into_any_element()
        } else {
            page.overflow_y_scrollbar()
                .id(self.page.id())
                .child(content)
                .into_any_element()
        };
        v_flex()
            .size_full()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .bg(p.surface)
            .text_color(p.ink)
            .on_action(cx.listener(Self::on_new))
            .on_action(cx.listener(Self::on_open))
            .on_action(cx.listener(Self::on_save))
            .on_action(cx.listener(Self::on_save_as))
            .on_action(cx.listener(Self::on_choose_climate))
            .on_action(cx.listener(Self::on_fetch_year))
            .on_action(cx.listener(Self::on_export_report))
            .on_action(cx.listener(Self::on_export_hours))
            .on_action(cx.listener(|this, _: &Undo, _, cx| this.session.update(cx, Session::undo)))
            .on_action(cx.listener(|this, _: &Redo, _, cx| this.session.update(cx, Session::redo)))
            .on_action(cx.listener(|_, _: &ToggleTheme, _, cx| theme::toggle(cx)))
            .on_action(cx.listener(|this, _: &FocusNavigation, window, cx| {
                this.focus_navigation(window, cx);
            }))
            .on_action(cx.listener(Self::on_about))
            .on_action(cx.listener(|this, _: &Quit, window, cx| {
                if this.may_close(window, cx) {
                    window.remove_window();
                }
            }))
            .child(self.title_bar(cx))
            .child(
                h_flex()
                    .flex_1()
                    .min_h(px(0.0))
                    .items_stretch()
                    .child(self.navigation(window, cx))
                    .child(page)
                    .child(
                        div()
                            .w(px(FIGURES_WIDTH))
                            .h_full()
                            .flex_shrink_0()
                            .child(self.figures.clone()),
                    ),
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
                view.on_fetch_year(&FetchYear, window, cx);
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

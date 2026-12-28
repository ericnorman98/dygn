//! Drives the real window: what a user clicks and types, and what they see afterwards.

#![allow(
    clippy::expect_used,
    reason = "a failing helper points at the test that called it"
)]

use std::time::Duration;

use dygn_app::{List, MainWindow, Page, Session, Status, init};
use dygn_core::model::ClimateChoice;
use gpui_kit::base::Root;
use gpui_kit::component::WindowExt as _;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, App, AppContext as _, Entity, TestAppContext, Window, px, size};

/// Tall enough for the longest page with any font, so that no test has to scroll.
const HEIGHT: f32 = 2400.0;

struct Opened {
    window: AnyWindowHandle,
    view: Entity<MainWindow>,
}

fn open(cx: &mut TestAppContext) -> Opened {
    open_with_width(1440.0, cx)
}

fn open_with_width(width: f32, cx: &mut TestAppContext) -> Opened {
    cx.update(init);
    let mut view = None;
    let window = cx.open_window(size(px(width), px(HEIGHT)), |window, cx| {
        let main = MainWindow::new(window, cx);
        view = Some(main.clone());
        Root::new(main, window, cx)
    });
    let opened = Opened {
        window: window.into(),
        view: view.expect("the window ran its builder"),
    };
    opened.settle(cx);
    opened
}

impl Opened {
    /// Lets the pause before a calculation pass, and the calculation finish.
    fn settle(&self, cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        self.act(cx, |window, cx| window.render_frame(cx));
    }

    fn act<R>(&self, cx: &mut TestAppContext, act: impl FnOnce(&mut Window, &mut App) -> R) -> R {
        cx.update_window(self.window, |_, window, cx| act(window, cx))
            .expect("the window is open")
    }

    fn show(&self, page: Page, cx: &mut TestAppContext) {
        let view = self.view.clone();
        self.act(cx, |window, cx| {
            view.update(cx, |view, cx| view.show(page, window, cx));
            window.render_frame(cx);
        });
    }

    /// Replaces what is in a field, the way a person does.
    fn fill(&self, field: &'static str, text: &str, cx: &mut TestAppContext) {
        self.act(cx, |window, cx| {
            window.click(field, cx);
            window.press("ctrl-a", cx);
            window.input(text, cx);
        });
        self.settle(cx);
    }

    fn bought_kwh(&self, cx: &mut TestAppContext) -> f64 {
        self.view.read_with(cx, |view, cx| {
            let session = view.session().read(cx);
            assert!(matches!(session.status, Status::Ready));
            session
                .calculation
                .as_ref()
                .expect("a finished calculation")
                .results
                .bought
                .total()
        })
    }
}

#[gpui_kit::test]
fn the_example_is_calculated_when_the_program_starts(cx: &mut TestAppContext) {
    let opened = open(cx);
    assert!(opened.bought_kwh(cx) > 1000.0);
}

#[gpui_kit::test]
fn every_page_can_be_drawn(cx: &mut TestAppContext) {
    let opened = open(cx);
    let lists = List::ALL
        .into_iter()
        .flat_map(|list| [Page::List(list), Page::Item(list, 1)]);
    for page in lists
        .chain([Page::Project, Page::Plant])
        .chain(Page::RESULTS)
    {
        opened.show(page, cx);
        assert_eq!(opened.view.read_with(cx, |view, _| view.page()), page);
    }
}

#[gpui_kit::test]
fn a_changed_figure_gives_a_new_result_and_undo_brings_the_old_one_back(cx: &mut TestAppContext) {
    let opened = open(cx);
    let before = opened.bought_kwh(cx);
    opened.show(Page::Item(List::OperatingCases, 1), cx);
    opened.fill("heat_to", "22,5", cx);
    assert!(opened.bought_kwh(cx) > before * 1.05);

    let session = opened.view.read_with(cx, |view, _| view.session().clone());
    session.update(cx, |session, cx| session.undo(cx));
    opened.settle(cx);
    assert_eq!(opened.bought_kwh(cx), before);
    let shown = opened.act(cx, |window, _| {
        window.find("heat_to").value().map(str::to_owned)
    });
    assert_eq!(
        shown.as_deref(),
        Some("21"),
        "the form shows the project again"
    );
}

#[gpui_kit::test]
fn text_that_is_no_number_never_reaches_the_project(cx: &mut TestAppContext) {
    let opened = open(cx);
    let before = opened.bought_kwh(cx);
    opened.show(Page::Item(List::OperatingCases, 1), cx);
    opened.fill("heat_to", "varmt", cx);
    assert_eq!(opened.bought_kwh(cx), before);
}

#[gpui_kit::test]
fn an_impossible_value_is_explained_with_a_way_to_it(cx: &mut TestAppContext) {
    let opened = open(cx);
    opened.show(Page::Item(List::WindowTypes, 1), cx);
    opened.fill("u_value", "99", cx);
    opened.show(Page::Balance, cx);
    let is_invalid = opened.view.read_with(cx, |view, cx| {
        matches!(view.session().read(cx).status, Status::Invalid(_))
    });
    assert!(is_invalid);
    opened.act(cx, |window, cx| window.click("finding-0", cx));
    opened.settle(cx);
    let page = opened.view.read_with(cx, |view, _| view.page());
    assert_eq!(page, Page::Item(List::WindowTypes, 1));
}

#[gpui_kit::test]
fn a_window_can_be_added_and_removed(cx: &mut TestAppContext) {
    let opened = open(cx);
    let before = opened.bought_kwh(cx);
    let session = opened.view.read_with(cx, |view, _| view.session().clone());
    let count = |cx: &mut TestAppContext| {
        session.read_with(cx, |session, _| {
            session.project().zones[0].thermal_bridges.len()
        })
    };
    opened.show(Page::Item(List::Zones, 1), cx);
    let at_first = count(cx);
    opened.act(cx, |window, cx| window.click("thermal_bridges-add", cx));
    opened.settle(cx);
    assert_eq!(count(cx), at_first + 1);
    assert!(opened.bought_kwh(cx) > before);
    opened.act(cx, |window, cx| {
        window.click("thermal_bridges-5-remove", cx)
    });
    opened.settle(cx);
    assert_eq!(count(cx), at_first);
    assert_eq!(opened.bought_kwh(cx), before);
}

#[gpui_kit::test]
fn a_construction_in_use_cannot_be_removed(cx: &mut TestAppContext) {
    let opened = open(cx);
    opened.show(Page::List(List::Constructions), cx);
    opened.act(cx, |window, _| {
        let used = "Används i projektet och kan inte tas bort: Yttervägg, träregel 290";
        assert_eq!(window.find_by_label(used).disabled(), Some(true));
        assert_ne!(window.find("remove-7").disabled(), Some(true));
    });
}

#[gpui_kit::test]
fn a_saved_project_opens_again_as_it_was(cx: &mut TestAppContext) {
    let opened = open(cx);
    let directory = tempfile::tempdir().expect("a temporary directory");
    let path = directory.path().join("Rör & Luft.dygn");
    let session = opened.view.read_with(cx, |view, _| view.session().clone());
    opened.show(Page::Item(List::OperatingCases, 1), cx);
    opened.fill("heat_to", "20", cx);
    let saved = opened.bought_kwh(cx);
    session.update(cx, |session, cx| {
        assert!(session.has_unsaved_changes());
        session.save(&path, cx).expect("the project is saved");
        assert!(!session.has_unsaved_changes());
        session.start_new(cx);
    });
    opened.settle(cx);
    assert_ne!(opened.bought_kwh(cx), saved);
    session.update(cx, |session, cx| {
        session.open(&path, cx).expect("the project opens")
    });
    opened.settle(cx);
    assert_eq!(opened.bought_kwh(cx), saved);
}

#[gpui_kit::test]
fn shortcuts_and_buttons_work_before_a_field_is_chosen(cx: &mut TestAppContext) {
    let opened = open(cx);
    let session = opened.view.read_with(cx, |view, _| view.session().clone());
    let heated_to = |cx: &mut TestAppContext| {
        session.read_with(cx, |session, _| {
            session.project().operating_cases[0].heat_to_c
        })
    };
    let before = heated_to(cx);
    session.update(cx, |session, cx| {
        session.edit_layout(|project| project.operating_cases[0].heat_to_c = 19.0, cx);
    });
    opened.show(Page::Balance, cx);
    opened.act(cx, |window, cx| window.press("ctrl-z", cx));
    opened.settle(cx);
    assert_eq!(heated_to(cx), before);
    opened.act(cx, |window, cx| window.click("redo", cx));
    opened.settle(cx);
    assert_eq!(heated_to(cx), 19.0);
    // A field had the focus, and is gone after the page has changed.
    opened.show(Page::Item(List::OperatingCases, 1), cx);
    opened.act(cx, |window, cx| window.click("heat_to", cx));
    opened.show(Page::Balance, cx);
    opened.act(cx, |window, cx| window.press("ctrl-z", cx));
    opened.settle(cx);
    assert_eq!(heated_to(cx), before);
}

#[gpui_kit::test]
fn saving_asks_for_a_place_once_and_adds_the_file_ending(cx: &mut TestAppContext) {
    let opened = open(cx);
    let directory = tempfile::tempdir().expect("a temporary directory");
    opened.act(cx, |window, cx| window.press("ctrl-s", cx));
    cx.run_until_parked();
    cx.simulate_new_path_selection(|_| Some(directory.path().join("villa")));
    opened.settle(cx);
    let path = directory.path().join("villa.dygn");
    assert!(path.exists());
    opened.act(cx, |window, cx| window.press("ctrl-s", cx));
    opened.settle(cx);
    assert!(!cx.did_prompt_for_new_path());
}

#[gpui_kit::test]
fn unsaved_changes_are_kept_when_the_user_cancels(cx: &mut TestAppContext) {
    let opened = open(cx);
    opened.show(Page::Item(List::OperatingCases, 1), cx);
    opened.fill("heat_to", "19", cx);
    let changed = opened.bought_kwh(cx);
    opened.show(Page::Balance, cx);
    opened.act(cx, |window, cx| window.press("ctrl-n", cx));
    cx.run_until_parked();
    cx.simulate_prompt_answer("Avbryt");
    opened.settle(cx);
    assert_eq!(opened.bought_kwh(cx), changed);
    opened.act(cx, |window, cx| window.press("ctrl-n", cx));
    cx.run_until_parked();
    cx.simulate_prompt_answer("Spara inte");
    opened.settle(cx);
    assert_ne!(opened.bought_kwh(cx), changed);
}

#[gpui_kit::test]
fn the_report_is_written_where_the_user_says(cx: &mut TestAppContext) {
    let opened = open(cx);
    let directory = tempfile::tempdir().expect("a temporary directory");
    let path = directory.path().join("rapport.html");
    opened.act(cx, |window, cx| window.click("report", cx));
    cx.run_until_parked();
    cx.simulate_new_path_selection(|_| Some(path.clone()));
    opened.settle(cx);
    let report = std::fs::read_to_string(&path).expect("the report is written");
    assert!(report.contains("<h1>Exempelvilla</h1>"));
}

#[gpui_kit::test]
fn a_broken_file_is_refused_with_a_message(cx: &mut TestAppContext) {
    let opened = open(cx);
    let before = opened.bought_kwh(cx);
    let directory = tempfile::tempdir().expect("a temporary directory");
    let path = directory.path().join("trasig.dygn");
    std::fs::write(&path, "inte json").expect("the file is written");
    opened.act(cx, |window, cx| window.press("ctrl-o", cx));
    cx.run_until_parked();
    cx.simulate_path_prompt_response(|_| Some(vec![path.clone()]));
    opened.settle(cx);
    let messages = opened.act(cx, |window, cx| window.notifications(cx).len());
    assert_eq!(messages, 1);
    assert_eq!(opened.bought_kwh(cx), before);
}

#[gpui_kit::test]
fn fields_in_a_wide_table_keep_their_width_in_a_small_window(cx: &mut TestAppContext) {
    let mut width_in = |window_width: f32| {
        let opened = open_with_width(window_width, cx);
        opened.show(Page::Item(List::Zones, 1), cx);
        opened.act(cx, |window, _| {
            window.find("parts-0-area").bounds().size.width
        })
    };
    let (small, large) = (width_in(1100.0), width_in(1440.0));
    assert!(small > large * 0.9, "{small} beside {large}");
}

#[gpui_kit::test]
fn the_saved_comparison_level_follows_the_project(cx: &mut TestAppContext) {
    use dygn_core::compliance::Level;

    let opened = open(cx);
    let directory = tempfile::tempdir().expect("a temporary directory");
    let path = directory.path().join("existing.dygn");
    let session = opened.view.read_with(cx, |view, _| view.session().clone());
    let limit = |cx: &mut TestAppContext| {
        session.read_with(cx, |s, _| {
            s.calculation
                .as_ref()
                .expect("calculated")
                .rules
                .as_ref()
                .expect("applicable")
                .energy_performance
                .limit
        })
    };
    let default_limit = limit(cx);
    session.update(cx, |s, cx| s.set_level(Level::Existing, cx));
    opened.settle(cx);
    let saved = limit(cx);
    assert_ne!(saved, default_limit);
    session.update(cx, |s, cx| {
        s.save(&path, cx).expect("saved");
        s.set_level(Level::NewZeroEmission, cx);
        s.open(&path, cx).expect("reopened");
    });
    opened.settle(cx);
    assert_eq!(limit(cx), saved);
    session.update(cx, |s, cx| s.start_new(cx));
    opened.settle(cx);
    assert_eq!(limit(cx), default_limit);
}

#[gpui_kit::test]
fn a_file_without_a_level_opens_without_borrowing_a_verdict(cx: &mut TestAppContext) {
    use dygn_core::{compliance::Level, file, library::example_house};

    let opened = open(cx);
    let directory = tempfile::tempdir().expect("a temporary directory");
    let path = directory.path().join("legacy.dygn");
    let legacy: String = file::to_text(&example_house())
        .expect("saved")
        .lines()
        .filter(|line| !line.contains("\"level\""))
        .collect();
    std::fs::write(&path, legacy).expect("legacy file");
    let session = opened.view.read_with(cx, |view, _| view.session().clone());
    session.update(cx, |s, cx| {
        s.set_level(Level::Existing, cx);
        s.open(&path, cx).expect("older files still open");
    });
    opened.settle(cx);
    assert!(opened.bought_kwh(cx) > 0.0);
    opened.show(Page::Rules, cx);
    let has_verdict = |cx: &mut TestAppContext| {
        session.read_with(cx, |s, _| {
            s.calculation.as_ref().expect("calculated").rules.is_ok()
        })
    };
    assert!(!has_verdict(cx));
    session.update(cx, |s, cx| s.set_level(Level::NewNearlyZeroEnergy, cx));
    opened.settle(cx);
    assert!(has_verdict(cx));
    assert!(session.read_with(cx, |s, _| s.has_unsaved_changes()));
    session.update(cx, |s, cx| s.undo(cx));
    opened.settle(cx);
    assert!(!has_verdict(cx));
    assert!(!session.read_with(cx, |s, _| s.has_unsaved_changes()));
}

#[gpui_kit::test]
fn the_weather_follows_the_building_to_its_municipality(cx: &mut TestAppContext) {
    let opened = open(cx);
    let session = opened.view.read_with(cx, |view, _| view.session().clone());
    let site = |cx: &mut TestAppContext| {
        let site = session.read_with(cx, |session, _| session.project().site.clone());
        (site.municipality, site.climate)
    };
    let library = |id: &str| ClimateChoice::Library(id.to_owned());
    let at_first = site(cx);
    let move_to = |name: &str, cx: &mut TestAppContext| {
        let name = name.to_owned();
        session.update(cx, |session, cx| {
            session.edit_layout(|project| project.site.municipality = name, cx);
        });
    };
    move_to("Köping", cx);
    assert_eq!(site(cx), ("Köping".to_owned(), library("koping")));
    session.update(cx, Session::undo);
    assert_eq!(site(cx), at_first);

    // The engineer's own choices stay: another town, and a weather file.
    session.update(cx, |session, cx| {
        session.edit_field("climate", |p| p.site.climate = library("uppsala"), cx);
    });
    assert_eq!(site(cx).1, library("uppsala"));
    let file = ClimateChoice::File("normalår.epw".to_owned());
    session.update(cx, |session, cx| {
        session.edit_field("climate", |p| p.site.climate = file.clone(), cx);
    });
    move_to("Sala", cx);
    assert_eq!(site(cx), ("Sala".to_owned(), file));
}

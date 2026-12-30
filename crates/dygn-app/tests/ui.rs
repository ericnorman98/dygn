//! Drives the real window: what a user clicks and types, and what they see afterwards.

#![allow(
    clippy::expect_used,
    reason = "a failing helper points at the test that called it"
)]

use std::time::Duration;

use dygn_app::{List, MainWindow, Page, Session, Status, Target, ZonePart, init, tr};
use dygn_core::library::Start;
use dygn_core::model::{
    ClimateChoice, HeatSource, Measure, Measured, Obstacle, Overhang, Shade, SideScreen,
};
use gpui_kit::base::Root;
use gpui_kit::component::WindowExt as _;
use gpui_kit::test::{TestEventExt as _, TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Entity, MouseButton, TestAppContext, Window, px, size,
};

/// Tall enough for the longest page with any font, so that no test has to scroll.
const HEIGHT: f32 = 2400.0;

struct Opened {
    window: AnyWindowHandle,
    view: Entity<MainWindow>,
}

fn open(cx: &mut TestAppContext) -> Opened {
    open_with_size(1440.0, HEIGHT, cx)
}

fn open_with_size(width: f32, height: f32, cx: &mut TestAppContext) -> Opened {
    cx.update(init);
    let mut view = None;
    let window = cx.open_window(size(px(width), px(height)), |window, cx| {
        let main = MainWindow::new(window, cx);
        view = Some(main.clone());
        Root::new(main, window, cx)
    });
    let opened = Opened {
        window: window.into(),
        view: view.expect("the window ran its builder"),
    };
    opened.act(cx, |window, _| window.activate_window());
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
        // The field hears that it has the focus before anything is typed, as it does for a person.
        self.act(cx, |window, cx| window.click(field, cx));
        self.act(cx, |window, cx| {
            window.press("ctrl-a", cx);
            window.input(text, cx);
        });
        self.settle(cx);
    }

    /// Picks the line below the current one in a list of choices.
    fn choose_next(&self, field: &'static str, cx: &mut TestAppContext) {
        self.act(cx, |window, cx| window.click(field, cx));
        self.settle(cx);
        for key in ["down", "enter"] {
            self.act(cx, |window, cx| window.press(key, cx));
            self.settle(cx);
        }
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

fn everything_that_shades() -> Shade {
    let screen = Some(SideScreen {
        depth_m: 0.4,
        distance_m: 0.1,
    });
    Shade {
        name: "Balkong".to_owned(),
        opening_width_m: 1.2,
        opening_height_m: 1.4,
        overhang: Some(Overhang {
            depth_m: 1.4,
            distance_m: 0.2,
            past_sides_m: 0.6,
        }),
        left: screen,
        right: screen,
        obstacles: vec![Obstacle {
            name: "Grannhus".to_owned(),
            from_deg: 135.0,
            to_deg: 225.0,
            height_deg: 30.0,
        }],
        ..Shade::default()
    }
}

#[gpui_kit::test]
fn every_page_can_be_drawn(cx: &mut TestAppContext) {
    let opened = open(cx);
    let session = opened.view.read_with(cx, |view, _| view.session().clone());
    session.update(cx, |session, cx| {
        session.edit_layout(
            |project| {
                let line = dygn_core::library::detail();
                let mut point = line.clone();
                point.id = 2;
                point.is_point = true;
                project.details = vec![line, point];
                let mut shade = everything_that_shades();
                shade.id = 1;
                project.zones[0].windows[0].shade = Some(1);
                project.shades = vec![shade];
            },
            cx,
        );
    });
    opened.settle(cx);
    let lists = List::ALL
        .into_iter()
        .flat_map(|list| [Page::List(list), Page::Item(list, 1)]);
    for page in lists
        .chain([Page::Item(List::Details, 2), Page::Project, Page::Plant])
        .chain(ZonePart::ALL.map(|part| Page::ZonePart(part, 1)))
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
fn a_heat_pump_of_another_kind_keeps_what_was_typed(cx: &mut TestAppContext) {
    let opened = open(cx);
    let session = opened.view.read_with(cx, |view, _| view.session().clone());
    opened.show(Page::Plant, cx);
    opened.fill("heat_pumps-0-rated_heat", "11", cx);
    opened.choose_next("heat_pumps-0-heat_source", cx);
    session.read_with(cx, |session, _| {
        let pump = &session.project().plant.heat_pumps[0];
        assert_eq!(pump.source, HeatSource::OutdoorAir);
        assert_eq!(pump.rated_source_c, 7.0);
        assert_eq!(pump.rated_heat_w, 11_000.0);
    });
}

#[gpui_kit::test]
fn a_new_name_shows_at_once_where_it_can_be_chosen(cx: &mut TestAppContext) {
    let opened = open(cx);
    let session = opened.view.read_with(cx, |view, _| view.session().clone());
    session.update(cx, |session, cx| {
        session.edit_layout(
            |project| {
                let zone = &mut project.zones[0];
                zone.windows[0].sits_in = Some(0);
                zone.measures.push(Measure {
                    of: Measured::Part(0),
                    count: 1.0,
                    width_m: 10.0,
                    height_m: 5.0,
                });
            },
            cx,
        );
    });
    let page = |part| Page::ZonePart(part, 1);
    opened.show(page(ZonePart::Surfaces), cx);
    opened.fill("parts-0-name", "Gavel", cx);
    for (part, choice) in [
        (ZonePart::Surfaces, "measures-0-measured"),
        (ZonePart::Windows, "windows-0-sits_in"),
    ] {
        if part == ZonePart::Windows {
            opened.show(page(part), cx);
        }
        let shown = opened.act(cx, |window, _| {
            window.find(choice).value().map(str::to_owned)
        });
        assert_eq!(shown.as_deref(), Some("Gavel"), "{choice}");
    }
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
fn a_new_row_counts_first_when_it_is_filled_in_and_can_be_removed(cx: &mut TestAppContext) {
    let opened = open(cx);
    let before = opened.bought_kwh(cx);
    let session = opened.view.read_with(cx, |view, _| view.session().clone());
    let count = |cx: &mut TestAppContext| {
        session.read_with(cx, |session, _| {
            session.project().zones[0].thermal_bridges.len()
        })
    };
    opened.show(Page::ZonePart(ZonePart::ThermalBridges, 1), cx);
    let at_first = count(cx);
    opened.act(cx, |window, cx| window.click("thermal_bridges-add", cx));
    opened.settle(cx);
    assert_eq!(count(cx), at_first + 1);
    let is_missing = session.read_with(cx, |session, _| {
        matches!(session.status, Status::Invalid(_))
    });
    assert!(is_missing, "nobody has said how long the bridge is");
    opened.fill("thermal_bridges-5-psi", "0,2", cx);
    opened.fill("thermal_bridges-5-length", "30", cx);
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
        session.start_new(Start::Example, cx);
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
    opened.settle(cx);
    opened.act(cx, |window, cx| window.click("start-example", cx));
    cx.run_until_parked();
    cx.simulate_prompt_answer("Avbryt");
    opened.settle(cx);
    assert_eq!(opened.bought_kwh(cx), changed);
    opened.act(cx, |window, cx| window.press("ctrl-n", cx));
    opened.settle(cx);
    opened.act(cx, |window, cx| window.click("start-example", cx));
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
        let opened = open_with_size(window_width, HEIGHT, cx);
        opened.show(Page::ZonePart(ZonePart::Surfaces, 1), cx);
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
                .as_ref()
                .expect("no cooling is missing")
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
    session.update(cx, |s, cx| s.start_new(Start::Example, cx));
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
    let field = Target::field(Page::Project, "climate");
    session.update(cx, |session, cx| {
        session.edit_field(&field, |p| p.site.climate = library("uppsala"), cx);
    });
    assert_eq!(site(cx).1, library("uppsala"));
    let file = ClimateChoice::File("normalår.epw".to_owned());
    session.update(cx, |session, cx| {
        session.edit_field(&field, |p| p.site.climate = file.clone(), cx);
    });
    move_to("Sala", cx);
    assert_eq!(site(cx), ("Sala".to_owned(), file));
}

#[gpui_kit::test]
fn half_a_number_is_no_choice_of_value(cx: &mut TestAppContext) {
    let opened = open(cx);
    let session = opened.view.read_with(cx, |view, _| view.session().clone());
    let heated_to = |cx: &mut TestAppContext| {
        session.read_with(cx, |session, _| {
            session.project().operating_cases[0].heat_to_c
        })
    };
    opened.show(Page::Item(List::OperatingCases, 1), cx);
    // On the way to the text there is a number.
    opened.fill("heat_to", "2", cx);
    assert_eq!(heated_to(cx), 2.0);
    opened.act(cx, |window, cx| window.input("x", cx));
    opened.settle(cx);
    assert_eq!(heated_to(cx), 21.0);
    // Leaving the field keeps what was typed, so that the user sees that it didn't count.
    opened.act(cx, |window, cx| window.click("people", cx));
    opened.settle(cx);
    let shown = opened.act(cx, |window, _| {
        window.find("heat_to").value().map(str::to_owned)
    });
    assert_eq!(shown.as_deref(), Some("2x"));
    opened.fill("heat_to", "22 °C", cx);
    assert_eq!(heated_to(cx), 22.0);
}

#[gpui_kit::test]
fn edits_in_two_items_are_undone_one_at_a_time(cx: &mut TestAppContext) {
    let opened = open(cx);
    let session = opened.view.read_with(cx, |view, _| view.session().clone());
    let heated_to = |cx: &mut TestAppContext| {
        session.read_with(cx, |session, _| {
            let cases = &session.project().operating_cases;
            [cases[0].heat_to_c, cases[1].heat_to_c]
        })
    };
    let before = heated_to(cx);
    for (case, value) in [(1, "19"), (2, "18")] {
        opened.show(Page::Item(List::OperatingCases, case), cx);
        opened.fill("heat_to", value, cx);
    }
    assert_eq!(heated_to(cx), [19.0, 18.0]);
    session.update(cx, |session, cx| session.undo(cx));
    assert_eq!(heated_to(cx), [19.0, before[1]]);
    session.update(cx, |session, cx| session.undo(cx));
    assert_eq!(heated_to(cx), before);
}

/// The names of the files in a folder.
fn names(folder: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .expect("the folder exists")
        .map(|entry| {
            let entry = entry.expect("a readable entry");
            entry.file_name().to_string_lossy().into_owned()
        })
        .collect();
    names.sort();
    names
}

#[gpui_kit::test]
fn another_file_is_never_replaced_without_asking(cx: &mut TestAppContext) {
    let opened = open(cx);
    let directory = tempfile::tempdir().expect("a temporary directory");
    let theirs = directory.path().join("Kv. Eken 1.2.dygn");
    std::fs::write(&theirs, "something else").expect("the file is written");
    let content = || std::fs::read_to_string(&theirs).expect("the file is there");
    let save_as = |cx: &mut TestAppContext| {
        opened.act(cx, |window, cx| window.press("ctrl-shift-s", cx));
        cx.run_until_parked();
        cx.simulate_new_path_selection(|_| Some(directory.path().join("Kv. Eken 1.2")));
        cx.run_until_parked();
    };
    save_as(cx);
    cx.simulate_prompt_answer("Avbryt");
    opened.settle(cx);
    assert_eq!(content(), "something else");
    save_as(cx);
    cx.simulate_prompt_answer("Ersätt");
    opened.settle(cx);
    assert!(content().contains("Exempelvilla"));
    assert_eq!(names(directory.path()), ["Kv. Eken 1.2.dygn"]);

    // Somebody else saves the same file from another computer.
    std::fs::write(&theirs, "a colleague's work").expect("the file is written");
    opened.act(cx, |window, cx| window.press("ctrl-s", cx));
    cx.run_until_parked();
    cx.simulate_prompt_answer("Avbryt");
    opened.settle(cx);
    assert_eq!(content(), "a colleague's work");
}

#[gpui_kit::test]
fn work_that_a_crash_left_behind_is_offered_at_the_next_start(cx: &mut TestAppContext) {
    use dygn_core::{file, library::example_house};

    let directory = tempfile::tempdir().expect("a temporary directory");
    let mut project = example_house();
    project.info.name = "Rönnen 4".to_owned();
    project.site.municipality = "Sala".to_owned();
    let text = file::to_text(&project).expect("a project as text");
    std::fs::write(directory.path().join("1.dygn"), text).expect("a copy is left");

    let opened = open(cx);
    opened.act(cx, |window, cx| {
        opened.view.update(cx, |view, cx| {
            view.keep_copies_in(directory.path(), window, cx);
        });
    });
    cx.run_until_parked();
    cx.simulate_prompt_answer("Öppna kopian");
    opened.settle(cx);
    let session = opened.view.read_with(cx, |view, _| view.session().clone());
    session.read_with(cx, |session, _| {
        assert_eq!(session.project(), &project);
        assert!(session.has_unsaved_changes());
        assert_eq!(session.path, None);
    });
    // The recovered work has a copy of its own at once, and keeps it until it is saved.
    let copies = names(directory.path());
    assert_eq!(copies.len(), 1);
    assert_ne!(copies, ["1.dygn"]);
    let saved = directory.path().join("saved");
    std::fs::create_dir(&saved).expect("a folder");
    session.update(cx, |session, cx| {
        session.save(&saved.join("a.dygn"), cx).expect("saved");
    });
    assert_eq!(names(directory.path()), ["saved"]);
}

#[gpui_kit::test]
fn a_weather_file_is_found_beside_a_project_that_was_moved(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let mut weather = String::from("LOCATION,Köping,-,SWE,Src,1,59.5,16.0,1.0,5\n");
    weather.push_str(&"HEADER\n".repeat(7));
    for (month, days) in dygn_core::MONTH_DAYS.into_iter().enumerate() {
        for day in 1..=days {
            for hour in 1..=24 {
                weather.push_str(&format!(
                    "2020,{},{day},{hour},60,x,7.0,0,80,0,0,0,0,0,0,0,0,0,0,0,180,3.0\n",
                    month + 1
                ));
            }
        }
    }
    std::fs::write(directory.path().join("ort.epw"), weather).expect("a weather file");
    let opened = open(cx);
    let session = opened.view.read_with(cx, |view, _| view.session().clone());
    let path = directory.path().join("villa.dygn");
    session.update(cx, |session, cx| {
        let elsewhere = r"C:\Projekt\Köping\ort.epw".to_owned();
        session.edit_layout(|p| p.site.climate = ClimateChoice::File(elsewhere), cx);
        session.save(&path, cx).expect("saved");
        session.open(&path, cx).expect("opened");
    });
    opened.settle(cx);
    session.read_with(cx, |session, _| {
        let calculation = session.calculation.as_ref().expect("calculated");
        assert_eq!(calculation.climate.name, "Köping");
    });
}

#[gpui_kit::test]
fn the_keyboard_reaches_the_navigation_and_leaves_it_again(cx: &mut TestAppContext) {
    let opened = open(cx);
    opened.act(cx, |window, cx| {
        window.press("f6", cx);
        window.render_frame(cx);
        window.press("down", cx);
        window.render_frame(cx);
    });
    opened.settle(cx);
    let page = |cx: &mut TestAppContext| opened.view.read_with(cx, |view, _| view.page());
    assert_eq!(page(cx), Page::List(List::Zones));
    // The arrow keys stay in the navigation after the page has changed.
    opened.act(cx, |window, cx| window.press("down", cx));
    opened.settle(cx);
    assert_eq!(page(cx), Page::Item(List::Zones, 1));
    // Tab leaves it for the page that was chosen.
    opened.act(cx, |window, cx| window.press("f6", cx));
    opened.act(cx, |window, cx| window.press("tab", cx));
}

#[gpui_kit::test]
fn every_kind_of_verdict_can_be_drawn(cx: &mut TestAppContext) {
    use dygn_core::compliance::Level;
    use dygn_core::model::{Category, EnergyCarrier};

    let opened = open(cx);
    opened.show(Page::Rules, cx);
    let session = opened.view.read_with(cx, |view, _| view.session().clone());
    for category in [Category::Office, Category::NotCounted] {
        for level in [Level::NewZeroEmission, Level::Existing] {
            session.update(cx, |session, cx| {
                session.edit_layout(
                    |project| {
                        project.level = Some(level);
                        project.plant.boiler.carrier = EnergyCarrier::FossilFuel;
                        project.zones[0].category = category;
                        project.zones[0].exhaust_air_l_s = 300.0;
                    },
                    cx,
                );
            });
            opened.settle(cx);
            session.read_with(cx, |session, _| {
                let calculation = session.calculation.as_ref().expect("calculated");
                assert_eq!(calculation.rules.is_ok(), category == Category::Office);
                // The air, and that people live there although it isn't a home.
                assert_eq!(calculation.doubts.len(), 2);
            });
        }
    }
    opened.act(cx, |window, cx| window.click("doubt-0", cx));
    let page = opened.view.read_with(cx, |view, _| view.page());
    assert_eq!(page, Page::ZonePart(ZonePart::Ventilation, 1));
}

#[gpui_kit::test]
fn work_left_behind_stays_until_the_user_has_decided_about_it(cx: &mut TestAppContext) {
    use dygn_core::{file, library::example_house};

    let directory = tempfile::tempdir().expect("a temporary directory");
    for name in ["a", "b"] {
        let mut project = example_house();
        project.info.name = name.to_owned();
        let text = file::to_text(&project).expect("a project as text");
        let path = directory.path().join(format!("{name}.dygn"));
        std::fs::write(path, text).expect("a copy is left");
    }
    let opened = open(cx);
    opened.act(cx, |window, cx| {
        opened.view.update(cx, |view, cx| {
            view.keep_copies_in(directory.path(), window, cx);
        });
    });
    cx.run_until_parked();
    assert_eq!(
        names(directory.path()),
        ["a.dygn", "b.dygn"],
        "not answered"
    );
    // Each one is asked about, and only what the user doesn't want goes.
    cx.simulate_prompt_answer("Ta bort kopian");
    cx.run_until_parked();
    assert_eq!(names(directory.path()).len(), 1);
    cx.simulate_prompt_answer("Ta bort kopian");
    opened.settle(cx);
    assert!(names(directory.path()).is_empty());
}

#[gpui_kit::test]
fn searching_in_a_long_list_of_choices_finds_the_right_one(cx: &mut TestAppContext) {
    let opened = open(cx);
    let session = opened.view.read_with(cx, |view, _| view.session().clone());
    let municipality = |cx: &mut TestAppContext| {
        session.read_with(cx, |session, _| session.project().site.municipality.clone())
    };
    let search = |text: &'static str, cx: &mut TestAppContext| {
        opened.act(cx, |window, cx| window.click("municipality", cx));
        opened.settle(cx);
        opened.act(cx, |window, cx| window.input(text, cx));
        opened.settle(cx);
        opened.act(cx, |window, cx| window.press("enter", cx));
        opened.settle(cx);
    };
    search("Lule", cx);
    assert_eq!(municipality(cx), "Luleå");
    // Nothing is chosen when nothing is found.
    search("Xyz", cx);
    assert_eq!(municipality(cx), "Luleå");
}

#[gpui_kit::test]
fn typing_after_tab_replaces_what_the_field_holds(cx: &mut TestAppContext) {
    let opened = open(cx);
    let session = opened.view.read_with(cx, |view, _| view.session().clone());
    opened.show(Page::Item(List::OperatingCases, 1), cx);
    opened.act(cx, |window, cx| window.click("name", cx));
    opened.settle(cx);
    opened.act(cx, |window, cx| window.press("tab", cx));
    opened.settle(cx);
    opened.act(cx, |window, cx| window.input("20", cx));
    opened.settle(cx);
    session.read_with(cx, |session, _| {
        assert_eq!(session.project().operating_cases[0].heat_to_c, 20.0);
    });
}

#[gpui_kit::test]
fn what_is_added_or_copied_in_a_list_opens_with_its_name_ready_to_type(cx: &mut TestAppContext) {
    let opened = open(cx);
    let session = opened.view.read_with(cx, |view, _| view.session().clone());
    for list in List::ALL {
        for button in ["add-item", "copy-1"] {
            if button == "copy-1" {
                // Of what the example has nothing of, the one added first gets number 1.
                let items = session.read_with(cx, |s, _| list.items(s.project()));
                assert!(items.iter().any(|(id, _)| *id == 1), "{list:?}");
            }
            opened.show(Page::List(list), cx);
            opened.act(cx, |window, cx| window.click(button, cx));
            opened.settle(cx);
            let page = opened.view.read_with(cx, |view, _| view.page());
            let newest = session.read_with(cx, |session, _| {
                list.items(session.project()).last().expect("an item").0
            });
            assert_eq!(page, Page::Item(list, newest), "{list:?} {button}");
            opened.act(cx, |window, cx| window.input("Eget namn", cx));
            opened.settle(cx);
            let name = session.read_with(cx, |session, _| {
                list.items(session.project())
                    .last()
                    .expect("an item")
                    .1
                    .clone()
            });
            assert_eq!(name, "Eget namn", "{list:?} {button}");
        }
    }
}

fn session_of(opened: &Opened, cx: &mut TestAppContext) -> Entity<Session> {
    opened.view.read_with(cx, |view, _| view.session().clone())
}

fn page_of(opened: &Opened, cx: &mut TestAppContext) -> Page {
    opened.view.read_with(cx, |view, _| view.page())
}

/// Presses keys one after the other, with the window drawn in between.
fn press(opened: &Opened, keys: &[&str], cx: &mut TestAppContext) {
    for key in keys {
        opened.act(cx, |window, cx| window.press(key, cx));
        opened.settle(cx);
    }
}

fn part_names(session: &Entity<Session>, cx: &mut TestAppContext) -> Vec<String> {
    session.read_with(cx, |session, _| {
        let parts = &session.project().zones[0].parts;
        parts.iter().map(|part| part.name.clone()).collect()
    })
}

#[gpui_kit::test]
fn tab_goes_to_the_first_field_of_a_page_that_was_just_opened(cx: &mut TestAppContext) {
    let opened = open(cx);
    let session = session_of(&opened, cx);
    opened.show(Page::Item(List::OperatingCases, 1), cx);
    press(&opened, &["tab"], cx);
    opened.act(cx, |window, cx| window.input("Hemma", cx));
    opened.settle(cx);
    let name = session.read_with(cx, |s, _| s.project().operating_cases[0].name.clone());
    assert_eq!(name, "Hemma");
}

#[gpui_kit::test]
fn a_finding_leads_to_its_field(cx: &mut TestAppContext) {
    let opened = open(cx);
    let session = session_of(&opened, cx);
    opened.show(Page::ZonePart(ZonePart::Windows, 1), cx);
    opened.fill("windows-1-area", "-4", cx);
    opened.show(Page::Balance, cx);
    opened.act(cx, |window, cx| window.click("finding-0", cx));
    opened.settle(cx);
    assert_eq!(page_of(&opened, cx), Page::ZonePart(ZonePart::Windows, 1));
    opened.act(cx, |window, cx| window.input("3", cx));
    opened.settle(cx);
    session.read_with(cx, |session, _| {
        assert_eq!(session.project().zones[0].windows[1].area_m2, 3.0);
        assert!(matches!(session.status, Status::Ready));
    });
}

#[gpui_kit::test]
fn text_that_does_not_count_stays_and_stops_the_report(cx: &mut TestAppContext) {
    let opened = open(cx);
    let case = Page::Item(List::OperatingCases, 1);
    opened.show(case, cx);
    opened.fill("heat_to", "2x", cx);
    opened.show(Page::Balance, cx);
    opened.act(cx, |window, cx| window.click("report", cx));
    opened.settle(cx);
    assert!(!cx.did_prompt_for_new_path());
    assert_eq!(
        page_of(&opened, cx),
        case,
        "the user is shown what is wrong"
    );
    let shown = opened.act(cx, |window, _| {
        window.find("heat_to").value().map(str::to_owned)
    });
    assert_eq!(shown.as_deref(), Some("2x"));
    // Asking again says the same thing once.
    opened.act(cx, |window, cx| window.click("report", cx));
    opened.settle(cx);
    let messages = opened.act(cx, |window, cx| window.notifications(cx).len());
    assert_eq!(messages, 1);
}

#[gpui_kit::test]
fn a_double_click_removes_one_row(cx: &mut TestAppContext) {
    let opened = open(cx);
    let session = session_of(&opened, cx);
    opened.show(Page::ZonePart(ZonePart::Surfaces, 1), cx);
    let before = part_names(&session, cx);
    opened.act(cx, |window, cx| window.double_click("parts-0-remove", cx));
    opened.settle(cx);
    assert_eq!(part_names(&session, cx), before[1..]);
}

#[gpui_kit::test]
fn undo_shows_what_it_changed(cx: &mut TestAppContext) {
    let opened = open(cx);
    let session = session_of(&opened, cx);
    let surfaces = Page::ZonePart(ZonePart::Surfaces, 1);
    opened.show(surfaces, cx);
    let before = part_names(&session, cx);
    opened.act(cx, |window, cx| window.click("parts-1-remove", cx));
    opened.settle(cx);
    opened.show(Page::Balance, cx);
    press(&opened, &["ctrl-z"], cx);
    assert_eq!(page_of(&opened, cx), surfaces);
    assert_eq!(part_names(&session, cx), before);
}

#[gpui_kit::test]
fn undo_and_redo_can_only_be_clicked_when_there_is_something_to_do(cx: &mut TestAppContext) {
    let opened = open(cx);
    let disabled = |cx: &mut TestAppContext| {
        opened.act(cx, |window, _| {
            ["undo", "redo"].map(|id| window.find(id).disabled() == Some(true))
        })
    };
    assert_eq!(disabled(cx), [true, true]);
    opened.show(Page::Item(List::OperatingCases, 1), cx);
    opened.fill("heat_to", "20", cx);
    assert_eq!(disabled(cx), [false, true]);
    press(&opened, &["ctrl-z"], cx);
    assert_eq!(disabled(cx), [true, false]);
}

#[gpui_kit::test]
fn the_keyboard_copies_removes_and_walks_between_rows(cx: &mut TestAppContext) {
    let opened = open(cx);
    let session = session_of(&opened, cx);
    opened.show(Page::ZonePart(ZonePart::Surfaces, 1), cx);
    let before = part_names(&session, cx);
    opened.act(cx, |window, cx| window.click("parts-0-area", cx));
    opened.settle(cx);
    press(&opened, &["ctrl-d"], cx);
    let copied = part_names(&session, cx);
    assert_eq!(copied.len(), before.len() + 1);
    assert_eq!(copied.last(), before.first());
    // The user goes on in the same column of the copy.
    opened.act(cx, |window, cx| window.input("12", cx));
    opened.settle(cx);
    session.read_with(cx, |session, _| {
        let parts = &session.project().zones[0].parts;
        assert_eq!(parts.last().map(|part| part.area_m2), Some(12.0));
    });
    press(&opened, &["ctrl-delete"], cx);
    assert_eq!(part_names(&session, cx), before);
    opened.act(cx, |window, cx| window.click("parts-0-area", cx));
    opened.settle(cx);
    press(&opened, &["enter", "down", "up"], cx);
    opened.act(cx, |window, cx| window.input("33", cx));
    opened.settle(cx);
    session.read_with(cx, |session, _| {
        assert_eq!(session.project().zones[0].parts[1].area_m2, 33.0);
    });
}

#[gpui_kit::test]
fn a_direction_and_a_sum_can_be_typed_as_people_say_them(cx: &mut TestAppContext) {
    let opened = open(cx);
    let session = session_of(&opened, cx);
    opened.show(Page::ZonePart(ZonePart::Windows, 1), cx);
    opened.fill("windows-0-azimuth", "sv", cx);
    opened.fill("windows-0-area", "2*1,2*1,4", cx);
    session.read_with(cx, |session, _| {
        let window = &session.project().zones[0].windows[0];
        assert_eq!(window.orientation.azimuth_deg, 225.0);
        assert!((window.area_m2 - 3.36).abs() < 1e-9);
    });
}

#[gpui_kit::test]
fn a_new_building_starts_without_sizes(cx: &mut TestAppContext) {
    let opened = open(cx);
    let session = session_of(&opened, cx);
    for (button, name) in [
        ("start-house", Start::House),
        ("start-apartments", Start::Apartments),
        ("start-office", Start::Office),
    ] {
        press(&opened, &["ctrl-n"], cx);
        opened.act(cx, |window, cx| window.click(button, cx));
        opened.settle(cx);
        session.read_with(cx, |session, _| {
            assert_eq!(session.project(), &name.project());
        });
    }
}

#[gpui_kit::test]
fn searching_leads_to_floor_heating(cx: &mut TestAppContext) {
    let opened = open(cx);
    press(&opened, &["ctrl-k"], cx);
    opened.act(cx, |window, cx| window.input("värmeslingor", cx));
    opened.settle(cx);
    press(&opened, &["enter"], cx);
    let Page::Item(List::Constructions, id) = page_of(&opened, cx) else {
        panic!("not on a construction");
    };
    // One click gives the layers their column.
    let session = session_of(&opened, cx);
    opened.act(cx, |window, cx| window.click("has_floor_heating", cx));
    opened.settle(cx);
    session.read_with(cx, |session, _| {
        let floor = session.project().construction(id).expect("the floor");
        assert!(floor.layers.iter().any(|layer| layer.heated_w_m2.is_some()));
    });
}

#[gpui_kit::test]
fn the_keyboard_scrolls_a_page(cx: &mut TestAppContext) {
    let opened = open_with_size(1440.0, 500.0, cx);
    opened.show(Page::Plant, cx);
    let top = |cx: &mut TestAppContext| {
        opened.act(cx, |window, _| {
            window.find("hot_water_temperature").bounds().top()
        })
    };
    let before = top(cx);
    press(&opened, &["pagedown"], cx);
    assert!(top(cx) < before);
    press(&opened, &["home"], cx);
    assert_eq!(top(cx), before);
}

#[gpui_kit::test]
fn open_questions_are_mentioned_before_a_report(cx: &mut TestAppContext) {
    let opened = open(cx);
    let session = session_of(&opened, cx);
    session.update(cx, |session, cx| {
        session.edit_layout(|p| p.zones[0].exhaust_air_l_s = 300.0, cx);
    });
    opened.settle(cx);
    opened.act(cx, |window, cx| window.click("report", cx));
    cx.run_until_parked();
    cx.simulate_prompt_answer("Avbryt");
    opened.settle(cx);
    assert!(!cx.did_prompt_for_new_path());
    opened.act(cx, |window, cx| window.click("report", cx));
    cx.run_until_parked();
    cx.simulate_prompt_answer("Skapa ändå");
    cx.run_until_parked();
    assert!(cx.did_prompt_for_new_path());
}

/// Chooses a command in a menu with the pointer, as most people do.
fn choose_in_menu(opened: &Opened, menu: &str, command: &str, cx: &mut TestAppContext) {
    for label in [menu, command] {
        opened.settle(cx);
        opened.act(cx, |window, cx| {
            let found = window
                .elements()
                .into_iter()
                .find(|element| element.label().is_some_and(|found| found == label));
            let target = found.unwrap_or_else(|| panic!("{label} is on screen"));
            let center = target.bounds().center();
            window.pointer_down(center, MouseButton::Left, cx);
            window.pointer_up(center, MouseButton::Left, cx);
        });
    }
    opened.settle(cx);
}

#[gpui_kit::test]
fn a_dialog_from_a_menu_takes_the_focus_and_closes_with_escape(cx: &mut TestAppContext) {
    let opened = open(cx);
    for (menu, command) in [
        ("menu.edit", "menu.fetch_year"),
        ("menu.file", "menu.new"),
        ("menu.view", "menu.find"),
    ] {
        choose_in_menu(&opened, &tr(menu), &tr(command), cx);
        assert!(
            opened.act(cx, |window, cx| window.has_active_dialog(cx)),
            "{command}"
        );
        opened.act(cx, |window, cx| window.press("escape", cx));
        opened.settle(cx);
        assert!(
            !opened.act(cx, |window, cx| window.has_active_dialog(cx)),
            "{command}"
        );
    }
}

#[gpui_kit::test]
fn a_narrow_window_gives_the_key_figures_place_to_the_tables(cx: &mut TestAppContext) {
    let field_width = |opened: &Opened, cx: &mut TestAppContext| {
        opened.show(Page::ZonePart(ZonePart::Surfaces, 1), cx);
        opened.act(cx, |window, _| {
            window.find("parts-0-area").bounds().size.width
        })
    };
    let wide = open_with_size(1300.0, 800.0, cx);
    let beside_figures = field_width(&wide, cx);
    let narrow = open_with_size(1299.0, 800.0, cx);
    assert!(field_width(&narrow, cx) > beside_figures);
    // What the user chooses holds from then on.
    narrow.act(cx, |window, cx| window.click("figures", cx));
    assert!(field_width(&narrow, cx) <= beside_figures);
}

/// Whether what has a label is on screen.
fn is_shown(opened: &Opened, label: &str, cx: &mut TestAppContext) -> bool {
    opened.act(cx, |window, _| !window.find_all_by_label(label).is_empty())
}

#[gpui_kit::test]
fn the_keyboard_goes_on_after_a_checkbox(cx: &mut TestAppContext) {
    let opened = open(cx);
    let session = session_of(&opened, cx);
    let has_prices = |cx: &mut TestAppContext| {
        session.read_with(cx, |session, _| session.project().prices.is_some())
    };
    opened.show(Page::Project, cx);
    let before = has_prices(cx);
    session.update(cx, |session, cx| {
        session.go_to(Target::field(Page::Project, "has_prices"), cx);
    });
    opened.settle(cx);
    press(&opened, &["space"], cx);
    assert_eq!(has_prices(cx), !before);
    // The form was built anew, and the checkbox still has the focus.
    press(&opened, &["space"], cx);
    assert_eq!(has_prices(cx), before);
    press(&opened, &["ctrl-z"], cx);
    assert_eq!(has_prices(cx), !before);
}

#[gpui_kit::test]
fn undo_leaves_text_that_does_not_count_elsewhere(cx: &mut TestAppContext) {
    let opened = open(cx);
    let session = session_of(&opened, cx);
    let texts = |cx: &mut TestAppContext| {
        session.read_with(cx, |session, _| {
            let texts = session.unreadable().iter();
            texts
                .map(|(at, text)| {
                    (
                        at.field.clone().unwrap_or_default().to_string(),
                        text.to_string(),
                    )
                })
                .collect::<Vec<_>>()
        })
    };
    let expected = |field: &str| vec![(field.to_owned(), "1x".to_owned())];
    opened.show(Page::ZonePart(ZonePart::Surfaces, 1), cx);
    opened.fill("parts-2-area", "1x", cx);
    opened.act(cx, |window, cx| window.click("parts-0-remove", cx));
    opened.settle(cx);
    assert_eq!(texts(cx), expected("parts-1-area"));
    // The text goes back with its row, and forth again.
    press(&opened, &["ctrl-z"], cx);
    assert_eq!(texts(cx), expected("parts-2-area"));
    press(&opened, &["ctrl-y"], cx);
    assert_eq!(texts(cx), expected("parts-1-area"));
    // In the field itself, undo brings the value of the project back.
    let parts = part_names(&session, cx);
    opened.act(cx, |window, cx| window.click("parts-1-area", cx));
    opened.settle(cx);
    press(&opened, &["ctrl-z"], cx);
    assert_eq!(texts(cx), []);
    assert_eq!(part_names(&session, cx), parts, "nothing else is undone");
    let area_m2 = session.read_with(cx, |s, _| s.project().zones[0].parts[1].area_m2);
    let shown = opened.act(cx, |window, _| {
        window.find("parts-1-area").value().map(str::to_owned)
    });
    let shown = shown.map(|text| text.replace(',', ".").parse());
    assert_eq!(shown, Some(Ok(area_m2)));
}

#[gpui_kit::test]
fn a_name_with_a_space_can_be_typed_to_choose_it(cx: &mut TestAppContext) {
    let opened = open(cx);
    let session = session_of(&opened, cx);
    let name = "Yttervägg tegel";
    let id = session.update(cx, |session, cx| {
        session.edit_layout(
            |project| {
                let mut wall = project.constructions[0].clone();
                wall.id = 99;
                wall.name = "Yttervägg tegel".to_owned();
                project.constructions.push(wall);
            },
            cx,
        );
        let added = session.project().constructions.last();
        added.filter(|wall| wall.name == name).map(|wall| wall.id)
    });
    opened.show(Page::ZonePart(ZonePart::Surfaces, 1), cx);
    opened.act(cx, |window, cx| window.click("parts-0-construction", cx));
    opened.settle(cx);
    opened.act(cx, |window, cx| window.input("yttervägg tegel", cx));
    opened.settle(cx);
    press(&opened, &["enter"], cx);
    let chosen = session.read_with(cx, |s, _| s.project().zones[0].parts[0].construction);
    assert_eq!(Some(chosen), id);
}

#[gpui_kit::test]
fn older_results_lead_to_what_is_wrong(cx: &mut TestAppContext) {
    let opened = open(cx);
    opened.show(Page::Balance, cx);
    assert!(opened.act(cx, |window, _| window.try_find("to-fault").is_none()));
    opened.show(Page::Plant, cx);
    opened.fill("hot_water_temperature", "0", cx);
    opened.show(Page::Balance, cx);
    opened.act(cx, |window, cx| window.click("to-fault", cx));
    opened.settle(cx);
    assert_eq!(page_of(&opened, cx), Page::Plant);
}

#[gpui_kit::test]
fn the_status_bar_opens_what_there_is_to_look_at(cx: &mut TestAppContext) {
    let opened = open_with_size(1200.0, 800.0, cx);
    let session = session_of(&opened, cx);
    let has_button =
        |cx: &mut TestAppContext| opened.act(cx, |window, _| window.try_find("status").is_some());
    assert!(!has_button(cx), "nothing is wrong with the example");
    session.update(cx, |session, cx| {
        session.edit_layout(|p| p.plant.hot_water_c = 0.0, cx);
    });
    opened.settle(cx);
    let is_open = |cx: &mut TestAppContext| {
        opened.act(cx, |window, _| window.try_find("finding-0").is_some())
    };
    assert!(!is_open(cx));
    opened.act(cx, |window, cx| window.click("status", cx));
    opened.settle(cx);
    assert!(is_open(cx));
}

#[gpui_kit::test]
fn the_list_of_details_leads_to_the_bridges_of_the_zone(cx: &mut TestAppContext) {
    let opened = open(cx);
    opened.show(Page::List(List::Details), cx);
    opened.act(cx, |window, cx| window.click("to-bridges", cx));
    opened.settle(cx);
    let bridges = Page::ZonePart(ZonePart::ThermalBridges, 1);
    assert_eq!(page_of(&opened, cx), bridges);
}

#[gpui_kit::test]
fn the_navigation_leads_to_the_same_part_of_the_next_zone(cx: &mut TestAppContext) {
    let opened = open(cx);
    let session = session_of(&opened, cx);
    session.update(cx, |session, cx| {
        session.edit_layout(
            |project| {
                let mut zone = project.zones[0].clone();
                zone.id = 2;
                zone.name = "Garage".to_owned();
                project.zones.push(zone);
            },
            cx,
        );
    });
    opened.show(Page::ZonePart(ZonePart::Windows, 1), cx);
    press(&opened, &["f6", "down"], cx);
    assert_eq!(page_of(&opened, cx), Page::ZonePart(ZonePart::Windows, 2));
    // Who has gone back to the first tab stays there.
    opened.show(Page::Item(List::Zones, 2), cx);
    press(&opened, &["f6", "up"], cx);
    assert_eq!(page_of(&opened, cx), Page::Item(List::Zones, 1));
    // Enter goes on in the page.
    press(&opened, &["enter"], cx);
    opened.act(cx, |window, cx| window.input("Bostad", cx));
    opened.settle(cx);
    let name = session.read_with(cx, |s, _| s.project().zones[0].name.clone());
    assert_eq!(name, "Bostad");
}

#[gpui_kit::test]
fn a_project_typed_in_from_nothing_is_compared_when_it_is_saved(cx: &mut TestAppContext) {
    let opened = open(cx);
    let session = session_of(&opened, cx);
    let has_baseline =
        |cx: &mut TestAppContext| session.read_with(cx, |session, _| session.baseline.is_some());
    assert!(has_baseline(cx), "the example is a whole building");
    let example = session.read_with(cx, |session, _| session.project().clone());
    session.update(cx, |session, cx| {
        session.start_new(Start::Office, cx);
        session.edit_layout(|project| *project = example, cx);
    });
    opened.settle(cx);
    assert!(opened.bought_kwh(cx) > 0.0);
    assert!(!has_baseline(cx));
    let directory = tempfile::tempdir().expect("a temporary directory");
    session.update(cx, |session, cx| {
        let path = directory.path().join("Kontor.dygn");
        session.save(&path, cx).expect("the project is saved");
    });
    assert!(has_baseline(cx));
}

#[gpui_kit::test]
fn the_name_and_the_tabs_stay_while_a_page_scrolls(cx: &mut TestAppContext) {
    let opened = open_with_size(1440.0, 500.0, cx);
    opened.show(Page::ZonePart(ZonePart::Surfaces, 1), cx);
    let tops = |cx: &mut TestAppContext| {
        opened.act(cx, |window, _| {
            let tab = window.find_by_label(&tr("zone_part.general"));
            (
                tab.bounds().top(),
                window.find("parts-0-area").bounds().top(),
            )
        })
    };
    let (tab, field) = tops(cx);
    press(&opened, &["pagedown"], cx);
    let (tab_after, field_after) = tops(cx);
    assert_eq!(tab, tab_after);
    assert!(field_after < field);
}

#[gpui_kit::test]
fn tab_reaches_a_page_of_results_so_that_it_can_be_scrolled(cx: &mut TestAppContext) {
    let opened = open_with_size(1440.0, 400.0, cx);
    press(&opened, &["f6"], cx);
    opened.show(Page::Rules, cx);
    let top = |cx: &mut TestAppContext| {
        opened.act(cx, |window, _| {
            let level = window.find_by_label(&tr("level.existing"));
            level.bounds().top()
        })
    };
    let before = top(cx);
    press(&opened, &["f6", "enter", "pagedown"], cx);
    assert!(top(cx) < before);
}

#[gpui_kit::test]
fn the_keyboard_raises_a_row_and_reaches_the_button_below_the_last(cx: &mut TestAppContext) {
    let opened = open(cx);
    let session = session_of(&opened, cx);
    opened.show(Page::ZonePart(ZonePart::Surfaces, 1), cx);
    let before = part_names(&session, cx);
    let last = before.len() - 1;
    let field = format!("parts-{last}-area");
    opened.act(cx, |window, cx| window.click(field, cx));
    opened.settle(cx);
    press(&opened, &["down", "enter"], cx);
    assert_eq!(part_names(&session, cx).len(), before.len() + 1);
    // Layers can change places.
    opened.show(Page::Item(List::Constructions, 1), cx);
    let layers = |cx: &mut TestAppContext| {
        session.read_with(cx, |session, _| {
            let layers = session.project().constructions[0].layers.iter();
            layers
                .map(|layer| layer.material.name.clone())
                .collect::<Vec<_>>()
        })
    };
    let at_first = layers(cx);
    opened.act(cx, |window, cx| window.click("layers-1-thickness", cx));
    opened.settle(cx);
    press(&opened, &["alt-up"], cx);
    let raised = layers(cx);
    assert_eq!(raised[0], at_first[1]);
    assert_eq!(raised[1], at_first[0]);
}

#[gpui_kit::test]
fn a_used_construction_leads_to_the_row_that_uses_it(cx: &mut TestAppContext) {
    let opened = open(cx);
    let session = session_of(&opened, cx);
    let used = session.read_with(cx, |s, _| s.project().zones[0].parts[2].construction);
    opened.show(Page::Item(List::Constructions, used), cx);
    let name = part_names(&session, cx).swap_remove(2);
    let link = opened.act(cx, |window, _| {
        let elements = window.elements().into_iter();
        let mut labels = elements.filter_map(|e| e.label().map(str::to_owned));
        labels.find(|label| label.ends_with(&name))
    });
    let link = link.expect("a link to the row");
    opened.act(cx, |window, cx| {
        let at = window.find_by_label(&link).bounds().center();
        window.pointer_down(at, MouseButton::Left, cx);
        window.pointer_up(at, MouseButton::Left, cx);
    });
    opened.settle(cx);
    opened.act(cx, |window, cx| window.input("Ny ", cx));
    opened.settle(cx);
    assert!(part_names(&session, cx)[2].contains("Ny"));
}

#[gpui_kit::test]
fn what_is_only_missing_is_not_called_wrong(cx: &mut TestAppContext) {
    let opened = open(cx);
    let session = session_of(&opened, cx);
    session.update(cx, |session, cx| session.start_new(Start::Office, cx));
    opened.settle(cx);
    let is_incomplete =
        |cx: &mut TestAppContext| session.read_with(cx, |session, _| session.is_incomplete());
    assert!(is_incomplete(cx));
    assert!(is_shown(&opened, &tr("status.to_fill_in"), cx));
    // A text that is no value is a fault, and so is an impossible one.
    opened.show(Page::Plant, cx);
    opened.fill("hot_water_temperature", "5x", cx);
    assert!(!is_incomplete(cx));
    opened.fill("hot_water_temperature", "0", cx);
    assert!(!is_incomplete(cx));
    assert!(is_shown(&opened, &tr("status.invalid"), cx));
    opened.fill("hot_water_temperature", "55", cx);
    assert!(is_incomplete(cx));
}

#[gpui_kit::test]
fn a_balcony_and_a_neighbour_are_filled_in_and_shade_the_window(cx: &mut TestAppContext) {
    let opened = open(cx);
    let session = session_of(&opened, cx);
    let is_invalid = |cx: &mut TestAppContext| {
        session.read_with(cx, |session, _| {
            matches!(session.status, Status::Invalid(_))
        })
    };
    let has = |field: &'static str, cx: &mut TestAppContext| {
        opened.act(cx, |window, _| window.try_find(field).is_some())
    };
    let solar_kwh = |cx: &mut TestAppContext| {
        session.read_with(cx, |session, _| {
            let done = session
                .calculation
                .as_ref()
                .expect("a finished calculation");
            let hours = done.results.simulation.zones[0].iter();
            hours.map(|hour| hour.solar_w).sum::<f64>() / 1000.0
        })
    };
    let before = solar_kwh(cx);

    let windows = Page::ZonePart(ZonePart::Windows, 1);
    opened.show(windows, cx);
    assert!(!has("windows-0-shade", cx), "there is nothing to choose");
    opened.show(Page::List(List::Shades), cx);
    opened.act(cx, |window, cx| window.click("add-item", cx));
    opened.settle(cx);
    let page = Page::Item(List::Shades, 1);
    assert_eq!(page_of(&opened, cx), page);
    assert!(!is_invalid(cx) && !has("opening_width", cx));

    for tick in ["has_overhang", "has_left", "has_right"] {
        opened.act(cx, |window, cx| window.click(tick, cx));
        opened.settle(cx);
    }
    assert!(is_invalid(cx), "nobody has said how deep they are");
    for (field, text) in [
        ("overhang_depth", "1,1"),
        ("overhang_distance", "0,2"),
        ("overhang_past", "0,3"),
        ("left_depth", "0,4"),
        ("left_distance", "0,5"),
        ("right_depth", "0,6"),
        ("right_distance", "0,7"),
        ("opening_width", "1,2"),
        ("opening_height", "1,3"),
    ] {
        opened.fill(field, text, cx);
    }
    assert!(!is_invalid(cx));
    for _ in 0..2 {
        opened.act(cx, |window, cx| window.click("obstacles-add", cx));
        opened.settle(cx);
    }
    assert!(is_invalid(cx), "nobody has said how high they are");
    opened.act(cx, |window, cx| window.click("obstacles-0-remove", cx));
    opened.settle(cx);
    opened.fill("obstacles-0-name", "Grannhus", cx);
    opened.fill("obstacles-0-from_direction", "SO", cx);
    opened.fill("obstacles-0-to_direction", "225", cx);
    opened.fill("obstacles-0-obstacle_height", "30", cx);
    assert!(!is_invalid(cx));
    assert_eq!(solar_kwh(cx), before, "no window uses it");
    session.read_with(cx, |session, _| {
        let screen = |depth_m, distance_m| {
            Some(SideScreen {
                depth_m,
                distance_m,
            })
        };
        let filled_in = Shade {
            id: 1,
            name: session.project().shades[0].name.clone(),
            opening_width_m: 1.2,
            opening_height_m: 1.3,
            overhang: Some(Overhang {
                depth_m: 1.1,
                distance_m: 0.2,
                past_sides_m: 0.3,
            }),
            left: screen(0.4, 0.5),
            right: screen(0.6, 0.7),
            obstacles: vec![Obstacle {
                name: "Grannhus".to_owned(),
                from_deg: 135.0,
                to_deg: 225.0,
                height_deg: 30.0,
            }],
        };
        assert_eq!(session.project().shades, [filled_in]);
    });

    opened.show(windows, cx);
    opened.choose_next("windows-0-shade", cx);
    session.read_with(cx, |session, _| {
        assert_eq!(session.project().zones[0].windows[0].shade, Some(1));
    });
    assert!(solar_kwh(cx) < before);
}

#[gpui_kit::test]
fn a_window_whose_shade_is_missing_can_be_put_right(cx: &mut TestAppContext) {
    let opened = open(cx);
    let session = session_of(&opened, cx);
    session.update(cx, |session, cx| {
        session.edit_layout(|project| project.zones[0].windows[0].shade = Some(7), cx);
    });
    opened.settle(cx);
    opened.show(Page::ZonePart(ZonePart::Windows, 1), cx);
    opened.choose_next("windows-0-shade", cx);
    session.read_with(cx, |session, _| {
        assert_eq!(session.project().zones[0].windows[0].shade, None);
        assert!(matches!(session.status, Status::Ready));
    });
}

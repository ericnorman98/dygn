//! Drives the real window: what a user clicks and types, and what they see afterwards.

#![allow(
    clippy::expect_used,
    reason = "a failing helper points at the test that called it"
)]

use std::time::Duration;

use dygn_app::{List, MainWindow, Page, Session, Status, init};
use dygn_core::model::{ClimateChoice, HeatSource, Measure, Measured};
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
    opened.show(Page::Item(List::Zones, 1), cx);
    opened.fill("parts-0-name", "Gavel", cx);
    for choice in ["windows-0-sits_in", "measures-0-measured"] {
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
    let field = opened.view.entity_id();
    session.update(cx, |session, cx| {
        session.edit_field(field, |p| p.site.climate = library("uppsala"), cx);
    });
    assert_eq!(site(cx).1, library("uppsala"));
    let file = ClimateChoice::File("normalår.epw".to_owned());
    session.update(cx, |session, cx| {
        session.edit_field(field, |p| p.site.climate = file.clone(), cx);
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
    assert_eq!(page(cx), Page::List(List::Constructions));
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
                assert_eq!(calculation.doubts.len(), 1);
            });
        }
    }
    opened.act(cx, |window, cx| window.click("doubt-0", cx));
    let page = opened.view.read_with(cx, |view, _| view.page());
    assert_eq!(page, Page::Item(List::Zones, 1));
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
    cx.simulate_prompt_answer("Släng kopian");
    cx.run_until_parked();
    assert_eq!(names(directory.path()).len(), 1);
    cx.simulate_prompt_answer("Släng kopian");
    opened.settle(cx);
    assert!(names(directory.path()).is_empty());
}

//! Draws every page without a screen, to look at: `cargo run -p dygn-app --example screens -- <dir>`.

use std::error::Error;

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn main() -> Result<(), Box<dyn Error>> {
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::Duration;

    use dygn_app::{ExportReport, List, MainWindow, Page, init, toggle_theme};
    use dygn_core::compliance::Level;
    use dygn_core::model::Category;
    use gpui_kit::assets::Assets;
    use gpui_kit::{Bounds, HeadlessAppContext, WindowBounds, WindowOptions, px, size};

    let directory = PathBuf::from(std::env::args().nth(1).ok_or("give a directory")?);
    std::fs::create_dir_all(&directory)?;
    let mut cx = HeadlessAppContext::with_platform(
        gpui_kit::platform::current_platform(true).text_system(),
        Arc::new(Assets),
        gpui_kit::platform::current_headless_renderer,
    );
    cx.update(init);
    let bounds = Bounds {
        origin: Default::default(),
        size: size(px(1440.0), px(1000.0)),
    };
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        focus: false,
        show: false,
        ..Default::default()
    };
    let main_window = std::rc::Rc::new(std::cell::RefCell::new(None));
    let keep = main_window.clone();
    cx.update(|cx| {
        gpui_kit::open_window(options, cx, move |window, cx| {
            let view = MainWindow::new(window, cx);
            *keep.borrow_mut() = Some((window.window_handle(), view.clone()));
            view
        })
        .detach();
    });
    cx.run_until_parked();
    let (handle, view) = main_window
        .borrow_mut()
        .take()
        .ok_or("the window didn't open")?;
    // Past the pause before a calculation, which then runs to its end.
    cx.advance_clock(Duration::from_secs(1));
    cx.run_until_parked();

    let pages = [
        ("project", Page::Project),
        ("construction-list", Page::List(List::Constructions)),
        ("construction", Page::Item(List::Constructions, 1)),
        ("window-type", Page::Item(List::WindowTypes, 2)),
        ("case", Page::Item(List::OperatingCases, 1)),
        ("unit", Page::Item(List::AirHandlingUnits, 1)),
        ("zone", Page::Item(List::Zones, 1)),
        ("plant", Page::Plant),
        ("balance", Page::Balance),
        ("flows", Page::Flows),
        ("hours", Page::Hours),
        ("rules", Page::Rules),
    ];
    for theme in ["light", "dark"] {
        for (name, page) in pages {
            cx.update_window(handle, |_, window, cx| {
                view.update(cx, |view, cx| view.show(page, window, cx));
            })?;
            // Charts grow in when they first appear.
            for _ in 0..3 {
                cx.advance_clock(Duration::from_secs(1));
                cx.run_until_parked();
                cx.update_window(handle, |_, window, cx| window.draw(cx).clear(cx))?;
            }
            cx.capture_screenshot(handle)?
                .save(directory.join(format!("{name}-{theme}.png")))?;
        }
        cx.update(toggle_theme);
    }

    let session = cx.update(|cx| view.read(cx).session().clone());

    // What can't be judged or looks doubtful: an existing office without cooling.
    cx.update(|cx| {
        session.update(cx, |session, cx| {
            session.edit_layout(
                |project| {
                    project.level = Some(Level::Existing);
                    project.zones[0].category = Category::Office;
                    project.zones[0].exhaust_air_l_s *= 2.0;
                },
                cx,
            );
        });
    });
    cx.advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |view, cx| view.show(Page::Rules, window, cx));
    })?;
    for _ in 0..3 {
        cx.advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        cx.update_window(handle, |_, window, cx| window.draw(cx).clear(cx))?;
    }
    cx.capture_screenshot(handle)?
        .save(directory.join("office.png"))?;

    // What a mistake looks like: the findings, an older result and a refused export.
    cx.update(|cx| {
        session.update(cx, |session, cx| {
            session.edit_layout(|project| project.window_types[0].u_w_m2k = 99.0, cx);
        });
    });
    cx.advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |view, cx| view.show(Page::Balance, window, cx));
        window.draw(cx).clear(cx);
        window.dispatch_action(Box::new(ExportReport), cx);
    })?;
    for _ in 0..3 {
        cx.run_until_parked();
        cx.update_window(handle, |_, window, cx| window.draw(cx).clear(cx))?;
        cx.advance_clock(Duration::from_millis(400));
    }
    cx.capture_screenshot(handle)?
        .save(directory.join("mistake.png"))?;
    Ok(())
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn main() -> Result<(), Box<dyn Error>> {
    Err("GPUI has no headless renderer on this platform".into())
}

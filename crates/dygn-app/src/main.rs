// A release build on Windows is a window, without a console beside it.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use dygn_app::{MainWindow, init, recovery_folder, tr, window_options};
use gpui_kit::assets::Assets;

fn main() {
    gpui_kit::application().with_assets(Assets).run(|cx| {
        init(cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let opening = gpui_kit::open_window(window_options(), cx, |window, cx| {
            let view = MainWindow::new(window, cx);
            if let Some(folder) = recovery_folder() {
                view.update(cx, |view, cx| view.keep_copies_in(&folder, window, cx));
            }
            view
        });
        cx.spawn(async move |_| {
            if let Err(error) = opening.await {
                eprintln!("{} {error:#}", tr("error.window"));
                std::process::exit(1);
            }
        })
        .detach();
        cx.activate(true);
    });
}

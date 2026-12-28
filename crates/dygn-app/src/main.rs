// A release build on Windows is a window, without a console beside it.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use dygn_app::{MainWindow, init, window_options};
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
        let opening = gpui_kit::open_window(window_options(), cx, MainWindow::new);
        cx.spawn(async move |_| {
            if let Err(error) = opening.await {
                // Without a window there is nowhere else to say it.
                eprintln!("Dygn kunde inte öppna sitt fönster: {error:#}");
                std::process::exit(1);
            }
        })
        .detach();
        cx.activate(true);
    });
}

//! Films the real window for the website, without a screen. Run it through `tools/film/make.sh`.
//!
//! `film <video> <captions>` writes a video without loss, and subtitles with the caption of each part.

use std::error::Error;

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn main() -> Result<(), Box<dyn Error>> {
    let mut arguments = std::env::args().skip(1);
    let (Some(video), Some(captions)) = (arguments.next(), arguments.next()) else {
        return Err("give a video file and a caption file".into());
    };
    let mut film = film::Film::start(&video)?;
    film::demo(&mut film)?;
    std::fs::write(captions, film.finish()?)?;
    Ok(())
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod film {
    use std::error::Error;
    use std::fmt::Write as _;
    use std::io::Write as _;
    use std::process::{Child, ChildStdin, Command, Stdio};
    use std::sync::Arc;
    use std::time::Duration;

    use dygn_app::{MainWindow, init, tr};
    use gpui_kit::assets::Assets;
    use gpui_kit::base::Root;
    use gpui_kit::test::{TestEventExt as _, TestQueryExt as _, TestWindowExt as _};
    use gpui_kit::{
        AnyWindowHandle, App, AppContext as _, HeadlessAppContext, MouseButton, Pixels, Point,
        Role, Window, point, px, size,
    };

    type Result<T> = std::result::Result<T, Box<dyn Error>>;

    const FRAMES_PER_S: u32 = 30;
    const WINDOW: (f32, f32) = (1440.0, 738.0);
    const PICTURE: (u32, u32) = (1920, 984);
    /// The outline of the pointer, in window pixels from its tip.
    const POINTER: [(f32, f32); 7] = [
        (0.0, 0.0),
        (0.0, 17.0),
        (4.2, 13.2),
        (7.2, 19.6),
        (10.0, 18.3),
        (7.1, 12.1),
        (12.4, 11.6),
    ];

    /// What the picture shows: its centre in the window, and how much it is enlarged.
    #[derive(Clone, Copy)]
    struct View {
        x: f32,
        y: f32,
        zoom: f32,
    }

    const WHOLE: View = View {
        x: WINDOW.0 / 2.0,
        y: WINDOW.1 / 2.0,
        zoom: 1.0,
    };

    pub struct Film {
        cx: HeadlessAppContext,
        window: AnyWindowHandle,
        encoder: Child,
        frames: Option<ChildStdin>,
        frame_count: u32,
        pointer: Point<Pixels>,
        view: View,
        captions: Vec<(u32, &'static str)>,
    }

    pub fn demo(film: &mut Film) -> Result<()> {
        film.say("film.house");
        film.wait(1.6)?;
        film.click(&tr("field.municipality"), Role::ComboBox)?;
        film.say("film.climate");
        film.wait(2.2)?;
        film.press("escape")?;
        film.wait(0.5)?;

        film.click(&tr("nav.constructions"), Role::TreeItem)?;
        film.click("Yttervägg, träregel 290", Role::TreeItem)?;
        film.say("film.wall");
        film.wait(1.8)?;
        film.say("film.insulation");
        film.look(
            View {
                x: 960.0,
                y: 260.0,
                zoom: 1.22,
            },
            1.0,
        )?;
        film.click_id("layers-0-thickness")?;
        film.press("ctrl-a")?;
        film.wait(0.5)?;
        film.type_text("200")?;
        film.say("film.u_value");
        film.wait(3.2)?;
        film.look(WHOLE, 1.0)?;

        film.click("Bostad", Role::TreeItem)?;
        film.click_part("section.parts")?;
        film.say("film.zone");
        film.wait(3.2)?;

        film.click(&tr("nav.balance"), Role::TreeItem)?;
        film.say("film.balance");
        film.wait(1.4)?;
        film.move_to(point(px(620.0), px(330.0)), 0.9)?;
        film.wait(2.6)?;

        film.click(&tr("nav.hours"), Role::TreeItem)?;
        film.say("film.year");
        film.wait(1.8)?;
        film.click(&tr("month.short_1"), Role::Tab)?;
        film.say("film.month");
        film.wait(1.6)?;
        film.click(&tr("month.short_7"), Role::Tab)?;
        film.wait(2.2)?;

        film.click(&tr("nav.rules"), Role::TreeItem)?;
        film.say("film.rules");
        film.wait(3.0)?;
        film.click(&tr("menu.theme"), Role::Button)?;
        film.say("film.theme");
        film.wait(1.8)?;
        film.click(&tr("nav.balance"), Role::TreeItem)?;
        film.wait(2.4)
    }

    impl Film {
        pub fn start(video: &str) -> Result<Self> {
            let mut cx = HeadlessAppContext::with_platform(
                gpui_kit::platform::current_platform(true).text_system(),
                Arc::new(Assets),
                gpui_kit::platform::current_headless_renderer,
            );
            cx.update(init);
            let window = cx.open_window(size(px(WINDOW.0), px(WINDOW.1)), |window, cx| {
                let view = MainWindow::new(window, cx);
                cx.new(|cx| Root::new(view, window, cx))
            })?;
            let mut encoder = Command::new("ffmpeg")
                .args(["-v", "error", "-y", "-f", "rawvideo", "-pix_fmt", "rgb24"])
                .args(["-s", &format!("{}x{}", PICTURE.0, PICTURE.1)])
                .args(["-r", &FRAMES_PER_S.to_string(), "-i", "-"])
                .args(["-c:v", "libx264rgb", "-preset", "ultrafast", "-crf", "0"])
                .arg(video)
                .stdin(Stdio::piped())
                .spawn()?;
            let mut film = Self {
                cx,
                window: window.into(),
                frames: encoder.stdin.take(),
                encoder,
                frame_count: 0,
                pointer: point(px(760.0), px(560.0)),
                view: WHOLE,
                captions: Vec::new(),
            };
            // The first calculation is done before the film starts.
            for _ in 0..3 {
                film.cx.advance_clock(Duration::from_secs(1));
                film.cx.run_until_parked();
                film.act(|window, cx| window.render_frame(cx))?;
            }
            Ok(film)
        }

        /// Closes the video and returns the captions as SRT.
        pub fn finish(mut self) -> Result<String> {
            drop(self.frames.take());
            if !self.encoder.wait()?.success() {
                return Err("ffmpeg failed".into());
            }
            let ends = self.captions.iter().skip(1).map(|(start, _)| *start);
            let mut srt = String::new();
            for (number, ((start, key), end)) in self
                .captions
                .iter()
                .zip(ends.chain([self.frame_count]))
                .enumerate()
            {
                let (start, end) = (timestamp(*start), timestamp(end));
                write!(srt, "{}\n{start} --> {end}\n{}\n\n", number + 1, tr(key))?;
            }
            Ok(srt)
        }

        fn say(&mut self, key: &'static str) {
            self.captions.push((self.frame_count, key));
        }

        fn wait(&mut self, seconds: f32) -> Result<()> {
            for _ in 0..frames(seconds) {
                self.frame()?;
            }
            Ok(())
        }

        fn look(&mut self, view: View, seconds: f32) -> Result<()> {
            let from = self.view;
            let count = frames(seconds);
            for step in 1..=count {
                let share = ease(step as f32 / count as f32);
                self.view = View {
                    x: mix(from.x, view.x, share),
                    y: mix(from.y, view.y, share),
                    zoom: mix(from.zoom, view.zoom, share),
                };
                self.frame()?;
            }
            Ok(())
        }

        fn move_to(&mut self, target: Point<Pixels>, seconds: f32) -> Result<()> {
            let from = self.pointer;
            let count = frames(seconds);
            for step in 1..=count {
                let share = ease(step as f32 / count as f32);
                self.pointer = point(
                    px(mix(from.x.into(), target.x.into(), share)),
                    px(mix(from.y.into(), target.y.into(), share)),
                );
                let position = self.pointer;
                self.act(|window, cx| window.pointer_move(position, None, cx))?;
                self.frame()?;
            }
            Ok(())
        }

        /// A part of the zone, whose tab also tells how many rows it holds.
        fn click_part(&mut self, key: &str) -> Result<()> {
            let name = tr(key);
            let label = self.act(|window, cx| {
                window.render_frame(cx);
                let mut labels = window.elements().into_iter().filter_map(|element| {
                    let is_tab = element.role() == Some(Role::Tab);
                    is_tab.then(|| element.label().map(|label| label.to_string()))?
                });
                labels.find(|label| label.starts_with(name.as_ref()))
            })?;
            let label = label.ok_or_else(|| format!("no part is called {name}"))?;
            self.click(&label, Role::Tab)
        }

        fn click(&mut self, label: &str, role: Role) -> Result<()> {
            let target = self
                .act(|window, cx| {
                    window.render_frame(cx);
                    let found = window.elements().into_iter().find(|element| {
                        element.label().is_some_and(|found| found == label)
                            && element.role() == Some(role)
                    });
                    found.map(|element| element.bounds().center())
                })?
                .ok_or_else(|| format!("nothing in the window is called {label}"))?;
            self.click_at(target)
        }

        fn click_id(&mut self, id: &'static str) -> Result<()> {
            let bounds = self.act(|window, cx| {
                window.render_frame(cx);
                window.find(id).bounds()
            })?;
            self.click_at(bounds.center())
        }

        fn click_at(&mut self, target: Point<Pixels>) -> Result<()> {
            self.move_to(target, 0.8)?;
            self.wait(0.15)?;
            self.act(|window, cx| window.pointer_down(target, MouseButton::Left, cx))?;
            self.wait(0.1)?;
            self.act(|window, cx| window.pointer_up(target, MouseButton::Left, cx))?;
            self.wait(0.2)
        }

        fn press(&mut self, key: &str) -> Result<()> {
            self.act(|window, cx| window.press(key, cx))
        }

        fn type_text(&mut self, text: &str) -> Result<()> {
            for letter in text.chars() {
                self.act(|window, cx| window.input(&letter.to_string(), cx))?;
                self.wait(0.16)?;
            }
            Ok(())
        }

        fn act<R>(&mut self, action: impl FnOnce(&mut Window, &mut App) -> R) -> Result<R> {
            Ok(self
                .cx
                .update_window(self.window, |_, window, cx| action(window, cx))?)
        }

        fn frame(&mut self) -> Result<()> {
            self.cx.advance_clock(Duration::from_secs(1) / FRAMES_PER_S);
            self.cx.run_until_parked();
            self.act(|window, cx| window.render_frame(cx))?;
            let screen = self.cx.capture_screenshot(self.window)?;
            let picture = self.picture(screen.as_raw(), screen.width(), screen.height());
            self.frames
                .as_mut()
                .ok_or("the film is finished")?
                .write_all(&picture)?;
            self.frame_count += 1;
            Ok(())
        }

        /// The part of the window in view, with the pointer on top.
        fn picture(&self, screen: &[u8], width: u32, height: u32) -> Vec<u8> {
            let shown = (WINDOW.0 / self.view.zoom, WINDOW.1 / self.view.zoom);
            // The view stays inside the window.
            let left = (self.view.x - shown.0 / 2.0).clamp(0.0, WINDOW.0 - shown.0);
            let top = (self.view.y - shown.1 / 2.0).clamp(0.0, WINDOW.1 - shown.1);
            let step = shown.0 / PICTURE.0 as f32;
            let scale = width as f32 / WINDOW.0;
            let tip = (f32::from(self.pointer.x), f32::from(self.pointer.y));
            let mut picture = Vec::with_capacity((PICTURE.0 * PICTURE.1 * 3) as usize);
            for row in 0..PICTURE.1 {
                let y = top + (row as f32 + 0.5) * step;
                for column in 0..PICTURE.0 {
                    let x = left + (column as f32 + 0.5) * step;
                    let color = sample(screen, width, height, x * scale - 0.5, y * scale - 0.5);
                    let color = pointer_over(color, x - tip.0, y - tip.1, step);
                    picture.extend(color.map(|channel| channel.round() as u8));
                }
            }
            picture
        }
    }

    fn timestamp(frame: u32) -> String {
        let ms = frame * 1000 / FRAMES_PER_S;
        format!(
            "00:{:02}:{:02},{:03}",
            ms / 60_000,
            ms / 1000 % 60,
            ms % 1000
        )
    }

    fn frames(seconds: f32) -> u32 {
        (seconds * FRAMES_PER_S as f32).round() as u32
    }

    fn mix(from: f32, to: f32, share: f32) -> f32 {
        from + (to - from) * share
    }

    fn ease(share: f32) -> f32 {
        share * share * (3.0 - 2.0 * share)
    }

    /// The colour between the four nearest pixels.
    fn sample(screen: &[u8], width: u32, height: u32, x: f32, y: f32) -> [f32; 3] {
        let (x, y) = (
            x.clamp(0.0, (width - 1) as f32),
            y.clamp(0.0, (height - 1) as f32),
        );
        let (left, top) = (x as u32, y as u32);
        let (right, bottom) = ((left + 1).min(width - 1), (top + 1).min(height - 1));
        let pixel = |column: u32, row: u32, channel: usize| {
            f32::from(screen[((row * width + column) * 4) as usize + channel])
        };
        std::array::from_fn(|channel| {
            let above = mix(
                pixel(left, top, channel),
                pixel(right, top, channel),
                x.fract(),
            );
            let below = mix(
                pixel(left, bottom, channel),
                pixel(right, bottom, channel),
                x.fract(),
            );
            mix(above, below, y.fract())
        })
    }

    /// A dark arrow with a light edge, smoothed over a picture element of the given size.
    fn pointer_over(color: [f32; 3], x: f32, y: f32, size: f32) -> [f32; 3] {
        if !(-3.0..=16.0).contains(&x) || !(-3.0..=23.0).contains(&y) {
            return color;
        }
        let distance = distance_to_pointer(x, y);
        let cover = |edge: f32| ((edge - distance) / size + 0.5).clamp(0.0, 1.0);
        let light = color.map(|channel| mix(channel, 255.0, cover(1.3)));
        light.map(|channel| mix(channel, 24.0, cover(0.0)))
    }

    /// The distance to the outline of the pointer, negative inside it.
    fn distance_to_pointer(x: f32, y: f32) -> f32 {
        let mut nearest = f32::MAX;
        let mut inside = false;
        for (index, (x1, y1)) in POINTER.into_iter().enumerate() {
            let (x2, y2) = POINTER[(index + 1) % POINTER.len()];
            let (dx, dy) = (x2 - x1, y2 - y1);
            let along = (((x - x1) * dx + (y - y1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
            nearest = nearest.min((x - x1 - along * dx).hypot(y - y1 - along * dy));
            if (y1 > y) != (y2 > y) && x < dx * (y - y1) / dy + x1 {
                inside = !inside;
            }
        }
        if inside { -nearest } else { nearest }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn main() -> Result<(), Box<dyn Error>> {
    Err("GPUI has no headless renderer on this platform".into())
}

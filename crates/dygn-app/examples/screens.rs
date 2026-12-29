//! Draws every page without a screen, to look at: `cargo run -p dygn-app --example screens -- <dir>`.
//! A second argument only draws the pictures with that in their names.

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let directory = std::env::args().nth(1).ok_or("give a directory")?;
    let only = std::env::args().nth(2).unwrap_or_default();
    screens::draw(std::path::Path::new(&directory), &only)
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod screens {
    use std::cell::RefCell;
    use std::error::Error;
    use std::path::Path;
    use std::rc::Rc;
    use std::sync::Arc;
    use std::time::Duration;

    use dygn_app::{
        ExportReport, FetchYear, Find, List, MainWindow, NewProject, Page, ZonePart, init,
        toggle_theme,
    };
    use dygn_core::compliance::Level;
    use dygn_core::library;
    use dygn_core::model::{
        Activity, AirFrom, Battery, Boost, Boreholes, Category, ChillerRating, CoolingSource,
        EnergyCarrier, Exposure, Fill, FreeCooling, FreeCoolingSource, HeatSource, Humidifier,
        HumidifierHeat, Material, Measure, Measured, Obstacle, Overhang, Part, Price, Prices,
        Project, Shade, SideScreen, SolarCells, SolarCollector,
    };
    use dygn_core::solar::Orientation;
    use gpui_kit::assets::Assets;
    use gpui_kit::component::WindowExt as _;
    use gpui_kit::{
        Action, AnyWindowHandle, Bounds, Entity, HeadlessAppContext, WindowBounds, WindowOptions,
        px, size,
    };

    const HEIGHT: f32 = 1000.0;
    /// Shows the longest page whole.
    const TALL: f32 = 2600.0;

    struct Screen<'a> {
        cx: &'a mut HeadlessAppContext,
        directory: &'a Path,
        only: &'a str,
        handle: AnyWindowHandle,
        view: Entity<MainWindow>,
    }

    impl<'a> Screen<'a> {
        fn open(
            cx: &'a mut HeadlessAppContext,
            directory: &'a Path,
            only: &'a str,
            height: f32,
        ) -> Result<Self, Box<dyn Error>> {
            let bounds = Bounds {
                origin: Default::default(),
                size: size(px(1440.0), px(height)),
            };
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                focus: false,
                show: false,
                ..Default::default()
            };
            let opened = Rc::new(RefCell::new(None));
            let keep = opened.clone();
            cx.update(|cx| {
                gpui_kit::open_window(options, cx, move |window, cx| {
                    let view = MainWindow::new(window, cx);
                    *keep.borrow_mut() = Some((window.window_handle(), view.clone()));
                    view
                })
                .detach();
            });
            cx.run_until_parked();
            let (handle, view) = opened.borrow_mut().take().ok_or("the window didn't open")?;
            let mut screen = Self {
                cx,
                directory,
                only,
                handle,
                view,
            };
            screen.calculate();
            Ok(screen)
        }

        /// Past the pause before a calculation, which then runs to its end.
        fn calculate(&mut self) {
            self.cx.advance_clock(Duration::from_secs(1));
            self.cx.run_until_parked();
        }

        fn edit(&mut self, change: fn(&mut Project)) {
            let view = &self.view;
            self.cx.update(|cx| {
                let session = view.read(cx).session().clone();
                session.update(cx, |session, cx| session.edit_layout(change, cx));
            });
            self.calculate();
        }

        /// Chooses something in the menu, with a page behind it.
        fn dispatch(&mut self, page: Page, action: Box<dyn Action>) -> Result<(), Box<dyn Error>> {
            let view = &self.view;
            self.cx.update_window(self.handle, |_, window, cx| {
                view.update(cx, |view, cx| view.show(page, window, cx));
                window.draw(cx).clear(cx);
                window.dispatch_action(action, cx);
            })?;
            for _ in 0..3 {
                self.cx.run_until_parked();
                self.cx
                    .update_window(self.handle, |_, window, cx| window.draw(cx).clear(cx))?;
                self.cx.advance_clock(Duration::from_millis(400));
            }
            Ok(())
        }

        fn save(&mut self, name: &str) -> Result<(), Box<dyn Error>> {
            if !name.contains(self.only) {
                return Ok(());
            }
            let picture = self.cx.capture_screenshot(self.handle)?;
            picture.save(self.directory.join(format!("{name}.png")))?;
            Ok(())
        }

        fn draw(&mut self, name: &str, page: Page) -> Result<(), Box<dyn Error>> {
            if !name.contains(self.only) {
                return Ok(());
            }
            let view = &self.view;
            self.cx.update_window(self.handle, |_, window, cx| {
                view.update(cx, |view, cx| view.show(page, window, cx));
            })?;
            // Charts grow in when they first appear.
            for _ in 0..3 {
                self.calculate();
                self.cx
                    .update_window(self.handle, |_, window, cx| window.draw(cx).clear(cx))?;
            }
            self.save(name)
        }
    }

    pub fn draw(directory: &Path, only: &str) -> Result<(), Box<dyn Error>> {
        std::fs::create_dir_all(directory)?;
        let mut cx = HeadlessAppContext::with_platform(
            gpui_kit::platform::current_platform(true).text_system(),
            Arc::new(Assets),
            gpui_kit::platform::current_headless_renderer,
        );
        cx.update(init);
        everything(Screen::open(&mut cx, directory, only, TALL)?)?;
        example(Screen::open(&mut cx, directory, only, HEIGHT)?)
    }

    /// Every kind of input at once, in a building with two zones.
    fn everything(mut screen: Screen) -> Result<(), Box<dyn Error>> {
        screen.edit(use_everything);
        for (name, page) in [
            ("project", Page::Project),
            ("construction", Page::Item(List::Constructions, 1)),
            ("case", Page::Item(List::OperatingCases, 1)),
            ("unit", Page::Item(List::AirHandlingUnits, 1)),
            ("zone", Page::Item(List::Zones, 2)),
            ("zone-surfaces", Page::ZonePart(ZonePart::Surfaces, 2)),
            ("zone-windows", Page::ZonePart(ZonePart::Windows, 2)),
            ("zone-bridges", Page::ZonePart(ZonePart::ThermalBridges, 2)),
            ("zone-ventilation", Page::ZonePart(ZonePart::Ventilation, 2)),
            ("zone-operation", Page::ZonePart(ZonePart::Operation, 2)),
            ("shade", Page::Item(List::Shades, 1)),
            ("shade-list", Page::List(List::Shades)),
            ("detail", Page::Item(List::Details, 1)),
            ("detail-point", Page::Item(List::Details, 2)),
            ("detail-list", Page::List(List::Details)),
            ("plant", Page::Plant),
            ("balance", Page::Balance),
            ("losses", Page::Losses),
            ("flows", Page::Flows),
            ("hours", Page::Hours),
        ] {
            screen.draw(&format!("everything-{name}"), page)?;
        }
        Ok(())
    }

    /// The project that a new user meets, in both themes.
    fn example(mut screen: Screen) -> Result<(), Box<dyn Error>> {
        for theme in ["light", "dark"] {
            for (name, page) in [
                ("project", Page::Project),
                ("construction-list", Page::List(List::Constructions)),
                ("construction", Page::Item(List::Constructions, 1)),
                ("window-type", Page::Item(List::WindowTypes, 2)),
                ("case", Page::Item(List::OperatingCases, 1)),
                ("unit", Page::Item(List::AirHandlingUnits, 1)),
                ("zone", Page::Item(List::Zones, 1)),
                ("zone-surfaces", Page::ZonePart(ZonePart::Surfaces, 1)),
                ("zone-windows", Page::ZonePart(ZonePart::Windows, 1)),
                ("plant", Page::Plant),
                ("balance", Page::Balance),
                ("losses", Page::Losses),
                ("flows", Page::Flows),
                ("hours", Page::Hours),
                ("rules", Page::Rules),
            ] {
                screen.draw(&format!("{name}-{theme}"), page)?;
            }
            screen.cx.update(toggle_theme);
        }

        let dialogs: [(&str, Box<dyn Action>); 3] = [
            ("fetch-year", Box::new(FetchYear)),
            ("find", Box::new(Find)),
            ("new-project", Box::new(NewProject)),
        ];
        for (name, action) in dialogs {
            screen.dispatch(Page::Project, action)?;
            screen.save(name)?;
            screen.cx.update_window(screen.handle, |_, window, cx| {
                window.close_all_dialogs(cx);
            })?;
        }

        // What can't be judged or looks doubtful: an existing office without cooling.
        screen.edit(|project| {
            project.level = Some(Level::Existing);
            project.zones[0].category = Category::Office;
            project.zones[0].exhaust_air_l_s *= 2.0;
        });
        screen.draw("office", Page::Rules)?;

        // What a mistake looks like: the findings, an older result and a refused export.
        screen.edit(|project| project.window_types[0].u_w_m2k = 99.0);
        screen.dispatch(Page::Balance, Box::new(ExportReport))?;
        screen.save("mistake")
    }

    /// Turns on every installation and choice that a project can have.
    fn use_everything(project: &mut Project) {
        let case = &mut project.operating_cases[0];
        case.cool_to_c = Some(24.0);
        case.moisture_g_h_m2 = 2.0;
        case.activity = Some(Activity {
            activity_met: 1.2,
            lightest_clo: 0.5,
            warmest_clo: 1.0,
            air_speed_m_s: 0.1,
        });
        project.prices = Some(Prices {
            carriers: vec![Price {
                carrier: EnergyCarrier::Electricity,
                energy_kr_kwh: 1.45,
                power_kr_kw_month: 45.0,
                fixed_kr_year: 3200.0,
            }],
            sold_electricity_kr_kwh: 0.6,
        });
        let unit = &mut project.air_handling_units[0];
        unit.recirculated_share = 0.2;
        unit.moisture_recovery = 0.6;
        unit.heat_supply_to_c = Some(16.0);
        unit.cool_supply_to_c = Some(18.0);
        unit.coil_surface_c = Some(10.0);

        let zone = &mut project.zones[0];
        zone.boost = Some(Boost {
            largest_share: 2.0,
            from_c: 23.0,
            to_c: 26.0,
        });
        zone.cooler_surface_c = Some(14.0);
        zone.humidifier = Some(Humidifier {
            lowest_relative_humidity: 0.3,
            heat: HumidifierHeat::Electricity,
        });
        zone.max_heating_w = Some(0.0);
        let ground = |part: &&mut Part| matches!(part.exposure, Exposure::Ground { .. });
        let floor = zone.parts.iter_mut().find(ground);
        let floor = floor.map(|part| part.construction);
        for construction in &mut project.constructions {
            if Some(construction.id) == floor
                && let Some(layer) = construction.layers.last_mut()
            {
                layer.heated_w_m2 = Some(60.0);
            }
        }
        let mut other = project.zones[0].clone();
        other.id = 2;
        "Övervåning".clone_into(&mut other.name);
        let mut between = other.parts[0].clone();
        between.exposure = Exposure::Zone { id: 1 };
        "Mellanvägg".clone_into(&mut between.name);
        other.parts.push(between);
        other.air_from.push(AirFrom {
            zone: 1,
            flow_l_s: 20.0,
        });
        project.zones.push(other);
        project.zones[0].air_from.push(AirFrom {
            zone: 2,
            flow_l_s: 20.0,
        });

        let zone = &mut project.zones[1];
        let measure = |of, count, width_m, height_m| Measure {
            of,
            count,
            width_m,
            height_m,
        };
        zone.measures = vec![
            measure(Measured::Part(0), 1.0, 10.0, 5.2),
            measure(Measured::Window(0), 4.0, 1.4, 1.2),
            measure(Measured::Window(0), 2.0, 1.2, 2.1),
        ];
        zone.windows[0].sits_in = Some(0);
        zone.windows[0].shade = Some(1);
        project.shades.push(Shade {
            id: 1,
            name: "Balkong mot gården".to_owned(),
            opening_width_m: 1.4,
            opening_height_m: 1.2,
            overhang: Some(Overhang {
                depth_m: 1.5,
                distance_m: 0.3,
                past_sides_m: 0.8,
            }),
            left: Some(SideScreen {
                depth_m: 1.5,
                distance_m: 0.8,
            }),
            right: None,
            obstacles: vec![Obstacle {
                name: "Grannhus".to_owned(),
                from_deg: 135.0,
                to_deg: 225.0,
                height_deg: 25.0,
            }],
        });
        project.details.push(library::detail());
        let mut fastener = library::detail();
        fastener.id = 2;
        "Konsol genom fasaden".clone_into(&mut fastener.name);
        fastener.is_point = true;
        fastener.blocks.truncate(4);
        for block in &mut fastener.blocks {
            (block.height_m, block.depth_m) = (1.0, 1.0);
        }
        let mut steel = fastener.blocks[1].clone();
        steel.fill = Fill::Solid(Material {
            name: "Stål".to_owned(),
            conductivity_w_mk: 50.0,
            density_kg_m3: 7800.0,
            specific_heat_j_kgk: 450.0,
        });
        (steel.y_m, steel.height_m) = (0.49, 0.02);
        (steel.z_m, steel.depth_m) = (0.45, 0.1);
        fastener.blocks.push(steel);
        project.details.push(fastener);
        project.zones[1].thermal_bridges[0].detail = Some(1);

        let plant = &mut project.plant;
        let mut second = plant.heat_pumps[0].clone();
        second.source = HeatSource::OutdoorAir;
        second.rated_source_c = 7.0;
        second.makes_hot_water = false;
        let mut third = second.clone();
        third.source = HeatSource::ExhaustAir { coldest_c: 2.0 };
        third.rated_source_c = 20.0;
        plant.heat_pumps.extend([second, third]);
        plant.boreholes = Some(Boreholes {
            rows: 1,
            per_row: 2,
            spacing_m: 15.0,
            depth_m: 160.0,
            undisturbed_c: 8.0,
            conductivity_w_mk: 3.5,
            resistance_mk_w: 0.1,
            years_in_use: 10,
        });
        plant.cooling = Some(CoolingSource::Chiller {
            cop: 3.2,
            rated: Some(ChillerRating {
                outdoor_c: 35.0,
                water_c: 7.0,
            }),
        });
        plant.free_cooling = Some(FreeCooling {
            source: FreeCoolingSource::Boreholes,
            max_power_w: 4000.0,
            warmest_source_c: 14.0,
            cop: 25.0,
        });
        let roof = |azimuth_deg| Orientation {
            azimuth_deg,
            tilt_deg: 30.0,
        };
        plant.solar_collector = Some(SolarCollector {
            area_m2: 8.0,
            orientation: roof(180.0),
            zero_loss_efficiency: 0.78,
            loss_w_m2k: 3.8,
            tank_l: 500.0,
        });
        plant.solar_cells = [90.0, 270.0]
            .map(|azimuth_deg| SolarCells {
                peak_power_w: 4000.0,
                orientation: roof(azimuth_deg),
                performance_ratio: 0.85,
            })
            .into();
        plant.battery = Some(Battery {
            capacity_wh: 10_000.0,
            max_power_w: 5000.0,
            efficiency: 0.9,
        });
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    Err("GPUI has no headless renderer on this platform".into())
}

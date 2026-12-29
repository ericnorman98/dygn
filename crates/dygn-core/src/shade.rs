//! What stands between a window and the sun: a roof or balcony above it, screens beside it, and
//! what is around the building in different directions.

use crate::model::{Shade, SideScreen};
use crate::solar::Orientation;

/// Lines across the opening where the shadow of the overhang is measured. Its edge is straight
/// between them.
const LINES: u32 = 16;
/// The sky and the ground are summed over directions at most this far apart.
const STEP_DEG: usize = 3;

/// A direction as the opening sees it. Right is seen from outside, facing the opening.
#[derive(Clone, Copy)]
struct Ray {
    outwards: f64,
    up: f64,
    right: f64,
}

impl Ray {
    fn new(altitude_rad: f64, azimuth_rad: f64, surface: Orientation) -> Self {
        let tilt = surface.tilt_deg.to_radians();
        let turned = azimuth_rad - surface.azimuth_deg.to_radians();
        let ahead = altitude_rad.cos() * turned.cos();
        Self {
            outwards: altitude_rad.sin() * tilt.cos() + ahead * tilt.sin(),
            up: altitude_rad.sin() * tilt.sin() - ahead * tilt.cos(),
            // Someone who faces a south wall has east, a smaller azimuth, to the right.
            right: -altitude_rad.cos() * turned.sin(),
        }
    }
}

/// How high the obstacles reach in a direction, as an angle.
fn obstacles_reach_deg(shade: &Shade, azimuth_deg: f64) -> f64 {
    let there = shade.obstacles.iter().filter(|o| o.is_towards(azimuth_deg));
    there.map(|o| o.height_deg).fold(0.0, f64::max)
}

/// Share of the opening that is lit from a direction, past what sticks out around it.
fn past_shades(shade: &Shade, ray: Ray) -> f64 {
    if !shade.sticks_out() || ray.outwards <= 0.0 {
        return 1.0;
    }
    let (width_m, height_m) = (shade.opening_width_m, shade.opening_height_m);
    // How far something that sticks out one metre throws its shadow along the wall.
    let aside = ray.right / ray.outwards;
    let down = ray.up / ray.outwards;
    let from_side = |screen: Option<SideScreen>| {
        screen.map_or(0.0, |screen| {
            (screen.depth_m * aside.abs() - screen.distance_m).clamp(0.0, width_m)
        })
    };
    // Only the screen on the side where the light comes from is in the way.
    let (left_m, right_m) = if aside < 0.0 {
        (from_side(shade.left), width_m)
    } else {
        (0.0, width_m - from_side(shade.right))
    };
    let shaded_m2 = shade.overhang.map_or(0.0, |overhang| {
        // How far below the top of the opening its shadow reaches.
        let reach_m = (overhang.depth_m * down - overhang.distance_m).clamp(0.0, height_m);
        let step_m = reach_m / f64::from(LINES);
        let lines = (0..LINES).map(|line| {
            let below_m = overhang.distance_m + (f64::from(line) + 0.5) * step_m;
            // Up at the overhang the light is this much further to the right.
            let shift_m = below_m * aside / down;
            let from_m = (-overhang.past_sides_m - shift_m).max(left_m);
            let to_m = (width_m + overhang.past_sides_m - shift_m).min(right_m);
            (to_m - from_m).max(0.0) * step_m
        });
        // Without a shadow there is no light from above to divide by.
        if reach_m > 0.0 { lines.sum() } else { 0.0 }
    });
    ((right_m - left_m) * height_m - shaded_m2) / (width_m * height_m)
}

/// Light on a surface from an even sky or ground, from this height up to another and all round.
/// `lowest_deg` is where it begins above `from_deg` in a direction, and `share` is how much of it
/// comes through. The sides of what hides it are in `edges_deg`.
fn light(
    (from_deg, to_deg): (i32, i32),
    surface: Orientation,
    edges_deg: &[f64],
    lowest_deg: impl Fn(f64) -> f64,
    share: impl Fn(Ray) -> f64,
) -> f64 {
    let whole = (0..=360).step_by(STEP_DEG).map(|deg| deg as f64);
    let mut sides: Vec<f64> = whole.chain(edges_deg.iter().copied()).collect();
    sides.sort_by(f64::total_cmp);
    let mut sum = 0.0;
    for side in sides.windows(2) {
        let azimuth_deg = f64::midpoint(side[0], side[1]);
        let lowest_deg = lowest_deg(azimuth_deg);
        for bottom_deg in (from_deg..to_deg).step_by(STEP_DEG) {
            // What is hidden ends inside a step as well as between two.
            let top_deg = f64::from(bottom_deg) + STEP_DEG as f64;
            let bottom_deg = f64::from(bottom_deg).max(lowest_deg);
            if bottom_deg >= top_deg || side[0] >= side[1] {
                continue;
            }
            let altitude_rad = f64::midpoint(bottom_deg, top_deg).to_radians();
            let ray = Ray::new(altitude_rad, azimuth_deg.to_radians(), surface);
            let size = (side[1] - side[0]) * (top_deg - bottom_deg) * altitude_rad.cos();
            sum += size * ray.outwards.max(0.0) * share(ray);
        }
    }
    sum
}

/// What remains of some light. A flat roof gets none from the ground, so nothing of it is hidden.
fn remaining(through: f64, all: f64) -> f64 {
    if all > 0.0 { through / all } else { 1.0 }
}

/// What a surface has in front of it.
#[derive(Clone, Copy, Debug)]
pub struct Outlook<'a> {
    /// The height of what stands there in every direction, as an angle.
    horizon_deg: f64,
    /// What shades the surface, and how the surface stands.
    shade: Option<(&'a Shade, Orientation)>,
    /// Shares of the light from the sky and from the ground that reach the surface.
    pub sky_share: f64,
    pub ground_share: f64,
}

impl<'a> Outlook<'a> {
    pub const OPEN: Self = Self {
        horizon_deg: 0.0,
        shade: None,
        sky_share: 1.0,
        ground_share: 1.0,
    };

    /// The horizon takes its share of the sky as a long row of houses along a wall does. An obstacle
    /// all round is summed over the sky instead, and gives another share at the same height.
    pub fn new(surface: Orientation, horizon_deg: f64, shade: Option<&'a Shade>) -> Self {
        let sky_share = 1.0 - horizon_deg.max(0.0).to_radians().sin();
        let plain = Self {
            horizon_deg,
            sky_share,
            ..Self::OPEN
        };
        let Some(shade) = shade else {
            return plain;
        };
        let obstacles = shade.obstacles.iter();
        let edges_deg: Vec<f64> = obstacles.flat_map(|o| [o.from_deg, o.to_deg]).collect();
        let past = |ray| past_shades(shade, ray);
        // What the horizon hides already isn't hidden once more.
        let (sky, horizon) = ((0, 90), |_| horizon_deg);
        let highest = |azimuth_deg| obstacles_reach_deg(shade, azimuth_deg).max(horizon_deg);
        let sky_past = light(sky, surface, &edges_deg, highest, past);
        let sky_above = light(sky, surface, &edges_deg, horizon, |_| 1.0);
        let (ground, nothing) = ((-90, 0), |_| f64::NEG_INFINITY);
        let ground_past = light(ground, surface, &[], nothing, past);
        let whole_ground = light(ground, surface, &[], nothing, |_| 1.0);
        Self {
            shade: Some((shade, surface)),
            sky_share: sky_share * remaining(sky_past, sky_above),
            ground_share: remaining(ground_past, whole_ground),
            ..plain
        }
    }

    /// Share of the surface that the sun reaches.
    pub fn sunlit_share(&self, altitude_rad: f64, azimuth_rad: f64) -> f64 {
        let altitude_deg = altitude_rad.to_degrees();
        if altitude_deg <= self.horizon_deg {
            return 0.0;
        }
        self.shade.map_or(1.0, |(shade, surface)| {
            let azimuth_deg = azimuth_rad.to_degrees().rem_euclid(360.0);
            if altitude_deg <= obstacles_reach_deg(shade, azimuth_deg) {
                0.0
            } else {
                past_shades(shade, Ray::new(altitude_rad, azimuth_rad, surface))
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Obstacle, Overhang};

    const SOUTH: Orientation = Orientation {
        azimuth_deg: 180.0,
        tilt_deg: 90.0,
    };

    fn shade() -> Shade {
        Shade {
            opening_width_m: 1.0,
            opening_height_m: 2.0,
            ..Shade::default()
        }
    }

    fn overhang(depth_m: f64, distance_m: f64, past_sides_m: f64) -> Shade {
        Shade {
            overhang: Some(Overhang {
                depth_m,
                distance_m,
                past_sides_m,
            }),
            ..shade()
        }
    }

    fn screen(depth_m: f64, distance_m: f64) -> Option<SideScreen> {
        Some(SideScreen {
            depth_m,
            distance_m,
        })
    }

    /// The share that is lit on a south wall.
    fn lit(shade: &Shade, altitude_deg: f64, azimuth_deg: f64) -> f64 {
        let (altitude, azimuth) = (altitude_deg.to_radians(), azimuth_deg.to_radians());
        past_shades(shade, Ray::new(altitude, azimuth, SOUTH))
    }

    /// The share of the surface that the sun reaches, with all that is in front of it.
    fn sunlit(outlook: &Outlook, altitude_deg: f64, azimuth_deg: f64) -> f64 {
        outlook.sunlit_share(altitude_deg.to_radians(), azimuth_deg.to_radians())
    }

    fn obstacle(from_deg: f64, to_deg: f64, height_deg: f64) -> Obstacle {
        Obstacle {
            name: String::new(),
            from_deg,
            to_deg,
            height_deg,
        }
    }

    fn assert_close(value: f64, expected: f64) {
        assert!((value - expected).abs() < 1e-3, "{value}, not {expected}");
    }

    #[test]
    fn the_shadow_of_an_overhang_falls_as_far_as_the_sun_is_high() {
        // Straight ahead at 45° the shadow reaches as far down as the overhang sticks out.
        assert_close(lit(&overhang(1.0, 0.0, 0.0), 45.0, 180.0), 0.5);
        assert_close(lit(&overhang(1.0, 0.5, 0.0), 45.0, 180.0), 0.75);
        assert_close(lit(&overhang(1.0, 1.5, 0.0), 45.0, 180.0), 1.0);
        assert_close(lit(&overhang(3.0, 0.0, 0.0), 45.0, 180.0), 0.0);
        assert_close(lit(&overhang(1.0, 0.0, 0.0), 0.0, 180.0), 1.0);
    }

    #[test]
    fn a_narrow_overhang_lets_the_sun_in_from_the_side() {
        // The light moves as far to the side as out from the wall, and as far down: the shadow is
        // half of the uppermost square.
        let altitude_deg = 0.5_f64.sqrt().atan().to_degrees();
        assert_close(lit(&overhang(1.0, 0.0, 0.0), altitude_deg, 225.0), 0.75);
        assert_close(lit(&overhang(1.0, 0.0, 0.0), altitude_deg, 135.0), 0.75);
        assert_close(lit(&overhang(1.0, 0.0, 9.0), altitude_deg, 225.0), 0.5);
    }

    #[test]
    fn a_screen_shades_from_its_own_side_only() {
        // Seen from outside, west is to the left of a south window.
        let left = Shade {
            left: screen(0.4, 0.0),
            ..shade()
        };
        assert_close(lit(&left, 0.0, 225.0), 0.6);
        assert_close(lit(&left, 0.0, 135.0), 1.0);
        let right = Shade {
            right: screen(0.4, 0.1),
            ..shade()
        };
        assert_close(lit(&right, 0.0, 135.0), 0.7);
        assert_close(lit(&right, 0.0, 225.0), 1.0);
    }

    #[test]
    fn shadows_that_overlap_count_once() {
        let mut both = overhang(1.0, 0.0, 9.0);
        both.left = screen(0.4, 0.0);
        let altitude_deg = 0.5_f64.sqrt().atan().to_degrees();
        // Half of the height and 0.6 of the width remain.
        assert_close(lit(&both, altitude_deg, 225.0), 0.3);
    }

    /// The view from one of two long surfaces that meet at a right angle to the other.
    fn view_of(depth_m: f64, size_m: f64) -> f64 {
        let ratio = depth_m / size_m;
        f64::midpoint(1.0, ratio - ratio.hypot(1.0))
    }

    #[test]
    fn what_sticks_out_hides_its_known_share_of_the_sky_and_the_ground() {
        let close = |value: f64, expected: f64| (value - expected).abs() < 0.01;
        let roof = overhang(1.5, 0.0, 1e4);
        let outlook = Outlook::new(SOUTH, 0.0, Some(&roof));
        // The wall sees as much sky as ground, and the roof is in the way of the sky.
        let sky = 1.0 - view_of(1.5, 2.0) / 0.5;
        assert!(close(outlook.sky_share, sky), "{outlook:?} {sky}");
        assert_eq!(outlook.ground_share, 1.0);

        let wall = Shade {
            left: screen(0.8, 0.0),
            ..shade()
        };
        let outlook = Outlook::new(SOUTH, 0.0, Some(&wall));
        let rest = 1.0 - view_of(0.8, 1.0);
        assert!(close(outlook.sky_share, rest), "{outlook:?} {rest}");
        assert!(close(outlook.ground_share, rest), "{outlook:?} {rest}");
    }

    #[test]
    fn an_overhang_on_a_roof_window_is_measured_along_the_slope() {
        let steep = Orientation {
            tilt_deg: 45.0,
            ..SOUTH
        };
        let shade = overhang(1.0, 0.0, 9.0);
        let outlook = Outlook::new(steep, 0.0, Some(&shade));
        // Straight at the glass there is no shadow. 45° higher up it is as long as the overhang is
        // deep, and lower down the light comes from below the overhang.
        assert_close(sunlit(&outlook, 45.0, 180.0), 1.0);
        assert_close(sunlit(&outlook, 89.999, 180.0), 0.5);
        assert_close(sunlit(&outlook, 10.0, 180.0), 1.0);
    }

    #[test]
    fn an_obstacle_hides_the_sun_in_its_directions() {
        let mut west = shade();
        west.obstacles = vec![obstacle(225.0, 315.0, 30.0), obstacle(240.0, 250.0, 50.0)];
        let outlook = Outlook::new(SOUTH, 0.0, Some(&west));
        for (altitude_deg, azimuth_deg, share) in [
            (20.0, 260.0, 0.0),
            (31.0, 260.0, 1.0),
            (20.0, 224.0, 1.0),
            (20.0, 226.0, 0.0),
            // The higher of two counts.
            (40.0, 245.0, 0.0),
            (51.0, 245.0, 1.0),
        ] {
            let lit = sunlit(&outlook, altitude_deg, azimuth_deg);
            assert_eq!(lit, share, "{altitude_deg} {azimuth_deg}");
        }
        // The horizon is still there.
        let outlook = Outlook::new(SOUTH, 10.0, Some(&west));
        assert_eq!(sunlit(&outlook, 9.0, 180.0), 0.0);
        assert_eq!(sunlit(&outlook, 11.0, 180.0), 1.0);
        // And so is the overhang.
        west.overhang = overhang(1.0, 0.0, 9.0).overhang;
        let outlook = Outlook::new(SOUTH, 0.0, Some(&west));
        assert_close(sunlit(&outlook, 45.0, 180.0), 0.5);
    }

    #[test]
    fn an_obstacle_reaches_clockwise_and_past_north() {
        let past_north = obstacle(300.0, 60.0, 30.0);
        for (azimuth_deg, is_there) in [(299.0, false), (300.0, true), (0.0, true), (61.0, false)] {
            assert_eq!(
                past_north.is_towards(azimuth_deg),
                is_there,
                "{azimuth_deg}"
            );
        }
        assert!(obstacle(0.0, 360.0, 30.0).is_towards(359.9));
    }

    #[test]
    fn an_obstacle_hides_its_part_of_the_sky_however_low_or_narrow_it_is() {
        let sky_share = |from_deg: f64, to_deg: f64, height_deg: f64| {
            let mut shade = shade();
            shade.obstacles = vec![obstacle(from_deg, to_deg, height_deg)];
            let outlook = Outlook::new(SOUTH, 0.0, Some(&shade));
            assert_eq!(outlook.ground_share, 1.0);
            outlook.sky_share
        };
        // A wall gets cos² of the height times cos of the direction from each part of the sky.
        let known = |half_deg: f64, height_deg: f64| {
            let height_rad = height_deg.to_radians();
            let below = height_rad + (2.0 * height_rad).sin() / 2.0;
            1.0 - half_deg.to_radians().sin() * below / std::f64::consts::FRAC_PI_2
        };
        for height_deg in [0.5, 1.4, 2.0, 4.4, 4.5, 30.0, 88.7] {
            assert_close(sky_share(90.0, 270.0, height_deg), known(90.0, height_deg));
        }
        for half_deg in [0.1, 1.0, 10.0, 45.0] {
            let share = sky_share(180.0 - half_deg, 180.0 + half_deg, 60.0);
            assert_close(share, known(half_deg, 60.0));
        }
        // The horizon hides the same part of the sky, but only once.
        let horizon = Outlook::new(SOUTH, 60.0, None).sky_share;
        let mut lower = shade();
        lower.obstacles = vec![obstacle(90.0, 270.0, 50.0)];
        assert_eq!(Outlook::new(SOUTH, 60.0, Some(&lower)).sky_share, horizon);
    }

    #[test]
    fn a_shade_with_nothing_in_it_changes_nothing() {
        let empty = shade();
        for tilt_deg in [0.0, 35.0, 90.0, 180.0] {
            for horizon_deg in [0.0, 10.0, 88.9] {
                let surface = Orientation { tilt_deg, ..SOUTH };
                let with = Outlook::new(surface, horizon_deg, Some(&empty));
                let without = Outlook::new(surface, horizon_deg, None);
                assert_eq!(with.sky_share, without.sky_share);
                assert_eq!(with.ground_share, without.ground_share);
            }
        }
    }
}

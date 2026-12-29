//! What stands between a window and the sun: a roof or balcony above it, screens beside it, and
//! what is around the building in different directions.

use crate::model::{Shade, SideScreen};
use crate::solar::{Orientation, SunPosition};

/// Lines across the opening where the shadow of the overhang is measured. Its edge is straight
/// between them.
const LINES: u32 = 16;
/// The sky and the ground are summed over directions this far apart.
const STEP_DEG: usize = 3;
const MIDDLE_DEG: f64 = STEP_DEG as f64 / 2.0;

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

fn is_behind_obstacle(shade: &Shade, altitude_rad: f64, azimuth_rad: f64) -> bool {
    let azimuth_deg = azimuth_rad.to_degrees().rem_euclid(360.0);
    let mut obstacles = shade.obstacles.iter();
    obstacles.any(|o| o.is_towards(azimuth_deg) && altitude_rad.to_degrees() <= o.height_deg)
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

/// How much of the light that a surface gets from an even sky or ground remains, when only a share
/// of it comes through from each direction.
fn mean_share(
    lowest_deg: i32,
    surface: Orientation,
    share: impl Fn(f64, f64, Ray) -> f64,
    without: impl Fn(f64) -> bool,
) -> f64 {
    let (mut all, mut through) = (0.0, 0.0);
    for altitude in (lowest_deg..lowest_deg + 90).step_by(STEP_DEG) {
        let altitude_rad = (f64::from(altitude) + MIDDLE_DEG).to_radians();
        if without(altitude_rad) {
            continue;
        }
        for azimuth in (0..360).step_by(STEP_DEG) {
            let azimuth_rad = (f64::from(azimuth) + MIDDLE_DEG).to_radians();
            let ray = Ray::new(altitude_rad, azimuth_rad, surface);
            let light = altitude_rad.cos() * ray.outwards.max(0.0);
            all += light;
            through += light * share(altitude_rad, azimuth_rad, ray);
        }
    }
    // A flat roof sees no ground, so nothing of it is hidden.
    if all > 0.0 { through / all } else { 1.0 }
}

/// What a surface has in front of it.
#[derive(Clone, Copy, Debug)]
pub struct Outlook<'a> {
    /// The height of what stands there in every direction, as an angle.
    horizon_deg: f64,
    shade: Option<&'a Shade>,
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
        // What the horizon hides already isn't hidden once more.
        let below_horizon = |altitude_rad: f64| altitude_rad.to_degrees() <= horizon_deg;
        let of_sky = |altitude_rad, azimuth_rad, ray| {
            if is_behind_obstacle(shade, altitude_rad, azimuth_rad) {
                0.0
            } else {
                past_shades(shade, ray)
            }
        };
        let of_ground = |_, _, ray| past_shades(shade, ray);
        Self {
            shade: Some(shade),
            sky_share: sky_share * mean_share(0, surface, of_sky, below_horizon),
            ground_share: mean_share(-90, surface, of_ground, |_| false),
            ..plain
        }
    }

    /// Share of the surface that the sun reaches.
    pub fn sunlit_share(&self, sun: &SunPosition, surface: Orientation) -> f64 {
        if sun.altitude_rad.to_degrees() <= self.horizon_deg {
            return 0.0;
        }
        self.shade.map_or(1.0, |shade| {
            if is_behind_obstacle(shade, sun.altitude_rad, sun.azimuth_rad) {
                0.0
            } else {
                past_shades(shade, Ray::new(sun.altitude_rad, sun.azimuth_rad, surface))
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
            id: 1,
            name: String::new(),
            opening_width_m: 1.0,
            opening_height_m: 2.0,
            overhang: None,
            left: None,
            right: None,
            obstacles: Vec::new(),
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
    fn an_obstacle_hides_the_sun_and_the_sky_in_its_directions() {
        let obstacle = |from_deg, to_deg, height_deg| Obstacle {
            name: String::new(),
            from_deg,
            to_deg,
            height_deg,
        };
        let mut west = shade();
        west.obstacles = vec![obstacle(225.0, 315.0, 30.0), obstacle(240.0, 250.0, 50.0)];
        let hidden = |altitude: f64, azimuth: f64| {
            is_behind_obstacle(&west, altitude.to_radians(), azimuth.to_radians())
        };
        assert!(hidden(20.0, 270.0) && !hidden(31.0, 270.0));
        assert!(!hidden(20.0, 224.0) && !hidden(20.0, 316.0));
        assert!(hidden(40.0, 245.0), "the higher of two counts");

        let outlook = Outlook::new(SOUTH, 0.0, Some(&west));
        assert!((0.8..1.0).contains(&outlook.sky_share), "{outlook:?}");
        assert_eq!(outlook.ground_share, 1.0);
        // The horizon hides the same part of the sky, but only once.
        let horizon = Outlook::new(SOUTH, 60.0, None);
        let both = Outlook::new(SOUTH, 60.0, Some(&west));
        assert_eq!(both.sky_share, horizon.sky_share);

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
    fn a_shade_with_nothing_in_it_changes_nothing() {
        let empty = shade();
        for tilt_deg in [0.0, 35.0, 90.0, 180.0] {
            for horizon_deg in [0.0, 10.0, 89.0] {
                let surface = Orientation { tilt_deg, ..SOUTH };
                let with = Outlook::new(surface, horizon_deg, Some(&empty));
                let without = Outlook::new(surface, horizon_deg, None);
                assert_eq!(with.sky_share, without.sky_share);
                assert_eq!(with.ground_share, without.ground_share);
            }
        }
    }
}

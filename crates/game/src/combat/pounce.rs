//! Hunters that bound across gaps (foes.ron `leap`, the spirit jaguars): the
//! astral plane is islands with open air between them, and a walking foe's
//! way (`path`) stops at the edge. One that can leap looks along the straight
//! line to you; where the ground drops away under it and there is ground by
//! you, it springs across in one arc. Pure, no Bevy.

use bevy::math::Vec3;

/// No ground within this many blocks under the way counts as a gap (deeper
/// than `path` will drop).
pub const DROP: i32 = 3;
/// It won't leap at you from closer than this (it just runs in).
pub const MIN: f32 = 3.5;
/// Most it will leap up, blocks.
pub const RISE: f32 = 4.0;
/// It lands this far short of you, so it comes down facing you.
pub const SHORT: f32 = 1.4;
/// Seconds after landing before it leaps again.
pub const WAIT: f32 = 1.2;
/// Shortest and longest time in the air.
const FLIGHT: (f32, f32) = (0.45, 1.6);

/// Is there a gap on the straight way from `from` to `to` (feet)? Samples
/// every half block, leaving out a block at each end, for any ground within
/// `DROP` under the higher of the two heights.
pub fn gap_between(solid: impl Fn(i32, i32, i32) -> bool, from: Vec3, to: Vec3) -> bool {
    let d = Vec3::new(to.x - from.x, 0.0, to.z - from.z);
    let len = d.length();
    if len < 2.0 {
        return false;
    }
    let top = from.y.max(to.y).floor() as i32 - 1;
    let steps = (len / 0.5) as i32;
    (2..steps - 1).any(|i| {
        let p = from + d * (i as f32 * 0.5 / len);
        let (x, z) = (p.x.floor() as i32, p.z.floor() as i32);
        !(0..=DROP).any(|k| solid(x, top - k, z))
    })
}

/// Ground right under `at` (feet), within a block either way?
pub fn ground_at(solid: impl Fn(i32, i32, i32) -> bool, at: Vec3) -> bool {
    let (x, y, z) = (at.x.floor() as i32, (at.y + 0.01).floor() as i32, at.z.floor() as i32);
    (y - 2..=y).any(|y| solid(x, y, z) && !solid(x, y + 1, z) && !solid(x, y + 2, z))
}

/// Where to land on a leap at `you`: `SHORT` short of you along the way.
pub fn landing(from: Vec3, you: Vec3) -> Vec3 {
    let d = Vec3::new(you.x - from.x, 0.0, you.z - from.z);
    you - d.normalize_or_zero() * SHORT
}

/// The starting velocity of an arc from `from` that comes down at `to` under
/// `gravity`, crossing at about `speed` blocks/s.
pub fn bound(from: Vec3, to: Vec3, speed: f32, gravity: f32) -> Vec3 {
    let d = Vec3::new(to.x - from.x, 0.0, to.z - from.z);
    let h = to.y - from.y;
    // Long enough to top out above a higher landing and come down onto it.
    let least = FLIGHT.0.max(1.2 * (2.0 * h.max(0.0) / gravity).sqrt());
    let t = (d.length() / speed.max(0.1)).clamp(least, FLIGHT.1.max(least));
    Vec3::new(d.x / t, (h + 0.5 * gravity * t * t) / t, d.z / t)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two islands (x < 5 and x >= 15, ground top at y 0) with air between.
    fn islands(x: i32, y: i32, _z: i32) -> bool {
        y < 0 && !(5..15).contains(&x)
    }

    #[test]
    fn sees_the_gap_between_islands() {
        assert!(gap_between(islands, Vec3::new(2.5, 0.0, 0.5), Vec3::new(18.5, 0.0, 0.5)));
        // Along one island: no gap.
        assert!(!gap_between(islands, Vec3::new(15.5, 0.0, 0.5), Vec3::new(25.5, 0.0, 0.5)));
        // A step down of three is still ground.
        let step = |x: i32, y: i32, _z: i32| y < if x < 5 { 0 } else { -3 };
        assert!(!gap_between(step, Vec3::new(1.5, 0.0, 0.5), Vec3::new(9.5, -3.0, 0.5)));
    }

    #[test]
    fn finds_ground_to_land_on() {
        assert!(ground_at(islands, Vec3::new(17.5, 0.0, 0.5)));
        assert!(!ground_at(islands, Vec3::new(9.5, 0.0, 0.5)));
    }

    #[test]
    fn the_arc_comes_down_where_it_aims() {
        const G: f32 = 25.0;
        for (from, to) in [(Vec3::ZERO, Vec3::new(10.0, 0.0, 3.0)), (Vec3::ZERO, Vec3::new(4.0, 3.0, 0.0)), (Vec3::new(0.0, 2.0, 0.0), Vec3::new(-14.0, -1.0, 6.0))] {
            let mut v = bound(from, to, 9.0, G);
            let mut p = from;
            let dt = 1.0 / 600.0;
            // Fly until it comes back down through the target's height.
            for _ in 0..6000 {
                v.y -= G * dt;
                p += v * dt;
                if v.y < 0.0 && p.y <= to.y {
                    break;
                }
            }
            assert!((p - to).length() < 0.25, "{from} -> {to}: {p}");
        }
    }

    #[test]
    fn lands_short_of_you() {
        let at = landing(Vec3::ZERO, Vec3::new(10.0, 0.0, 0.0));
        assert!((at.x - (10.0 - SHORT)).abs() < 1e-4);
    }
}

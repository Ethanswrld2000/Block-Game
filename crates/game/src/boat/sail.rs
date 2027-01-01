//! Sailing on water: pure rules, no ECS. Shared by your boat and the ghost
//! ships. A vessel floats at the water's surface (its `pos.y` is the water
//! line), turns about its middle and moves one axis at a time, only where
//! every point of its footprint is still over water at about the same height.
//! The water line follows the surface, so a rising or falling level carries it.

use bevy::math::{Quat, Vec2, Vec3};
use serde::Deserialize;

/// How far (blocks) the surface under a point of the hull may differ from
/// the water line and still count as the same water.
pub const SAME_WATER: f32 = 0.6;

/// A boat's numbers, from `assets/data/machines.ron` (and the ghost ships').
#[derive(Debug, Clone, Copy, Deserialize, PartialEq)]
pub struct Spec {
    /// Blocks per second at full ahead.
    pub speed: f32,
    /// Degrees per second at full rudder.
    pub turn: f32,
    /// Seconds to come up to speed.
    pub ease: f32,
}

/// A hull's shape on the water: half its width (x) and length (z).
#[derive(Debug, Clone, Copy, Deserialize, PartialEq)]
pub struct Hull {
    pub half: Vec2,
}

/// Something afloat.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vessel {
    /// The middle of the hull at the water line.
    pub pos: Vec3,
    /// Which way the bow points (0 = -z, like the camera's yaw).
    pub yaw: f32,
    pub vel: Vec3,
    /// Radians per second.
    pub spin: f32,
}

/// The oars or the rudder: each -1..1.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Helm {
    /// + ahead (W), - astern (S).
    pub ahead: f32,
    /// + to port / left (A), - to starboard (D).
    pub turn: f32,
}

impl Vessel {
    pub fn new(pos: Vec3, yaw: f32) -> Self {
        Self { pos, yaw, vel: Vec3::ZERO, spin: 0.0 }
    }

    pub fn rotation(self) -> Quat {
        Quat::from_rotation_y(self.yaw)
    }

    pub fn forward(self) -> Vec3 {
        self.rotation() * Vec3::NEG_Z
    }

    /// A point in the vessel's frame, in the world.
    pub fn to_world(self, local: Vec3) -> Vec3 {
        self.pos + self.rotation() * local
    }

    /// A point in the world, in the vessel's frame.
    pub fn to_local(self, world: Vec3) -> Vec3 {
        self.rotation().inverse() * (world - self.pos)
    }
}

/// The points of a hull that must be over water: middle, bow, stern and four
/// corners (a little in from the ends, where a hull narrows).
pub fn footprint(hull: Hull) -> [Vec2; 7] {
    let (x, z) = (hull.half.x, hull.half.y);
    [
        Vec2::ZERO,
        Vec2::new(0.0, -z),
        Vec2::new(0.0, z),
        Vec2::new(-x, -z * 0.6),
        Vec2::new(x, -z * 0.6),
        Vec2::new(-x, z * 0.6),
        Vec2::new(x, z * 0.6),
    ]
}

/// Is a hull at `pos` turned to `yaw` over water everywhere, at about the
/// height of its water line? `surface(x, z, near)` is the top of the water in
/// that column near a height, if there is water there.
pub fn afloat(pos: Vec3, yaw: f32, hull: Hull, surface: &dyn Fn(i32, i32, f32) -> Option<f32>) -> bool {
    let rot = Quat::from_rotation_y(yaw);
    footprint(hull).iter().all(|p| {
        let w = pos + rot * Vec3::new(p.x, 0.0, p.y);
        surface(w.x.floor() as i32, w.z.floor() as i32, pos.y).is_some_and(|s| (s - pos.y).abs() <= SAME_WATER)
    })
}

/// One step on the water. Speed and turning ease towards what the helm asks;
/// the hull turns and moves only where it stays afloat (one axis at a time,
/// so it slides along a shore instead of stopping dead), and its water line
/// follows the surface under its middle. Returns false when there's no water
/// under it at all (stranded: it stays where it is).
pub fn step(v: &mut Vessel, h: Helm, spec: &Spec, hull: Hull, dt: f32, surface: &dyn Fn(i32, i32, f32) -> Option<f32>) -> bool {
    let Some(level) = surface(v.pos.x.floor() as i32, v.pos.z.floor() as i32, v.pos.y) else {
        v.vel = Vec3::ZERO;
        v.spin = 0.0;
        return false;
    };
    // Ride the surface as it rises and falls.
    v.pos.y += (level - v.pos.y) * (dt * 4.0).min(1.0);
    let k = (dt / spec.ease.max(0.05)).min(1.0);
    let want = v.forward() * (h.ahead.clamp(-1.0, 1.0) * spec.speed);
    v.vel += (want - v.vel) * k;
    v.vel.y = 0.0;
    v.spin += (h.turn.clamp(-1.0, 1.0) * spec.turn.to_radians() - v.spin) * k;

    // A hull already partly aground may move any way to work itself free.
    let stuck = !afloat(v.pos, v.yaw, hull, surface);
    let yaw = v.yaw + v.spin * dt;
    if stuck || afloat(v.pos, yaw, hull, surface) {
        v.yaw = yaw;
    } else {
        v.spin = 0.0;
    }
    for axis in [0, 2] {
        let mut p = v.pos;
        p[axis] += v.vel[axis] * dt;
        if stuck || afloat(p, v.yaw, hull, surface) {
            v.pos = p;
        } else {
            v.vel[axis] = 0.0;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPEC: Spec = Spec { speed: 6.0, turn: 50.0, ease: 0.8 };
    const HULL: Hull = Hull { half: Vec2::new(0.8, 2.0) };

    /// A lake at height 10.9 where x is within -20..20 and z within -40..40.
    fn lake(x: i32, z: i32, _near: f32) -> Option<f32> {
        ((-20..20).contains(&x) && (-40..40).contains(&z)).then_some(10.9)
    }

    fn sail(v: &mut Vessel, h: Helm, seconds: f32, surface: &dyn Fn(i32, i32, f32) -> Option<f32>) {
        for _ in 0..(seconds * 60.0) as usize {
            step(v, h, &SPEC, HULL, 1.0 / 60.0, surface);
        }
    }

    #[test]
    fn rowing_ahead_goes_the_way_the_bow_points_on_the_surface() {
        let mut v = Vessel::new(Vec3::new(0.5, 10.0, 0.5), 0.0);
        sail(&mut v, Helm { ahead: 1.0, turn: 0.0 }, 3.0, &lake);
        assert!(v.pos.z < -12.0, "{}", v.pos);
        assert!((v.pos.x - 0.5).abs() < 1e-3, "{}", v.pos);
        assert!((v.pos.y - 10.9).abs() < 0.05, "rides the surface: {}", v.pos);
    }

    #[test]
    fn it_stops_at_the_shore_and_never_leaves_the_water() {
        let mut v = Vessel::new(Vec3::new(0.5, 10.9, 0.5), 0.0);
        sail(&mut v, Helm { ahead: 1.0, turn: 0.0 }, 20.0, &lake);
        assert!(afloat(v.pos, v.yaw, HULL, &lake), "{}", v.pos);
        assert!(v.pos.z - HULL.half.y >= -40.5, "{}", v.pos);
        assert!(v.pos.z < -35.0, "rowed up to the shore: {}", v.pos);
        // Turning and rowing on keeps it in the lake too.
        sail(&mut v, Helm { ahead: 1.0, turn: 1.0 }, 20.0, &lake);
        assert!(afloat(v.pos, v.yaw, HULL, &lake), "{}", v.pos);
    }

    #[test]
    fn water_at_another_height_is_another_pond() {
        // A raised pond beside the lake: the boat won't climb into it.
        let ponds = |x: i32, z: i32, n: f32| if x >= 5 { Some(14.9) } else { lake(x, z, n) };
        let mut v = Vessel::new(Vec3::new(0.5, 10.9, 0.5), -std::f32::consts::FRAC_PI_2);
        sail(&mut v, Helm { ahead: 1.0, turn: 0.0 }, 5.0, &ponds);
        assert!(v.pos.x < 5.0, "{}", v.pos);
    }

    #[test]
    fn a_rising_level_lifts_it_and_no_water_strands_it() {
        let mut v = Vessel::new(Vec3::new(0.5, 10.9, 0.5), 0.0);
        let risen = |x: i32, z: i32, n: f32| lake(x, z, n).map(|s| s + 0.5);
        sail(&mut v, Helm::default(), 2.0, &risen);
        assert!((v.pos.y - 11.4).abs() < 0.05, "{}", v.pos);
        let dry = |_: i32, _: i32, _: f32| None;
        assert!(!step(&mut v, Helm { ahead: 1.0, turn: 0.0 }, &SPEC, HULL, 0.1, &dry));
        assert_eq!(v.vel, Vec3::ZERO);
    }
}

//! Things that crawl over every surface (pure, reusable): `path` finds a way
//! across floors, walls and ceilings, `legs` places each foot on the nearest
//! surface, and `Crawler` moves a body along a found way, turning it to the
//! surface under it and falling when it loses hold. Spiders use it
//! (`game::spider`); any other wall-walker can.

pub mod legs;
pub mod path;

use bevy::math::{IVec3, Quat, Vec3};

/// Blocks per second per second a crawler falls when it lets go.
pub const GRAVITY: f32 = 24.0;
/// Longest piece of a fall moved at once (so nothing is skipped).
const FALL_PIECE: f32 = 0.2;

/// A body that clings and climbs.
#[derive(Debug, Clone)]
pub struct Crawler {
    /// Centre of the body.
    pub pos: Vec3,
    pub vel: Vec3,
    /// Surface normal it stands on, eased, and its turn.
    pub up: Vec3,
    pub rot: Quat,
    /// The hold it's in, and the way ahead (first step first).
    pub cell: IVec3,
    pub way: Vec<IVec3>,
    /// Falling (let go or knocked off).
    pub falling: bool,
    /// How far the body's centre rides above the surface.
    pub ride: f32,
}

/// The middle of a cell.
pub fn centre(c: IVec3) -> Vec3 {
    c.as_vec3() + Vec3::splat(0.5)
}

pub fn cell_of(p: Vec3) -> IVec3 {
    IVec3::new(p.x.floor() as i32, p.y.floor() as i32, p.z.floor() as i32)
}

impl Crawler {
    pub fn new(pos: Vec3, ride: f32) -> Self {
        Self { pos, vel: Vec3::ZERO, up: Vec3::Y, rot: Quat::IDENTITY, cell: cell_of(pos), way: Vec::new(), falling: true, ride }
    }

    /// Where the body sits in hold `c`: pressed towards what it clings to.
    pub fn anchor(&self, solid: &impl Fn(i32, i32, i32) -> bool, c: IVec3) -> Vec3 {
        centre(c) - path::normal(solid, c) * (0.5 - self.ride)
    }

    /// Find a way to `goal` (snapped to the nearest hold within 2).
    pub fn seek(&mut self, solid: &impl Fn(i32, i32, i32) -> bool, goal: IVec3, radius: i32) {
        if self.falling {
            return;
        }
        let Some(goal) = path::nearest_hold(solid, goal, 2) else {
            self.way.clear();
            return;
        };
        self.way = path::find(solid, self.cell, goal, radius);
    }

    /// Go on along the way at `speed`, turning to the surface. Returns true if
    /// it landed this step.
    pub fn step(&mut self, solid: &impl Fn(i32, i32, i32) -> bool, speed: f32, dt: f32) -> bool {
        if self.falling {
            self.vel.y -= GRAVITY * dt;
            // Move in short pieces, so a fast fall or leap can't skip a block,
            // and test the body's leading edge as well as its middle.
            let motion = self.vel * dt;
            let pieces = (motion.length() / FALL_PIECE).ceil().max(1.0);
            let part = motion / pieces;
            for _ in 0..pieces as usize {
                let next = self.pos + part;
                let here = cell_of(self.pos);
                let c = cell_of(next);
                let lead = cell_of(next + part.normalize_or_zero() * self.ride);
                let grip = path::holds(solid, here);
                if solid(c.x, c.y, c.z) || (grip && solid(lead.x, lead.y, lead.z)) {
                    // Land on whatever it meets.
                    if grip {
                        self.cell = here;
                        self.falling = false;
                        self.vel = Vec3::ZERO;
                        self.way.clear();
                        return true;
                    }
                    // Only a corner in the way: stop going sideways (or up) and drop.
                    self.vel = Vec3::new(0.0, self.vel.y.min(0.0), 0.0);
                    return false;
                }
                self.pos = next;
            }
            self.up = self.up.lerp(Vec3::Y, (dt * 4.0).min(1.0)).normalize_or(Vec3::Y);
            self.rot = legs::facing(self.up, self.rot * Vec3::NEG_Z, Vec3::NEG_Z);
            return false;
        }
        if !path::holds(solid, self.cell) {
            self.let_go(Vec3::ZERO);
            return false;
        }
        // Drop steps that no longer hold (a block was broken or placed).
        if self.way.first().is_some_and(|n| !path::can_step(solid, self.cell, *n)) {
            self.way.clear();
        }
        let target = match self.way.first() {
            Some(n) => self.anchor(solid, *n),
            None => self.anchor(solid, self.cell),
        };
        let to = target - self.pos;
        let go = (speed * dt).min(to.length());
        let before = self.pos;
        self.pos += to.normalize_or_zero() * go;
        // Pushed into a block (by a packmate, or a block put down on it): back to its hold.
        let inside = cell_of(self.pos);
        if solid(inside.x, inside.y, inside.z) {
            self.pos = self.anchor(solid, self.cell);
        }
        if let Some(n) = self.way.first().copied()
            && to.length() < 0.2
        {
            self.cell = n;
            self.way.remove(0);
        }
        self.vel = (self.pos - before) / dt.max(1e-4);
        let n = path::normal(solid, self.cell);
        self.up = self.up.lerp(n, (dt * 10.0).min(1.0)).normalize_or(n);
        // Face the way it goes, or keep facing where it was.
        let ahead = match self.way.get(1).or(self.way.first()) {
            Some(c) => self.anchor(solid, *c) - self.pos,
            None => Vec3::ZERO,
        };
        let want = legs::facing(self.up, ahead, self.rot * Vec3::NEG_Z);
        self.rot = self.rot.slerp(want, (dt * 8.0).min(1.0)).normalize();
        false
    }

    /// Turn to look at `p` without moving (a body standing over its prey).
    pub fn face(&mut self, p: Vec3, dt: f32) {
        let want = legs::facing(self.up, p - self.pos, self.rot * Vec3::NEG_Z);
        self.rot = self.rot.slerp(want, (dt * 8.0).min(1.0)).normalize();
    }

    /// Let go and fall (thrown off by `push`).
    pub fn let_go(&mut self, push: Vec3) {
        self.falling = true;
        self.vel = push;
        self.way.clear();
    }

    /// Nudge the body by `by` unless that would put its middle in a block.
    pub fn nudge(&mut self, solid: &impl Fn(i32, i32, i32) -> bool, by: Vec3) {
        let c = cell_of(self.pos + by);
        if !solid(c.x, c.y, c.z) {
            self.pos += by;
        }
    }

    pub fn frame(&self) -> legs::Frame {
        legs::Frame { pos: self.pos, rot: self.rot }
    }
}

/// How far to shift a body at `frame` so none of `points` (in its own frame)
/// is inside a block: out along its up first (off the surface it's on), else
/// back or forward along its length; up to `max`. Zero when it's clear.
pub fn clearance(solid: &impl Fn(i32, i32, i32) -> bool, frame: legs::Frame, points: &[Vec3], max: f32) -> Vec3 {
    let clear = |off: Vec3| {
        points.iter().all(|p| {
            let c = cell_of(frame.at(*p) + off);
            !solid(c.x, c.y, c.z)
        })
    };
    if clear(Vec3::ZERO) {
        return Vec3::ZERO;
    }
    let up = frame.up();
    let fwd = frame.rot * Vec3::NEG_Z;
    let steps = (max / 0.04).ceil() as i32;
    for i in 1..=steps {
        let d = max * i as f32 / steps as f32;
        for dir in [up, -fwd, fwd] {
            if clear(dir * d) {
                return dir * d;
            }
        }
    }
    Vec3::ZERO
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn walks_up_a_wall_and_onto_its_top() {
        // A wall at x = 0, 3 high; floor below y 0.
        let solid = |x: i32, y: i32, _z: i32| y < 0 || (x == 0 && y < 3);
        let mut c = Crawler::new(Vec3::new(-2.5, 0.3, 0.5), 0.25);
        for _ in 0..60 {
            c.step(&solid, 4.0, 1.0 / 60.0);
        }
        assert!(!c.falling, "landed");
        c.seek(&solid, IVec3::new(0, 3, 0), 8);
        assert_eq!(c.way.last(), Some(&IVec3::new(0, 3, 0)));
        let mut climbed = false;
        for _ in 0..600 {
            c.step(&solid, 4.0, 1.0 / 60.0);
            climbed |= c.up.x < -0.7;
        }
        assert!(climbed, "stood on the wall's face on the way");
        assert_eq!(c.cell, IVec3::new(0, 3, 0));
        assert!(c.up.y > 0.9, "upright on top");
    }

    #[test]
    fn a_fast_fall_never_passes_through_a_floor() {
        // A one-block floor at y 0, nothing under it; dropped from high up, very fast.
        let solid = |_: i32, y: i32, _: i32| y == 0;
        let mut c = Crawler::new(Vec3::new(0.5, 30.5, 0.5), 0.29);
        c.vel = Vec3::new(0.0, -60.0, 0.0);
        for _ in 0..200 {
            c.step(&solid, 4.0, 1.0 / 20.0);
        }
        assert!(!c.falling, "landed");
        assert!(c.pos.y > 1.0, "on top of the floor, not through it: {}", c.pos);
    }

    #[test]
    fn a_sideways_throw_stops_at_a_wall() {
        // Floor below y 0, a wall at x 3.
        let solid = |x: i32, y: i32, _: i32| y < 0 || x == 3;
        let mut c = Crawler::new(Vec3::new(0.5, 1.5, 0.5), 0.29);
        c.let_go(Vec3::new(40.0, 2.0, 0.0));
        for _ in 0..100 {
            c.step(&solid, 4.0, 1.0 / 20.0);
            assert!(c.pos.x < 3.0, "never inside the wall: {}", c.pos);
        }
        assert!(!c.falling);
    }

    #[test]
    fn a_push_into_a_block_is_refused() {
        let solid = |x: i32, y: i32, _: i32| y < 0 || x == 1;
        let mut c = Crawler::new(Vec3::new(0.5, 0.25, 0.5), 0.25);
        c.nudge(&solid, Vec3::new(0.8, 0.0, 0.0));
        assert_eq!(c.pos.x, 0.5);
        c.nudge(&solid, Vec3::new(0.3, 0.0, 0.0));
        assert!((c.pos.x - 0.8).abs() < 1e-5);
    }

    #[test]
    fn clearance_lifts_a_body_out_of_the_floor() {
        let solid = |_: i32, y: i32, _: i32| y < 0;
        let frame = legs::Frame { pos: Vec3::new(0.5, 0.1, 0.5), rot: Quat::IDENTITY };
        let off = clearance(&solid, frame, &[Vec3::new(0.0, -0.2, 0.0)], 0.5);
        assert!(off.y >= 0.1 && off.x == 0.0 && off.z == 0.0, "{off}");
        let frame = legs::Frame { pos: Vec3::new(0.5, 0.5, 0.5), rot: Quat::IDENTITY };
        assert_eq!(clearance(&solid, frame, &[Vec3::new(0.0, -0.2, 0.0)], 0.5), Vec3::ZERO);
    }

    #[test]
    fn falls_when_its_hold_goes() {
        let mut c = Crawler::new(Vec3::new(0.5, 0.3, 0.5), 0.25);
        c.falling = false;
        c.cell = IVec3::ZERO;
        c.step(&|_, _, _| false, 4.0, 0.016);
        assert!(c.falling);
    }
}

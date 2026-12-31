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
            let next = self.pos + self.vel * dt;
            let c = cell_of(next);
            // Land on whatever it meets.
            if solid(c.x, c.y, c.z) {
                let here = cell_of(self.pos);
                if path::holds(solid, here) {
                    self.cell = here;
                    self.falling = false;
                    self.vel = Vec3::ZERO;
                    self.way.clear();
                    return true;
                }
                self.vel = Vec3::ZERO;
                return false;
            }
            self.pos = next;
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

    pub fn frame(&self) -> legs::Frame {
        legs::Frame { pos: self.pos, rot: self.rot }
    }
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
    fn falls_when_its_hold_goes() {
        let mut c = Crawler::new(Vec3::new(0.5, 0.3, 0.5), 0.25);
        c.falling = false;
        c.cell = IVec3::ZERO;
        c.step(&|_, _, _| false, 4.0, 0.016);
        assert!(c.falling);
    }
}

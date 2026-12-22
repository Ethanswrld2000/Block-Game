//! Ragdolls (pure): a fallen body topples about its feet, tumbles with
//! the blow that felled it, lands, and its joints flop loose on underdamped
//! springs that a hard landing kicks, until it lies still.

use bevy::math::{IVec3, Quat, Vec3};

use crate::creatures::brain::Rng;
use crate::npc::body::Limp;

/// Loose joints: legs (2), spread (2), knees (2), shoulders (2), arms out
/// (2), elbows (2), head pitch, head turn, chest.
pub const LIMBS: usize = 15;
const GRAVITY: f32 = 25.0;
/// How hard gravity pulls a leaning body the rest of the way over.
const TOPPLE: f32 = 16.0;
/// Lying flat.
pub const FLAT: f32 = std::f32::consts::FRAC_PI_2;
/// Joint springs: stiffness and damping (underdamped, so they flop).
const STIFF: f32 = 70.0;
const DAMP: f32 = 6.0;
/// Seconds lying still before it counts as settled.
const SETTLE: f32 = 0.8;
/// Settled anyway after this long (wedged against something).
pub const GIVE_UP: f32 = 4.0;

#[derive(Debug, Clone, Copy, Default)]
pub struct Flop {
    pub a: f32,
    pub v: f32,
    pub rest: f32,
}

impl Flop {
    fn step(&mut self, dt: f32) {
        let acc = STIFF * (self.rest - self.a) - DAMP * self.v;
        self.v += acc * dt;
        self.a += self.v * dt;
    }
}

/// A falling or fallen body.
#[derive(Debug, Clone)]
pub struct Fall {
    /// Where its feet are (the body turns about them).
    pub feet: Vec3,
    pub vel: Vec3,
    /// The flat way its head goes as it topples.
    pub dir: Vec3,
    /// The way it faced, standing.
    pub facing: f32,
    /// How far over it is (0 standing, `FLAT` lying), and how fast it's going.
    pub tip: f32,
    pub tip_v: f32,
    pub limbs: [Flop; LIMBS],
    /// Body length and half its depth (lying, it rests that far off the ground).
    pub height: f32,
    pub depth: f32,
    pub grounded: bool,
    /// Seconds since it fell, and lying still.
    pub age: f32,
    pub still: f32,
    rng: Rng,
}

impl Fall {
    /// A body felled while moving at `vel`, toppling towards `dir`.
    pub fn new(feet: Vec3, vel: Vec3, dir: Vec3, facing: f32, height: f32, depth: f32, seed: u64) -> Self {
        let mut rng = Rng(seed | 1);
        let dir = Vec3::new(dir.x, 0.0, dir.z).normalize_or(Vec3::Z);
        let mut f = Self {
            feet,
            vel: vel + Vec3::Y * 2.5,
            dir,
            facing,
            tip: 0.08,
            tip_v: 1.2 + 0.4 * Vec3::new(vel.x, 0.0, vel.z).length().min(6.0),
            limbs: [Flop::default(); LIMBS],
            height,
            depth,
            grounded: false,
            age: 0.0,
            still: 0.0,
            rng: Rng(0),
        };
        let mut r = |a: f32, b: f32| rng.range(a, b);
        let rests = [
            r(-0.15, 0.35),
            r(-0.15, 0.35),
            r(0.05, 0.3),
            r(0.05, 0.3),
            r(0.0, 0.9),
            r(0.0, 0.9),
            r(-2.6, 0.3),
            r(-2.6, 0.3),
            r(0.2, 1.3),
            r(0.2, 1.3),
            r(0.0, 1.2),
            r(0.0, 1.2),
            r(-0.35, 0.25),
            r(0.3, 0.9) * if r(0.0, 1.0) < 0.5 { -1.0 } else { 1.0 },
            r(-0.1, 0.15),
        ];
        for (l, rest) in f.limbs.iter_mut().zip(rests) {
            l.rest = rest;
        }
        f.rng = rng;
        f
    }

    /// The body's turn: toppled about its feet towards `dir`.
    pub fn rotation(&self) -> Quat {
        let axis = Vec3::Y.cross(self.dir).normalize_or(Vec3::X);
        Quat::from_axis_angle(axis, self.tip) * Quat::from_rotation_y(self.facing)
    }

    /// Where the root goes: the feet, lifted by the body's depth as it lies.
    pub fn root(&self) -> Vec3 {
        self.feet + Vec3::Y * self.depth * self.tip.sin().max(0.0)
    }

    /// Its middle.
    pub fn middle(&self) -> Vec3 {
        self.root() + self.rotation() * (Vec3::Y * self.height * 0.5)
    }

    /// Lying still long enough (or stuck long enough) to be taken.
    pub fn settled(&self) -> bool {
        self.still >= SETTLE || self.age >= GIVE_UP
    }

    /// The joints now.
    pub fn limp(&self) -> Limp {
        let a = |i: usize| self.limbs[i].a;
        Limp {
            leg: [a(0), a(1)],
            spread: [a(2), a(3)],
            knee: [a(4).max(0.0), a(5).max(0.0)],
            shoulder: [a(6), a(7)],
            arm_out: [a(8), a(9)],
            elbow: [a(10).max(0.0), a(11).max(0.0)],
            head_pitch: a(12),
            head_turn: a(13),
            torso: a(14),
        }
    }

    /// A jolt through every joint.
    fn jolt(&mut self, strength: f32) {
        for i in 0..LIMBS {
            let kick = self.rng.range(-1.0, 1.0) * strength;
            self.limbs[i].v += kick;
        }
    }

    /// One step: `solid` says which cells are solid.
    pub fn step(&mut self, dt: f32, solid: impl Fn(IVec3) -> bool) {
        if dt <= 0.0 {
            return;
        }
        self.age += dt;
        let cell = |p: Vec3| IVec3::new(p.x.floor() as i32, p.y.floor() as i32, p.z.floor() as i32);

        // The feet: thrown by the blow, then gravity, stopped by walls and the ground.
        self.vel.y -= GRAVITY * dt;
        let step = self.vel * dt;
        for axis in [0, 2] {
            let mut next = self.feet;
            next[axis] += step[axis];
            if solid(cell(next + Vec3::Y * 0.5)) {
                self.vel[axis] = 0.0;
            } else {
                self.feet = next;
            }
        }
        let was = self.grounded;
        let below = self.feet + Vec3::Y * (step.y - 0.001);
        if self.vel.y <= 0.0 && solid(cell(below)) {
            let speed = -self.vel.y;
            self.feet.y = below.y.floor() + 1.0;
            self.vel.y = 0.0;
            self.grounded = true;
            if !was && speed > 3.0 {
                self.jolt(speed * 0.6);
            }
        } else {
            self.feet.y += step.y;
            self.grounded = false;
        }
        if self.grounded {
            let keep = (-6.0 * dt).exp();
            self.vel.x *= keep;
            self.vel.z *= keep;
        }

        // Toppling: gravity pulls it over the more it leans; a wall or hill
        // in the way stops it leaning on.
        if self.tip < FLAT {
            self.tip_v += TOPPLE * self.tip.max(0.1).sin() * dt;
            let next = (self.tip + self.tip_v * dt).min(FLAT);
            let axis = Vec3::Y.cross(self.dir).normalize_or(Vec3::X);
            let head = self.root() + Quat::from_axis_angle(axis, next) * (Vec3::Y * self.height * 0.85);
            if solid(cell(head)) && next < FLAT {
                self.tip_v = 0.0;
            } else {
                self.tip = next;
            }
            if self.tip >= FLAT {
                // It hits the ground: a bounce if hard, and every joint jolts.
                let hit = self.tip_v;
                self.tip_v = if hit > 2.5 { -hit * 0.25 } else { 0.0 };
                self.jolt(hit * 1.8);
            }
        } else {
            self.tip_v = 0.0;
        }

        for l in &mut self.limbs {
            l.step(dt);
        }
        let moving = self.vel.length() > 0.2 || self.tip_v.abs() > 0.05 || self.limbs.iter().any(|l| l.v.abs() > 0.4);
        self.still = if self.grounded && !moving { self.still + dt } else { 0.0 };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn floor(c: IVec3) -> bool {
        c.y < 0
    }

    fn run(f: &mut Fall, secs: f32, solid: impl Fn(IVec3) -> bool + Copy) {
        let mut t = 0.0;
        while t < secs {
            f.step(1.0 / 60.0, solid);
            t += 1.0 / 60.0;
        }
    }

    #[test]
    fn a_felled_body_topples_flat_and_settles_on_the_ground() {
        let mut f = Fall::new(Vec3::new(0.5, 0.0, 0.5), Vec3::new(0.0, 0.0, 2.0), Vec3::Z, 0.0, 1.82, 0.15, 7);
        run(&mut f, 3.0, floor);
        assert!((f.tip - FLAT).abs() < 0.01, "lies flat: {}", f.tip);
        assert!(f.feet.y.abs() < 0.01, "on the ground: {}", f.feet.y);
        assert!(f.settled());
        // It went the way it was knocked, head first.
        assert!(f.middle().z > f.feet.z + 0.5);
        assert!(f.middle().y < 0.5);
    }

    #[test]
    fn joints_flop_then_come_to_rest_limp() {
        let mut f = Fall::new(Vec3::ZERO, Vec3::ZERO, Vec3::X, 0.0, 1.82, 0.15, 3);
        let mut peak = 0.0f32;
        let mut t = 0.0;
        while t < 4.0 {
            f.step(1.0 / 60.0, floor);
            peak = peak.max(f.limbs.iter().map(|l| (l.a - l.rest).abs()).fold(0.0, f32::max));
            t += 1.0 / 60.0;
        }
        assert!(peak > 0.3, "the landing throws the limbs about");
        for l in &f.limbs {
            assert!((l.a - l.rest).abs() < 0.05);
        }
    }

    #[test]
    fn a_wall_stops_it_falling_through() {
        // A wall two blocks along its fall: it leans on it instead.
        let wall = |c: IVec3| c.y < 0 || c.z == 1;
        let mut f = Fall::new(Vec3::new(0.5, 0.0, 0.5), Vec3::ZERO, Vec3::Z, 0.0, 1.82, 0.15, 9);
        run(&mut f, 2.0, wall);
        assert!(f.tip < FLAT - 0.2, "leans: {}", f.tip);
        let head = f.root() + f.rotation() * (Vec3::Y * f.height * 0.85);
        assert!(head.z < 1.0);
    }

    #[test]
    fn over_the_void_it_keeps_falling() {
        let mut f = Fall::new(Vec3::new(0.0, 10.0, 0.0), Vec3::ZERO, Vec3::Z, 0.0, 1.82, 0.15, 1);
        run(&mut f, 2.0, |_| false);
        assert!(f.feet.y < -20.0);
        assert!(!f.settled());
    }
}

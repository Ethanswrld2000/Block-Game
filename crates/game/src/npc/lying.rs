//! How a body lies asleep (pure): one of three positions, picked at random
//! each time it lies down. Used by `body::drive` for NPCs and your body in
//! the sleep cinematic.
//!
//! The body lies about its feet, head along +z of its facing. Each position
//! is a turn of the whole body (`turn`), how far it's lifted off the ground
//! (`lift`) and the limbs (`pose`).

use bevy::prelude::*;
use std::f32::consts::FRAC_PI_2;

use super::motion::Pose;

/// A sleeping position.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Lying {
    /// Face up, one hand on the chest.
    #[default]
    Back,
    /// On the left side, knees drawn up, arms in front.
    Side,
    /// Face down, head turned to one side, arms splayed up by the head.
    Stomach,
}

impl Lying {
    pub const ALL: [Lying; 3] = [Lying::Back, Lying::Side, Lying::Stomach];

    /// One of the three from any seed, evenly.
    pub fn pick(seed: u32) -> Lying {
        // Mix the bits so nearby seeds don't give the same position.
        let mut x = seed.wrapping_mul(0x9E37_79B9) ^ 0x85EB_CA6B;
        x ^= x >> 15;
        x = x.wrapping_mul(0x2C1B_3C6D);
        x ^= x >> 12;
        Self::ALL[(x % 3) as usize]
    }

    /// Roll about the body's own long axis before it's laid back.
    fn roll(self) -> f32 {
        match self {
            Lying::Back => 0.0,
            Lying::Side => FRAC_PI_2,
            Lying::Stomach => std::f32::consts::PI,
        }
    }

    /// The body's turn (after its facing) at `lie` 0 standing .. 1 down:
    /// laid back about the feet while rolling into the position.
    pub fn turn(self, lie: f32) -> Quat {
        Quat::from_rotation_x(lie * FRAC_PI_2) * Quat::from_rotation_y(lie * self.roll())
    }

    /// How far the body is held off the ground when down (its half depth, or
    /// half width on its side, plus the bedroll), blocks.
    pub fn lift(self) -> f32 {
        match self {
            Lying::Back => 0.26,
            Lying::Side => 0.36,
            Lying::Stomach => 0.24,
        }
    }

    /// The hips' offset in the body's frame that lifts it `lift` straight up
    /// in the world at `lie`.
    pub fn raise(self, lie: f32) -> Vec3 {
        self.turn(lie).inverse() * Vec3::Y * self.lift() * lie
    }

    /// Limbs while asleep at time `t` (slow breathing in the chest).
    pub fn pose(self, t: f32) -> Pose {
        let breath = 0.025 * (t * 1.3).sin();
        match self {
            Lying::Back => Pose {
                lean: breath,
                hip: [0.04, 0.08],
                knee: [0.06, 0.3],
                // Left arm by the side, right hand resting on the chest.
                shoulder: [0.08, 0.45],
                arm_out: [0.22, -0.2],
                elbow: [0.2, 1.5],
                shake: 0.3,
                ..Pose::default()
            },
            Lying::Side => Pose {
                // Curled a little: knees drawn up, the top one further.
                lean: 0.18 + breath,
                hip: [0.95, 1.3],
                knee: [1.35, 1.15],
                shoulder: [1.45, 1.05],
                arm_out: [0.0, -0.1],
                elbow: [1.2, 0.7],
                nod: -0.2,
                ..Pose::default()
            },
            Lying::Stomach => Pose {
                lean: breath * 0.6,
                knee: [0.08, 0.35],
                // Arms out and up beside the head, elbows bent.
                shoulder: [-0.12, -0.12],
                arm_out: [1.95, 1.7],
                elbow: [0.35, 0.5],
                shake: 1.3,
                ..Pose::default()
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: Vec3, b: Vec3) -> bool {
        (a - b).length() < 1e-4
    }

    #[test]
    fn picks_all_three() {
        let mut seen = [0; 3];
        for s in 0..300u32 {
            let i = Lying::ALL.iter().position(|l| *l == Lying::pick(s)).unwrap();
            seen[i] += 1;
        }
        assert!(seen.iter().all(|n| *n > 60), "{seen:?}");
    }

    #[test]
    fn each_lies_head_first_facing_its_way() {
        // The model faces -Z, up is +Y, its right is +X.
        let (front, up, right) = (Vec3::NEG_Z, Vec3::Y, Vec3::X);
        for l in Lying::ALL {
            assert!(near(l.turn(1.0) * up, Vec3::Z), "{l:?}: head along +z");
            assert!(near(l.turn(0.0) * front, front), "{l:?}: standing unchanged");
        }
        assert!(near(Lying::Back.turn(1.0) * front, Vec3::Y), "back: face up");
        assert!(near(Lying::Stomach.turn(1.0) * front, Vec3::NEG_Y), "stomach: face down");
        let side = Lying::Side.turn(1.0);
        assert!((side * front).y.abs() < 1e-4, "side: face level");
        assert!(near(side * right, Vec3::Y), "side: lies on its left, right side up");
    }

    #[test]
    fn raise_lifts_straight_up() {
        for l in Lying::ALL {
            for lie in [0.3, 1.0] {
                let world = l.turn(lie) * l.raise(lie);
                assert!(near(world, Vec3::Y * l.lift() * lie), "{l:?} at {lie}: {world}");
            }
        }
    }
}

//! Which way and how fast things move: `Velocity` on foes, creatures and NPCs
//! (a required component of `Foe`, `Creature` and `Npc`; add it to anything
//! else that should have one). Worked out each frame from how far the
//! entity's `Transform` moved, eased a little so one uneven frame doesn't
//! jerk it. The player's is `player::Player.vel`.

use bevy::prelude::*;

/// World velocity, blocks per second.
#[derive(Component, Debug, Default, Clone, Copy, PartialEq)]
#[require(Last)]
pub struct Velocity(pub Vec3);

/// Where it was last frame.
#[derive(Component, Debug, Default, Clone, Copy)]
struct Last(Option<Vec3>);

/// Faster than this in one frame is a jump in place (a teleport), not movement.
const TELEPORT: f32 = 200.0;
/// How quickly the eased velocity follows the frame's (per second).
const EASE: f32 = 25.0;

pub struct VelocityPlugin;

impl Plugin for VelocityPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PostUpdate, track.before(bevy::transform::TransformSystems::Propagate).run_if(crate::menu::in_game));
    }
}

fn track(time: Res<Time>, mut q: Query<(&Transform, &mut Velocity, &mut Last)>) {
    let dt = time.delta_secs();
    for (tf, mut vel, mut last) in &mut q {
        if dt > 0.0
            && let Some(was) = last.0
        {
            vel.0 = follow(vel.0, was, tf.translation, dt);
        }
        last.0 = Some(tf.translation);
    }
}

/// The eased velocity after moving from `was` to `now` in `dt` seconds.
pub fn follow(vel: Vec3, was: Vec3, now: Vec3, dt: f32) -> Vec3 {
    let raw = (now - was) / dt;
    if raw.length() > TELEPORT {
        return vel;
    }
    vel.lerp(raw, 1.0 - (-EASE * dt).exp())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settles_on_the_real_speed() {
        let mut v = Vec3::ZERO;
        let mut p = Vec3::ZERO;
        for _ in 0..60 {
            let next = p + Vec3::new(3.0, 0.0, -1.0) / 60.0;
            v = follow(v, p, next, 1.0 / 60.0);
            p = next;
        }
        assert!((v - Vec3::new(3.0, 0.0, -1.0)).length() < 0.01);
    }

    #[test]
    fn teleports_are_ignored() {
        let v = follow(Vec3::X, Vec3::ZERO, Vec3::new(500.0, 0.0, 0.0), 1.0 / 60.0);
        assert_eq!(v, Vec3::X);
    }
}

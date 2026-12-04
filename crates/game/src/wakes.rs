//! Ripples on water from the player: wading, swimming and splashing in drop
//! rings that spread out from where you were (`Wakes`, pure). A line of them
//! left behind a moving body adds up to a wake. The last `WAKES` drops go to
//! the water shader (`VoxelExtension::wakes`), which draws each as a spreading
//! ring (`wake_slope` in voxel.wesl).

use bevy::prelude::*;

use crate::blocks::{Blocks, VoxelMaterial};
use crate::player::{Player, PlayerSet};

/// Drops kept (and sent to the shader).
pub const WAKES: usize = 24;
/// Seconds a ring lasts before it has died away.
pub const LIFE: f32 = 3.5;
/// A new drop every this many blocks moved through the water.
const SPACING: f32 = 0.35;
/// A treading swimmer still stirs the water this often (seconds).
const IDLE_EVERY: f32 = 0.9;
/// Ripple strength at a walking pace (blocks per second); faster is stronger.
const PACE: f32 = 4.0;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Drop {
    /// Where it fell (x, z) and the feet's height then.
    pub at: Vec3,
    /// Seconds since it fell.
    pub age: f32,
    /// 0..1.5, how big the ring is.
    pub strength: f32,
}

#[derive(Resource, Debug, Clone, Default)]
pub struct Wakes {
    drops: Vec<Drop>,
    last: Option<Vec3>,
    idle: f32,
    was_in: bool,
}

impl Wakes {
    /// One frame: age the drops and maybe drop a new one where the player is.
    /// `vel` is the player's velocity; `in_water` whether the feet are in a water block.
    pub fn step(&mut self, dt: f32, pos: Vec3, vel: Vec3, in_water: bool) {
        for d in &mut self.drops {
            d.age += dt;
        }
        self.drops.retain(|d| d.age < LIFE);
        if !in_water {
            self.last = None;
            self.was_in = false;
            return;
        }
        let flat = Vec2::new(vel.x, vel.z).length();
        if !self.was_in {
            // Going in: a splash, bigger the harder you came down.
            self.push(Drop { at: pos, age: 0.0, strength: (0.6 + (-vel.y).max(0.0) * 0.12).min(1.5) });
            self.was_in = true;
            self.last = Some(pos);
            self.idle = 0.0;
            return;
        }
        let moved = self.last.map_or(f32::MAX, |l| Vec2::new(pos.x - l.x, pos.z - l.z).length());
        self.idle += dt;
        if moved >= SPACING {
            self.push(Drop { at: pos, age: 0.0, strength: (0.25 + 0.75 * flat / PACE).min(1.2) });
            self.last = Some(pos);
            self.idle = 0.0;
        } else if self.idle >= IDLE_EVERY {
            self.push(Drop { at: pos, age: 0.0, strength: 0.18 });
            self.idle = 0.0;
        }
    }

    fn push(&mut self, d: Drop) {
        if self.drops.len() < WAKES {
            self.drops.push(d);
        } else {
            // Full: the oldest goes.
            let oldest = self.drops.iter().enumerate().max_by(|a, b| a.1.age.total_cmp(&b.1.age)).map_or(0, |(i, _)| i);
            self.drops[oldest] = d;
        }
    }

    #[cfg(test)]
    pub fn drops(&self) -> &[Drop] {
        &self.drops
    }

    /// For the shader: two vectors per drop, (x, z, age, strength) and (feet y, 0, 0, 0).
    /// Unused slots have strength 0.
    pub fn pack(&self) -> [Vec4; WAKES * 2] {
        let mut out = [Vec4::ZERO; WAKES * 2];
        for (i, d) in self.drops.iter().enumerate() {
            out[i * 2] = Vec4::new(d.at.x, d.at.z, d.age, d.strength);
            out[i * 2 + 1] = Vec4::new(d.at.y, 0.0, 0.0, 0.0);
        }
        out
    }
}

pub struct WakesPlugin;

impl Plugin for WakesPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Wakes>().add_systems(crate::menu::GameUpdate, stir.after(PlayerSet));
    }
}

fn stir(time: Res<Time>, player: Res<Player>, blocks: Res<Blocks>, mut wakes: ResMut<Wakes>, mut materials: ResMut<Assets<VoxelMaterial>>) {
    let in_water = player.in_water || player.wading.water >= 1.0;
    let had = !wakes.drops.is_empty();
    wakes.step(time.delta_secs().min(0.25), player.pos, player.vel, in_water);
    // Only the water's material needs them; skip the upload once it's calm.
    if !had && wakes.drops.is_empty() {
        return;
    }
    let packed = wakes.pack();
    if let Some(mut m) = blocks.translucent_material.as_ref().and_then(|h| materials.get_mut(h)) {
        m.extension.wakes = packed;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn walking_through_water_leaves_a_trail() {
        let mut w = Wakes::default();
        let vel = Vec3::new(3.0, 0.0, 0.0);
        let mut pos = Vec3::ZERO;
        for _ in 0..60 {
            pos += vel / 60.0;
            w.step(1.0 / 60.0, pos, vel, true);
        }
        // Splash going in, then about one drop per SPACING moved.
        let n = w.drops().len();
        assert!((8..=11).contains(&n), "{n} drops");
        assert!(w.drops().iter().all(|d| d.age < 1.01));
    }

    #[test]
    fn rings_die_away_and_never_pile_up() {
        let mut w = Wakes::default();
        let vel = Vec3::new(8.0, 0.0, 0.0);
        let mut pos = Vec3::ZERO;
        for _ in 0..600 {
            pos += vel / 60.0;
            w.step(1.0 / 60.0, pos, vel, true);
            assert!(w.drops().len() <= WAKES);
        }
        for _ in 0..(LIFE * 60.0) as usize + 2 {
            w.step(1.0 / 60.0, pos, Vec3::ZERO, false);
        }
        assert!(w.drops().is_empty());
        assert_eq!(w.pack()[0].w, 0.0);
    }

    #[test]
    fn standing_still_barely_stirs() {
        let mut w = Wakes::default();
        w.step(0.1, Vec3::ZERO, Vec3::ZERO, true);
        for _ in 0..30 {
            w.step(0.1, Vec3::ZERO, Vec3::ZERO, true);
        }
        // The splash, then a small ring now and then.
        assert!(w.drops().iter().skip(1).all(|d| d.strength < 0.2));
        assert!(w.drops().len() <= 5);
    }
}

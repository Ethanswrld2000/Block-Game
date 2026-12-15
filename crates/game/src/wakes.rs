//! Ripples on water from the player and from creatures and critters: wading,
//! swimming and splashing in drop rings that spread out from where each was
//! (`Wakes` and `Stirrer`, pure). A line of them
//! left behind a moving body adds up to a wake. The last `WAKES` drops go to
//! the water shader (`VoxelExtension::wakes`), which draws each as a spreading
//! ring (`wake_slope` in voxel.wesl).

use std::collections::HashMap;

use bevy::prelude::*;
use voxel::BlockPos;

use crate::blocks::{Blocks, VoxelMaterial};
use crate::creatures::data::Kinds;
use crate::creatures::{Creature, CreatureSet};
use crate::player::{Player, PlayerSet};
use crate::world::World;

/// Drops kept (and sent to the shader).
pub const WAKES: usize = 32;
/// Seconds a ring lasts before it has died away.
pub const LIFE: f32 = 3.5;
/// A new drop every this many blocks moved through the water.
const SPACING: f32 = 0.35;
/// A treading swimmer still stirs the water this often (seconds).
const IDLE_EVERY: f32 = 0.9;
/// Ripple strength at a walking pace (blocks per second); faster is stronger.
const PACE: f32 = 4.0;
/// Creatures further than this from you leave no rings (too far to see them).
const CREATURE_RANGE: f32 = 48.0;
/// A body this wide (blocks) makes full-size rings, like yours; smaller ones make smaller rings.
const FULL_WIDTH: f32 = 0.6;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Drop {
    /// Where it fell (x, z) and the feet's height then.
    pub at: Vec3,
    /// Seconds since it fell.
    pub age: f32,
    /// 0..1.5, how big the ring is.
    pub strength: f32,
}

/// One body moving through the water: when it last left a drop.
#[derive(Debug, Clone, Copy, Default)]
pub struct Stirrer {
    last: Option<Vec3>,
    idle: f32,
    was_in: bool,
}

impl Stirrer {
    /// One frame of a body at `pos` moving at `vel`; `in_water` whether its feet are
    /// in a water block. `size` scales the rings (1 = the player). A new drop, if any.
    pub fn stir(&mut self, dt: f32, pos: Vec3, vel: Vec3, in_water: bool, size: f32) -> Option<Drop> {
        if !in_water {
            self.last = None;
            self.was_in = false;
            return None;
        }
        let flat = Vec2::new(vel.x, vel.z).length();
        if !self.was_in {
            // Going in: a splash, bigger the harder it came down.
            self.was_in = true;
            self.last = Some(pos);
            self.idle = 0.0;
            return Some(Drop { at: pos, age: 0.0, strength: (0.6 + (-vel.y).max(0.0) * 0.12).min(1.5) * size });
        }
        let moved = self.last.map_or(f32::MAX, |l| Vec2::new(pos.x - l.x, pos.z - l.z).length());
        self.idle += dt;
        if moved >= SPACING * size.max(0.5) {
            self.last = Some(pos);
            self.idle = 0.0;
            Some(Drop { at: pos, age: 0.0, strength: (0.25 + 0.75 * flat / PACE).min(1.2) * size })
        } else if self.idle >= IDLE_EVERY {
            self.idle = 0.0;
            Some(Drop { at: pos, age: 0.0, strength: 0.18 * size })
        } else {
            None
        }
    }
}

#[derive(Resource, Debug, Clone, Default)]
pub struct Wakes {
    drops: Vec<Drop>,
    player: Stirrer,
    /// One per creature in the water.
    creatures: HashMap<Entity, Stirrer>,
}

impl Wakes {
    /// One frame: age the drops and maybe drop a new one where the player is.
    /// `vel` is the player's velocity; `in_water` whether the feet are in a water block.
    pub fn step(&mut self, dt: f32, pos: Vec3, vel: Vec3, in_water: bool) {
        for d in &mut self.drops {
            d.age += dt;
        }
        self.drops.retain(|d| d.age < LIFE);
        if let Some(d) = self.player.stir(dt, pos, vel, in_water, 1.0) {
            self.push(d);
        }
    }

    /// One frame of a creature (after `step`); `size` from `size_of` its width.
    pub fn creature(&mut self, e: Entity, dt: f32, pos: Vec3, vel: Vec3, in_water: bool, size: f32) {
        if !in_water {
            self.creatures.remove(&e);
            return;
        }
        if let Some(d) = self.creatures.entry(e).or_default().stir(dt, pos, vel, true, size) {
            self.push(d);
        }
    }

    /// Forget creatures that are gone.
    fn keep_creatures(&mut self, alive: impl Fn(Entity) -> bool) {
        self.creatures.retain(|e, _| alive(*e));
    }

    /// Ring size for a body `width` blocks wide.
    pub fn size_of(width: f32) -> f32 {
        (width / FULL_WIDTH).clamp(0.3, 1.2)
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
        app.init_resource::<Wakes>().add_systems(crate::menu::GameUpdate, stir.after(PlayerSet).after(CreatureSet));
    }
}

#[allow(clippy::too_many_arguments)]
fn stir(
    time: Res<Time>,
    player: Res<Player>,
    world: Res<World>,
    blocks: Res<Blocks>,
    kinds: Option<Res<Kinds>>,
    creatures: Query<(Entity, &Transform, &Creature, &Visibility)>,
    mut wakes: ResMut<Wakes>,
    mut materials: ResMut<Assets<VoxelMaterial>>,
) {
    let dt = time.delta_secs().min(0.25);
    let in_water = player.in_water || player.wading.water >= 1.0;
    let had = !wakes.drops.is_empty();
    wakes.step(dt, player.pos, player.vel, in_water);
    // Creatures and critters near you with feet or body in a water block (a frog in
    // the shallows, a stag wading, a bird coming down on a pond).
    if let Some(kinds) = kinds {
        let water = blocks.registry.id("water");
        let wet = |p: Vec3| water.is_some() && world.block(BlockPos::from_world(p.to_array())) == water;
        for (e, tf, c, vis) in &creatures {
            let pos = tf.translation;
            let near = *vis != Visibility::Hidden && (pos - player.pos).length() < CREATURE_RANGE;
            let k = kinds.get(c.kind);
            let in_water = near && (wet(pos + Vec3::Y * 0.05) || wet(pos + Vec3::Y * (k.height * 0.4)));
            wakes.creature(e, dt, pos, c.vel, in_water, Wakes::size_of(k.half * 2.0));
        }
        wakes.keep_creatures(|e| creatures.contains(e));
    }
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
    fn creatures_stir_the_water_too_smaller_ones_less() {
        let mut w = Wakes::default();
        let (stag, frog) = (Entity::from_raw_u32(1).unwrap(), Entity::from_raw_u32(2).unwrap());
        let vel = Vec3::new(2.0, 0.0, 0.0);
        let mut pos = Vec3::ZERO;
        for _ in 0..30 {
            pos += vel / 60.0;
            w.step(1.0 / 60.0, Vec3::splat(100.0), Vec3::ZERO, false);
            w.creature(stag, 1.0 / 60.0, pos, vel, true, Wakes::size_of(0.8));
            w.creature(frog, 1.0 / 60.0, Vec3::Z * 5.0, Vec3::ZERO, true, Wakes::size_of(0.12));
        }
        let most = |z: f32| w.drops().iter().filter(|d| (d.at.z - z).abs() < 0.1).map(|d| d.strength).fold(0.0, f32::max);
        assert!(most(0.0) > 0.5, "the stag splashes in");
        assert!(most(5.0) > 0.0 && most(5.0) < 0.3, "the frog barely ripples");
        // Out of the water, or gone: forgotten.
        w.creature(stag, 0.1, pos, vel, false, 1.0);
        w.keep_creatures(|e| e == stag);
        assert!(w.creatures.is_empty());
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

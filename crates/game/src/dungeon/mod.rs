//! Dungeon entrances in the game. The story dungeons' gates stand in the world as
//! scenery (pure worldgen, `worldgen::dungeons`); nobody walks in. The way below is
//! Brindlespheimer's vision at his stones, which casts the spirit form (`spirit`)
//! and warps it down (`delve`). This plugin keeps a list of the gates near you.
//! Blocks of every gate are under the spirit ward (`WorldGen::warded`, checked in `interact`).

pub mod spirit;

use std::sync::Arc;

use bevy::prelude::*;
use worldgen::Dungeon;

use crate::player::Player;
use crate::world::Generator;

pub struct DungeonPlugin;

impl Plugin for DungeonPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Nearby>()
            .add_message::<LeftDungeon>()
            .add_systems(
                crate::menu::GameUpdate,
                refresh_nearby.after(crate::player::PlayerSet).before(crate::npc::NpcSet),
            )
            .add_plugins(spirit::SpiritPlugin);
    }
}

/// How far around you dungeons are looked up, blocks.
const LOOK: i32 = 400;

/// The spirit form ended: walked back out (`fell: false`) or fell below.
#[derive(Message, Debug, Clone)]
pub struct LeftDungeon {
    #[allow(dead_code)]
    pub dungeon: Arc<Dungeon>,
    pub fell: bool,
}

/// Dungeon entrances near you.
#[derive(Resource, Default)]
pub struct Nearby {
    pub list: Vec<Arc<Dungeon>>,
    tick: f32,
}

impl Nearby {
    /// The dungeon whose door is closest to a point.
    pub fn nearest(&self, at: Vec3) -> Option<Arc<Dungeon>> {
        self.list.iter().min_by(|a, b| gate_dist(a, at).total_cmp(&gate_dist(b, at))).cloned()
    }
}

/// Horizontal distance from the path in front of a dungeon's door.
pub fn gate_dist(d: &Dungeon, at: Vec3) -> f32 {
    Vec2::new(d.outside[0] - at.x, d.outside[2] - at.z).length()
}

fn refresh_nearby(time: Res<Time>, generator: Option<Res<Generator>>, player: Res<Player>, mut nearby: ResMut<Nearby>) {
    let Some(generator) = generator else { return };
    nearby.tick -= time.delta_secs();
    if nearby.tick > 0.0 {
        return;
    }
    nearby.tick = 1.0;
    // Down on a floor: keep the list (the entrance is where you come back to).
    if worldgen::in_pocket(player.pos.x as i32, player.pos.z as i32) {
        return;
    }
    let p = player.pos.floor().as_ivec3();
    nearby.list = generator.0.dungeons_in(p.x - LOOK, p.z - LOOK, p.x + LOOK, p.z + LOOK);
}

//! Things that fall out of the world are taken away: foes, creatures,
//! critters, bodies and dropped items once they're well below anything that
//! could hold them. Each place has its own limit (`lost_below`): the island
//! world's void floor, or just under the astral plane's islands, which float
//! high in the same map. People (story NPCs) are never taken; one that falls
//! out is set back down beside you, so no quest loses its speaker.

use bevy::prelude::*;

use crate::player::Player;

/// How far under the world's floor things go before they're taken.
pub const UNDER_FLOOR: f32 = 16.0;
/// How far under the astral start island (the same line that ends your visit
/// when you fall).
pub const UNDER_ASTRAL: f32 = 60.0;

/// The height below which anything at `(x, z)` is lost.
pub fn lost_below(x: f32, z: f32) -> f32 {
    if worldgen::in_astral(x.floor() as i32, z.floor() as i32) {
        worldgen::ASTRAL[1] as f32 - UNDER_ASTRAL
    } else {
        worldgen::WORLD_FLOOR as f32 - UNDER_FLOOR
    }
}

/// Is a thing at `p` lost?
pub fn is_lost(p: Vec3) -> bool {
    p.y < lost_below(p.x, p.z)
}

/// Takes away every `T` that has fallen out of the world. Each plugin adds
/// this for its own things.
pub fn cull<T: Component>(mut commands: Commands, q: Query<(Entity, &GlobalTransform), With<T>>) {
    for (e, tf) in &q {
        if is_lost(tf.translation()) {
            commands.entity(e).despawn();
        }
    }
}

/// A person who fell out is set back down beside you (once you're on your
/// feet yourself).
pub fn catch_people(player: Res<Player>, mut q: Query<(&mut Transform, &mut crate::npc::Npc)>) {
    if is_lost(player.pos) || !player.ready {
        return;
    }
    for (mut tf, mut npc) in &mut q {
        if is_lost(tf.translation) {
            tf.translation = player.pos + Vec3::new(1.2, 0.5, 0.0);
            npc.vel = Vec3::ZERO;
            npc.on_ground = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_place_has_its_own_floor() {
        let (ax, az) = (worldgen::ASTRAL[0] as f32, worldgen::ASTRAL[2] as f32);
        // Over the astral field, falling under its islands is lost...
        assert!(is_lost(Vec3::new(ax, worldgen::ASTRAL[1] as f32 - 80.0, az)));
        assert!(!is_lost(Vec3::new(ax, worldgen::ASTRAL[1] as f32, az)));
        // ...while the same height over the island world is just sky.
        assert!(!is_lost(Vec3::new(0.0, worldgen::ASTRAL[1] as f32 - 80.0, 0.0)));
        // The island world keeps things down to its void floor.
        assert!(!is_lost(Vec3::new(0.0, worldgen::WORLD_FLOOR as f32 + 1.0, 0.0)));
        assert!(is_lost(Vec3::new(0.0, worldgen::WORLD_FLOOR as f32 - 20.0, 0.0)));
    }
}

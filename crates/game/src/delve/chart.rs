//! The dungeon map: down a dungeon the map (M) shows the floor you're on, but
//! only what you've seen of it. The room you stand in is charted whole; halls,
//! stairs and pits as you pass within `REVEAL` blocks. It starts blank on each
//! new floor. `paint` (pure) draws it; `map` shows it.

use std::collections::HashSet;

use bevy::prelude::*;
use worldgen::Floor;

use super::{Below, DelveSet};
use crate::player::Player;

/// Blocks round you that get charted as you walk.
pub const REVEAL: i32 = 6;

pub struct ChartPlugin;

impl Plugin for ChartPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Chart>().add_systems(crate::menu::GameUpdate, reveal.after(DelveSet));
    }
}

/// What you've seen of the floor you're on: columns (x, z).
#[derive(Resource, Default)]
pub struct Chart {
    on: Option<(u32, u8)>,
    pub seen: HashSet<(i32, i32)>,
    /// Bumped whenever something new is charted (so the picture is drawn again).
    pub version: u32,
}

/// Columns charted from where you stand (pure): the whole room you're in, and
/// every open cell of the floor within `REVEAL` blocks at about your height.
pub fn seen_from(floor: &Floor, feet: [f32; 3]) -> Vec<(i32, i32)> {
    let mut out = Vec::new();
    if let Some(r) = floor.room_at(feet) {
        let b = floor.rooms[r].inner;
        for x in b.min[0]..=b.max[0] {
            for z in b.min[2]..=b.max[2] {
                out.push((x, z));
            }
        }
    }
    let [fx, fy, fz] = feet.map(|v| v.floor() as i32);
    for s in floor.spaces.iter().chain(&floor.pits) {
        if s.max[1] < fy - 3 || s.min[1] > fy + 3 || s.max[0] < fx - REVEAL || s.min[0] > fx + REVEAL || s.max[2] < fz - REVEAL || s.min[2] > fz + REVEAL {
            continue;
        }
        for x in s.min[0].max(fx - REVEAL)..=s.max[0].min(fx + REVEAL) {
            for z in s.min[2].max(fz - REVEAL)..=s.max[2].min(fz + REVEAL) {
                if (x - fx).pow(2) + (z - fz).pow(2) <= REVEAL * REVEAL {
                    out.push((x, z));
                }
            }
        }
    }
    out
}

fn reveal(below: Res<Below>, player: Res<Player>, mut chart: ResMut<Chart>, time: Res<Time>, mut wait: Local<f32>) {
    let here = below.run.map(|r| (r.number, r.floor));
    if chart.on != here {
        chart.on = here;
        chart.seen.clear();
        chart.version += 1;
    }
    *wait -= time.delta_secs();
    if *wait > 0.0 {
        return;
    }
    *wait = 0.2;
    let Some(floor) = below.floor.as_ref() else { return };
    let before = chart.seen.len();
    let new = seen_from(floor, player.pos.to_array());
    chart.seen.extend(new);
    if chart.seen.len() != before {
        chart.version += 1;
    }
}

/// The square the picture covers: its low corner (x, z) and side, one pixel a block.
pub fn frame(floor: &Floor) -> (IVec2, u32) {
    let b = floor.bounds;
    let side = (b.max[0] - b.min[0]).max(b.max[2] - b.min[2]) + 3;
    let mid = IVec2::new((b.min[0] + b.max[0]) / 2, (b.min[2] + b.max[2]) / 2);
    (mid - IVec2::splat(side / 2), side as u32)
}

/// Draw the charted floor (pure): RGBA rows from the low corner of `frame`,
/// north (low z) at the top. Floor you've seen is pale stone, pits darker,
/// walls round it dark; the rest stays empty.
pub fn paint(floor: &Floor, seen: &HashSet<(i32, i32)>) -> (Vec<u8>, IVec2, u32) {
    let (lo, side) = frame(floor);
    let n = side as usize;
    // 0 = rock, 1 = open floor, 2 = pit.
    let mut open = vec![0u8; n * n];
    let mut mark = |s: &worldgen::Aabb, v: u8| {
        for x in s.min[0]..=s.max[0] {
            for z in s.min[2]..=s.max[2] {
                let (i, j) = (x - lo.x, z - lo.y);
                if (0..side as i32).contains(&i) && (0..side as i32).contains(&j) {
                    let c = &mut open[j as usize * n + i as usize];
                    *c = (*c).max(v);
                }
            }
        }
    };
    for s in &floor.spaces {
        mark(s, 1);
    }
    for s in &floor.pits {
        mark(s, 2);
    }
    let seen_at = |i: i32, j: i32| seen.contains(&(lo.x + i, lo.y + j));
    let open_at = |i: i32, j: i32| (0..side as i32).contains(&i) && (0..side as i32).contains(&j) && open[j as usize * n + i as usize] > 0;
    let mut px = vec![0u8; n * n * 4];
    for j in 0..side as i32 {
        for i in 0..side as i32 {
            let k = j as usize * n + i as usize;
            let c: [u8; 4] = match open[k] {
                1 if seen_at(i, j) => [196, 182, 150, 255],
                2 if seen_at(i, j) => [70, 58, 48, 255],
                0 if (-1..=1).any(|dj| (-1..=1).any(|di| open_at(i + di, j + dj) && seen_at(i + di, j + dj))) => [52, 44, 38, 255],
                _ => [14, 16, 22, 255],
            };
            px[k * 4..k * 4 + 4].copy_from_slice(&c);
        }
    }
    (px, lo, side)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_map_shows_only_what_you_have_seen() {
        let tiles = voxel::TileSheet::from_ron(include_str!("../../../../assets/textures/blocks.ron")).unwrap();
        let reg = voxel::BlockRegistry::from_ron(include_str!("../../../../assets/data/blocks.ron"), &tiles).unwrap();
        let d = worldgen::Delves::load(include_str!("../../../../assets/data/dungeons.ron"), include_str!("../../../../assets/data/rooms.ron"), &reg).unwrap();
        let floor = worldgen::delve::floor(&d, &worldgen::FloorPlan { seed: 42, dungeon: 1, theme: 0, run: 1, floor: 1, floors: 2, chain: false, done: false });
        let (blank, lo, side) = paint(&floor, &HashSet::new());
        assert_eq!(blank.len(), (side * side * 4) as usize);
        assert!(blank.chunks(4).all(|p| p == [14, 16, 22, 255]), "nothing charted yet");
        let seen: HashSet<_> = seen_from(&floor, floor.entry).into_iter().collect();
        // The start room is charted whole, and a bit of the hall beyond it.
        let start = floor.rooms[0].inner;
        assert!(seen.contains(&(start.min[0], start.min[2])) && seen.contains(&(start.max[0], start.max[2])));
        let (pic, _, _) = paint(&floor, &seen);
        let at = |x: i32, z: i32| {
            let k = ((z - lo.y) as usize * side as usize + (x - lo.x) as usize) * 4;
            [pic[k], pic[k + 1], pic[k + 2]]
        };
        assert_eq!(at(start.min[0], start.min[2]), [196, 182, 150]);
        let boss = floor.rooms[floor.boss_room].inner;
        assert_eq!(at((boss.min[0] + boss.max[0]) / 2, (boss.min[2] + boss.max[2]) / 2), [14, 16, 22], "the boss room is still unknown");
    }
}

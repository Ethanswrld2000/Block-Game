//! Block collision by each block's real shape, shared by the player, NPCs,
//! foes, creatures and dropped items.
//!
//! A block stops movement with the boxes it is drawn with: furniture, doors,
//! chests and barrels with their model boxes (`chunk_mesh::model_boxes`, facing
//! from the walls beside them, like the mesher), notched logs and chipped stone
//! with what is left of them, dug-down soil (`dirt_layer_4`, ...) as high as its
//! level, any other solid block as a whole cube. Snow layers, puddles, plants,
//! torches and chains are walked through. Stations standing in the world
//! (benches, urns, pots) stop movement with their bounding box. Unloaded cells count as whole blocks
//! so nobody falls out of the world.
//!
//! The movement rules below are pure: they take a function that lists the
//! boxes in a cell (`World` gives one with [`world_boxes`]).

use bevy::math::Vec3;
use voxel::{BlockDef, BlockPos};

use crate::blocks::Blocks;
use crate::chunk_mesh::Walls;
use crate::world::World;

/// A box in world space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aabb {
    pub min: Vec3,
    pub max: Vec3,
}

impl Aabb {
    /// A body's box: feet at `pos` (middle of its base), `half` wide each way, `height` tall.
    pub fn body(pos: Vec3, half: f32, height: f32) -> Self {
        Self { min: pos - Vec3::new(half, 0.0, half), max: pos + Vec3::new(half, height, half) }
    }

    fn overlaps(&self, o: &Aabb) -> bool {
        (0..3).all(|i| self.min[i] < o.max[i] - EPS && self.max[i] > o.min[i] + EPS)
    }

    /// Overlap on the two axes other than `axis`.
    fn overlaps_across(&self, o: &Aabb, axis: usize) -> bool {
        (0..3).filter(|i| *i != axis).all(|i| self.min[i] < o.max[i] - EPS && self.max[i] > o.min[i] + EPS)
    }
}

/// Touching isn't overlapping: faces closer than this don't count.
const EPS: f32 = 1e-4;
/// How far a moved box stops short of what it ran into.
const GAP: f32 = 1e-3;

/// The boxes (within the cell, 0..1) a block stops movement with; none = you pass through.
/// `walls` = which sides have a wall beside them (doors and chairs face by them);
/// `local` = the cell's place in its chunk (chipped stone's pattern).
pub fn shape(def: &BlockDef, walls: Walls, local: [i32; 3]) -> Vec<([f32; 3], [f32; 3])> {
    use voxel::{Model, Shape};
    const WHOLE: ([f32; 3], [f32; 3]) = ([0.0; 3], [1.0; 3]);
    match (def.shape, def.model) {
        (Shape::Model, Some(Model::Chips { face, depth })) if def.solid => {
            crate::chunk_mesh::chip_boxes(face, depth, local, def.material == "ore").into_iter().map(|(lo, hi, _)| (lo, hi)).collect()
        }
        // An open door still has its panel standing against the hinge side.
        (Shape::Model, Some(m @ Model::DoorOpen)) => crate::chunk_mesh::model_boxes(m, walls),
        (Shape::Model, Some(m)) if def.solid => crate::chunk_mesh::model_boxes(m, walls),
        (Shape::Layer, _) => crate::player::stand_height(def).map(|h| ([0.0; 3], [1.0, h, 1.0])).into_iter().collect(),
        _ if def.solid => vec![WHOLE],
        _ => Vec::new(),
    }
}

/// Lists the world boxes in a cell into `out`, from the world: unloaded = a whole block.
pub fn world_boxes<'a>(world: &'a World, blocks: &'a Blocks) -> impl Fn(BlockPos, &mut Vec<Aabb>) + 'a {
    move |p, out| {
        let at = Vec3::new(p.x as f32, p.y as f32, p.z as f32);
        // Stations standing in this cell stop movement too.
        let cell = Aabb { min: at, max: at + Vec3::ONE };
        out.extend(world.station_boxes.iter().filter(|b| b.overlaps(&cell)));
        let Some(id) = world.block(p) else {
            out.push(Aabb { min: at, max: at + Vec3::ONE });
            return;
        };
        let reg = &blocks.registry;
        let def = reg.get(id);
        // Plain solid cubes (most of the world) skip the shape list.
        if def.solid && def.shape == voxel::Shape::Cube {
            out.push(Aabb { min: at, max: at + Vec3::ONE });
            return;
        }
        if !def.solid && !matches!(def.shape, voxel::Shape::Layer | voxel::Shape::Model) {
            return;
        }
        let wall = |dx: i32, dz: i32| world.block(BlockPos::new(p.x + dx, p.y, p.z + dz)).is_some_and(|n| !n.is_air() && reg.get(n).is_wall());
        let walls = Walls { east: wall(1, 0), west: wall(-1, 0), south: wall(0, 1), north: wall(0, -1) };
        let n = voxel::CHUNK_SIZE as i32;
        let local = [p.x.rem_euclid(n), p.y.rem_euclid(n), p.z.rem_euclid(n)];
        out.extend(shape(def, walls, local).into_iter().map(|(lo, hi)| Aabb { min: at + Vec3::from(lo), max: at + Vec3::from(hi) }));
    }
}

/// Every block box touching `area`.
fn boxes_in(cells: &impl Fn(BlockPos, &mut Vec<Aabb>), area: Aabb) -> Vec<Aabb> {
    let mut out = Vec::new();
    for b in crate::player::blocks_in(area.min, area.max) {
        cells(b, &mut out);
    }
    out
}

/// Does `b` overlap any block?
pub fn hits(cells: &impl Fn(BlockPos, &mut Vec<Aabb>), b: Aabb) -> bool {
    boxes_in(cells, b).iter().any(|o| o.overlaps(&b))
}

/// Does a body (feet at `pos`) overlap any block?
pub fn hits_body(cells: &impl Fn(BlockPos, &mut Vec<Aabb>), pos: Vec3, half: f32, height: f32) -> bool {
    hits(cells, Aabb::body(pos, half, height))
}

/// Move `b` by `amount` along `axis`, stopping just short of the first block
/// in the way. Returns how far it went; less than `amount` = blocked. A box
/// already inside a block doesn't move (as before: nothing shoves it out).
pub fn sweep(cells: &impl Fn(BlockPos, &mut Vec<Aabb>), b: Aabb, axis: usize, amount: f32) -> f32 {
    if amount == 0.0 {
        return 0.0;
    }
    let mut reach = b;
    if amount > 0.0 {
        reach.max[axis] += amount;
    } else {
        reach.min[axis] += amount;
    }
    let near = boxes_in(cells, reach);
    if near.iter().any(|o| o.overlaps(&b)) {
        return 0.0;
    }
    let mut go = amount;
    for o in near.iter().filter(|o| o.overlaps_across(&b, axis)) {
        if amount > 0.0 && o.min[axis] >= b.max[axis] - EPS {
            go = go.min((o.min[axis] - b.max[axis] - GAP).max(0.0));
        } else if amount < 0.0 && o.max[axis] <= b.min[axis] + EPS {
            go = go.max((o.max[axis] - b.min[axis] + GAP).min(0.0));
        }
    }
    go
}

/// Move a body (feet at `pos`) along `axis`, flush against what it runs into.
/// Returns true if it was blocked.
pub fn slide(cells: &impl Fn(BlockPos, &mut Vec<Aabb>), pos: &mut Vec3, half: f32, height: f32, axis: usize, amount: f32) -> bool {
    let went = sweep(cells, Aabb::body(*pos, half, height), axis, amount);
    pos[axis] += went;
    went != amount
}

/// A body at `pos` pressed against something low (no higher than `most`
/// above its feet): the feet height on top of it, if there's room there.
pub fn step_up(cells: &impl Fn(BlockPos, &mut Vec<Aabb>), pos: Vec3, half: f32, height: f32, most: f32) -> Option<f32> {
    let b = Aabb::body(pos, half, height);
    let top = boxes_in(cells, b).iter().filter(|o| o.overlaps(&b)).map(|o| o.max.y).fold(None, |m: Option<f32>, t| Some(m.map_or(t, |m| m.max(t))))?;
    let y = top + GAP;
    (y - pos.y <= most && !hits_body(cells, Vec3::new(pos.x, y, pos.z), half, height)).then_some(y)
}

/// Top of the highest block box overlapping `b`, if any (to lift something
/// that a block was put over out on top of it).
pub fn top_inside(cells: &impl Fn(BlockPos, &mut Vec<Aabb>), b: Aabb) -> Option<f32> {
    boxes_in(cells, b).iter().filter(|o| o.overlaps(&b)).map(|o| o.max.y).fold(None, |m: Option<f32>, t| Some(m.map_or(t, |m| m.max(t))))
}

/// Most a spawn is lifted to get it out of what it's inside.
pub const FIT_LIFT: f32 = 3.0;
/// How far round a spot a spawn looks for room when it can't be lifted clear.
const FIT_AROUND: i32 = 2;

/// A spot for a body (feet at `pos`) to appear at without being inside any
/// block by its real shape: lifted out on top of what it overlaps (a dug-down
/// layer, a chair, a notched log; at most `FIT_LIFT`), else the nearest column
/// round it with room (up to `FIT_AROUND` blocks off), then set down on the real
/// top of what is within a block under it. `None` = no room near (unloaded
/// cells count as whole blocks, so that includes ground not loaded yet).
pub fn fit(cells: &impl Fn(BlockPos, &mut Vec<Aabb>), pos: Vec3, half: f32, height: f32) -> Option<Vec3> {
    let lifted = |at: Vec3| {
        let mut at = at;
        while let Some(top) = top_inside(cells, Aabb::body(at, half, height)) {
            at.y = top + GAP;
            if at.y - pos.y > FIT_LIFT {
                return None;
            }
        }
        Some(at)
    };
    let mut around = vec![(0, 0)];
    for r in 1..=FIT_AROUND {
        for dx in -r..=r {
            for dz in -r..=r {
                if dx.abs().max(dz.abs()) == r {
                    around.push((dx, dz));
                }
            }
        }
    }
    around.sort_by_key(|(dx, dz)| dx * dx + dz * dz);
    let mut at = around.into_iter().find_map(|(dx, dz)| lifted(pos + Vec3::new(dx as f32, 0.0, dz as f32)))?;
    let down = sweep(cells, Aabb::body(at, half, height), 1, -1.0);
    if down > -1.0 {
        at.y += down;
    }
    Some(at)
}

/// [`fit`] against the world, keeping `pos` if there's no room near.
pub fn fit_in(world: &World, blocks: &Blocks, pos: Vec3, half: f32, height: f32) -> Vec3 {
    fit(&world_boxes(world, blocks), pos, half, height).unwrap_or(pos)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// A world of hand-placed cell boxes (cell-local), everything else air.
    fn world(cells: &[([i32; 3], ([f32; 3], [f32; 3]))]) -> impl Fn(BlockPos, &mut Vec<Aabb>) + use<> {
        let mut map: HashMap<[i32; 3], Vec<([f32; 3], [f32; 3])>> = HashMap::new();
        for (c, b) in cells {
            map.entry(*c).or_default().push(*b);
        }
        move |p: BlockPos, out: &mut Vec<Aabb>| {
            let at = Vec3::new(p.x as f32, p.y as f32, p.z as f32);
            for (lo, hi) in map.get(&[p.x, p.y, p.z]).into_iter().flatten() {
                out.push(Aabb { min: at + Vec3::from(*lo), max: at + Vec3::from(*hi) });
            }
        }
    }

    const WHOLE: ([f32; 3], [f32; 3]) = ([0.0; 3], [1.0; 3]);

    #[test]
    fn lands_on_a_partial_block_at_its_height() {
        // A half-high layer of dug soil on y 0.
        let w = world(&[([0, 0, 0], ([0.0; 3], [1.0, 0.5, 1.0]))]);
        let mut pos = Vec3::new(0.5, 3.0, 0.5);
        assert!(slide(&w, &mut pos, 0.3, 1.8, 1, -10.0));
        assert!((pos.y - 0.5).abs() < 0.01, "stands on the layer's top, not the cell's: {}", pos.y);
    }

    #[test]
    fn walks_under_a_table_top_but_not_through_its_legs() {
        let table = crate::chunk_mesh::model_boxes(voxel::Model::Table, Walls::default());
        let w = world(&table.iter().map(|b| ([1, 0, 0], *b)).collect::<Vec<_>>());
        // A small body (an item) slides in under the top between the legs.
        let mut pos = Vec3::new(0.5, 0.0, 0.5);
        assert!(!slide(&w, &mut pos, 0.1, 0.3, 0, 1.0), "nothing in the way under the top");
        // A tall body bumps the table top's edge.
        let mut tall = Vec3::new(0.5, 0.0, 0.5);
        assert!(slide(&w, &mut tall, 0.3, 1.8, 0, 1.0));
        assert!((tall.x + 0.3 - 1.0).abs() < 0.01);
    }

    #[test]
    fn stops_flush_against_a_door_panel() {
        let ew = Walls { east: true, west: true, ..Walls::default() };
        let door = crate::chunk_mesh::model_boxes(voxel::Model::Door, ew)[0];
        let w = world(&[([0, 0, 0], door)]);
        // Walking along z into the panel (thin in z, at the middle).
        let mut pos = Vec3::new(0.5, 0.0, -1.0);
        assert!(slide(&w, &mut pos, 0.3, 1.8, 2, 2.0));
        assert!((pos.z + 0.3 - door.0[2]).abs() < 0.01, "stops at the panel, not the cell edge: {}", pos.z);
    }

    #[test]
    fn steps_up_low_ledges_only() {
        let w = world(&[([1, 0, 0], ([0.0; 3], [1.0, 0.25, 1.0])), ([1, 0, 2], WHOLE)]);
        let low = Vec3::new(1.0, 0.0, 0.5);
        assert!((step_up(&w, low, 0.3, 1.8, 0.5).unwrap() - 0.25).abs() < 0.01);
        let high = Vec3::new(1.0, 0.0, 2.5);
        assert_eq!(step_up(&w, high, 0.3, 1.8, 0.5), None, "a whole block needs a jump");
    }

    #[test]
    fn a_fast_fall_cannot_pass_through() {
        let w = world(&[([0, 0, 0], WHOLE)]);
        let mut pos = Vec3::new(0.5, 20.0, 0.5);
        slide(&w, &mut pos, 0.14, 0.28, 1, -40.0);
        assert!((pos.y - 1.0).abs() < 0.01);
    }

    #[test]
    fn the_real_shapes_come_from_the_blocks() {
        let tiles = voxel::TileSheet::from_ron(include_str!("../../../assets/textures/blocks.ron")).unwrap();
        let reg = voxel::BlockRegistry::from_ron(include_str!("../../../assets/data/blocks.ron"), &tiles).unwrap();
        let get = |n: &str| reg.get(reg.expect(n));
        let s = |n: &str| shape(get(n), Walls::default(), [0; 3]);
        assert_eq!(s("stone"), vec![WHOLE]);
        assert!(s("water").is_empty() && s("tall_grass").is_empty() && s("torch").is_empty());
        assert_eq!(s("dirt_layer_4"), vec![([0.0; 3], [1.0, 0.5, 1.0])]);
        assert!(s("snow_layer_3").is_empty(), "snow is waded through");
        assert!(s("table").len() > 1 && s("chair").len() > 1, "furniture by its boxes");
        assert_eq!(s("wooden_door_open").len(), 1, "an open door's panel still stops you");
        assert!(s("iron_chain").is_empty());
    }

    #[test]
    fn a_spawn_inside_a_partial_block_is_lifted_onto_it() {
        // Feet inside a chair-height box and a half layer beside it.
        let w = world(&[([0, 0, 0], ([0.0; 3], [1.0, 0.5, 1.0]))]);
        let at = fit(&w, Vec3::new(0.5, 0.1, 0.5), 0.3, 1.8).unwrap();
        assert!((at.y - 0.5).abs() < 0.01, "on the layer's top: {}", at.y);
        assert!(!hits_body(&w, at, 0.3, 1.8));
    }

    #[test]
    fn a_spawn_over_a_partial_block_is_set_down_on_its_real_top() {
        // Picked as "the cell above ground" but the ground is a quarter layer.
        let w = world(&[([0, 0, 0], ([0.0; 3], [1.0, 0.25, 1.0]))]);
        let at = fit(&w, Vec3::new(0.5, 1.0, 0.5), 0.3, 1.8).unwrap();
        assert!((at.y - 0.25).abs() < 0.01, "{}", at.y);
    }

    #[test]
    fn a_spawn_in_a_wall_moves_to_open_ground_beside_it() {
        // A wall four high at x 0; open ground to the east.
        let mut cells: Vec<_> = (0..4).map(|y| ([0, y, 0], WHOLE)).collect();
        cells.extend((-1..=2).flat_map(|x| [([x, -1, 0], WHOLE), ([x, -1, 1], WHOLE), ([x, -1, -1], WHOLE)]));
        let w = world(&cells);
        let at = fit(&w, Vec3::new(0.5, 0.0, 0.5), 0.3, 1.8).unwrap();
        assert!(!hits_body(&w, at, 0.3, 1.8));
        assert!(at.y.abs() < 0.01 && (at.x - 0.5).abs() + (at.z - 0.5).abs() > 0.5, "beside the wall: {at}");
    }

    #[test]
    fn a_spawn_with_no_room_near_is_refused() {
        let cells: Vec<_> = (-3..=3).flat_map(|x| (-3..=3).flat_map(move |z| (-1..6).map(move |y| ([x, y, z], WHOLE)))).collect();
        let w = world(&cells);
        assert_eq!(fit(&w, Vec3::new(0.5, 0.0, 0.5), 0.3, 1.8), None);
    }

    #[test]
    fn a_clear_spot_stays_put() {
        let w = world(&[([0, -1, 0], WHOLE)]);
        assert_eq!(fit(&w, Vec3::new(0.5, 0.0, 0.5), 0.3, 1.8).map(|p| (p * 100.0).round()), Some(Vec3::new(50.0, 0.0, 50.0)));
    }
}

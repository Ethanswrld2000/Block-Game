//! Voxel ray traversal (Amanatides & Woo) for picking the block under the crosshair.

use crate::BlockPos;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RayHit {
    pub block: BlockPos,
    /// The empty block in front of the hit face: where a placed block goes.
    pub before: BlockPos,
}

/// A whole cell, as a box within it.
pub const FULL: [[f32; 3]; 2] = [[0.0; 3], [1.0; 3]];

/// Step through blocks from `origin` along `dir` up to `max_dist`, returning the
/// first block for which `is_solid` is true.
pub fn raycast(origin: [f32; 3], dir: [f32; 3], max_dist: f32, mut is_solid: impl FnMut(BlockPos) -> bool) -> Option<RayHit> {
    raycast_boxes(origin, dir, max_dist, |p| is_solid(p).then_some(FULL))
}

/// Like `raycast`, but each block gives the box (`lo`, `hi` within its cell,
/// 0..1) the ray has to pass through to hit it: a pebble, a twig or a low
/// layer is only hit where it is drawn. `before` is the cell beyond the face
/// the ray came in through.
pub fn raycast_boxes(origin: [f32; 3], dir: [f32; 3], max_dist: f32, mut shape: impl FnMut(BlockPos) -> Option<[[f32; 3]; 2]>) -> Option<RayHit> {
    let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
    if len == 0.0 {
        return None;
    }
    let d = [dir[0] / len, dir[1] / len, dir[2] / len];
    let mut cell = [origin[0].floor() as i32, origin[1].floor() as i32, origin[2].floor() as i32];
    let mut step = [0i32; 3];
    let mut t_max = [f32::INFINITY; 3];
    let mut t_delta = [f32::INFINITY; 3];
    for i in 0..3 {
        if d[i] > 0.0 {
            step[i] = 1;
            t_max[i] = (cell[i] as f32 + 1.0 - origin[i]) / d[i];
            t_delta[i] = 1.0 / d[i];
        } else if d[i] < 0.0 {
            step[i] = -1;
            t_max[i] = (origin[i] - cell[i] as f32) / -d[i];
            t_delta[i] = -1.0 / d[i];
        }
    }
    let mut prev = cell;
    let mut t = 0.0;
    while t <= max_dist {
        let pos = BlockPos::new(cell[0], cell[1], cell[2]);
        if let Some(b) = shape(pos) {
            if b == FULL {
                return Some(RayHit { block: pos, before: BlockPos::new(prev[0], prev[1], prev[2]) });
            }
            if let Some(normal) = enter_box(origin, d, max_dist, cell, b) {
                let before = match normal {
                    Some((i, s)) => {
                        let mut c = cell;
                        c[i] += s;
                        c
                    }
                    // Starting inside the box: the cell the ray came from.
                    None => prev,
                };
                return Some(RayHit { block: pos, before: BlockPos::new(before[0], before[1], before[2]) });
            }
        }
        prev = cell;
        let i = if t_max[0] < t_max[1] {
            if t_max[0] < t_max[2] { 0 } else { 2 }
        } else if t_max[1] < t_max[2] {
            1
        } else {
            2
        };
        cell[i] += step[i];
        t = t_max[i];
        t_max[i] += t_delta[i];
    }
    None
}

/// Where the ray (unit `d`) meets box `b` in `cell`: `Some(None)` if it starts
/// inside, `Some(Some((axis, sign)))` for the face it comes in through, `None` if
/// it misses or the box is further than `max_dist`.
fn enter_box(origin: [f32; 3], d: [f32; 3], max_dist: f32, cell: [i32; 3], b: [[f32; 3]; 2]) -> Option<Option<(usize, i32)>> {
    let (mut near, mut far) = (f32::NEG_INFINITY, f32::INFINITY);
    let mut face = None;
    for i in 0..3 {
        let lo = cell[i] as f32 + b[0][i];
        let hi = cell[i] as f32 + b[1][i];
        if d[i] == 0.0 {
            if origin[i] < lo || origin[i] > hi {
                return None;
            }
            continue;
        }
        let (t0, t1) = ((lo - origin[i]) / d[i], (hi - origin[i]) / d[i]);
        let (t0, t1) = if t0 < t1 { (t0, t1) } else { (t1, t0) };
        if t0 > near {
            near = t0;
            face = Some((i, if d[i] > 0.0 { -1 } else { 1 }));
        }
        far = far.min(t1);
    }
    if near > far || far < 0.0 || near > max_dist {
        return None;
    }
    Some(if near < 0.0 { None } else { face })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hits_floor_below() {
        let hit = raycast([0.5, 5.5, 0.5], [0.0, -1.0, 0.0], 10.0, |p| p.y <= 0).unwrap();
        assert_eq!(hit.block, BlockPos::new(0, 0, 0));
        assert_eq!(hit.before, BlockPos::new(0, 1, 0));
    }

    #[test]
    fn diagonal_hit_and_range_limit() {
        let wall = |p: BlockPos| p.x == 3;
        let hit = raycast([0.5, 0.5, 0.5], [1.0, 0.2, 0.1], 10.0, wall).unwrap();
        assert_eq!(hit.block.x, 3);
        assert_eq!(hit.before.x, 2);
        assert!(raycast([0.5, 0.5, 0.5], [1.0, 0.0, 0.0], 2.0, wall).is_none());
    }

    #[test]
    fn low_box_is_hit_on_its_top_and_missed_above_it() {
        let layer = |p: BlockPos| (p == BlockPos::new(2, 0, 0)).then_some([[0.0; 3], [1.0, 0.25, 1.0]]);
        // Level, through the empty upper part of the cell: missed.
        assert!(raycast_boxes([0.5, 0.5, 0.5], [1.0, 0.0, 0.0], 10.0, layer).is_none());
        // Down onto it: hit on the top, placing goes in the cell above.
        let hit = raycast_boxes([2.5, 3.0, 0.5], [0.0, -1.0, 0.0], 10.0, layer).unwrap();
        assert_eq!(hit.block, BlockPos::new(2, 0, 0));
        assert_eq!(hit.before, BlockPos::new(2, 1, 0));
        // Low from the side: hit on the side face.
        let hit = raycast_boxes([0.5, 0.1, 0.5], [1.0, 0.0, 0.0], 10.0, layer).unwrap();
        assert_eq!(hit.before, BlockPos::new(1, 0, 0));
    }

    #[test]
    fn small_box_only_where_it_is() {
        let pebble = |p: BlockPos| (p == BlockPos::new(0, 0, 3)).then_some([[0.4, 0.0, 0.4], [0.6, 0.1, 0.6]]);
        assert!(raycast_boxes([0.1, 0.05, 0.5], [0.0, 0.0, 1.0], 10.0, pebble).is_none());
        assert!(raycast_boxes([0.5, 0.05, 0.5], [0.0, 0.0, 1.0], 10.0, pebble).is_some());
    }
}

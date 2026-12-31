//! Finding a way over every surface: A* for things that cling (spiders and
//! anything else that walks on walls and ceilings). Pure: it only asks
//! `solid(x, y, z)` (unloaded = solid).
//!
//! A hold is an open cell with a solid block next to it, by a face or by an
//! edge (so the outside corner over the top of a wall is a hold too). Steps go
//! to the six cells round a hold, if that cell is a hold too and the two share
//! a block to cling to, so a climber goes up walls, over ledges and along
//! ceilings but never across open air.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};

use bevy::math::{IVec3, Vec3};

/// Cells looked at before giving up.
pub const BUDGET: usize = 2400;

pub const FACES: [IVec3; 6] = [IVec3::X, IVec3::NEG_X, IVec3::Y, IVec3::NEG_Y, IVec3::Z, IVec3::NEG_Z];

/// The twelve cells that touch a cell by an edge.
pub const EDGES: [IVec3; 12] = [
    IVec3::new(1, 1, 0),
    IVec3::new(1, -1, 0),
    IVec3::new(-1, 1, 0),
    IVec3::new(-1, -1, 0),
    IVec3::new(0, 1, 1),
    IVec3::new(0, 1, -1),
    IVec3::new(0, -1, 1),
    IVec3::new(0, -1, -1),
    IVec3::new(1, 0, 1),
    IVec3::new(1, 0, -1),
    IVec3::new(-1, 0, 1),
    IVec3::new(-1, 0, -1),
];

fn is_solid(solid: &impl Fn(i32, i32, i32) -> bool, c: IVec3) -> bool {
    solid(c.x, c.y, c.z)
}

/// The solid blocks a climber in `c` can cling to.
fn grips(solid: &impl Fn(i32, i32, i32) -> bool, c: IVec3) -> impl Iterator<Item = IVec3> + '_ {
    FACES.into_iter().chain(EDGES).map(move |d| c + d).filter(|n| is_solid(solid, *n))
}

/// Can a climber be in `c`: open, with something to cling to?
pub fn holds(solid: &impl Fn(i32, i32, i32) -> bool, c: IVec3) -> bool {
    !is_solid(solid, c) && grips(solid, c).next().is_some()
}

/// Does a block touch `c` by a face or an edge?
fn touches(c: IVec3, block: IVec3) -> bool {
    let d = (block - c).abs();
    d.max_element() == 1 && d.x + d.y + d.z <= 2
}

/// Can a climber go from hold `a` to the cell beside it, `b`, keeping hold of
/// something the whole way?
pub fn can_step(solid: &impl Fn(i32, i32, i32) -> bool, a: IVec3, b: IVec3) -> bool {
    holds(solid, b) && grips(solid, a).any(|g| touches(b, g))
}

/// Which way is "up" for a climber in `c`: away from the blocks it clings
/// to (face neighbours count most). A floor gives +Y, a ceiling -Y.
pub fn normal(solid: &impl Fn(i32, i32, i32) -> bool, c: IVec3) -> Vec3 {
    let away = |dirs: &[IVec3]| dirs.iter().filter(|d| is_solid(solid, c + **d)).fold(Vec3::ZERO, |n, d| n - d.as_vec3());
    let n = away(&FACES);
    if n.length_squared() > 0.01 {
        return n.normalize();
    }
    let e = away(&EDGES);
    if e.length_squared() > 0.01 {
        return e.normalize();
    }
    // Clinging all round evenly (a tight tunnel): stand on whatever is below.
    if is_solid(solid, c - IVec3::Y) { Vec3::Y } else { FACES.iter().find(|d| is_solid(solid, c + **d)).map_or(Vec3::Y, |d| -d.as_vec3()) }
}

/// The hold nearest `c` within `r` cells (by straight distance), if any.
pub fn nearest_hold(solid: &impl Fn(i32, i32, i32) -> bool, c: IVec3, r: i32) -> Option<IVec3> {
    let mut best: Option<(i32, IVec3)> = None;
    for x in -r..=r {
        for y in -r..=r {
            for z in -r..=r {
                let d = IVec3::new(x, y, z);
                let dd = d.length_squared();
                if best.is_some_and(|(b, _)| b <= dd) {
                    continue;
                }
                if holds(solid, c + d) {
                    best = Some((dd, c + d));
                }
            }
        }
    }
    best.map(|(_, c)| c)
}

/// Steps from `c`, and what each costs: the floor is easiest, walls a
/// little harder, hanging under a ceiling hardest, so a climber keeps to the
/// ground when that's no longer way round.
fn neighbours(solid: &impl Fn(i32, i32, i32) -> bool, c: IVec3) -> impl Iterator<Item = (IVec3, u32)> + '_ {
    FACES.into_iter().map(move |d| c + d).filter(move |n| can_step(solid, c, *n)).map(move |n| {
        let cost = if is_solid(solid, n - IVec3::Y) {
            10
        } else if is_solid(solid, n + IVec3::Y) && !FACES[..2].iter().chain(&FACES[4..]).any(|d| is_solid(solid, n + *d)) {
            14
        } else {
            12
        };
        (n, cost)
    })
}

fn guess(a: IVec3, b: IVec3) -> u32 {
    let d = (a - b).abs();
    ((d.x + d.y + d.z) * 10) as u32
}

/// The way from hold `start` to `goal`, first step first, `start` left out.
/// If the goal can't be reached within the budget (or within `radius` of the
/// start), the way to the hold closest to it. Empty when already there.
pub fn find(solid: impl Fn(i32, i32, i32) -> bool, start: IVec3, goal: IVec3, radius: i32) -> Vec<IVec3> {
    if start == goal {
        return Vec::new();
    }
    let mut open = BinaryHeap::new();
    let mut came: HashMap<IVec3, (IVec3, u32)> = HashMap::new();
    came.insert(start, (start, 0));
    open.push(Reverse((guess(start, goal), 0u32, [start.x, start.y, start.z])));
    let mut best = (guess(start, goal), start);
    let mut looked = 0;
    while let Some(Reverse((_, g, c))) = open.pop() {
        let c = IVec3::from_array(c);
        if c == goal {
            best = (0, c);
            break;
        }
        if came.get(&c).is_some_and(|(_, known)| *known < g) {
            continue;
        }
        looked += 1;
        if looked > BUDGET {
            break;
        }
        for (n, cost) in neighbours(&solid, c) {
            if (n - start).abs().max_element() > radius {
                continue;
            }
            let ng = g + cost;
            if came.get(&n).is_none_or(|(_, known)| ng < *known) {
                came.insert(n, (c, ng));
                let h = guess(n, goal);
                if h < best.0 {
                    best = (h, n);
                }
                open.push(Reverse((ng + h, ng, [n.x, n.y, n.z])));
            }
        }
    }
    let mut way = Vec::new();
    let mut c = best.1;
    while c != start {
        way.push(c);
        c = came[&c].0;
    }
    way.reverse();
    way
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    /// A floor at y = -1 plus these extra solid blocks.
    fn world(extra: &[(i32, i32, i32)]) -> impl Fn(i32, i32, i32) -> bool {
        let extra: HashSet<(i32, i32, i32)> = extra.iter().copied().collect();
        move |x, y, z| y < 0 || extra.contains(&(x, y, z))
    }

    fn connected(solid: &impl Fn(i32, i32, i32) -> bool, way: &[IVec3], start: IVec3) {
        let mut at = start;
        for c in way {
            assert_eq!((*c - at).abs().element_sum(), 1, "{at} -> {c} is not one step");
            assert!(can_step(solid, at, *c), "{at} -> {c} lets go");
            at = *c;
        }
    }

    #[test]
    fn floors_walls_and_ceilings_face_the_right_way() {
        let solid = world(&[(0, 1, 0), (0, 3, 1)]);
        assert_eq!(normal(&solid, IVec3::new(3, 0, 3)), Vec3::Y);
        assert_eq!(normal(&solid, IVec3::new(1, 1, 0)), Vec3::X);
        assert_eq!(normal(&solid, IVec3::new(0, 2, 1)), Vec3::NEG_Y);
        assert!(!holds(&solid, IVec3::new(5, 4, 5)), "open air is no hold");
        assert!(holds(&solid, IVec3::new(1, 2, 0)), "the edge over a block's top is a hold");
    }

    #[test]
    fn climbs_up_over_and_down_a_wall() {
        // A wall along z, 4 high, at x = 0: no way round inside the radius.
        let wall: Vec<(i32, i32, i32)> = (-6..=6).flat_map(|z| (0..4).map(move |y| (0, y, z))).collect();
        let solid = world(&wall);
        let (start, goal) = (IVec3::new(-2, 0, 0), IVec3::new(2, 0, 0));
        let way = find(&solid, start, goal, 5);
        assert_eq!(way.last(), Some(&goal));
        connected(&solid, &way, start);
        assert!(way.iter().any(|c| c.y >= 4), "goes over the top");
    }

    #[test]
    fn crosses_a_pit_by_the_ceiling() {
        // A bottomless pit at x 1..=3 under a ceiling at y 2, with a pillar each side holding the ceiling up.
        let solid = |x: i32, y: i32, z: i32| {
            let pillar = (x == 0 || x == 4) && z == 0 && (0..2).contains(&y);
            y == 2 || pillar || (y < 0 && !(1..=3).contains(&x))
        };
        let (start, goal) = (IVec3::new(-1, 0, 0), IVec3::new(5, 0, 0));
        let way = find(solid, start, goal, 8);
        assert_eq!(way.last(), Some(&goal));
        connected(&solid, &way, start);
        assert!(way.iter().any(|c| (1..=3).contains(&c.x) && c.y == 1), "hangs from the ceiling over the pit");
    }

    #[test]
    fn never_steps_across_open_air() {
        // Two ledges 2 apart over a void: no shared block to cling to.
        let solid = |x: i32, y: i32, _z: i32| y < 0 && !(1..=2).contains(&x) && y > -3;
        let a = IVec3::new(0, 0, 0);
        assert!(!can_step(&solid, IVec3::new(1, 0, 0), IVec3::new(2, 0, 0)));
        let way = find(solid, a, IVec3::new(3, 0, 0), 4);
        assert_ne!(way.last(), Some(&IVec3::new(3, 0, 0)));
    }

    #[test]
    fn nearest_hold_finds_the_floor() {
        let solid = world(&[]);
        assert_eq!(nearest_hold(&solid, IVec3::new(0, 2, 0), 3), Some(IVec3::new(0, 0, 0)));
        assert_eq!(nearest_hold(&solid, IVec3::new(0, 9, 0), 2), None);
    }
}

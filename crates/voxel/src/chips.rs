//! Chunks a pick knocks out of stone and ore (pure).
//!
//! A block is cut into `GRID`^3 sub-cubes. Each stage of mining knocks a few
//! more out of the face it was struck on, always ones open to the air, so the
//! hole grows ragged from that face. Ore blocks hold 1-3 ore sub-cubes: the
//! pick goes round them, and once one stands out on most sides it pops out
//! (`Chipped::popped`); any left when the block breaks pop out then.
//!
//! Patterns are fixed per block position (`seed`), so the mesher and the
//! game work out the same thing from the cell alone.

use crate::Face;

/// Sub-cubes per block edge (a quarter block, 8 tile pixels).
pub const GRID: usize = 4;

/// How many stone sub-cubes are gone at each stage (1..=`CHIP_STAGES`).
pub const CHIPPED: [usize; crate::CHIP_STAGES as usize] = [3, 6, 10, 14, 19, 25, 31];

/// An ore sub-cube pops out once this many of its six sides are open
/// (gone, or the outside of the block).
pub const POP_OPEN: usize = 4;

/// A sub-cube in block coordinates (x, y, z), each 0..GRID.
pub type Cell = [usize; 3];

/// The seed for the block at a world position (only its place in the chunk
/// counts, so the mesher can use local coordinates).
pub fn seed(pos: [i32; 3]) -> u32 {
    let [x, y, z] = pos.map(|v| v.rem_euclid(crate::CHUNK_SIZE_I32) as u32);
    let h = x.wrapping_mul(73_856_093) ^ y.wrapping_mul(19_349_663) ^ z.wrapping_mul(83_492_791);
    h.wrapping_mul(2_654_435_761) ^ (h >> 13)
}

fn hash(seed: u32, k: u32) -> u32 {
    let mut h = seed ^ k.wrapping_mul(0x9E37_79B9);
    h ^= h >> 16;
    h = h.wrapping_mul(0x85EB_CA6B);
    h ^= h >> 13;
    h = h.wrapping_mul(0xC2B2_AE35);
    h ^ (h >> 16)
}

fn index([x, y, z]: Cell) -> usize {
    (x * GRID + y) * GRID + z
}

fn cell(i: usize) -> Cell {
    [i / (GRID * GRID), (i / GRID) % GRID, i % GRID]
}

/// The 1-3 ore sub-cubes inside an ore block (never two the same).
pub fn ore_cells(seed: u32) -> Vec<Cell> {
    let count = 1 + (hash(seed, 1) % 3) as usize;
    let mut cells: Vec<Cell> = Vec::new();
    let mut k = 2;
    while cells.len() < count {
        // Mostly inside the block, so the pick has to dig them out.
        let pick = |k: u32| 1 + (hash(seed, k) % (GRID as u32 - 2)) as usize;
        let c = if hash(seed, k + 100) % 4 == 0 { cell((hash(seed, k) as usize) % (GRID * GRID * GRID)) } else { [pick(k), pick(k + 1), pick(k + 2)] };
        if !cells.contains(&c) {
            cells.push(c);
        }
        k += 3;
    }
    cells
}

/// What's gone from a block struck on `face`, `stage` stages in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chipped {
    /// Every sub-cube that's gone (stone knocked out, ore popped), by index.
    pub gone: Vec<bool>,
    /// The ore sub-cubes that have popped out, in the order they went.
    pub popped: Vec<Cell>,
    /// The ore sub-cubes still in the block.
    pub ore: Vec<Cell>,
}

impl Chipped {
    pub fn is_gone(&self, c: Cell) -> bool {
        self.gone[index(c)]
    }
}

/// Knock out stone `stage` stages in from `face` (0 = untouched), going round
/// `ore` and popping ore that stands out (pass no ore for plain stone).
pub fn chip(face: Face, stage: u8, seed: u32, ore: &[Cell]) -> Chipped {
    let n = GRID;
    let want = match stage {
        0 => 0,
        s => CHIPPED[(s.min(crate::CHIP_STAGES) - 1) as usize],
    };
    let axis = face.axis();
    // How deep a sub-cube is from the struck face (0 = on it).
    let depth = |c: Cell| if face.is_positive() { n - 1 - c[axis] } else { c[axis] };
    let (ua, va) = face.plane_axes();
    let mid = (n as f32 - 1.0) / 2.0;
    let cost = |c: Cell| {
        let jitter = (hash(seed, 1000 + index(c) as u32) % 1000) as f32 / 1000.0;
        depth(c) as f32 * 1.1 + (c[ua] as f32 - mid).hypot(c[va] as f32 - mid) * 0.55 + jitter * 0.9
    };
    let mut gone = vec![false; n * n * n];
    let neighbours = |c: Cell| {
        (0..3).flat_map(move |k| {
            [-1i32, 1].into_iter().map(move |s| {
                let x = c[k] as i32 + s;
                (0..n as i32).contains(&x).then(|| {
                    let mut q = c;
                    q[k] = x as usize;
                    q
                })
            })
        })
    };
    // Open on the struck face, or beside something gone.
    let open = |c: Cell, gone: &[bool]| depth(c) == 0 || neighbours(c).any(|q| q.is_some_and(|q| gone[index(q)]));
    let open_sides = |c: Cell, gone: &[bool]| neighbours(c).filter(|q| q.is_none_or(|q| gone[index(q)])).count();
    let mut popped = Vec::new();
    let mut knocked = 0;
    while knocked < want {
        let next = (0..n * n * n).map(cell).filter(|&c| !gone[index(c)] && !ore.contains(&c) && open(c, &gone)).min_by(|&a, &b| cost(a).total_cmp(&cost(b)));
        let Some(next) = next else { break };
        gone[index(next)] = true;
        knocked += 1;
        // Ore that now stands out on most sides pops (which can free more).
        loop {
            let Some(&o) = ore.iter().find(|&&o| !gone[index(o)] && open_sides(o, &gone) >= POP_OPEN) else { break };
            gone[index(o)] = true;
            popped.push(o);
        }
    }
    let left = ore.iter().copied().filter(|&o| !gone[index(o)]).collect();
    Chipped { gone, popped, ore: left }
}

/// The middle of a sub-cube, in the block (0..1 each way).
pub fn centre(c: Cell) -> [f32; 3] {
    c.map(|v| (v as f32 + 0.5) / GRID as f32)
}

/// What's left of the block as boxes in the cell (`lo`, `hi`, and whether
/// it's ore): rows of sub-cubes merged along z.
pub fn boxes(c: &Chipped, ore: &[Cell]) -> Vec<([f32; 3], [f32; 3], bool)> {
    let n = GRID;
    let step = 1.0 / n as f32;
    let mut out = Vec::new();
    for x in 0..n {
        for y in 0..n {
            let mut z = 0;
            while z < n {
                let at = [x, y, z];
                if c.is_gone(at) {
                    z += 1;
                    continue;
                }
                let is_ore = ore.contains(&at);
                let z0 = z;
                z += 1;
                // Ore stays its own box; stone runs on through stone.
                while !is_ore && z < n && !c.is_gone([x, y, z]) && !ore.contains(&[x, y, z]) {
                    z += 1;
                }
                out.push(([x as f32 * step, y as f32 * step, z0 as f32 * step], [(x + 1) as f32 * step, (y + 1) as f32 * step, z as f32 * step], is_ore));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn volume(b: &[([f32; 3], [f32; 3], bool)]) -> f32 {
        b.iter().map(|(lo, hi, _)| (0..3).map(|k| hi[k] - lo[k]).product::<f32>()).sum()
    }

    #[test]
    fn stone_chips_from_the_struck_face_and_grows() {
        for s in [0u32, 7, 12345, 0xDEAD_BEEF] {
            for face in Face::ALL {
                let mut last = 1.0 + 1e-4;
                for stage in 1..=crate::CHIP_STAGES {
                    let c = chip(face, stage, s, &[]);
                    let gone = c.gone.iter().filter(|&&g| g).count();
                    assert_eq!(gone, CHIPPED[stage as usize - 1]);
                    let v = volume(&boxes(&c, &[]));
                    assert!(v < last && v > 0.4, "{face:?} {stage}: {v}");
                    last = v;
                    // The back layer stays whole.
                    let axis = face.axis();
                    let back = if face.is_positive() { 0 } else { GRID - 1 };
                    assert!((0..GRID * GRID * GRID).map(cell).filter(|c| c[axis] == back).all(|q| !c.is_gone(q)));
                }
            }
        }
    }

    #[test]
    fn ore_pops_out_once_it_stands_out() {
        let mut popped_some = false;
        for s in 0..200u32 {
            let ore = ore_cells(s);
            assert!((1..=3).contains(&ore.len()));
            let mut before = 0;
            for stage in 0..=crate::CHIP_STAGES {
                let c = chip(Face::PosY, stage, s, &ore);
                // Popped and left add up, and popping only grows.
                assert_eq!(c.popped.len() + c.ore.len(), ore.len());
                assert!(c.popped.len() >= before);
                assert_eq!(&chip(Face::PosY, stage.saturating_sub(1), s, &ore).popped[..], &c.popped[..before.min(c.popped.len())]);
                before = c.popped.len();
                for &o in &c.ore {
                    assert!(!c.is_gone(o));
                }
            }
            popped_some |= before > 0;
        }
        assert!(popped_some, "some ore gets dug out before the block breaks");
        assert_eq!(ore_cells(seed([3, 4, 5])), ore_cells(seed([35, -28, 5])), "same place in the chunk, same ore");
    }
}

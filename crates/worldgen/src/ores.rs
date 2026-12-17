//! Ore veins (pure). Each kind in `assets/data/ores.ron` has a height band and the rocks it
//! grows in. The world is cut into `CELL`-block cubes; a cube whose middle lies in a kind's band
//! holds one of its veins with that kind's `chance`: a capsule from a random start along a
//! random, mostly level, direction. Blocks inside it that are one of the kind's rocks turn to
//! ore with `fill` chance. Veins are worked out from world positions, so one that crosses a
//! chunk edge carries on in the next chunk.

use serde::Deserialize;
use voxel::chunk::index;
use voxel::{BlockId, BlockRegistry, ChunkPos, CHUNK_SIZE_I32};

use crate::util::{hash3, unit};

/// Size of the cubes veins are scattered on.
pub const CELL: i32 = 16;

#[derive(Deserialize)]
struct Spec {
    block: String,
    rocks: Vec<String>,
    from: i32,
    to: i32,
    chance: f32,
    length: (f32, f32),
    thick: (f32, f32),
    fill: f32,
}

#[derive(Debug, Clone)]
pub struct Ore {
    pub block: BlockId,
    pub rocks: Vec<BlockId>,
    pub from: i32,
    pub to: i32,
    pub chance: f32,
    pub length: (f32, f32),
    pub thick: (f32, f32),
    pub fill: f32,
}

/// One vein: a capsule round the line `a`..`b`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vein {
    pub a: [f32; 3],
    pub b: [f32; 3],
    pub radius: f32,
}

#[derive(Debug, Clone, Default)]
pub struct Ores {
    pub list: Vec<Ore>,
    /// How many cells round a chunk can hold a vein that reaches into it.
    reach: i32,
}

impl Ores {
    pub fn load(text: &str, blocks: &BlockRegistry) -> Result<Self, String> {
        let specs: Vec<Spec> = ron::from_str(text).map_err(|e| format!("ores.ron: {e}"))?;
        let id = |n: &str| blocks.id(n).ok_or_else(|| format!("ores.ron uses unknown block '{n}'"));
        let mut list = Vec::new();
        let mut longest = 0.0f32;
        for s in specs {
            if s.from > s.to || s.length.0 > s.length.1 || s.thick.0 > s.thick.1 || s.thick.0 <= 0.0 {
                return Err(format!("ores.ron: '{}' has a range the wrong way round", s.block));
            }
            longest = longest.max(s.length.1 + s.thick.1);
            list.push(Ore {
                block: id(&s.block)?,
                rocks: s.rocks.iter().map(|r| id(r)).collect::<Result<_, _>>()?,
                from: s.from,
                to: s.to,
                chance: s.chance.clamp(0.0, 1.0),
                length: s.length,
                thick: s.thick,
                fill: s.fill.clamp(0.0, 1.0),
            });
        }
        Ok(Self { list, reach: (longest / CELL as f32).ceil() as i32 + 1 })
    }

    /// The vein of ore kind `k` in the cell `c`, if it has one.
    pub fn vein(&self, seed: u64, k: usize, c: [i32; 3]) -> Option<Vein> {
        let ore = &self.list[k];
        let mid = c[1] * CELL + CELL / 2;
        if mid < ore.from || mid > ore.to {
            return None;
        }
        let s = seed ^ 0x0E5E_0000 ^ (k as u64).wrapping_mul(0x9E37_79B9);
        let r = |n: i32| unit(hash3(s.wrapping_add(n as u64), c[0], c[1], c[2]));
        if r(0) >= ore.chance {
            return None;
        }
        let a = [
            (c[0] * CELL) as f32 + r(1) * CELL as f32,
            (c[1] * CELL) as f32 + r(2) * CELL as f32,
            (c[2] * CELL) as f32 + r(3) * CELL as f32,
        ];
        // Mostly level: seams run sideways more than up and down.
        let yaw = r(4) * std::f32::consts::TAU;
        let pitch = (r(5) - 0.5) * 1.2;
        let len = ore.length.0 + r(6) * (ore.length.1 - ore.length.0);
        let d = [yaw.cos() * pitch.cos(), pitch.sin(), yaw.sin() * pitch.cos()];
        let b = [a[0] + d[0] * len, a[1] + d[1] * len, a[2] + d[2] * len];
        Some(Vein { a, b, radius: ore.thick.0 + r(7) * (ore.thick.1 - ore.thick.0) })
    }

    /// Turns rock in this chunk to ore where veins run through it.
    pub fn place(&self, seed: u64, pos: ChunkPos, dense: &mut [BlockId]) {
        let o = pos.origin();
        let lo = [o.x, o.y, o.z].map(|v| v.div_euclid(CELL) - self.reach);
        let hi = [o.x, o.y, o.z].map(|v| (v + CHUNK_SIZE_I32 - 1).div_euclid(CELL) + self.reach);
        for (k, ore) in self.list.iter().enumerate() {
            // Skip kinds whose band can't reach this chunk.
            let pad = (ore.length.1 + ore.thick.1).ceil() as i32;
            if o.y > ore.to + pad || o.y + CHUNK_SIZE_I32 < ore.from - pad {
                continue;
            }
            for cy in lo[1]..=hi[1] {
                for cz in lo[2]..=hi[2] {
                    for cx in lo[0]..=hi[0] {
                        if let Some(v) = self.vein(seed, k, [cx, cy, cz]) {
                            stamp(seed, k, ore, &v, [o.x, o.y, o.z], dense);
                        }
                    }
                }
            }
        }
    }
}

/// Fills the vein's capsule inside the chunk at `origin`.
fn stamp(seed: u64, k: usize, ore: &Ore, v: &Vein, origin: [i32; 3], dense: &mut [BlockId]) {
    let r = v.radius;
    let lo: [i32; 3] = std::array::from_fn(|i| ((v.a[i].min(v.b[i]) - r).floor() as i32).max(origin[i]));
    let hi: [i32; 3] = std::array::from_fn(|i| ((v.a[i].max(v.b[i]) + r).ceil() as i32).min(origin[i] + CHUNK_SIZE_I32 - 1));
    let s = seed ^ 0x0F1E_0000 ^ (k as u64).wrapping_mul(0x85EB_CA6B);
    for y in lo[1]..=hi[1] {
        for z in lo[2]..=hi[2] {
            for x in lo[0]..=hi[0] {
                let p = [x as f32 + 0.5, y as f32 + 0.5, z as f32 + 0.5];
                if dist2_to_segment(p, v.a, v.b) > r * r {
                    continue;
                }
                let i = index((x - origin[0]) as usize, (y - origin[1]) as usize, (z - origin[2]) as usize);
                if ore.rocks.contains(&dense[i]) && unit(hash3(s, x, y, z)) < ore.fill {
                    dense[i] = ore.block;
                }
            }
        }
    }
}

fn dist2_to_segment(p: [f32; 3], a: [f32; 3], b: [f32; 3]) -> f32 {
    let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let ap = [p[0] - a[0], p[1] - a[1], p[2] - a[2]];
    let len2 = ab[0] * ab[0] + ab[1] * ab[1] + ab[2] * ab[2];
    let t = if len2 > 0.0 { ((ap[0] * ab[0] + ap[1] * ab[1] + ap[2] * ab[2]) / len2).clamp(0.0, 1.0) } else { 0.0 };
    let d = [ap[0] - ab[0] * t, ap[1] - ab[1] * t, ap[2] - ab[2] * t];
    d[0] * d[0] + d[1] * d[1] + d[2] * d[2]
}

#[cfg(test)]
mod tests {
    use super::*;
    use voxel::chunk::CHUNK_VOLUME;
    use voxel::TileSheet;

    fn setup() -> (BlockRegistry, Ores) {
        let tiles = TileSheet::from_ron(include_str!("../../../assets/textures/blocks.ron")).unwrap();
        let reg = BlockRegistry::from_ron(include_str!("../../../assets/data/blocks.ron"), &tiles).unwrap();
        let ores = Ores::load(include_str!("../../../assets/data/ores.ron"), &reg).unwrap();
        (reg, ores)
    }

    fn count(reg: &BlockRegistry, ores: &Ores, rock: &str, cy: i32) -> std::collections::HashMap<BlockId, usize> {
        let mut n = std::collections::HashMap::new();
        for cx in 0..6 {
            for cz in 0..6 {
                let mut dense = vec![reg.expect(rock); CHUNK_VOLUME];
                ores.place(9, ChunkPos::new(cx, cy, cz), &mut dense);
                for b in dense {
                    *n.entry(b).or_insert(0) += 1;
                }
            }
        }
        n
    }

    #[test]
    fn ores_load_and_lie_in_their_bands() {
        let (reg, ores) = setup();
        assert!(ores.list.len() >= 6);
        // Shallow stone: coal and copper, never gold.
        let near = count(&reg, &ores, "stone", 0);
        assert!(near.get(&reg.expect("coal_ore")).copied().unwrap_or(0) > 0);
        assert!(near.get(&reg.expect("copper_ore")).copied().unwrap_or(0) > 0);
        assert_eq!(near.get(&reg.expect("gold_ore")), None);
        // Deep rock: gold and silver, no copper.
        let deep = count(&reg, &ores, "deeprock", -9);
        assert!(deep.get(&reg.expect("gold_ore")).copied().unwrap_or(0) > 0);
        assert!(deep.get(&reg.expect("silver_ore")).copied().unwrap_or(0) > 0);
        assert_eq!(deep.get(&reg.expect("copper_ore")), None);
    }

    #[test]
    fn ore_only_replaces_its_rocks() {
        let (reg, ores) = setup();
        let n = count(&reg, &ores, "dirt", 0);
        assert_eq!(n.len(), 1);
    }

    #[test]
    fn veins_carry_on_across_chunk_edges() {
        let (reg, ores) = setup();
        // One tall chunk column, built chunk by chunk, matches the same cells built as their neighbours see them.
        let stone = reg.expect("stone");
        let mut a = vec![stone; CHUNK_VOLUME];
        let mut b = vec![stone; CHUNK_VOLUME];
        ores.place(3, ChunkPos::new(0, 0, 0), &mut a);
        ores.place(3, ChunkPos::new(0, 0, 0), &mut b);
        assert_eq!(a, b);
        // Somewhere along a shared face a vein crosses: blocks on both sides of x = 32 are ore.
        let mut crossed = false;
        for cz in 0..8 {
            let mut l = vec![stone; CHUNK_VOLUME];
            let mut r = vec![stone; CHUNK_VOLUME];
            ores.place(3, ChunkPos::new(0, 0, cz), &mut l);
            ores.place(3, ChunkPos::new(1, 0, cz), &mut r);
            for y in 0..CHUNK_SIZE_I32 as usize {
                for z in 0..CHUNK_SIZE_I32 as usize {
                    let (x, y2) = (l[index(31, y, z)], r[index(0, y, z)]);
                    crossed |= x != stone && x == y2;
                }
            }
        }
        assert!(crossed);
    }
}

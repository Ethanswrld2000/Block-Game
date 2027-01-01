//! The astral plane (pure): where the court hides the enemies of the kingdom.
//!
//! Brindlespheimer's vision takes your spirit to an area here instead of a
//! dungeon. An area is a field of floating islands on a jittered grid
//! (`CELL` apart) round a start island, joined by plank bridges, built in the
//! `ASTRAL` region far out in empty sky (no other land generates there, and
//! nothing there is saved). Everything is a pure function of the area's seed
//! and a cell, so islands appear as you explore outward without any list.
//!
//! - Every island links to the neighbour one step nearer the start (so all of
//!   them can be reached), plus some extra links.
//! - Boss islands are rare (`BOSS_CHANCE`, from `BOSS_MIN_RING` rings out; one
//!   is always at `SURE_RING`): bigger, ringed with pillars, with a prisoner
//!   chained at the far side.
//! - Blue flames are the ways out: one in the start island's circle of posts,
//!   and on some islands further out (`FLAME_CHANCE`, one always on
//!   `SURE_FLAME_RING`). Standing within `FLAME_RADIUS` of one lifts you and
//!   takes you back to Brindlespheimer (`game::astral::flames`).
//! - Some plain islands (`HOUSE_CHANCE`) hold an abandoned house (`House`): broken
//!   walls, a fallen-in roof, an alchemy station to brew draughts at and a chest of loot.
//! - Barrels (`Area::barrels`) stand in small groups on some islands and one in each
//!   house; hitting one breaks it and spills brewing things (drops.ron `astral_barrel`).
//! - A theme with a `sea` (dungeons.ron; the Flooded Crypt) has water in place of the
//!   void (`Area::sea`): a bed `depth` under it, a rim wall round the field, and the
//!   islands are stone pillars standing up out of it. Some plain islands (`SeaLevels::lows`)
//!   are low pillars just over the water, which the tide covers (`game::astral::sea`).

use voxel::chunk::CHUNK_VOLUME;
use voxel::{BlockId, Chunk, ChunkPos, CHUNK_SIZE_I32};

use crate::trees::Canvas;
use crate::util::{hash2, unit};
use crate::WorldGen;

/// Centre of the astral region and the height of the start island's top.
/// Away from the dungeon pocket (x 7000, z -7000), above every island and under the ceiling,
/// and near enough the origin for f32 precision.
pub const ASTRAL: [i32; 3] = [-7_000, 760, 7_000];
/// Half the region's size (blocks).
pub const ASTRAL_HALF: i32 = 1_600;
/// Grid spacing of the islands (blocks).
pub const CELL: i32 = 72;
/// Islands stop this many cells out from the start.
pub const MAX_RING: i32 = 14;
/// Chance a cell from `BOSS_MIN_RING` out is a boss island.
pub const BOSS_CHANCE: f32 = 0.04;
pub const BOSS_MIN_RING: i32 = 3;
/// One boss island is always this many rings out.
pub const SURE_RING: i32 = 4;
/// Radius of the boss islands.
pub const BOSS_RADIUS: i32 = 24;
/// Radius of the start island.
pub const START_RADIUS: i32 = 15;
/// How far the return circle's posts stand from its middle.
pub const CIRCLE: i32 = 4;
/// Chance a plain island from `FLAME_MIN_RING` out holds a blue flame (a way out).
pub const FLAME_CHANCE: f32 = 0.06;
pub const FLAME_MIN_RING: i32 = 2;
/// One flame island is always this many rings out.
pub const SURE_FLAME_RING: i32 = 2;
/// How far round a flame its pull reaches (blocks, flat); marked by a ring in the ground.
pub const FLAME_RADIUS: f32 = 3.5;

/// Chance a plain island big enough (`HOUSE_MIN_RADIUS`) holds an abandoned house.
pub const HOUSE_CHANCE: f32 = 0.18;
pub const HOUSE_MIN_RADIUS: i32 = 13;
/// Half the house's outer size (walls at +-`HOUSE_HALF`, so 5x5 inside).
pub const HOUSE_HALF: i32 = 3;

/// Chance an island (not a boss island) has a group of barrels.
pub const BARREL_CHANCE: f32 = 0.55;
/// Most barrels in one group.
pub const BARREL_GROUP: u64 = 3;

/// The sea stops this far from the start island's middle (blocks, along x and z), at a rim wall.
pub const SEA_HALF: i32 = MAX_RING * CELL + CELL;

/// The heights of an area's sea (block y), and its blocks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SeaLevels {
    /// The top water block (its surface shows a little under `surface + 1`).
    pub surface: i32,
    /// The bed block; water fills `bed + 1..=surface`.
    pub bed: i32,
    /// Top block of a low pillar.
    pub low_top: i32,
    /// Share of plain islands that are low.
    pub lows: f32,
    pub water: BlockId,
    pub bed_block: BlockId,
}

impl SeaLevels {
    pub fn of(sea: &crate::delve::Sea) -> Self {
        let surface = ASTRAL[1] - sea.def.below;
        SeaLevels { surface, bed: surface - sea.def.depth, low_top: surface + sea.def.low_rise, lows: sea.def.lows, water: sea.water, bed_block: sea.bed }
    }
}

/// Is this column inside the sea's rim (the sea spreads over it)?
pub fn in_sea(x: i32, z: i32) -> bool {
    (x - ASTRAL[0]).abs() < SEA_HALF && (z - ASTRAL[2]).abs() < SEA_HALF
}

/// An abandoned house on a plain island, square with the grid, its door towards the start.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct House {
    /// The island's middle block (the house stands centred on it).
    pub x: i32,
    pub z: i32,
    /// The floor's height (blocks stand on `top + 1`).
    pub top: i32,
    /// Quarter turns of its frame; 0 = the door faces -z.
    pub turns: u8,
}

impl House {
    /// A spot in the house's frame (`u` across, `v` front to back, door at `v = -HOUSE_HALF`) in the world.
    pub fn at(&self, u: i32, v: i32) -> (i32, i32) {
        let (a, b) = turn(self.turns, u as f32, v as f32);
        (self.x + a as i32, self.z + b as i32)
    }

    /// The chest's block: the back left corner inside.
    pub fn chest(&self) -> [i32; 3] {
        let (x, z) = self.at(-(HOUSE_HALF - 1), HOUSE_HALF - 1);
        [x, self.top + 1, z]
    }

    /// The barrel inside: beside the chest, along the left wall.
    pub fn barrel(&self) -> [i32; 3] {
        let (x, z) = self.at(-(HOUSE_HALF - 1), HOUSE_HALF - 2);
        [x, self.top + 1, z]
    }

    /// The alchemy station's foot (middle of its bottom), towards the back right.
    pub fn alchemy(&self) -> [f32; 3] {
        let (a, b) = turn(self.turns, 1.0, 1.0);
        [self.x as f32 + 0.5 + a, (self.top + 1) as f32, self.z as f32 + 0.5 + b]
    }
}

/// Turn a spot about the middle by quarter turns.
fn turn(turns: u8, u: f32, v: f32) -> (f32, f32) {
    match turns % 4 {
        0 => (u, v),
        1 => (-v, u),
        2 => (-u, -v),
        _ => (v, -u),
    }
}

/// Is this column in the astral region?
pub fn in_astral(x: i32, z: i32) -> bool {
    (x - ASTRAL[0]).abs() <= ASTRAL_HALF && (z - ASTRAL[2]).abs() <= ASTRAL_HALF
}

/// What an island is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IsleKind {
    /// Where you arrive; the return circle with a blue flame is in its middle.
    Start,
    Plain,
    /// A plain island with a blue flame in its middle: a way out.
    Flame,
    /// A boss and a prisoner.
    Boss,
}

/// One floating island.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Isle {
    pub cell: (i32, i32),
    /// Middle of its top: blocks stand at `top`, feet at `top + 1`.
    pub x: i32,
    pub top: i32,
    pub z: i32,
    pub radius: i32,
    pub kind: IsleKind,
    /// A low pillar just over the sea (the tide covers it).
    pub low: bool,
}

impl Isle {
    /// Ring (cells out from the start).
    pub fn ring(&self) -> i32 {
        self.cell.0.abs().max(self.cell.1.abs())
    }

    /// Is the column within the island's top (with a margin)?
    pub fn covers(&self, x: f32, z: f32, margin: f32) -> bool {
        let (dx, dz) = (x - self.x as f32 - 0.5, z - self.z as f32 - 0.5);
        dx * dx + dz * dz <= (self.radius as f32 + margin).powi(2)
    }

    /// Feet position at a fraction of the radius, at an angle (radians).
    pub fn spot(&self, angle: f32, along: f32) -> [f32; 3] {
        let r = self.radius as f32 * along;
        [self.x as f32 + 0.5 + angle.cos() * r, (self.top + 1) as f32, self.z as f32 + 0.5 + angle.sin() * r]
    }
}

/// One visit's field of islands.
#[derive(Debug, Clone, PartialEq)]
pub struct Area {
    pub seed: u64,
    /// The dungeon theme it is dressed in (`Delves::themes`).
    pub theme: usize,
    /// The cell that is always a boss island.
    pub sure_boss: (i32, i32),
    /// The cell that always holds a flame island.
    pub sure_flame: (i32, i32),
    /// Water in place of the void, if the theme has a sea (`with_sea`).
    pub sea: Option<SeaLevels>,
}

/// A cell on ring `r`, picked by `k` (any number; wraps round the ring).
fn on_ring(k: i32, r: i32) -> (i32, i32) {
    let k = k.rem_euclid(8 * r);
    let side = k / (2 * r);
    let o = k % (2 * r) - r;
    match side {
        0 => (o, -r),
        1 => (r, o),
        2 => (-o, r),
        _ => (-r, -o),
    }
}

impl Area {
    /// A fresh area for a visit (a new layout every visit).
    pub fn new(world_seed: u64, chain: u8, visit: u32, theme: usize) -> Self {
        let seed = hash2(world_seed ^ 0xA57A_1000, chain as i32, visit as i32);
        // Somewhere on the sure rings.
        let sure_boss = on_ring((hash2(seed, 77, 11) % (8 * SURE_RING) as u64) as i32, SURE_RING);
        let sure_flame = on_ring((hash2(seed, 91, 23) % (8 * SURE_FLAME_RING) as u64) as i32, SURE_FLAME_RING);
        Area { seed, theme, sure_boss, sure_flame, sea: None }
    }

    /// The same area over the theme's sea, if it has one.
    pub fn with_sea(mut self, sea: Option<&crate::delve::Sea>) -> Self {
        self.sea = sea.map(SeaLevels::of);
        self
    }

    /// Is this column open sea: inside the rim and off every island's top
    /// (bridges may still cross over it)? For things that keep to the water.
    pub fn is_sea(&self, x: f32, z: f32) -> bool {
        if self.sea.is_none() || !in_sea(x.floor() as i32, z.floor() as i32) {
            return false;
        }
        let (cx, cz) = Self::cell_at(x, z);
        !(-1..=1).flat_map(|dz| (-1..=1).map(move |dx| (cx + dx, cz + dz))).filter_map(|(a, b)| self.isle(a, b)).any(|i| {
            let (dx, dz) = (x - i.x as f32 - 0.5, z - i.z as f32 - 0.5);
            dx.hypot(dz) <= self.edge(&i, dz.atan2(dx)) + 0.5
        })
    }

    /// A steady 0..1 roll for a cell, different per `salt` (the game picks
    /// things like cultist islands with it).
    pub fn roll(&self, cell: (i32, i32), salt: u64) -> f32 {
        unit(hash2(self.seed ^ salt, cell.0, cell.1))
    }

    /// The island in a cell (none past `MAX_RING`).
    pub fn isle(&self, cx: i32, cz: i32) -> Option<Isle> {
        let ring = cx.abs().max(cz.abs());
        if ring > MAX_RING {
            return None;
        }
        let h = hash2(self.seed, cx, cz);
        let kind = if ring == 0 {
            IsleKind::Start
        } else if (cx, cz) == self.sure_boss || (ring >= BOSS_MIN_RING && unit(hash2(self.seed ^ 0xB055, cx, cz)) < BOSS_CHANCE) {
            IsleKind::Boss
        } else if (cx, cz) == self.sure_flame || (ring >= FLAME_MIN_RING && unit(hash2(self.seed ^ 0xF1A3, cx, cz)) < FLAME_CHANCE) {
            IsleKind::Flame
        } else {
            IsleKind::Plain
        };
        let (radius, jitter) = match kind {
            IsleKind::Start => (START_RADIUS, 0),
            IsleKind::Boss => (BOSS_RADIUS, 4),
            IsleKind::Plain => (11 + (h >> 20) as i32 % 10, 10),
            // Room for the flame's ring and a walk round it.
            IsleKind::Flame => (13 + ((h >> 20) % 6) as i32, 10),
        };
        let j = |s: u32| if jitter == 0 { 0 } else { ((h >> s) % (2 * jitter as u64 + 1)) as i32 - jitter };
        let low = kind == IsleKind::Plain && self.sea.is_some_and(|s| unit(hash2(self.seed ^ 0x10_3E, cx, cz)) < s.lows);
        let top = match self.sea {
            Some(s) if low => s.low_top,
            _ if ring == 0 => ASTRAL[1],
            _ => ASTRAL[1] + ((h >> 44) % 11) as i32 - 5,
        };
        Some(Isle { cell: (cx, cz), x: ASTRAL[0] + cx * CELL + j(4), top, z: ASTRAL[2] + cz * CELL + j(12), radius, kind, low })
    }

    /// The start island.
    pub fn start(&self) -> Isle {
        self.isle(0, 0).expect("the start island")
    }

    /// Where you arrive (feet): on the start island, beside the return circle.
    pub fn entry(&self) -> [f32; 3] {
        let s = self.start();
        [s.x as f32 + 0.5 + (CIRCLE + 4) as f32, (s.top + 1) as f32, s.z as f32 + 0.5]
    }

    /// The middle of the return circle (feet).
    pub fn exit(&self) -> [f32; 3] {
        let s = self.start();
        [s.x as f32 + 0.5, (s.top + 1) as f32, s.z as f32 + 0.5]
    }

    /// Where an island's blue flame burns (its foot, on top of the pedestal), if it has one.
    pub fn flame(isle: &Isle) -> Option<[f32; 3]> {
        matches!(isle.kind, IsleKind::Start | IsleKind::Flame).then(|| [isle.x as f32 + 0.5, (isle.top + 2) as f32, isle.z as f32 + 0.5])
    }

    /// Every blue flame within `cells` cells of a point.
    pub fn flames_near(&self, x: f32, z: f32, cells: i32) -> Vec<[f32; 3]> {
        let (cx, cz) = Self::cell_at(x, z);
        (-cells..=cells)
            .flat_map(|dz| (-cells..=cells).map(move |dx| (cx + dx, cz + dz)))
            .filter_map(|(a, b)| self.isle(a, b))
            .filter_map(|i| Self::flame(&i))
            .collect()
    }

    /// Is a point (feet) within a flame's pull? Gives the flame.
    pub fn in_flame(&self, p: [f32; 3]) -> Option<[f32; 3]> {
        self.flames_near(p[0], p[2], 1).into_iter().find(|f| {
            let flat = ((p[0] - f[0]).powi(2) + (p[2] - f[2]).powi(2)).sqrt();
            flat < FLAME_RADIUS && p[1] > f[1] - 1.5 && p[1] < f[1] + 6.0
        })
    }

    /// The cell one step nearer the start (along the longer axis).
    fn parent(c: (i32, i32)) -> Option<(i32, i32)> {
        if c == (0, 0) {
            return None;
        }
        Some(if c.0.abs() >= c.1.abs() { (c.0 - c.0.signum(), c.1) } else { (c.0, c.1 - c.1.signum()) })
    }

    /// Is there a bridge between two neighbouring cells?
    pub fn linked(&self, a: (i32, i32), b: (i32, i32)) -> bool {
        if (a.0 - b.0).abs() + (a.1 - b.1).abs() != 1 || self.isle(a.0, a.1).is_none() || self.isle(b.0, b.1).is_none() {
            return false;
        }
        if Self::parent(a) == Some(b) || Self::parent(b) == Some(a) {
            return true;
        }
        let (lo, hi) = if a < b { (a, b) } else { (b, a) };
        unit(hash2(self.seed ^ 0x0B21_D9E5, lo.0 * 31 + hi.0, lo.1 * 31 + hi.1)) < 0.35
    }

    /// The islands bridged to this one.
    pub fn neighbours(&self, c: (i32, i32)) -> Vec<Isle> {
        [(1, 0), (-1, 0), (0, 1), (0, -1)]
            .into_iter()
            .map(|(dx, dz)| (c.0 + dx, c.1 + dz))
            .filter(|n| self.linked(c, *n))
            .filter_map(|n| self.isle(n.0, n.1))
            .collect()
    }

    /// The cell whose square holds this column.
    pub fn cell_at(x: f32, z: f32) -> (i32, i32) {
        (((x - ASTRAL[0] as f32) / CELL as f32).round() as i32, ((z - ASTRAL[2] as f32) / CELL as f32).round() as i32)
    }

    /// The island you stand over, if any.
    pub fn isle_at(&self, x: f32, z: f32) -> Option<Isle> {
        let (cx, cz) = Self::cell_at(x, z);
        (-1..=1).flat_map(|dz| (-1..=1).map(move |dx| (cx + dx, cz + dz))).filter_map(|(a, b)| self.isle(a, b)).find(|i| i.covers(x, z, 0.5))
    }

    /// The nearest island to a point (by its middle).
    pub fn nearest(&self, x: f32, z: f32) -> Option<Isle> {
        let (cx, cz) = Self::cell_at(x, z);
        (-1..=1)
            .flat_map(|dz| (-1..=1).map(move |dx| (cx + dx, cz + dz)))
            .filter_map(|(a, b)| self.isle(a, b))
            .min_by(|a, b| {
                let d = |i: &Isle| (i.x as f32 - x).powi(2) + (i.z as f32 - z).powi(2);
                d(a).total_cmp(&d(b))
            })
    }

    /// The abandoned house on an island, if it has one.
    pub fn house(&self, isle: &Isle) -> Option<House> {
        if isle.kind != IsleKind::Plain || isle.low || isle.radius < HOUSE_MIN_RADIUS || unit(hash2(self.seed ^ 0x40_05E, isle.cell.0, isle.cell.1)) >= HOUSE_CHANCE {
            return None;
        }
        // The door faces the start island, the way you come from.
        let (dx, dz) = (ASTRAL[0] - isle.x, ASTRAL[2] - isle.z);
        let turns = if dx.abs() > dz.abs() { if dx > 0 { 1 } else { 3 } } else if dz < 0 { 0 } else { 2 };
        Some(House { x: isle.x, z: isle.z, top: isle.top, turns })
    }

    /// Every abandoned house within `cells` cells of a point.
    pub fn houses_near(&self, x: f32, z: f32, cells: i32) -> Vec<House> {
        let (cx, cz) = Self::cell_at(x, z);
        (-cells..=cells)
            .flat_map(|dz| (-cells..=cells).map(move |dx| (cx + dx, cz + dz)))
            .filter_map(|(a, b)| self.isle(a, b))
            .filter_map(|i| self.house(&i))
            .collect()
    }

    /// Is there an abandoned house's chest at this block?
    pub fn house_chest(&self, x: i32, y: i32, z: i32) -> bool {
        self.isle_at(x as f32 + 0.5, z as f32 + 0.5).and_then(|i| self.house(&i)).is_some_and(|h| h.chest() == [x, y, z])
    }

    /// Where a boss island's prisoner is chained (feet): on the far side from the start.
    pub fn prison(&self, isle: &Isle) -> [f32; 3] {
        let away = ((isle.z - ASTRAL[2]) as f32).atan2((isle.x - ASTRAL[0]) as f32);
        isle.spot(away, 0.62)
    }

    /// The barrels on an island (blocks they stand in): one in its house, and maybe a
    /// group of 1-`BARREL_GROUP` side by side part way out from the middle. None on boss islands.
    pub fn barrels(&self, isle: &Isle) -> Vec<[i32; 3]> {
        let mut out: Vec<[i32; 3]> = self.house(isle).map(|h| h.barrel()).into_iter().collect();
        let h = hash2(self.seed ^ 0xBA22E1, isle.cell.0, isle.cell.1);
        if isle.kind == IsleKind::Boss || unit(h) >= BARREL_CHANCE {
            return out;
        }
        // Clear of the middle (flame ring, start circle, house) and inside the edge.
        let a = unit(h >> 16) * std::f32::consts::TAU;
        let out_by = if isle.kind == IsleKind::Start { 10.0 } else { 6.3 };
        let s = isle.spot(a, out_by / isle.radius as f32);
        let (x, z) = (s[0].floor() as i32, s[2].floor() as i32);
        let n = 1 + (h >> 40) % BARREL_GROUP;
        for [dx, dz] in [[0, 0], [1, 0], [0, 1]].into_iter().take(n as usize) {
            // Only on solid ground (small islands may have none this far out).
            let (bx, bz) = ((x + dx - isle.x) as f32, (z + dz - isle.z) as f32);
            if bx.hypot(bz) + 0.5 < self.edge(isle, bz.atan2(bx)) {
                out.push([x + dx, isle.top + 1, z + dz]);
            }
        }
        out
    }

    /// Where a boss island's boss stands (feet): the middle.
    pub fn boss_spot(&self, isle: &Isle) -> [f32; 3] {
        isle.spot(0.0, 0.0)
    }

    /// The pillars round a boss island: (x, z) of each.
    fn boss_pillars(isle: &Isle) -> Vec<(i32, i32)> {
        (0..8)
            .map(|i| {
                let a = i as f32 / 8.0 * std::f32::consts::TAU + 0.2;
                let r = isle.radius as f32 - 4.0;
                (isle.x + (a.cos() * r).round() as i32, isle.z + (a.sin() * r).round() as i32)
            })
            .collect()
    }

    /// The edge wobble of an island at an angle: its radius there.
    pub(crate) fn edge(&self, isle: &Isle, angle: f32) -> f32 {
        let n = 12;
        let f = (angle / std::f32::consts::TAU).rem_euclid(1.0) * n as f32;
        let (i, t) = (f.floor() as i32, f.fract());
        let v = |k: i32| unit(hash2(self.seed ^ 0xED6E, isle.cell.0 * 64 + k.rem_euclid(n), isle.cell.1));
        let w = v(i) + (v(i + 1) - v(i)) * (t * t * (3.0 - 2.0 * t));
        isle.radius as f32 * (0.82 + 0.18 * w)
    }
}

/// A bridge's deck height at a point along it (0..1).
pub fn bridge_y(a: &Isle, b: &Isle, t: f32) -> i32 {
    (a.top as f32 + (b.top - a.top) as f32 * t).round() as i32
}

impl WorldGen {
    /// Generate a chunk in the astral region from the area being visited (none = empty sky).
    pub fn generate_astral(&self, pos: ChunkPos, area: Option<&Area>) -> Chunk {
        let Some(area) = area else { return Chunk::filled(BlockId::AIR) };
        let o = pos.origin();
        let (lo, hi) = (o.y, o.y + CHUNK_SIZE_I32 - 1);
        let theme = &self.delves.themes[area.theme.min(self.delves.themes.len() - 1)];
        // Islands hang at most ~30 below the start and stand ~12 above (more with trees and vines).
        let (up, down) = theme.flora.as_ref().map_or((16, 40), WorldGen::overgrowth_reach);
        let down = area.sea.map_or(down, |s| down.max(ASTRAL[1] - s.bed + 1));
        if hi < ASTRAL[1] - down || lo > ASTRAL[1] + up {
            return Chunk::filled(BlockId::AIR);
        }
        let margin = theme.flora.as_ref().map_or(2, WorldGen::overgrowth_margin);
        let mut dense = vec![BlockId::AIR; CHUNK_VOLUME];
        let mut c = Canvas { origin: [o.x, o.y, o.z], dense: &mut dense };
        let (x0, z0) = (o.x, o.z);
        let (x1, z1) = (x0 + CHUNK_SIZE_I32 - 1, z0 + CHUNK_SIZE_I32 - 1);
        let (ca, cb) = (Area::cell_at(x0 as f32, z0 as f32), Area::cell_at(x1 as f32, z1 as f32));
        let mut isles = Vec::new();
        for cz in ca.1 - 1..=cb.1 + 1 {
            for cx in ca.0 - 1..=cb.0 + 1 {
                if let Some(i) = area.isle(cx, cz) {
                    isles.push(i);
                }
            }
        }
        // Bridges first; the islands draw over their ends.
        for i in &isles {
            for n in [(i.cell.0 + 1, i.cell.1), (i.cell.0, i.cell.1 + 1)] {
                if area.linked(i.cell, n)
                    && let Some(b) = area.isle(n.0, n.1)
                {
                    self.draw_bridge(&mut c, theme, i, &b, (x0, z0, x1, z1));
                }
            }
        }
        for i in &isles {
            if i.x + i.radius + margin < x0 || i.x - i.radius - margin > x1 || i.z + i.radius + margin < z0 || i.z - i.radius - margin > z1 {
                continue;
            }
            self.draw_isle(&mut c, area, theme, i);
        }
        if let Some(sea) = area.sea {
            self.draw_sea(&mut c, theme, &sea);
        }
        Chunk::from_dense(&dense)
    }

    fn draw_isle(&self, c: &mut Canvas, area: &Area, theme: &crate::delve::Theme, isle: &Isle) {
        let lo = c.origin;
        let r = isle.radius + 1;
        let flora = theme.flora.as_ref();
        // Columns for the plants and underside vines, drawn once everything else stands.
        let mut columns = Vec::new();
        for z in (isle.z - r).max(lo[2])..=(isle.z + r).min(lo[2] + CHUNK_SIZE_I32 - 1) {
            for x in (isle.x - r).max(lo[0])..=(isle.x + r).min(lo[0] + CHUNK_SIZE_I32 - 1) {
                let (dx, dz) = ((x - isle.x) as f32, (z - isle.z) as f32);
                let d = (dx * dx + dz * dz).sqrt();
                let edge = area.edge(isle, dz.atan2(dx));
                if d > edge {
                    continue;
                }
                let h = hash2(area.seed ^ 0x15_1E, x, z);
                let inner = 1.0 - d / edge;
                // A rounded underside that hangs in drips towards the middle.
                let top = isle.top;
                // Over a sea, a pillar standing on the bed.
                let depth = match area.sea {
                    Some(s) => top - s.bed,
                    None => 3 + (inner.sqrt() * isle.radius as f32 * 0.9) as i32 + (h % 3) as i32,
                };
                // A tide line on a pillar's sides: growth where the water rises and falls.
                let tide_line = |y: i32| area.sea.is_some_and(|s| d > edge - 1.5 && (s.surface - 1..=s.surface + 4).contains(&y) && unit(h >> (y & 15)) < 0.55);
                let growth = !theme.growth.is_empty() && unit(h) < theme.def.growth_share + 0.1;
                for y in top - depth..=top {
                    let b = if y == top {
                        if growth { theme.growth[(h >> 30) as usize % theme.growth.len()] } else { theme.floor }
                    } else if y >= top - 1 {
                        theme.floor
                    } else if tide_line(y) && !theme.growth.is_empty() {
                        theme.growth[(h >> 36) as usize % theme.growth.len()]
                    } else {
                        theme.wall
                    };
                    c.put(x, y, z, b);
                }
                if flora.is_some() {
                    columns.push((x, z, top - depth, inner));
                }
            }
        }
        let parts = &self.delves.parts;
        if Area::flame(isle).is_some() {
            // The flame's pedestal, and its reach marked by a ring of skystone in the ground.
            c.put(isle.x, isle.top + 1, isle.z, self.ids.skystone);
            let r = FLAME_RADIUS.ceil() as i32 + 1;
            for dz in -r..=r {
                for dx in -r..=r {
                    let d = ((dx * dx + dz * dz) as f32).sqrt();
                    if (d - FLAME_RADIUS).abs() < 0.5 {
                        c.put(isle.x + dx, isle.top, isle.z + dz, self.ids.skystone);
                    }
                }
            }
        }
        match isle.kind {
            IsleKind::Start => {
                // The return circle: a skystone disc ringed with lit posts.
                for dz in -2..=2 {
                    for dx in -2..=2 {
                        if dx * dx + dz * dz <= 5 {
                            c.put(isle.x + dx, isle.top, isle.z + dz, self.ids.skystone);
                        }
                    }
                }
                for i in 0..6 {
                    let a = i as f32 / 6.0 * std::f32::consts::TAU;
                    let (px, pz) = (isle.x + (a.cos() * CIRCLE as f32).round() as i32, isle.z + (a.sin() * CIRCLE as f32).round() as i32);
                    c.put(px, isle.top + 1, pz, theme.pillar);
                    c.put(px, isle.top + 2, pz, theme.pillar);
                    c.put(px, isle.top + 3, pz, self.ids.torch);
                }
            }
            IsleKind::Boss => {
                for (px, pz) in Area::boss_pillars(isle) {
                    for y in isle.top + 1..=isle.top + 5 {
                        c.put(px, y, pz, theme.pillar);
                    }
                    c.put(px, isle.top + 6, pz, self.ids.torch);
                }
                // The prisoner's chains: a little frame with chains hanging round.
                let p = area.prison(isle);
                let (px, pz) = (p[0].floor() as i32, p[2].floor() as i32);
                for dz in -2..=2i32 {
                    for dx in -2..=2i32 {
                        c.put(px + dx, isle.top + 5, pz + dz, theme.pillar);
                        let corner = dx.abs() == 2 && dz.abs() == 2;
                        let side = dx.abs() == 2 || dz.abs() == 2;
                        for y in isle.top + 1..isle.top + 5 {
                            if corner {
                                c.put(px + dx, y, pz + dz, theme.pillar);
                            } else if side && (dx + dz).rem_euclid(2) == 0 {
                                c.put(px + dx, y, pz + dz, parts.chain);
                            }
                        }
                    }
                }
                c.put(px, isle.top + 4, pz, parts.chain);
            }
            IsleKind::Flame => {}
            IsleKind::Plain if area.house(isle).is_some() => {
                if let Some(house) = area.house(isle) {
                    self.draw_house(c, area, theme, &house);
                }
            }
            IsleKind::Plain => {
                // A broken pillar or two: ruins of whatever stood here.
                let h = hash2(area.seed ^ 0x9111, isle.cell.0, isle.cell.1);
                for k in 0..(h % 3) as i32 {
                    let a = unit(h >> (8 + k * 7)) * std::f32::consts::TAU;
                    let s = isle.spot(a, 0.5);
                    let (px, pz) = (s[0].floor() as i32, s[2].floor() as i32);
                    for y in isle.top + 1..=isle.top + 1 + ((h >> (20 + k * 3)) % 4) as i32 {
                        c.put(px, y, pz, theme.pillar);
                    }
                }
            }
        }
        // Barrels, only where nothing else stands.
        for [x, y, z] in area.barrels(isle) {
            c.fill(x, y, z, self.ids.astral_barrel);
        }
        // Overgrown themes: big trees, vines and bushes, then ground plants wherever is still open.
        if let Some(flora) = flora {
            self.draw_overgrowth(c, area, flora, isle);
            for (x, z, bottom, inner) in columns {
                self.overgrow_column(c, area, flora, isle, x, z, bottom, inner);
            }
        }
    }

    /// The sea: a bed, water over it up to the surface wherever nothing stands, and a
    /// rim wall round the field so it ends somewhere.
    fn draw_sea(&self, c: &mut Canvas, theme: &crate::delve::Theme, sea: &SeaLevels) {
        let o = c.origin;
        for z in o[2]..o[2] + CHUNK_SIZE_I32 {
            for x in o[0]..o[0] + CHUNK_SIZE_I32 {
                let (ax, az) = ((x - ASTRAL[0]).abs(), (z - ASTRAL[2]).abs());
                if ax > SEA_HALF || az > SEA_HALF {
                    continue;
                }
                c.put(x, sea.bed, z, sea.bed_block);
                if ax == SEA_HALF || az == SEA_HALF {
                    for y in sea.bed + 1..=sea.surface + 2 {
                        c.put(x, y, z, theme.wall);
                    }
                    continue;
                }
                for y in sea.bed + 1..=sea.surface {
                    c.fill(x, y, z, sea.water);
                }
            }
        }
    }

    /// An abandoned house: planked floor with gaps, walls broken at the top, windows,
    /// a roof fallen in, and a chest in the back corner. The alchemy station is a station, put
    /// there by the game (`House::alchemy`); its corner is kept clear.
    fn draw_house(&self, c: &mut Canvas, area: &Area, theme: &crate::delve::Theme, house: &House) {
        let n = HOUSE_HALF;
        let top = house.top;
        let h = |u: i32, v: i32, y: i32| unit(hash2(area.seed ^ 0x40_05E ^ (y as u64).wrapping_mul(0x9E37), house.x * 64 + u, house.z * 64 + v));
        // Which back corner of the roof fell in.
        let fallen = if h(0, 0, 999) < 0.5 { 1 } else { -1 };
        let clear = |u: i32, v: i32| (0..=2).contains(&u) && (0..=2).contains(&v);
        for v in -n..=n {
            for u in -n..=n {
                let (x, z) = house.at(u, v);
                let wall = u.abs() == n || v.abs() == n;
                let corner = u.abs() == n && v.abs() == n;
                // The floor: old planks, some gone to the island's own ground.
                if !wall {
                    c.put(x, top, z, if h(u, v, 0) < 0.75 { self.ids.planks } else { theme.floor });
                }
                if wall {
                    for y in top + 1..=top + 4 {
                        let door = v == -n && u == 0 && y <= top + 2;
                        let window = y == top + 2 && ((u.abs() == n && v == 0) || (v == n && u.abs() == 1));
                        // Broken at the top, more so at the corner that fell in.
                        let broken = match y - top {
                            4 => h(u, v, y) < if u.signum() == fallen && v > 0 { 0.8 } else { 0.4 },
                            3 => h(u, v, y) < 0.12,
                            _ => false,
                        };
                        if door || window || (broken && !corner) {
                            continue;
                        }
                        c.put(x, y, z, if corner { theme.pillar } else { theme.wall });
                    }
                } else if !clear(u, v) && h(u, v, 7) < 0.12 && u != -(n - 1) && v > -n + 1 {
                    // Fallen roof planks on the floor (never in the doorway, the chest, the barrel or the alchemy station's corner).
                    c.put(x, top + 1, z, self.ids.planks);
                }
                // The roof, with holes, and one back corner fallen in.
                let caved = u.signum() == fallen && v > 0 && u.abs() + v >= 3;
                if !caved && h(u, v, 5) > 0.3 {
                    c.put(x, top + 5, z, self.ids.planks);
                }
            }
        }
        let [cx, cy, cz] = house.chest();
        c.put(cx, cy, cz, self.ids.chest);
    }

    fn draw_bridge(&self, c: &mut Canvas, theme: &crate::delve::Theme, a: &Isle, b: &Isle, (x0, z0, x1, z1): (i32, i32, i32, i32)) {
        let (ax, az, bx, bz) = (a.x as f32 + 0.5, a.z as f32 + 0.5, b.x as f32 + 0.5, b.z as f32 + 0.5);
        if ax.max(bx) + 3.0 < x0 as f32 || ax.min(bx) - 3.0 > x1 as f32 || az.max(bz) + 3.0 < z0 as f32 || az.min(bz) - 3.0 > z1 as f32 {
            return;
        }
        let len = ((bx - ax).powi(2) + (bz - az).powi(2)).sqrt();
        let (ux, uz) = ((bx - ax) / len, (bz - az) / len);
        let (px, pz) = (-uz, ux);
        let steps = (len * 2.0) as i32;
        for s in 0..=steps {
            let t = s as f32 / steps as f32;
            let (cx, cz) = (ax + (bx - ax) * t, az + (bz - az) * t);
            // Only the stretch over open sky.
            if a.covers(cx, cz, -2.0) || b.covers(cx, cz, -2.0) {
                continue;
            }
            let y = bridge_y(a, b, t);
            for w in [-1.0f32, -0.5, 0.0, 0.5, 1.0] {
                let (x, z) = ((cx + px * w).floor() as i32, (cz + pz * w).floor() as i32);
                c.put(x, y, z, self.ids.planks);
            }
            // Rope posts every few blocks along both sides.
            if s % 8 == 0 {
                for w in [-2.0f32, 2.0] {
                    let (x, z) = ((cx + px * w).floor() as i32, (cz + pz * w).floor() as i32);
                    c.put(x, y, z, self.ids.planks);
                    c.put(x, y + 1, z, theme.pillar);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(visit: u32) -> Area {
        Area::new(1234, 2, visit, 0)
    }

    #[test]
    fn every_island_can_be_reached_from_the_start() {
        let a = area(1);
        for cz in -MAX_RING..=MAX_RING {
            for cx in -MAX_RING..=MAX_RING {
                let mut c = (cx, cz);
                let mut steps = 0;
                while let Some(p) = Area::parent(c) {
                    assert!(a.linked(c, p), "{c:?} reaches {p:?}");
                    c = p;
                    steps += 1;
                }
                assert_eq!(steps, cx.abs() + cz.abs());
            }
        }
    }

    #[test]
    fn islands_never_touch_and_stay_in_the_region() {
        let a = area(3);
        for cz in -MAX_RING..=MAX_RING {
            for cx in -MAX_RING..=MAX_RING {
                let i = a.isle(cx, cz).unwrap();
                assert!(in_astral(i.x + i.radius, i.z + i.radius) && in_astral(i.x - i.radius, i.z - i.radius));
                for n in [(cx + 1, cz), (cx, cz + 1)] {
                    if let Some(j) = a.isle(n.0, n.1) {
                        let d = (((i.x - j.x) as f32).powi(2) + ((i.z - j.z) as f32).powi(2)).sqrt();
                        assert!(d > (i.radius + j.radius) as f32 + 3.0, "{i:?} and {j:?} overlap");
                    }
                }
            }
        }
    }

    #[test]
    fn boss_islands_are_rare_and_never_near_the_start() {
        for visit in 0..20 {
            let a = area(visit);
            assert_eq!(a.isle(a.sure_boss.0, a.sure_boss.1).unwrap().kind, IsleKind::Boss);
            let mut bosses = 0;
            let mut all = 0;
            for cz in -MAX_RING..=MAX_RING {
                for cx in -MAX_RING..=MAX_RING {
                    let i = a.isle(cx, cz).unwrap();
                    all += 1;
                    if i.kind == IsleKind::Boss {
                        bosses += 1;
                        assert!(i.ring() >= BOSS_MIN_RING);
                    }
                }
            }
            assert!(bosses * 12 < all, "{bosses} of {all}");
            assert_eq!(a.isle(0, 0).unwrap().kind, IsleKind::Start);
        }
    }

    #[test]
    fn every_visit_lays_the_field_out_afresh() {
        assert_ne!(area(1).seed, area(2).seed);
        assert_eq!(area(1), area(1));
    }

    #[test]
    fn you_arrive_on_the_start_island_off_the_circle() {
        let a = area(5);
        let s = a.start();
        let e = a.entry();
        assert!(s.covers(e[0], e[2], 0.0));
        let x = a.exit();
        assert!(((e[0] - x[0]).powi(2) + (e[2] - x[2]).powi(2)).sqrt() > CIRCLE as f32 + 2.0);
        assert_eq!(a.isle_at(e[0], e[2]).map(|i| i.kind), Some(IsleKind::Start));
    }

    #[test]
    fn flames_burn_on_the_start_island_and_a_few_others() {
        for visit in 0..20 {
            let a = area(visit);
            assert_eq!(a.isle(a.sure_flame.0, a.sure_flame.1).unwrap().kind, IsleKind::Flame);
            let s = a.start();
            let f = Area::flame(&s).expect("a flame in the start circle");
            // You arrive outside its pull, and standing by it you're in.
            assert!(a.in_flame(a.entry()).is_none());
            assert_eq!(a.in_flame([f[0] + 2.0, (s.top + 1) as f32, f[2]]), Some(f));
            assert!(a.in_flame([f[0] + FLAME_RADIUS + 0.5, (s.top + 1) as f32, f[2]]).is_none());
            let mut flames = 0;
            for cz in -MAX_RING..=MAX_RING {
                for cx in -MAX_RING..=MAX_RING {
                    let i = a.isle(cx, cz).unwrap();
                    if i.kind == IsleKind::Flame {
                        flames += 1;
                        assert!(i.ring() >= FLAME_MIN_RING);
                        assert!(i.radius as f32 > FLAME_RADIUS + 4.0, "room round the flame");
                    }
                }
            }
            assert!((1..100).contains(&flames), "{flames}");
        }
    }

    #[test]
    fn the_prisoner_waits_on_the_boss_island() {
        let a = area(7);
        let b = a.isle(a.sure_boss.0, a.sure_boss.1).unwrap();
        let p = a.prison(&b);
        assert!(b.covers(p[0], p[2], 0.0));
        let m = a.boss_spot(&b);
        assert!(((p[0] - m[0]).powi(2) + (p[2] - m[2]).powi(2)).sqrt() > 8.0, "the boss stands between you and the prisoner");
    }

    #[test]
    fn some_islands_hold_a_house_facing_the_start() {
        let a = area(3);
        let houses = a.houses_near(ASTRAL[0] as f32, ASTRAL[2] as f32, MAX_RING);
        assert!(houses.len() >= 5, "{} houses", houses.len());
        let plain = (-MAX_RING..=MAX_RING).flat_map(|z| (-MAX_RING..=MAX_RING).map(move |x| (x, z))).filter_map(|(x, z)| a.isle(x, z)).filter(|i| i.kind == IsleKind::Plain).count();
        assert!(houses.len() * 3 < plain, "only some islands: {} of {plain}", houses.len());
        for h in houses {
            let isle = a.isle_at(h.x as f32 + 0.5, h.z as f32 + 0.5).unwrap();
            assert_eq!(isle.kind, IsleKind::Plain);
            // The house fits on its island with room to walk round.
            for (u, v) in [(-HOUSE_HALF, -HOUSE_HALF), (HOUSE_HALF, HOUSE_HALF), (-HOUSE_HALF, HOUSE_HALF), (HOUSE_HALF, -HOUSE_HALF)] {
                let (x, z) = h.at(u, v);
                assert!(isle.covers(x as f32 + 0.5, z as f32 + 0.5, -3.0), "{h:?} corner off the island");
            }
            // The door side looks towards the start.
            let (fx, fz) = h.at(0, -HOUSE_HALF);
            let d = |x: i32, z: i32| ((x - ASTRAL[0]) as f32).hypot((z - ASTRAL[2]) as f32);
            assert!(d(fx, fz) < d(h.x, h.z), "{h:?} door faces away");
            let c = h.chest();
            assert!(a.house_chest(c[0], c[1], c[2]));
            assert!(!a.house_chest(c[0], c[1] + 1, c[2]));
            // The alchemy station stands inside, clear of the chest.
            let k = h.alchemy();
            assert!((k[0] - h.x as f32 - 0.5).abs() < 2.0 && (k[2] - h.z as f32 - 0.5).abs() < 2.0);
            assert!((k[0] - c[0] as f32 - 0.5).hypot(k[2] - c[2] as f32 - 0.5) > 2.0);
        }
    }

    #[test]
    fn barrels_stand_on_islands_in_small_groups() {
        let a = area(5);
        let (mut groups, mut total) = (0, 0);
        for z in -MAX_RING..=MAX_RING {
            for x in -MAX_RING..=MAX_RING {
                let Some(isle) = a.isle(x, z) else { continue };
                let barrels = a.barrels(&isle);
                if isle.kind == IsleKind::Boss {
                    assert!(barrels.is_empty());
                    continue;
                }
                let house = a.house(&isle);
                if let Some(h) = house {
                    let b = h.barrel();
                    assert_eq!(barrels[0], b);
                    assert_ne!(b, h.chest());
                    // Inside the walls, out of the doorway.
                    let k = h.alchemy();
                    assert!((b[0] as f32 + 0.5 - k[0]).hypot(b[2] as f32 + 0.5 - k[2]) > 2.0);
                }
                let outside = &barrels[house.is_some() as usize..];
                assert!(outside.len() <= BARREL_GROUP as usize);
                groups += !outside.is_empty() as usize;
                total += outside.len();
                for b in outside {
                    assert_eq!(b[1], isle.top + 1);
                    let (dx, dz) = (b[0] as f32 + 0.5 - isle.x as f32 - 0.5, b[2] as f32 + 0.5 - isle.z as f32 - 0.5);
                    let d = dx.hypot(dz);
                    // On solid ground, clear of the middle (flame ring, start circle, house).
                    assert!(d + 0.5 < a.edge(&isle, dz.atan2(dx)), "{b:?} near the edge of {isle:?}: {d} vs {}", a.edge(&isle, dz.atan2(dx)));
                    assert!(d > FLAME_RADIUS + 1.5 && d > (HOUSE_HALF as f32 + 1.0) * std::f32::consts::SQRT_2, "{b:?} too near the middle");
                }
            }
        }
        assert!(groups > 20 && total > groups, "{groups} groups, {total} barrels");
    }
}

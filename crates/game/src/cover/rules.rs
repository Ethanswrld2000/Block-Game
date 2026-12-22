//! Pure rules for snow cover and puddles (see the module above).

use std::collections::HashMap;
use voxel::{BlockId, BlockPos, BlockRegistry, Shape};

use super::flow::Waters;

/// The blocks cover is made of.
#[derive(Debug, Clone)]
pub struct Kinds {
    /// Per block id (snow layers only, not dug soil layers): snow level and what stands in the snow (air if nothing).
    snow: Vec<Option<(u8, BlockId)>>,
    /// (level, what stands in it) -> snow block.
    snowy: HashMap<(u8, BlockId), BlockId>,
    /// Water levels.
    pub water: Waters,
    /// Per block id: grass that spreads onto dirt beside it (every `regrows` target).
    grassy: Vec<bool>,
}

impl Kinds {
    pub fn new(reg: &BlockRegistry) -> Self {
        let mut snowy = HashMap::new();
        let snow = reg
            .iter()
            .map(|(id, d)| {
                (d.shape == Shape::Layer && !d.translucent && d.name.starts_with("snow_layer")).then(|| {
                    let s = (d.level, d.inside.unwrap_or(BlockId::AIR));
                    snowy.insert(s, id);
                    s
                })
            })
            .collect();
        let mut grassy = vec![false; reg.iter().count()];
        for (_, d) in reg.iter() {
            if let Some(g) = d.regrows {
                grassy[g.0 as usize] = true;
            }
        }
        Self { snow, snowy, water: Waters::new(reg), grassy }
    }

    /// Snow level of a block, 0 if it isn't snow.
    pub fn snow_level(&self, b: BlockId) -> u8 {
        self.snow.get(b.0 as usize).copied().flatten().map_or(0, |s| s.0)
    }

    /// Water level of a block below a full block (a puddle), 0 otherwise.
    pub fn puddle_level(&self, b: BlockId) -> u8 {
        self.water.level(b) % 8
    }

    /// What stands in the cell apart from snow (air, a plant or a pebble).
    fn under_snow(&self, b: BlockId) -> BlockId {
        self.snow.get(b.0 as usize).copied().flatten().map_or(b, |s| s.1)
    }

    /// Grass that spreads onto dirt beside it.
    pub fn is_grassy(&self, b: BlockId) -> bool {
        self.grassy.get(b.0 as usize).copied().unwrap_or(false)
    }

    /// Snow can fill up around it (a plant or pebble).
    pub fn fills_around(&self, b: BlockId) -> bool {
        !b.is_air() && self.snowy.contains_key(&(1, b))
    }

    /// The block for `level` eighths of snow around `inside` (0 = just `inside`).
    pub fn snow_at(&self, level: u8, inside: BlockId) -> BlockId {
        if level == 0 {
            return inside;
        }
        self.snowy.get(&(level, inside)).or_else(|| self.snowy.get(&(level, BlockId::AIR))).copied().unwrap_or(BlockId::AIR)
    }
}

/// Chances per look at a column (0..1).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Sky {
    /// Add a snow layer.
    pub snow: f32,
    /// Add a level of water in a low spot.
    pub rain: f32,
    /// Melt a snow layer.
    pub melt: f32,
    /// Dry a puddle (short of a full block) a level.
    pub dry: f32,
    /// Grow grass back over bare dirt beside grass (same height).
    pub grass: f32,
}

impl Sky {
    /// Nothing can change.
    pub fn is_still(&self) -> bool {
        self.snow <= 0.0 && self.rain <= 0.0 && self.melt <= 0.0 && self.dry <= 0.0 && self.grass <= 0.0
    }
}

/// xorshift, 0..1.
pub fn rand(state: &mut u64) -> f32 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    (*state >> 40) as f32 / (1u64 << 24) as f32
}

const SIDES: [[i32; 3]; 4] = [[1, 0, 0], [-1, 0, 0], [0, 0, 1], [0, 0, -1]];

fn add(p: BlockPos, d: [i32; 3]) -> BlockPos {
    BlockPos::new(p.x + d[0], p.y + d[1], p.z + d[2])
}

fn below(p: BlockPos) -> BlockPos {
    BlockPos::new(p.x, p.y - 1, p.z)
}

/// Snow can lie on it: a solid cube that isn't see-through (ground, leaves, logs).
fn holds_snow(reg: &BlockRegistry, b: BlockId) -> bool {
    let d = reg.get(b);
    d.solid && d.shape == Shape::Cube && !d.translucent
}

/// The cell where cover goes in column (x, z), searching down from `top` to
/// `bottom`: the snow, puddle, plant or pebble on top of the column, or the
/// air over its top block. `None` if the top is something else (water, a
/// torch, a vine), nothing is found, or the column isn't loaded.
pub fn surface(get: &impl Fn(BlockPos) -> Option<BlockId>, reg: &BlockRegistry, kinds: &Kinds, x: i32, z: i32, top: i32, bottom: i32) -> Option<BlockPos> {
    for y in (bottom..=top).rev() {
        let p = BlockPos::new(x, y, z);
        let b = get(p)?;
        if b.is_air() {
            continue;
        }
        let d = reg.get(b);
        // Dug-down dirt on top: grass may grow back over it (see `regrow`).
        if kinds.snow_level(b) > 0 || kinds.puddle_level(b) > 0 || kinds.fills_around(b) || (d.shape == Shape::Layer && d.regrows.is_some()) {
            return Some(p);
        }
        return (d.shape == Shape::Cube && !d.translucent).then(|| BlockPos::new(x, y + 1, z));
    }
    None
}

/// The bare dirt at the cover cell `at` that grass can grow back over, and what
/// it becomes: a dug dirt layer on top of the column (the same height with a
/// grass top), or a dirt block under air or a plant, with grass in one of the
/// 26 cells round it (as Minecraft's grass spreads; so moss, spore soil and
/// deep pits stay bare until grass reaches them).
pub fn regrow(get: &impl Fn(BlockPos) -> Option<BlockId>, reg: &BlockRegistry, kinds: &Kinds, at: BlockPos) -> Option<(BlockPos, BlockId)> {
    let here = get(at)?;
    let (soil, block) = match reg.get(here).regrows {
        Some(g) if reg.get(here).shape == Shape::Layer => (at, g),
        _ if here.is_air() || reg.get(here).shape == Shape::Plant => (below(at), reg.get(get(below(at))?).regrows?),
        _ => return None,
    };
    let near = (-1..=1).flat_map(|dx| (-1..=1).flat_map(move |dy| (-1..=1).map(move |dz| [dx, dy, dz])));
    near.filter(|d| *d != [0, 0, 0]).any(|d| get(add(soil, d)).is_some_and(|b| kinds.is_grassy(b))).then_some((soil, block))
}

/// What one look at the cover cell `at` changes, given the weather's chances.
/// Water only gathers and dries here (flow is off for now).
pub fn step(
    get: &impl Fn(BlockPos) -> Option<BlockId>,
    reg: &BlockRegistry,
    kinds: &Kinds,
    at: BlockPos,
    sky: &Sky,
    seed: &mut u64,
) -> Vec<(BlockPos, BlockId)> {
    let Some(here) = get(at) else { return Vec::new() };
    let Some(under) = get(below(at)) else { return Vec::new() };
    if sky.grass > 0.0 {
        if let Some(grown) = regrow(get, reg, kinds, at) {
            if rand(seed) < sky.grass {
                return vec![grown];
            }
        }
    }
    // Dug dirt layers only grow grass back (no snow or puddles on them).
    if reg.get(here).regrows.is_some() {
        return Vec::new();
    }
    let snow = kinds.snow_level(here);
    let water = kinds.puddle_level(here);
    // Snow goes in air, on snow, or round a plant or pebble.
    let takes_snow = |b: BlockId| b.is_air() || kinds.snow_level(b) > 0 || kinds.fills_around(b);

    // Snowfall: a layer goes on the lowest spot here or beside here.
    if sky.snow > 0.0 && rand(seed) < sky.snow {
        if !takes_snow(here) || !holds_snow(reg, under) {
            return Vec::new();
        }
        let mut best = (at, snow, here);
        for d in SIDES {
            let n = add(at, d);
            let (Some(nb), Some(nu)) = (get(n), get(below(n))) else { continue };
            let level = kinds.snow_level(nb);
            if takes_snow(nb) && holds_snow(reg, nu) && level < best.1 {
                best = (n, level, nb);
            }
        }
        if best.1 >= 8 {
            return Vec::new();
        }
        return vec![(best.0, kinds.snow_at(best.1 + 1, kinds.under_snow(best.2)))];
    }
    if snow > 0 {
        if sky.melt > 0.0 && rand(seed) < sky.melt {
            return vec![(at, kinds.snow_at(snow - 1, kinds.under_snow(here)))];
        }
        return Vec::new();
    }

    // Rain: water gathers where walls hold it on two sides or more (it stays put; flow is off for now).
    let mut level = water;
    if sky.rain > 0.0 && (here.is_air() || water > 0) && reg.get(under).is_wall() && rand(seed) < sky.rain {
        let walls = SIDES.iter().filter(|d| get(add(at, **d)).is_some_and(|b| reg.get(b).is_wall())).count();
        if water > 0 || walls >= 2 {
            level += 1;
        }
    }
    // After the rain, water short of a full block dries a little.
    if water > 0 && level == water && sky.dry > 0.0 && rand(seed) < sky.dry {
        level -= 1;
    }
    if level == water {
        return Vec::new();
    }
    vec![(at, kinds.water.block(level))]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn registry() -> BlockRegistry {
        let tiles = voxel::TileSheet::from_ron(include_str!("../../../../assets/textures/blocks.ron")).unwrap();
        BlockRegistry::from_ron(include_str!("../../../../assets/data/blocks.ron"), &tiles).unwrap()
    }

    /// A world of `ground` at y < 0 with `holes` dug out of it (air), everything else air.
    struct Grid {
        cells: HashMap<BlockPos, BlockId>,
        ground: BlockId,
    }

    impl Grid {
        fn get(&self, p: BlockPos) -> Option<BlockId> {
            Some(*self.cells.get(&p).unwrap_or(if p.y < 0 { &self.ground } else { &BlockId::AIR }))
        }

        fn run(&mut self, reg: &BlockRegistry, kinds: &Kinds, sky: &Sky, cols: &[(i32, i32)], looks: usize) {
            let mut seed = 0x1234_5678_9ABC_DEF1;
            for i in 0..looks {
                let (x, z) = cols[i % cols.len()];
                let get = |p: BlockPos| self.get(p);
                let Some(at) = surface(&get, reg, kinds, x, z, 10, -10) else { continue };
                let changes = step(&get, reg, kinds, at, sky, &mut seed);
                for (p, b) in changes {
                    self.cells.insert(p, b);
                }
            }
        }
    }

    fn setup() -> (BlockRegistry, Kinds, Grid) {
        let reg = registry();
        let kinds = Kinds::new(&reg);
        let grid = Grid { cells: HashMap::new(), ground: reg.expect("dirt") };
        (reg, kinds, grid)
    }

    fn area(r: i32) -> Vec<(i32, i32)> {
        (-r..=r).flat_map(|x| (-r..=r).map(move |z| (x, z))).collect()
    }

    #[test]
    fn snow_piles_up_evenly_to_a_full_layer_and_melts_away() {
        let (reg, kinds, mut g) = setup();
        let cols = area(3);
        let snowing = Sky { snow: 1.0, ..Default::default() };
        g.run(&reg, &kinds, &snowing, &cols, 49 * 3);
        // Spread out: no column is more than a couple of layers off another.
        let levels: Vec<u8> = cols.iter().map(|&(x, z)| kinds.snow_level(g.get(BlockPos::new(x, 0, z)).unwrap())).collect();
        let (lo, hi) = (*levels.iter().min().unwrap(), *levels.iter().max().unwrap());
        assert!(lo >= 1 && hi - lo <= 2, "levels {lo}..{hi}");
        g.run(&reg, &kinds, &snowing, &cols, 49 * 20);
        assert!(cols.iter().all(|&(x, z)| kinds.snow_level(g.get(BlockPos::new(x, 0, z)).unwrap()) == 8), "tops out at 8");
        assert!(cols.iter().all(|&(x, z)| g.get(BlockPos::new(x, 1, z)) == Some(BlockId::AIR)), "never more than a block");
        let thaw = Sky { melt: 1.0, ..Default::default() };
        g.run(&reg, &kinds, &thaw, &cols, 49 * 8);
        assert!(cols.iter().all(|&(x, z)| g.get(BlockPos::new(x, 0, z)) == Some(BlockId::AIR)));
    }

    #[test]
    fn snow_fills_up_around_plants_and_pebbles_and_leaves_them_when_it_melts() {
        let (reg, kinds, mut g) = setup();
        let things = [(0, 0, "reeds"), (1, 0, "pebble"), (0, 1, "bog_bloom")];
        for (x, z, n) in things {
            g.cells.insert(BlockPos::new(x, 0, z), reg.expect(n));
        }
        let cols = area(2);
        g.run(&reg, &kinds, &Sky { snow: 1.0, ..Default::default() }, &cols, 25 * 4);
        for (x, z, n) in things {
            let b = g.get(BlockPos::new(x, 0, z)).unwrap();
            assert!(kinds.snow_level(b) > 0, "{n} snowed in");
            assert_eq!(reg.get(b).inside, Some(reg.expect(n)), "{n} still there");
        }
        g.run(&reg, &kinds, &Sky { melt: 1.0, ..Default::default() }, &cols, 25 * 8);
        for (x, z, n) in things {
            assert_eq!(g.get(BlockPos::new(x, 0, z)), Some(reg.expect(n)), "{n} back after the thaw");
        }
    }

    #[test]
    fn no_cover_on_water() {
        let (reg, kinds, mut g) = setup();
        g.cells.insert(BlockPos::new(0, -1, 0), reg.expect("water"));
        let get = |p: BlockPos| g.get(p);
        assert_eq!(surface(&get, &reg, &kinds, 0, 0, 10, -10), None);
    }

    #[test]
    fn rain_fills_a_pit_but_not_flat_ground() {
        let (reg, kinds, mut g) = setup();
        // A 2x2 pit one deep.
        let pit = [(0, 0), (1, 0), (0, 1), (1, 1)];
        for (x, z) in pit {
            g.cells.insert(BlockPos::new(x, -1, z), BlockId::AIR);
        }
        let rain = Sky { rain: 1.0, ..Default::default() };
        let cols = area(4);
        g.run(&reg, &kinds, &rain, &cols, 81 * 6);
        for (x, z) in pit {
            assert!(kinds.puddle_level(g.get(BlockPos::new(x, -1, z)).unwrap()) >= 3, "pit fills");
        }
        let flat = cols.iter().filter(|&&(x, z)| g.get(BlockPos::new(x, 0, z)) != Some(BlockId::AIR)).count();
        assert_eq!(flat, 0, "flat ground stays dry");
        g.run(&reg, &kinds, &rain, &pit, 4 * 20);
        assert_eq!(g.get(BlockPos::new(0, -1, 0)), Some(reg.expect("water")), "a full pit is a water block");
    }

    #[test]
    fn puddles_dry_only_after_the_rain() {
        let (reg, kinds, mut g) = setup();
        let p = BlockPos::new(0, -1, 0);
        let mut seed = 99;
        for level in [1, 4, 7] {
            g.cells.insert(p, kinds.water.block(level));
            let get = |q: BlockPos| g.get(q);
            let out = step(&get, &reg, &kinds, p, &Sky { dry: 1.0, ..Default::default() }, &mut seed);
            assert_eq!(out, vec![(p, kinds.water.block(level - 1))], "level {level} dries");
        }
        g.cells.insert(p, reg.expect("water"));
        let get = |q: BlockPos| g.get(q);
        assert_eq!(surface(&get, &reg, &kinds, 0, 0, 10, -10), None, "a full block isn't a puddle");
    }

    #[test]
    fn grass_grows_back_over_dug_dirt_next_to_grass_keeping_its_height() {
        let (reg, kinds, mut g) = setup();
        let grass = reg.expect("grass");
        // Grass ground with one column dug down to each layer, a dirt block next
        // to them, and a dirt patch far off with no grass round it.
        for x in -3..=3 {
            for z in -3..=3 {
                g.cells.insert(BlockPos::new(x, -1, z), grass);
            }
        }
        let dug = [(0, "dirt_layer_6", "grass_layer_6"), (1, "dirt_layer_4", "grass_layer_4"), (2, "dirt_layer_2", "grass_layer_2"), (-1, "dirt", "grass")];
        for (x, from, _) in dug {
            g.cells.insert(BlockPos::new(x, -1, 0), reg.expect(from));
        }
        let lone = BlockPos::new(20, -1, 20);
        let looked: Vec<(i32, i32)> = dug.iter().map(|d| (d.0, 0)).chain([(20, 20)]).collect();
        g.run(&reg, &kinds, &Sky { grass: 1.0, ..Default::default() }, &looked, looked.len() * 2);
        for (x, _, to) in dug {
            assert_eq!(g.get(BlockPos::new(x, -1, 0)), Some(reg.expect(to)), "column {x}");
        }
        assert_eq!(g.get(lone), Some(reg.expect("dirt")), "no grass near it");
        assert_eq!(g.get(BlockPos::new(0, 0, 0)), Some(BlockId::AIR), "nothing piled on top");
        // Grass layers keep their height and dig back down to bare dirt.
        let d = reg.get(reg.expect("grass_layer_4"));
        assert_eq!((d.level, d.dig_to), (4, Some(reg.expect("dirt_layer_2"))));
    }

    #[test]
    fn grass_does_not_grow_without_the_chance_or_under_snow() {
        let (reg, kinds, mut g) = setup();
        g.cells.insert(BlockPos::new(1, -1, 0), reg.expect("grass"));
        g.cells.insert(BlockPos::new(0, 0, 0), kinds.snow_at(2, BlockId::AIR));
        g.run(&reg, &kinds, &Sky { grass: 1.0, ..Default::default() }, &[(0, 0)], 4);
        assert_eq!(g.get(BlockPos::new(0, -1, 0)), Some(reg.expect("dirt")), "snow on top");
        g.cells.remove(&BlockPos::new(0, 0, 0));
        g.run(&reg, &kinds, &Sky { snow: 0.0, ..Default::default() }, &[(0, 0)], 4);
        assert_eq!(g.get(BlockPos::new(0, -1, 0)), Some(reg.expect("dirt")), "chance 0");
    }
}

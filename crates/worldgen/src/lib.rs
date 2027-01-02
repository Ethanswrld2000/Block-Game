//! World generation.
//!
//! Every function here is a pure function of (seed, position), so any chunk
//! can be generated alone, in any order, on any thread.
//!
//! Pipeline per chunk:
//! 1. **Climate** per column (2D, domain-warped): continentalness, erosion,
//!    peaks-and-valleys (ridged), temperature, humidity, detail.
//! 2. **Height** from climate through hand-tuned curves: oceans, coasts, flat
//!    swamp basins, rolling hills and tall ridged mountain ranges.
//! 3. **3D density** near the surface in mountains for overhangs and cliffs.
//! 4. **Biome** per column from data (`biomes.ron`), picking surface blocks.
//! 5. **Caves**: chambers (wider deeper down) plus two crossing tunnel networks of varying width, with
//!    the odd cave mouth at the surface, from 3D noise sampled on a
//!    coarse grid and interpolated (cheap).
//! 6. **Ores, trees, barrows (`structures`), landmarks, sky islands.**
//!
//! All of it floats (`floating`): one big island around spawn with a rounded,
//! stalactite-hung underside, open void past its coast, and more islands off
//! in the distance.

pub mod astral;
pub mod overgrowth;
mod biome;
pub mod delve;
mod dungeons;
mod floating;
mod islands;
mod landmarks;
pub mod ores;
mod plants;
mod structures;
mod trees;
mod util;

pub use astral::{in_astral, Area, House, Isle, IsleKind, ASTRAL};
pub use overgrowth::{Strand, Tree};
pub use biome::{Biome, Biomes, Guaranteed, Quadrant, Region, TreeKind};
pub use delve::{in_old_pocket, in_pocket, Delves, Floor, FloorPlan, RoomType, POCKET};
pub use dungeons::{Aabb, Dungeon, Look, SpawnKind, SpawnPoint};
pub use floating::{far_quarters, Far, Land, FAR_RADIUS, MAIN_RADIUS};
pub use landmarks::{AuntIsland, Castle, Forge, HeartIsle, Stones, HEART_RADIUS, SPORROW_RADIUS, STONES_RADIUS};
pub use structures::{Barrow, Hut, Village};

use std::collections::HashMap;
use std::sync::Arc;

use fastnoise_lite::{FastNoiseLite, FractalType};
use voxel::chunk::{index, CHUNK_VOLUME};
use voxel::{BlockId, BlockRegistry, Chunk, ChunkPos, CHUNK_SIZE, CHUNK_SIZE_I32};

use util::{lerp, noise, smoothstep, spline};

/// Sea level in blocks.
pub const SEA_LEVEL: i32 = 0;
/// Below this, stone turns to deeprock.
pub const DEEP_LEVEL: i32 = -64;
/// The bottom of the void: nothing generates below this height (the lowest
/// island undersides end above it), and falling past it is fatal.
pub const WORLD_FLOOR: i32 = -520;
/// The top of the world: nothing generates or can be built at or above this height.
pub const WORLD_CEILING: i32 = 1000;
/// Sky islands float in this band.
pub const SKY_MIN: i32 = 340;
pub const SKY_MAX: i32 = 600;

/// Climate at one column.
#[derive(Debug, Clone, Copy, Default)]
pub struct Climate {
    pub continentalness: f32,
    pub erosion: f32,
    pub ridges: f32,
    pub temperature: f32,
    pub humidity: f32,
    /// How much 3D overhang to apply (0 = plain heightmap).
    pub overhang: f32,
}

/// One column's result: surface height, climate and biome.
#[derive(Debug, Clone, Copy, Default)]
pub struct Column {
    /// Top of the ground (below `WORLD_FLOOR` in the void).
    pub height: i32,
    pub climate: Climate,
    pub biome: usize,
    /// Which island this column is on, if any.
    pub land: Land,
    /// The island's underside: blocks at or below this are open air.
    pub bottom: i32,
    /// Water fills open blocks up to this height (only on the main island).
    pub water: i32,
    /// How far the smooth ground rises over `height`, in eighths (0, 2, 4 or 6).
    /// Where a neighbouring column is taller, a soil layer this high sits on top
    /// (`WorldGen::surface_layer`), so slopes climb in quarter steps.
    pub rise: u8,
}

/// Soil layers for each biome surface block, by level: `<surface>_layer_<n>` blocks
/// where they exist, else the layers the surface digs down to (`dig_to`: grass ->
/// `dirt_layer_6` -> 4 -> 2).
fn surface_layers(biomes: &Biomes, blocks: &BlockRegistry) -> HashMap<BlockId, [BlockId; 8]> {
    let mut map = HashMap::new();
    for surface in biomes.iter().map(|b| b.surface) {
        let mut layers = [BlockId::AIR; 8];
        let mut next = blocks.get(surface).dig_to;
        for _ in 0..8 {
            let Some(id) = next else { break };
            let d = blocks.get(id);
            if d.shape == voxel::Shape::Layer && d.level < 8 {
                layers[d.level as usize] = id;
            }
            next = d.dig_to;
        }
        let name = &blocks.get(surface).name;
        for (n, l) in layers.iter_mut().enumerate().skip(1) {
            if let Some(id) = blocks.id(&format!("{name}_layer_{n}")) {
                *l = id;
            }
        }
        if layers.iter().any(|b| !b.is_air()) {
            map.insert(surface, layers);
        }
    }
    map
}

/// The part of a smooth height above its whole block, in eighths, rounded down to
/// the quarter steps the dug-soil layers come in (0, 2, 4, 6).
fn rise_of(height: f32) -> u8 {
    (((height - height.floor()) * 4.0).floor() as u8).min(3) * 2
}

impl Column {
    /// Open sky all the way down.
    fn void(climate: Climate, biome: usize) -> Self {
        Self { height: WORLD_FLOOR - 1, climate, biome, land: Land::Void, bottom: i32::MAX, water: i32::MIN, rise: 0 }
    }
}

#[derive(Clone, Copy)]
struct Ids {
    stone: BlockId,
    deeprock: BlockId,
    dirt: BlockId,
    water: BlockId,
    coal: BlockId,
    log: BlockId,
    leaves: BlockId,
    swamp_log: BlockId,
    swamp_leaves: BlockId,
    skystone: BlockId,
    cloud_moss: BlockId,
    snow: BlockId,
    cobblestone: BlockId,
    planks: BlockId,
    torch: BlockId,
    chest: BlockId,
    astral_barrel: BlockId,
    sky_shrine: BlockId,
    /// Vines clinging to the north, south, east and west side of their cell.
    vine: [BlockId; 4],
    /// A free-hanging vine you can swing on (`shape: rope`): the astral jungle's strands.
    hanging_vine: BlockId,
    /// Twigs poking out of the trunk beside them, by the side they're attached to.
    twig: [BlockId; 4],
    pebble: BlockId,
    moss: BlockId,
    mud: BlockId,
    mushroom_stem: BlockId,
    mushroom_cap: BlockId,
    redwood_log: BlockId,
    redwood_leaves: BlockId,
    silverwood_log: BlockId,
    silverwood_leaves: BlockId,
    star_crystal: BlockId,
    glimmer_moss: BlockId,
    skyheart: BlockId,
    // The Far Reach's trees and formations.
    lanternwood_log: BlockId,
    lanternwood_leaves: BlockId,
    lantern_pod: BlockId,
    bone_block: BlockId,
    basalt: BlockId,
    ember_vent: BlockId,
    ash_soil: BlockId,
    reefstone: BlockId,
    coral_branch: BlockId,
    coral_tip: BlockId,
}

/// The world generator. Build once, share between threads with `Arc`.
pub struct WorldGen {
    seed: u64,
    warp_x: FastNoiseLite,
    warp_z: FastNoiseLite,
    continents: FastNoiseLite,
    erosion: FastNoiseLite,
    ridges: FastNoiseLite,
    temperature: FastNoiseLite,
    humidity: FastNoiseLite,
    detail: FastNoiseLite,
    overhang: FastNoiseLite,
    cheese: FastNoiseLite,
    tunnel_a: FastNoiseLite,
    tunnel_b: FastNoiseLite,
    /// A second tunnel network, crossing the first.
    tunnel_c: FastNoiseLite,
    tunnel_d: FastNoiseLite,
    /// How wide tunnels run here.
    cave_width: FastNoiseLite,
    /// Where tunnels may break out at the surface (cave mouths).
    cave_mouth: FastNoiseLite,
    island_shape: FastNoiseLite,
    /// Clumps ground plants into patches.
    plant_patch: FastNoiseLite,
    /// Main island coastline (outer islands use it scaled down).
    coast: FastNoiseLite,
    /// Lumps on island undersides.
    underside: FastNoiseLite,
    pub biomes: Biomes,
    ids: Ids,
    structures: structures::Cache,
    spawn: [i32; 3],
    /// Centre of the main island (the spawn column).
    center: (i32, i32),
    /// Dungeon themes and room templates (`dungeons.ron`, `rooms.ron`).
    pub delves: delve::Delves,
    /// Ore veins (`ores.ron`).
    pub ores: ores::Ores,
    /// The five story dungeons, in order (`None` where the land had no room).
    chain: Vec<Option<Arc<dungeons::Dungeon>>>,
    /// Sporrow, Gilm's hut and the castle (one each per world).
    landmarks: Landmarks,
    /// Areas of guaranteed biomes on the main island (one per such biome).
    zones: Vec<Zone>,
    /// The Far Reach, the big island a long flight away.
    far: floating::Far,
    /// Soil layers by level (index = eighths, AIR = none) for each biome surface block.
    surface_layers: HashMap<BlockId, [BlockId; 8]>,
}

/// Where a guaranteed biome (`Biome::guaranteed`) lies on the main island.
#[derive(Debug, Clone, Copy)]
pub struct Zone {
    pub biome: usize,
    pub x: i32,
    pub z: i32,
    pub radius: f32,
}

#[derive(Default)]
struct Landmarks {
    sporrow: Option<Arc<Village>>,
    forge: Option<landmarks::Forge>,
    castle: Option<landmarks::Castle>,
    aunt: Option<landmarks::AuntIsland>,
    heart: Option<landmarks::HeartIsle>,
    stones: Option<landmarks::Stones>,
}

impl WorldGen {
    pub fn new(seed: u64, blocks: &BlockRegistry, biomes_ron: &str) -> Result<Self, String> {
        let b = |n: &str| blocks.id(n).ok_or_else(|| format!("worldgen needs block '{n}'"));
        let ids = Ids {
            stone: b("stone")?,
            deeprock: b("deeprock")?,
            vine: [b("vine_north")?, b("vine_south")?, b("vine_east")?, b("vine_west")?],
            hanging_vine: b("hanging_vine")?,
            twig: [b("twig_north")?, b("twig_south")?, b("twig_east")?, b("twig_west")?],
            pebble: b("pebble")?,
            moss: b("moss")?,
            mud: b("mud")?,
            mushroom_stem: b("mushroom_stem")?,
            mushroom_cap: b("mushroom_cap")?,
            redwood_log: b("redwood_log")?,
            redwood_leaves: b("redwood_leaves")?,
            silverwood_log: b("silverwood_log")?,
            silverwood_leaves: b("silverwood_leaves")?,
            star_crystal: b("star_crystal")?,
            glimmer_moss: b("glimmer_moss")?,
            skyheart: b("skyheart")?,
            lanternwood_log: b("lanternwood_log")?,
            lanternwood_leaves: b("lanternwood_leaves")?,
            lantern_pod: b("lantern_pod")?,
            bone_block: b("bone_block")?,
            basalt: b("basalt")?,
            ember_vent: b("ember_vent")?,
            ash_soil: b("ash_soil")?,
            reefstone: b("reefstone")?,
            coral_branch: b("coral_branch")?,
            coral_tip: b("coral_tip")?,
            dirt: b("dirt")?,
            water: b("water")?,
            coal: b("coal_ore")?,
            log: b("log")?,
            leaves: b("leaves")?,
            swamp_log: b("swamp_log")?,
            swamp_leaves: b("swamp_leaves")?,
            skystone: b("skystone")?,
            cloud_moss: b("cloud_moss")?,
            snow: b("snow")?,
            cobblestone: b("cobblestone")?,
            planks: b("planks")?,
            torch: b("torch")?,
            chest: b("chest")?,
            astral_barrel: b("astral_barrel")?,
            sky_shrine: b("sky_shrine")?,
        };
        use FractalType::{Ridged, FBm};
        let mut wg = Self {
            seed,
            warp_x: noise(seed, 1, 0.004, 2, FBm),
            warp_z: noise(seed, 2, 0.004, 2, FBm),
            continents: noise(seed, 3, 0.0007, 5, FBm),
            erosion: noise(seed, 4, 0.0015, 4, FBm),
            ridges: noise(seed, 5, 0.0028, 4, Ridged),
            temperature: noise(seed, 6, 0.0009, 3, FBm),
            humidity: noise(seed, 7, 0.0011, 3, FBm),
            detail: noise(seed, 8, 0.035, 3, FBm),
            overhang: noise(seed, 9, 0.022, 3, FBm),
            cheese: noise(seed, 10, 0.014, 2, FBm),
            tunnel_a: noise(seed, 11, 0.009, 1, FBm),
            tunnel_b: noise(seed, 12, 0.009, 1, FBm),
            tunnel_c: noise(seed, 17, 0.011, 1, FBm),
            tunnel_d: noise(seed, 18, 0.011, 1, FBm),
            cave_width: noise(seed, 19, 0.02, 1, FBm),
            cave_mouth: noise(seed, 20, 0.006, 1, FBm),
            island_shape: noise(seed, 13, 0.04, 2, FBm),
            plant_patch: noise(seed, 14, 0.045, 2, FBm),
            coast: noise(seed, 15, 0.0011, 4, FBm),
            underside: noise(seed, 16, 0.02, 2, FBm),
            surface_layers: HashMap::new(),
            biomes: Biomes::from_ron(biomes_ron, blocks)?,
            ids,
            structures: structures::Cache::default(),
            spawn: [0, 0, 0],
            center: (0, 0),
            ores: ores::Ores::load(include_str!("../../../assets/data/ores.ron"), blocks)?,
            delves: delve::Delves::load(include_str!("../../../assets/data/dungeons.ron"), include_str!("../../../assets/data/rooms.ron"), blocks)?,
            chain: Vec::new(),
            landmarks: Landmarks::default(),
            zones: Vec::new(),
            far: floating::place_far(seed, (0, 0)),
        };
        wg.surface_layers = surface_layers(&wg.biomes, blocks);
        wg.spawn = wg.search_spawn();
        wg.center = (wg.spawn[0], wg.spawn[2]);
        wg.far = floating::place_far(seed, wg.center);
        wg.zones = wg.search_zones();
        // The story dungeons, with Sporrow and the castle placed by the Gate.
        wg.search_chain();
        wg.landmarks.aunt = wg.search_aunt_island();
        wg.landmarks.heart = wg.search_heart_isle();
        wg.landmarks.stones = wg.search_stones();
        Ok(wg)
    }

    pub fn seed(&self) -> u64 {
        self.seed
    }

    /// Centre of the main island.
    pub fn island_center(&self) -> (i32, i32) {
        self.center
    }

    /// Climate, height and biome of a column, on whichever island it is (or void).
    pub fn column(&self, x: i32, z: i32) -> Column {
        let terrain = self.terrain(x, z);
        let e = floating::main_edge(self, x, z);
        if e < 1.0 {
            let d = self.detail.get_noise_2d(x as f32, z as f32);
            let smooth = floating::lift_rim(terrain.height as f32 + terrain.rise as f32 / 8.0, e, d);
            let lifted = smooth.floor() as i32;
            let mut col = terrain;
            if lifted != terrain.height {
                col.height = lifted;
                col.rise = rise_of(smooth);
                col.biome = self.biomes.select(col.climate.temperature, col.climate.humidity, lifted - SEA_LEVEL);
            }
            if let Some(b) = self.zone_biome(x, z, col.height - SEA_LEVEL) {
                col.biome = b;
            }
            col.bottom = floating::underside(self, x, z, SEA_LEVEL as f32, e, floating::CORE_DEPTH, 1.0);
            if col.height <= col.bottom {
                (col.height, col.rise) = (col.bottom + 1, 0);
            }
            return col;
        }
        let fe = floating::far_edge(self, x, z);
        if fe < 1.0 {
            return self.far_column(x, z, fe, terrain.climate);
        }
        let Some((isl, e)) = floating::outer_at(self, x, z) else {
            return Column::void(terrain.climate, terrain.biome);
        };
        // Same climate and relief as the main terrain, flattened onto the island.
        let scale = (isl.radius / 150.0).clamp(0.3, 1.0);
        let fall = 1.0 - e.powi(4);
        let relief = ((terrain.height - SEA_LEVEL) as f32 + terrain.rise as f32 / 8.0).clamp(-8.0, 80.0) * 0.35 * scale * fall;
        let dome = isl.radius * 0.06 * (1.0 - e * e);
        let smooth = isl.y as f32 + dome + relief;
        let top = smooth.floor() as i32;
        let bottom = floating::underside(self, x, z, isl.y as f32, e, isl.radius * 0.9, scale);
        let c = terrain.climate;
        Column {
            height: top.max(bottom + 1),
            climate: Climate { overhang: 0.0, ..c },
            biome: {
                let rel = (top - isl.y).max(2);
                self.biomes.select_in(Region::Outer, c.temperature, c.humidity, rel).unwrap_or_else(|| self.biomes.select(c.temperature, c.humidity, rel))
            },
            land: Land::Outer,
            bottom,
            water: i32::MIN,
            rise: if top > bottom { rise_of(smooth) } else { 0 },
        }
    }

    /// The Far Reach.
    pub fn far(&self) -> Far {
        self.far
    }

    /// A Far Reach column: each quarter has its own lay of the land (rolling
    /// Lanternwood hills, flat Bone Steppe, stepped Ember Wastes mesas, tiered
    /// Sky Reef shelves), blended where two quarters meet. No water up here.
    fn far_column(&self, x: i32, z: i32, e: f32, climate: Climate) -> Column {
        let (fx, fz) = (x as f32, z as f32);
        let f = self.far;
        let warp = self.warp_x.get_noise_2d(fx * 0.5, fz * 0.5);
        let w = far_quarters(fx - f.x as f32, fz - f.z as f32, warp);
        let d = self.detail.get_noise_2d(fx, fz);
        let unit_noise = |n: &FastNoiseLite, k: f32, ox: f32| (n.get_noise_2d(fx * k + ox, fz * k - ox) * 0.5 + 0.5).clamp(0.0, 1.0);
        let shapes = [
            // North, Lanternwood: rolling hills.
            12.0 + self.erosion.get_noise_2d(fx * 2.2 + 911.0, fz * 2.2) * 16.0 + d * 2.0,
            // East, Bone Steppe: wide, nearly flat grassland.
            4.0 + self.continents.get_noise_2d(fx * 3.0, fz * 3.0 - 777.0) * 5.0 + d * 0.8,
            // South, Ember Wastes: flat-topped mesas in steps of six.
            {
                let m = unit_noise(&self.ridges, 1.6, 300.0).powi(3) * 60.0;
                5.0 + (m / 6.0).floor() * 6.0 + d * 0.8
            },
            // West, Sky Reef: broad shelves stepping up in fives.
            8.0 + (unit_noise(&self.erosion, 3.2, -500.0) * 5.0).floor() * 5.0 + d * 1.2,
        ];
        let relief: f32 = shapes.iter().zip(w).map(|(s, k)| s * k).sum();
        let fall = 1.0 - e.powi(4);
        let dome = floating::FAR_RADIUS * 0.02 * (1.0 - e * e);
        let smooth = f.y as f32 + dome + relief * fall;
        let top = smooth.floor() as i32;
        let bottom = floating::far_underside(self, x, z, e);
        let q = (0..4).max_by(|a, b| w[*a].total_cmp(&w[*b])).unwrap_or(0);
        Column {
            height: top.max(bottom + 1),
            climate: Climate { overhang: 0.0, ..climate },
            biome: self.biomes.far[q],
            land: Land::Far,
            bottom,
            water: i32::MIN,
            rise: if top > bottom { rise_of(smooth) } else { 0 },
        }
    }

    /// The endless terrain the islands are cut from (main island land, no underside).
    fn terrain(&self, x: i32, z: i32) -> Column {
        let (fx, fz) = (x as f32, z as f32);
        // Domain warp: bends coastlines and ranges so they look organic.
        let wx = fx + self.warp_x.get_noise_2d(fx, fz) * 70.0;
        let wz = fz + self.warp_z.get_noise_2d(fx, fz) * 70.0;

        let c = self.continents.get_noise_2d(wx, wz) * 1.4 + 0.12;
        let e = self.erosion.get_noise_2d(wx, wz) * 1.3;
        // Ridged noise is ~-1..1 with sharp crests at the top; remap to 0..1.
        let r = (self.ridges.get_noise_2d(wx, wz) * 0.5 + 0.5).clamp(0.0, 1.0);
        let t = (self.temperature.get_noise_2d(wx, wz) * 1.5).clamp(-1.0, 1.0);
        let h = (self.humidity.get_noise_2d(wx, wz) * 1.5).clamp(-1.0, 1.0);
        let d = self.detail.get_noise_2d(fx, fz);

        // Base land height from continentalness: deep ocean -> coast -> inland.
        let base = spline(
            &[(-1.2, -60.0), (-0.45, -28.0), (-0.18, -6.0), (-0.05, 0.5), (0.1, 3.0), (0.4, 10.0), (0.8, 22.0), (1.2, 30.0)],
            c,
        );
        let inland = smoothstep(-0.05, 0.35, c);
        // Low erosion = rugged mountains; high erosion = worn-down plains.
        let mountain = smoothstep(0.15, -0.55, e) * inland;
        let hills = (1.0 - mountain) * inland * smoothstep(0.6, -0.2, e);
        let peaks = r * r * r * 300.0 + r * 30.0;
        let mut height = base + mountain * peaks + hills * r * 22.0;

        // The swamp: warm, wet, low and flat. Flatten towards just above sea level.
        let swamp = smoothstep(0.35, 0.65, h) * smoothstep(-0.1, 0.25, t) * (1.0 - mountain) * smoothstep(-0.2, 0.1, c);
        height = lerp(height, SEA_LEVEL as f32 + 0.2 + d * 2.4, swamp * 0.92);

        // Small-scale roughness so nothing looks too smooth; more on mountains.
        height += d * (1.5 + mountain * 7.0 + hills * 2.0);

        // Colder with altitude.
        let t_alt = (t - (height - 40.0).max(0.0) / 220.0).clamp(-1.0, 1.0);
        let height_i = height.floor() as i32;
        let overhang = mountain * smoothstep(0.25, 0.6, r);
        let biome = self.biomes.select(t_alt, h, height_i - SEA_LEVEL);
        Column {
            height: height_i,
            climate: Climate { continentalness: c, erosion: e, ridges: r, temperature: t_alt, humidity: h, overhang },
            biome,
            land: Land::Main,
            bottom: WORLD_FLOOR,
            water: SEA_LEVEL,
            rise: rise_of(height),
        }
    }

    /// The biome at a position: a sky island's high up, open air (an `air` biome)
    /// over the void or far above the land, else the column's.
    pub fn biome_at(&self, x: i32, y: i32, z: i32) -> &Biome {
        if y > SKY_MIN - 40
            && let Some(b) = self.island_biome(x, z)
        {
            return b;
        }
        let col = self.column(x, z);
        if col.land == Land::Void || (y > SKY_MIN - 40 && y > col.height + 40) {
            let c = col.climate;
            if let Some(b) = self.biomes.select_in(Region::Air, c.temperature, c.humidity, y - SEA_LEVEL) {
                return self.biomes.get(b);
            }
        }
        self.biomes.get(col.biome)
    }

    /// The biome of the sky island over this column, if any (picked by the
    /// climate under the island's centre, so one island is one biome).
    pub fn island_biome(&self, x: i32, z: i32) -> Option<&Biome> {
        islands::island_at(self, x, z).map(|isl| self.biome_of_island(&isl))
    }

    pub(crate) fn biome_of_island(&self, isl: &islands::Island) -> &Biome {
        let c = self.terrain(isl.x, isl.z).climate;
        let i = self.biomes.select_in(Region::Sky, c.temperature, c.humidity, isl.y - SEA_LEVEL).unwrap_or(self.biomes.sky);
        self.biomes.get(i)
    }

    /// Areas of the guaranteed biomes (e.g. the fungal growth) on the main island.
    pub fn zones(&self) -> &[Zone] {
        &self.zones
    }

    /// The guaranteed biome covering this main island column, if its height fits.
    fn zone_biome(&self, x: i32, z: i32, height: i32) -> Option<usize> {
        self.zones.iter().find_map(|zn| {
            let b = self.biomes.get(zn.biome);
            if height < b.min_height || height > b.max_height {
                return None;
            }
            let (dx, dz) = ((x - zn.x) as f32, (z - zn.z) as f32);
            let wobble = 1.0 + 0.25 * self.coast.get_noise_2d(x as f32 * 6.0, z as f32 * 6.0);
            (dx * dx + dz * dz <= (zn.radius * wobble).powi(2)).then_some(zn.biome)
        })
    }

    /// Place each guaranteed biome once: dry, low ground on the main island,
    /// `near..far` blocks from spawn, with room for its whole radius.
    fn search_zones(&self) -> Vec<Zone> {
        let [sx, _, sz] = self.spawn;
        let mut out: Vec<Zone> = Vec::new();
        for (biome, g) in self.biomes.guaranteed() {
            let b = self.biomes.get(biome);
            let fits = |x: i32, z: i32| {
                let c = self.column(x, z);
                let h = c.height - SEA_LEVEL;
                c.land == Land::Main && h >= b.min_height.max(1) && h <= b.max_height
            };
            let clear = |x: i32, z: i32| out.iter().all(|o| ((o.x - x).pow(2) + (o.z - z).pow(2)) as f32 > (o.radius + g.radius).powi(2));
            let mut best: Option<(usize, i32, i32)> = None;
            for k in 0..160u64 {
                let h = util::hash2(self.seed ^ 0xF0_06, k as i32, biome as i32);
                let a = util::unit(h) * std::f32::consts::TAU;
                let r = g.near + util::unit(h.rotate_left(19)) * (g.far - g.near).max(0.0);
                let (x, z) = (sx + (a.cos() * r) as i32, sz + (a.sin() * r) as i32);
                if floating::main_edge(self, x, z) > 0.7 || !fits(x, z) || !clear(x, z) {
                    continue;
                }
                // Count how much of the area is ground the biome can cover.
                let mut good = 0;
                for i in 0..16 {
                    let t = i as f32 / 16.0 * std::f32::consts::TAU;
                    for f in [0.4, 0.8] {
                        let (px, pz) = (x + (t.cos() * g.radius * f) as i32, z + (t.sin() * g.radius * f) as i32);
                        good += fits(px, pz) as usize;
                    }
                }
                if best.is_none_or(|(n, _, _)| good > n) {
                    best = Some((good, x, z));
                }
                if good >= 26 {
                    break;
                }
            }
            // Fall back to a spot `near` blocks out so the biome always exists.
            let (x, z) = best.map(|(_, x, z)| (x, z)).unwrap_or((sx + g.near as i32, sz));
            out.push(Zone { biome, x, z, radius: g.radius });
        }
        out
    }

    /// Surface height ignoring overhangs and caves.
    pub fn surface_height(&self, x: i32, z: i32) -> i32 {
        self.column(x, z).height
    }

    /// A spawn point in the swamp, on dry ground, near the origin.
    pub fn find_spawn(&self) -> [i32; 3] {
        self.spawn
    }

    fn search_spawn(&self) -> [i32; 3] {
        let swamp = self.biomes.spawn;
        // Spiral search on a coarse grid, out to ~6 km.
        for ring in 0..200i32 {
            let r = ring * 32;
            let steps = (ring * 8).max(1);
            for s in 0..steps {
                let a = s as f32 / steps as f32 * std::f32::consts::TAU;
                let (x, z) = ((a.cos() * r as f32) as i32, (a.sin() * r as f32) as i32);
                let col = self.terrain(x, z);
                if col.biome == swamp && col.height > SEA_LEVEL && col.climate.overhang < 0.01 {
                    return [x, col.height + 1, z];
                }
            }
        }
        [0, self.terrain(0, 0).height.max(SEA_LEVEL) + 2, 0]
    }

    /// Generate one chunk.
    pub fn generate(&self, pos: ChunkPos) -> Chunk {
        let origin = pos.origin();
        let (min_y, max_y) = (origin.y, origin.y + CHUNK_SIZE_I32 - 1);

        if max_y < WORLD_FLOOR {
            return Chunk::filled(BlockId::AIR);
        }
        let island_chunk = max_y >= SKY_MIN - 80 && min_y <= SKY_MAX;
        if min_y > SKY_MAX || min_y >= WORLD_CEILING {
            return Chunk::filled(BlockId::AIR);
        }

        let mut cols = [[Column::default(); CHUNK_SIZE]; CHUNK_SIZE];
        let (mut hi, mut lo) = (i32::MIN, i32::MAX);
        for (lz, row) in cols.iter_mut().enumerate() {
            for (lx, col) in row.iter_mut().enumerate() {
                *col = self.column(origin.x + lx as i32, origin.z + lz as i32);
                if col.land != Land::Void {
                    hi = hi.max(col.height.max(col.water));
                    lo = lo.min(col.bottom);
                }
            }
        }
        // Overhangs reach at most 24 above the heightmap; trees `trees::TALLEST`.
        let top_reach = hi.saturating_add(24.max(trees::TALLEST + 2));
        let mut dense = vec![BlockId::AIR; CHUNK_VOLUME];
        let mut any = false;

        // Trees on land just past the chunk's side may still reach over the void.
        if hi == i32::MIN
            && let Some(near) = self.land_near(origin.x, origin.z)
        {
            (hi, lo) = (near.height.max(near.water), near.height - 4);
        }
        if hi > i32::MIN && min_y <= top_reach && max_y > lo {
            any = true;
            self.fill_terrain(pos, &cols, &mut dense);
            self.ores.place(self.seed, pos, &mut dense);
            trees::place(self, pos, &mut dense);
            structures::place(self, pos, &mut dense);
            plants::place(self, pos, &cols, &mut dense);
        }
        if island_chunk {
            any |= islands::place(self, pos, &mut dense);
        }
        if !any {
            return Chunk::filled(BlockId::AIR);
        }
        Chunk::from_dense(&dense)
    }

    /// Some land column within a few blocks around this chunk's columns, if any.
    fn land_near(&self, x0: i32, z0: i32) -> Option<Column> {
        const PAD: i32 = 8;
        let steps = [x0 - PAD, x0 + CHUNK_SIZE_I32 / 2, x0 + CHUNK_SIZE_I32 + PAD];
        let zsteps = [z0 - PAD, z0 + CHUNK_SIZE_I32 / 2, z0 + CHUNK_SIZE_I32 + PAD];
        zsteps.iter().flat_map(|&z| steps.iter().map(move |&x| (x, z))).map(|(x, z)| self.column(x, z)).find(|c| c.land != Land::Void)
    }

    fn solid_at(&self, x: i32, y: i32, z: i32, col: &Column) -> bool {
        if y <= col.bottom {
            return false;
        }
        if col.climate.overhang < 0.02 || (y - col.height).abs() > 22 {
            return y <= col.height;
        }
        let n = self.overhang.get_noise_3d(x as f32, y as f32 * 1.4, z as f32);
        (col.height - y) as f32 + n * 22.0 * col.climate.overhang > 0.0
    }

    fn fill_terrain(&self, pos: ChunkPos, cols: &[[Column; CHUNK_SIZE]; CHUNK_SIZE], dense: &mut [BlockId]) {
        let origin = pos.origin();
        let min_y = origin.y;
        let ids = self.ids;
        let caves = CaveField::new(self, pos);
        for lz in 0..CHUNK_SIZE {
            for lx in 0..CHUNK_SIZE {
                let col = &cols[lz][lx];
                if col.land == Land::Void {
                    continue;
                }
                let biome = self.biomes.get(col.biome);
                let (wx, wz) = (origin.x + lx as i32, origin.z + lz as i32);
                let mouth = col.land == Land::Main && self.cave_mouth.get_noise_2d(wx as f32, wz as f32) > CAVE_MOUTH;
                let layer = self.surface_layer(pos, cols, lx, lz, mouth);
                // Depth below the nearest air above, scanning down from just above the chunk.
                let mut depth = 0;
                for y in (min_y + CHUNK_SIZE_I32..min_y + CHUNK_SIZE_I32 + 4).rev() {
                    depth = if self.solid_at(wx, y, wz, col) { depth + 1 } else { 0 };
                }
                for ly in (0..CHUNK_SIZE).rev() {
                    let y = min_y + ly as i32;
                    let solid = y < WORLD_CEILING && self.solid_at(wx, y, wz, col);
                    let b = if !solid {
                        depth = 0;
                        if y == col.height + 1 && let Some(l) = layer {
                            l
                        } else if y <= col.water && y > col.bottom { ids.water } else { BlockId::AIR }
                    } else {
                        depth += 1;
                        let underwater = col.height < col.water;
                        let rock = match biome.rock {
                            Some(r) => r,
                            None if y < DEEP_LEVEL + (wx ^ wz) % 3 => ids.deeprock,
                            None => ids.stone,
                        };
                        let mut b = if depth == 1 {
                            if underwater {
                                biome.underwater
                            } else if biome.name == "highlands" && col.height > 110 {
                                ids.snow
                            } else if col.climate.overhang > 0.02 && y < col.height - 2 {
                                ids.stone // cliff faces
                            } else {
                                biome.surface
                            }
                        } else if depth <= 4 {
                            if underwater { biome.underwater } else if biome.subsurface == ids.dirt && col.climate.overhang > 0.02 { ids.stone } else { biome.subsurface }
                        } else {
                            rock
                        };
                        // Caves: carved below the surface layers, never right under the sea floor;
                        // where a cave mouth is, tunnels may break out at the surface.
                        let cover = if mouth && !underwater && y > col.water { 0 } else { 4 };
                        if depth > cover && y > col.bottom + 6 && !(underwater && y > col.height - 12) && caves.is_cave(lx, ly, lz, y, depth <= 4) {
                            b = BlockId::AIR;
                        }
                        b
                    };
                    dense[index(lx, ly, lz)] = b;
                }
            }
        }
    }

    /// The soil layer on top of this column (at `height + 1`), if any: where a
    /// neighbouring column stands taller, the ground's leftover height (`Column::rise`)
    /// becomes a layer of the surface soil, so slopes rise in quarter steps instead
    /// of whole blocks. Only on plain ground: not under water, on cliffs, snow caps or
    /// in cave mouths.
    fn surface_layer(&self, pos: ChunkPos, cols: &[[Column; CHUNK_SIZE]; CHUNK_SIZE], lx: usize, lz: usize, mouth: bool) -> Option<BlockId> {
        let col = &cols[lz][lx];
        let origin = pos.origin();
        let y = col.height + 1;
        if col.rise == 0 || mouth || col.climate.overhang > 0.02 || y <= col.water || !(origin.y..origin.y + CHUNK_SIZE_I32).contains(&y) || y >= WORLD_CEILING {
            return None;
        }
        let biome = self.biomes.get(col.biome);
        if biome.name == "highlands" && col.height > 110 {
            return None;
        }
        let layers = self.surface_layers.get(&biome.surface)?;
        let level = (1..=col.rise as usize).rev().map(|l| layers[l]).find(|b| !b.is_air())?;
        let taller = [(-1, 0), (1, 0), (0, -1), (0, 1)].iter().any(|&(dx, dz)| {
            let (nx, nz) = (lx as i32 + dx, lz as i32 + dz);
            let h = if (0..CHUNK_SIZE_I32).contains(&nx) && (0..CHUNK_SIZE_I32).contains(&nz) {
                cols[nz as usize][nx as usize].height
            } else {
                self.column(origin.x + nx, origin.z + nz).height
            };
            h > col.height
        });
        taller.then_some(level)
    }

    /// Top of the sky island over this column, if any.
    pub fn island_top(&self, x: i32, z: i32) -> Option<i32> {
        islands::top_at(self, x, z)
    }

    /// (bottom, top) of the sky island over this column, if any.
    pub fn island_span(&self, x: i32, z: i32) -> Option<(i32, i32)> {
        islands::span_at(self, x, z)
    }

    /// Is there a sky island's chest at this block?
    pub fn island_chest(&self, x: i32, y: i32, z: i32) -> bool {
        islands::chest_near(self, x, z) == Some([x, y, z])
    }
}

/// Cave noise sampled every 4 blocks and interpolated: ~50x cheaper than per block.
/// Chambers (`cheese`) open wider the deeper you go; two crossing tunnel networks
/// (where two noises are both near zero) wind between them, wider in places.
struct CaveField {
    cheese: Vec<f32>,
    /// How far inside a tunnel (below 0 = inside), the nearer of the two networks.
    tunnel: Vec<f32>,
}

const CAVE_STEP: usize = 4;
const CAVE_N: usize = CHUNK_SIZE / CAVE_STEP + 1;
/// Chambers open where `cheese` is above this near the surface ...
const CHEESE_SHALLOW: f32 = 0.62;
/// ... and above this from `CHEESE_DEEP_Y` down.
const CHEESE_DEEP: f32 = 0.47;
const CHEESE_DEEP_Y: f32 = -260.0;
/// Tunnel radius (in squared noise) where they're thinnest and widest.
const TUNNEL_THIN: f32 = 0.012;
const TUNNEL_WIDE: f32 = 0.04;
/// Cave mouths open where the mouth noise is above this (a few per square km).
const CAVE_MOUTH: f32 = 0.62;

impl CaveField {
    fn new(wg: &WorldGen, pos: ChunkPos) -> Self {
        let o = pos.origin();
        let mut cheese = vec![0.0; CAVE_N * CAVE_N * CAVE_N];
        let mut tunnel = vec![0.0; CAVE_N * CAVE_N * CAVE_N];
        for iy in 0..CAVE_N {
            for iz in 0..CAVE_N {
                for ix in 0..CAVE_N {
                    let x = (o.x + (ix * CAVE_STEP) as i32) as f32;
                    let y = (o.y + (iy * CAVE_STEP) as i32) as f32;
                    let z = (o.z + (iz * CAVE_STEP) as i32) as f32;
                    let i = ix + iz * CAVE_N + iy * CAVE_N * CAVE_N;
                    cheese[i] = wg.cheese.get_noise_3d(x, y * 1.7, z);
                    // Squashed in y, so tunnels mostly run level and slope gently.
                    let (a, b) = (wg.tunnel_a.get_noise_3d(x, y * 1.6, z), wg.tunnel_b.get_noise_3d(x, y * 1.6, z));
                    let (c, d) = (wg.tunnel_c.get_noise_3d(x, y * 1.4, z), wg.tunnel_d.get_noise_3d(x, y * 1.4, z));
                    let w = wg.cave_width.get_noise_3d(x, y, z) * 0.5 + 0.5;
                    let radius = lerp(TUNNEL_THIN, TUNNEL_WIDE, w * w);
                    tunnel[i] = (a * a + b * b).min(c * c + d * d) - radius;
                }
            }
        }
        Self { cheese, tunnel }
    }

    fn sample(field: &[f32], lx: usize, ly: usize, lz: usize) -> f32 {
        let (ix, iy, iz) = (lx / CAVE_STEP, ly / CAVE_STEP, lz / CAVE_STEP);
        let s = CAVE_STEP as f32;
        let (fx, fy, fz) = ((lx % CAVE_STEP) as f32 / s, (ly % CAVE_STEP) as f32 / s, (lz % CAVE_STEP) as f32 / s);
        let at = |x: usize, y: usize, z: usize| field[x + z * CAVE_N + y * CAVE_N * CAVE_N];
        let l = |a: f32, b: f32, t: f32| a + (b - a) * t;
        let x00 = l(at(ix, iy, iz), at(ix + 1, iy, iz), fx);
        let x10 = l(at(ix, iy + 1, iz), at(ix + 1, iy + 1, iz), fx);
        let x01 = l(at(ix, iy, iz + 1), at(ix + 1, iy, iz + 1), fx);
        let x11 = l(at(ix, iy + 1, iz + 1), at(ix + 1, iy + 1, iz + 1), fx);
        l(l(x00, x10, fy), l(x01, x11, fy), fz)
    }

    /// Open cave at this cell (world height `y`). `shallow` = within the surface
    /// layers (only at a cave mouth): tunnels only, no chambers caving the ground in.
    fn is_cave(&self, lx: usize, ly: usize, lz: usize, y: i32, shallow: bool) -> bool {
        if Self::sample(&self.tunnel, lx, ly, lz) < 0.0 {
            return true;
        }
        let thr = lerp(CHEESE_SHALLOW, CHEESE_DEEP, smoothstep(0.0, CHEESE_DEEP_Y, y as f32));
        !shallow && Self::sample(&self.cheese, lx, ly, lz) > thr
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use voxel::TileSheet;

    pub(crate) fn wg() -> WorldGen {
        let tiles = TileSheet::from_ron(include_str!("../../../assets/textures/blocks.ron")).unwrap();
        let reg = BlockRegistry::from_ron(include_str!("../../../assets/data/blocks.ron"), &tiles).unwrap();
        WorldGen::new(42, &reg, include_str!("../../../assets/data/biomes.ron")).unwrap()
    }

    #[test]
    fn deterministic() {
        let g = wg();
        let p = ChunkPos::new(3, 0, -2);
        assert_eq!(g.generate(p).to_dense(), g.generate(p).to_dense());
    }

    #[test]
    fn the_pocket_is_clear_of_the_main_island() {
        let tiles = TileSheet::from_ron(include_str!("../../../assets/textures/blocks.ron")).unwrap();
        let reg = BlockRegistry::from_ron(include_str!("../../../assets/data/blocks.ron"), &tiles).unwrap();
        for seed in [1, 7, 42, 99, 1234, 98765] {
            let g = WorldGen::new(seed, &reg, include_str!("../../../assets/data/biomes.ron")).unwrap();
            let (cx, cz) = g.island_center();
            for (x, z) in [(-1, -1), (-1, 1), (1, -1), (1, 1), (0, 1), (1, 0)] {
                let (px, pz) = (POCKET[0] + x * delve::POCKET_HALF, POCKET[2] + z * delve::POCKET_HALF);
                assert_eq!(g.column(px, pz).land, Land::Void, "seed {seed}: pocket edge ({px}, {pz}) on land (island at {cx}, {cz})");
            }
            let (dx, dz) = ((POCKET[0] - cx) as f32, (POCKET[2] - cz) as f32);
            assert!((dx * dx + dz * dz).sqrt() > floating::MAIN_RADIUS * 1.2 + delve::POCKET_HALF as f32 * 1.42, "seed {seed}: spawn {cx}, {cz} too near the pocket");
        }
    }

    #[test]
    fn the_astral_region_is_clear_of_the_islands() {
        let tiles = TileSheet::from_ron(include_str!("../../../assets/textures/blocks.ron")).unwrap();
        let reg = BlockRegistry::from_ron(include_str!("../../../assets/data/blocks.ron"), &tiles).unwrap();
        for seed in [1, 7, 42, 1234] {
            let g = WorldGen::new(seed, &reg, include_str!("../../../assets/data/biomes.ron")).unwrap();
            for (x, z) in [(-1, -1), (-1, 1), (1, -1), (1, 1), (0, 0), (0, 1), (1, 0)] {
                let (px, pz) = (ASTRAL[0] + x * astral::ASTRAL_HALF, ASTRAL[2] + z * astral::ASTRAL_HALF);
                assert_eq!(g.column(px, pz).land, Land::Void, "seed {seed}: astral ({px}, {pz}) on land");
                assert!(!in_pocket(px, pz));
            }
        }
    }

    #[test]
    fn you_land_on_solid_ground_in_the_astral_plane() {
        let g = wg();
        let theme = g.delves.theme_named("flooded_crypt").unwrap();
        let area = Area::new(g.seed(), 2, 1, theme);
        let at = |p: [f32; 3], dy: i32| {
            let b = voxel::BlockPos::new(p[0].floor() as i32, p[1] as i32 + dy, p[2].floor() as i32);
            let o = b.chunk().origin();
            g.generate_astral(b.chunk(), Some(&area)).get((b.x - o.x) as usize, (b.y - o.y) as usize, (b.z - o.z) as usize)
        };
        for p in [area.entry(), Area::flame(&area.start()).expect("the start flame")] {
            assert!(!at(p, -1).is_air() && at(p, 0).is_air() && at(p, 1).is_air(), "{p:?}");
        }
        // A bridge leads off the start island.
        let s = area.start();
        let n = area.neighbours(s.cell)[0];
        let mid = [(s.x + n.x) as f32 / 2.0 + 0.5, (astral::bridge_y(&s, &n, 0.5) + 1) as f32, (s.z + n.z) as f32 / 2.0 + 0.5];
        assert!(!at(mid, -1).is_air(), "bridge deck at {mid:?}");
        // Nothing when no area is open.
        assert_eq!(g.generate_astral(voxel::BlockPos::new(ASTRAL[0], ASTRAL[1], ASTRAL[2]).chunk(), None).is_uniform(), Some(BlockId::AIR));
    }

    #[test]
    fn the_flooded_crypt_stands_its_pillars_in_poison_water() {
        let g = wg();
        let theme = g.delves.theme_named("flooded_crypt").unwrap();
        let sea = g.delves.themes[theme].sea.as_ref().expect("the crypt has a sea");
        let area = Area::new(g.seed(), 2, 1, theme).with_sea(Some(sea));
        let l = area.sea.unwrap();
        let at = |x: i32, y: i32, z: i32| {
            let b = voxel::BlockPos::new(x, y, z);
            let o = b.chunk().origin();
            g.generate_astral(b.chunk(), Some(&area)).get((b.x - o.x) as usize, (b.y - o.y) as usize, (b.z - o.z) as usize)
        };
        // You still land on the start island.
        let e = area.entry();
        let s = area.start();
        assert!(at(e[0].floor() as i32, s.top, e[2].floor() as i32) != BlockId::AIR && at(e[0].floor() as i32, s.top + 1, e[2].floor() as i32).is_air());
        let (mut lows, mut plain) = (0, 0);
        for cz in -3..=3 {
            for cx in -3..=3 {
                let i = area.isle(cx, cz).unwrap();
                // Every island is a pillar standing on the bed, dry on top.
                for y in [l.bed + 1, l.surface, i.top] {
                    let b = at(i.x, y, i.z);
                    assert!(!b.is_air() && b != l.water, "{i:?} at y {y}");
                }
                assert!(at(i.x, i.top + 1, i.z) != l.water);
                if i.kind == IsleKind::Plain {
                    plain += 1;
                    if i.low {
                        lows += 1;
                        assert_eq!(i.top, l.low_top);
                        assert!(area.house(&i).is_none(), "no house on a low pillar");
                    }
                } else {
                    assert!(!i.low);
                }
                // Open sea between islands: the bed, water up to the surface, air over it.
                let (x, z) = (i.x + astral::CELL / 2, i.z + 3);
                if area.is_sea(x as f32 + 0.5, z as f32 + 0.5) {
                    assert_eq!(at(x, l.bed, z), l.bed_block);
                    assert_eq!(at(x, l.bed + 1, z), l.water);
                    assert_eq!(at(x, l.surface, z), l.water);
                    assert!(at(x, l.surface + 1, z) != l.water);
                }
            }
        }
        assert!(lows > 3 && lows < plain, "{lows} low of {plain}");
        assert!(!area.is_sea(s.x as f32, s.z as f32));
        // The jungle keeps its void.
        let jungle = Area::new(g.seed(), 1, 1, g.delves.theme_named("jungle").unwrap());
        assert!(jungle.sea.is_none() && !jungle.is_sea(s.x as f32 + 40.0, s.z as f32));
    }

    #[test]
    fn the_jungle_grows_giant_trees_and_hanging_vines() {
        let g = wg();
        let theme = g.delves.theme_named("jungle").unwrap();
        let flora = g.delves.themes[theme].def.astral.clone().unwrap();
        let area = Area::new(g.seed(), 1, 1, theme);
        let at = |x: i32, y: i32, z: i32| {
            let b = voxel::BlockPos::new(x, y, z);
            let o = b.chunk().origin();
            g.generate_astral(b.chunk(), Some(&area)).get((b.x - o.x) as usize, (b.y - o.y) as usize, (b.z - o.z) as usize)
        };
        let s = area.start();
        // You still land on open ground beside the flame.
        let e = area.entry();
        assert!(at(e[0].floor() as i32, s.top, e[2].floor() as i32) != BlockId::AIR && at(e[0].floor() as i32, s.top + 1, e[2].floor() as i32).is_air());
        let mut trunks = 0;
        let mut vines = 0;
        for cz in -2..=2 {
            for cx in -2..=2 {
                let Some(isle) = area.isle(cx, cz) else { continue };
                for t in area.trees(&isle, &flora) {
                    assert_eq!(at(t.x, t.top(), t.z), g.delves.themes[theme].flora.as_ref().unwrap().log, "{t:?}");
                    trunks += 1;
                }
                for st in area.strands(&isle, &flora).into_iter().take(6) {
                    let b = at(st.x, st.bottom(), st.z);
                    vines += (b == g.ids.hanging_vine) as usize;
                }
            }
        }
        assert!(trunks > 15, "{trunks} trees");
        assert!(vines > 10, "{vines} vines");
    }

    #[test]
    fn abandoned_houses_have_a_chest_a_door_and_room_for_the_alchemy_station() {
        let g = wg();
        let theme = g.delves.theme_named("flooded_crypt").unwrap();
        let area = Area::new(g.seed(), 2, 1, theme);
        let at = |x: i32, y: i32, z: i32| {
            let b = voxel::BlockPos::new(x, y, z);
            let o = b.chunk().origin();
            g.generate_astral(b.chunk(), Some(&area)).get((b.x - o.x) as usize, (b.y - o.y) as usize, (b.z - o.z) as usize)
        };
        let houses = area.houses_near(ASTRAL[0] as f32, ASTRAL[2] as f32, 6);
        assert!(!houses.is_empty());
        for h in houses {
            let [cx, cy, cz] = h.chest();
            assert_eq!(at(cx, cy, cz), g.ids.chest, "{h:?}");
            let (dx, dz) = h.at(0, -astral::HOUSE_HALF);
            assert!(at(dx, h.top + 1, dz).is_air() && at(dx, h.top + 2, dz).is_air(), "doorway open");
            let k = h.alchemy();
            for (ox, oz) in [(-0.7, -0.7), (0.7, 0.7), (-0.7, 0.7), (0.7, -0.7)] {
                let (x, z) = ((k[0] + ox).floor() as i32, (k[2] + oz).floor() as i32);
                assert!(at(x, h.top + 1, z).is_air(), "alchemy station's room at {x} {z}");
                assert!(!at(x, h.top, z).is_air(), "floor under the alchemy station");
            }
        }
    }

    #[test]
    fn high_sky_and_the_void_are_air() {
        let g = wg();
        assert_eq!(g.generate(ChunkPos::new(0, 40, 0)).is_uniform(), Some(BlockId::AIR));
        assert_eq!(g.generate(ChunkPos::new(0, 32, 0)).is_uniform(), Some(BlockId::AIR));
        assert_eq!(g.generate(ChunkPos::new(0, WORLD_FLOOR.div_euclid(32) - 1, 0)).is_uniform(), Some(BlockId::AIR));
        // Under the middle of the island, well below its underside: open air.
        let (cx, cz) = g.island_center();
        let below = (floating::CORE_DEPTH as i32 + 200).div_euclid(32);
        assert_eq!(g.generate(ChunkPos::new(cx.div_euclid(32), -below - 2, cz.div_euclid(32))).is_uniform(), Some(BlockId::AIR));
    }

    #[test]
    fn swamp_has_twigs_vines_and_pebbles() {
        let g = wg();
        let [sx, sy, sz] = g.find_spawn();
        let (mut twigs, mut vines, mut pebbles) = (0, 0, 0);
        for cz in -2..=2 {
            for cx in -2..=2 {
                for cy in -1..=0 {
                    let p = ChunkPos::new(sx.div_euclid(32) + cx, sy.div_euclid(32) + cy, sz.div_euclid(32) + cz);
                    for b in g.generate(p).to_dense() {
                        twigs += g.ids.twig.contains(&b) as u32;
                        vines += g.ids.vine.contains(&b) as u32;
                        pebbles += (b == g.ids.pebble) as u32;
                    }
                }
            }
        }
        assert!(twigs > 5 && vines > 10 && pebbles > 3, "twigs {twigs}, vines {vines}, pebbles {pebbles}");
    }

    #[test]
    fn main_island_is_two_to_three_miles_across() {
        let g = wg();
        let (cx, cz) = g.island_center();
        assert_eq!(g.column(cx, cz).land, Land::Main);
        let reach = |dx: i32, dz: i32| (1..).map(|i| i * 4).find(|d| floating::main_edge(&g, cx + dx * d, cz + dz * d) >= 1.0).unwrap();
        // A mile is 1609 blocks.
        for (w, axis) in [(reach(1, 0) + reach(-1, 0), "x"), (reach(0, 1) + reach(0, -1), "z")] {
            assert!((3219..=4828).contains(&w), "{w} blocks across along {axis}");
        }
        // Past the coast (and not on an outer island): nothing.
        let out = cx + reach(1, 0) + 16;
        let col = g.column(out, cz);
        assert!(col.land != Land::Main, "past the coast is still main island");
    }

    #[test]
    fn coast_holds_its_seas() {
        let g = wg();
        let (cx, cz) = g.island_center();
        for s in 0..360 {
            let a = s as f32 / 360.0 * std::f32::consts::TAU;
            for d in (1800..2400).step_by(4) {
                let (x, z) = (cx + (a.cos() * d as f32) as i32, cz + (a.sin() * d as f32) as i32);
                if (0.97..1.0).contains(&floating::main_edge(&g, x, z)) {
                    let h = g.column(x, z).height;
                    assert!(h >= SEA_LEVEL + 2, "coast at ({x}, {z}) is {h}, below the sea");
                }
            }
        }
    }

    #[test]
    fn underside_is_a_bowl_hung_with_drips() {
        let g = wg();
        let (cx, cz) = g.island_center();
        let middle = g.column(cx, cz).bottom;
        assert!((-460..=-280).contains(&middle), "middle underside at {middle}");
        let near_coast = g.column(cx + 1700, cz).bottom;
        assert!(near_coast > middle + 80, "underside rises towards the coast ({near_coast} vs {middle})");
        // Drips and lobes: the underside of a patch is far from flat.
        let (mut lo, mut hi) = (i32::MAX, i32::MIN);
        for z in (0..96).step_by(2) {
            for x in (0..96).step_by(2) {
                let b = g.column(cx + 300 + x, cz + z).bottom;
                lo = lo.min(b);
                hi = hi.max(b);
            }
        }
        assert!(hi - lo > 40, "underside spans {lo}..{hi}");
        // The generated blocks match the column: air under the underside, ground above it.
        let (x, z) = (cx + 300, cz);
        let col = g.column(x, z);
        let p = ChunkPos::new(x.div_euclid(32), col.bottom.div_euclid(32), z.div_euclid(32));
        let c = g.generate(p).to_dense();
        let (lx, lz, ly) = (x.rem_euclid(32) as usize, z.rem_euclid(32) as usize, col.bottom.rem_euclid(32) as usize);
        assert!(c[index(lx, ly, lz)].is_air(), "underside block is air");
        if ly + 1 < CHUNK_SIZE {
            assert!(!c[index(lx, ly + 1, lz)].is_air(), "block above the underside is solid");
        }
    }

    #[test]
    fn islands_float_in_the_distance() {
        let g = wg();
        let (cx, cz) = g.island_center();
        let mut outer = 0;
        for z in (-6000..6000).step_by(40) {
            for x in (-6000..6000).step_by(40) {
                let col = g.column(cx + x, cz + z);
                if col.land == Land::Outer {
                    outer += 1;
                    assert!(((x * x + z * z) as f32).sqrt() > MAIN_RADIUS * 1.1, "outer island at ({x}, {z}) overlaps the main one");
                    assert!(col.bottom < col.height && col.height < SKY_MIN, "outer island column {} .. {}", col.bottom, col.height);
                }
            }
        }
        assert!(outer > 200, "only {outer} sampled outer island columns");
    }

    #[test]
    fn the_far_reach_is_a_quarter_of_the_main_island_with_four_biomes() {
        let tiles = voxel::TileSheet::from_ron(include_str!("../../../assets/textures/blocks.ron")).unwrap();
        let reg = voxel::BlockRegistry::from_ron(include_str!("../../../assets/data/blocks.ron"), &tiles).unwrap();
        for seed in [1u64, 7, 42, 99, 1234] {
            let g = WorldGen::new(seed, &reg, include_str!("../../../assets/data/biomes.ron")).unwrap();
            let f = g.far();
            let (cx, cz) = g.island_center();
            let d = (((f.x - cx) as f32).powi(2) + ((f.z - cz) as f32).powi(2)).sqrt();
            assert!(d > floating::MAIN_RADIUS * 1.14 + floating::FAR_RADIUS * 1.12 + 500.0, "seed {seed}: open sky between the islands");
            assert_eq!(g.column(f.x, f.z).land, Land::Far);
            // Clear of the dungeon pocket and the astral region.
            for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (-1, -1), (1, -1), (-1, 1)] {
                let r = (floating::FAR_RADIUS * 1.15) as i32;
                let (x, z) = (f.x + dx * r, f.z + dz * r);
                assert!(!in_pocket(x, z) && !in_astral(x, z), "seed {seed}: Far Reach edge ({x}, {z}) in a special region");
            }
            // About half the main island's radius: a quarter of its area.
            let reach = |dx: i32, dz: i32| (1..).map(|i| i * 8).find(|r| g.column(f.x + dx * r, f.z + dz * r).land != Land::Far).unwrap() as f32;
            for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let r = reach(dx, dz);
                assert!((850.0..1150.0).contains(&r), "seed {seed}: radius {r}");
            }
            // One biome per quarter (north = -z), and floating: open air under it.
            for (q, (dx, dz)) in [(0, -1), (1, 0), (0, 1), (-1, 0)].into_iter().enumerate() {
                let c = g.column(f.x + dx * 500, f.z + dz * 500);
                assert_eq!(c.land, Land::Far);
                assert_eq!(c.biome, g.biomes.far[q], "seed {seed}: quarter {q}");
                assert!(c.bottom > WORLD_FLOOR && c.bottom < c.height - 20, "seed {seed}: an underside");
                assert!(c.height < 200, "under the cloud decks");
            }
            let names: std::collections::HashSet<_> = g.biomes.far.iter().map(|b| g.biomes.get(*b).name.clone()).collect();
            assert_eq!(names.len(), 4);
        }
    }

    #[test]
    fn far_reach_quarters_blend_only_at_their_borders() {
        let n = far_quarters(0.0, -100.0, 0.0);
        assert!((n[0] - 1.0).abs() < 1e-4, "{n:?}");
        let e = far_quarters(100.0, 0.0, 0.0);
        assert!((e[1] - 1.0).abs() < 1e-4, "{e:?}");
        let border = far_quarters(100.0, -100.0, 0.0);
        assert!((border[0] - 0.5).abs() < 0.01 && (border[1] - 0.5).abs() < 0.01, "{border:?}");
        for (x, z) in [(3.0, 7.0), (-50.0, 2.0), (9.0, 9.0)] {
            assert!((far_quarters(x, z, 0.3).iter().sum::<f32>() - 1.0).abs() < 1e-4);
        }
    }

    #[test]
    fn far_reach_biomes_grow_their_own_trees() {
        let g = wg();
        let f = g.far();
        for (q, (dx, dz)) in [(0, -1), (1, 0), (0, 1), (-1, 0)].into_iter().enumerate() {
            let want = match q {
                0 => g.ids.lanternwood_log,
                1 => g.ids.bone_block,
                2 => g.ids.basalt,
                _ => g.ids.coral_branch,
            };
            let mut found = false;
            'look: for k in 0..40 {
                let (x, z) = (f.x + dx * 400 + (k % 8) * 32, f.z + dz * 400 + (k / 8) * 32);
                let h = g.column(x, z).height;
                for cy in [h.div_euclid(32), h.div_euclid(32) + 1] {
                    let chunk = g.generate(voxel::ChunkPos { x: x.div_euclid(32), y: cy, z: z.div_euclid(32) });
                    if chunk.to_dense().contains(&want) {
                        found = true;
                        break 'look;
                    }
                }
            }
            assert!(found, "quarter {q} has its trees");
        }
    }

    #[test]
    fn spawn_is_in_the_swamp() {
        let g = wg();
        let [x, y, z] = g.find_spawn();
        assert_eq!(g.biome_at(x, y, z).name, "great_swamp");
        assert!(y >= SEA_LEVEL);
    }

    #[test]
    fn world_has_variety() {
        // Over the main island, expect seas, mountains and several biomes.
        let g = wg();
        let (cx, cz) = g.island_center();
        let (mut lo, mut hi) = (i32::MAX, i32::MIN);
        let mut seen = std::collections::HashSet::new();
        for z in (-1600..1600).step_by(25) {
            for x in (-1600..1600).step_by(25) {
                if x * x + z * z > 1500 * 1500 {
                    continue;
                }
                let c = g.column(cx + x, cz + z);
                assert_eq!(c.land, Land::Main);
                lo = lo.min(c.height);
                hi = hi.max(c.height);
                seen.insert(c.biome);
            }
        }
        assert!(lo < -20, "deep water exists (lowest {lo})");
        assert!(hi > 150, "tall mountains exist (highest {hi})");
        assert!(seen.len() >= 6, "at least six biomes, saw {}", seen.len());
    }

    #[test]
    fn slopes_climb_in_soil_layers() {
        let tiles = TileSheet::from_ron(include_str!("../../../assets/textures/blocks.ron")).unwrap();
        let reg = BlockRegistry::from_ron(include_str!("../../../assets/data/blocks.ron"), &tiles).unwrap();
        let g = wg();
        let (cx, cz) = g.island_center();
        let (mut layers, mut flat_tops) = (0, 0);
        let mut chunks = std::collections::HashMap::new();
        for dx in -96..96 {
            for dz in -96..96 {
                let (x, z) = (cx + dx, cz + dz);
                let col = g.column(x, z);
                if col.land == Land::Void || col.height + 1 <= col.water {
                    continue;
                }
                let y = col.height + 1;
                let pos = ChunkPos::new(x.div_euclid(32), y.div_euclid(32), z.div_euclid(32));
                let chunk = chunks.entry(pos).or_insert_with(|| g.generate(pos));
                let b = chunk.get(x.rem_euclid(32) as usize, y.rem_euclid(32) as usize, z.rem_euclid(32) as usize);
                let d = reg.get(b);
                if d.shape == voxel::Shape::Layer && d.material == "soil" {
                    layers += 1;
                    assert_eq!(d.level, col.rise, "layer at {x},{z} is as high as the ground's rise");
                    let taller = [(-1, 0), (1, 0), (0, -1), (0, 1)].iter().any(|&(a, c)| g.column(x + a, z + c).height > col.height);
                    assert!(taller, "a layer at {x},{z} sits at the foot of a step");
                } else if col.rise > 0 {
                    flat_tops += 1;
                }
            }
        }
        assert!(layers > 200, "slopes near spawn have soil layers ({layers})");
        assert!(flat_tops > 0, "level ground keeps whole blocks");
    }

    #[test]
    fn caves_exist_underground() {
        let g = wg();
        let (cx, cz) = g.island_center();
        let mut air = 0;
        for x in -4..4 {
            for z in -4..4 {
                let c = g.generate(ChunkPos::new(cx.div_euclid(32) + x, -2, cz.div_euclid(32) + z)).to_dense();
                air += c.iter().filter(|b| b.is_air()).count();
            }
        }
        assert!(air > 1000, "some cave air between y -64 and -33 ({air})");
    }

    #[test]
    fn fungal_growth_on_every_main_island() {
        let tiles = TileSheet::from_ron(include_str!("../../../assets/textures/blocks.ron")).unwrap();
        let reg = BlockRegistry::from_ron(include_str!("../../../assets/data/blocks.ron"), &tiles).unwrap();
        for seed in [1u64, 42, 777, 9001, 123456] {
            let g = WorldGen::new(seed, &reg, include_str!("../../../assets/data/biomes.ron")).unwrap();
            let z = g.zones().iter().find(|z| g.biomes.get(z.biome).name == "fungal_growth").expect("fungal zone");
            let r = z.radius as i32;
            let mut fungal = 0;
            for dz in (-r..=r).step_by(8) {
                for dx in (-r..=r).step_by(8) {
                    let c = g.column(z.x + dx, z.z + dz);
                    if c.land == Land::Main && g.biomes.get(c.biome).name == "fungal_growth" {
                        fungal += 1;
                    }
                }
            }
            assert!(fungal > 150, "seed {seed}: only {fungal} fungal samples at {:?}", (z.x, z.z));
        }
    }

    #[test]
    fn crystal_grove_on_every_main_island_with_its_trees_and_spires() {
        let tiles = TileSheet::from_ron(include_str!("../../../assets/textures/blocks.ron")).unwrap();
        let reg = BlockRegistry::from_ron(include_str!("../../../assets/data/blocks.ron"), &tiles).unwrap();
        for seed in [1u64, 42, 777] {
            let g = WorldGen::new(seed, &reg, include_str!("../../../assets/data/biomes.ron")).unwrap();
            let z = g.zones().iter().find(|z| g.biomes.get(z.biome).name == "crystal_grove").expect("crystal zone");
            let fungal = g.zones().iter().find(|z| g.biomes.get(z.biome).name == "fungal_growth").unwrap();
            let apart = (((z.x - fungal.x).pow(2) + (z.z - fungal.z).pow(2)) as f32).sqrt();
            assert!(apart > z.radius + fungal.radius, "seed {seed}: zones overlap");
            let r = z.radius as i32;
            let mut grove = 0;
            for dz in (-r..=r).step_by(8) {
                for dx in (-r..=r).step_by(8) {
                    let c = g.column(z.x + dx, z.z + dz);
                    if c.land == Land::Main && g.biomes.get(c.biome).name == "crystal_grove" {
                        grove += 1;
                    }
                }
            }
            assert!(grove > 120, "seed {seed}: only {grove} grove samples at {:?}", (z.x, z.z));
        }
        // Its chunks hold silverwood and star crystal.
        let g = WorldGen::new(1, &reg, include_str!("../../../assets/data/biomes.ron")).unwrap();
        let z = g.zones().iter().find(|z| g.biomes.get(z.biome).name == "crystal_grove").unwrap();
        let (wood, crystal) = (reg.expect("silverwood_log"), reg.expect("star_crystal"));
        let (mut woods, mut crystals) = (0, 0);
        for cz in -3..3 {
            for cx in -3..3 {
                let h = g.column(z.x + cx * 32, z.z + cz * 32).height;
                for cy in [h.div_euclid(32), h.div_euclid(32) + 1] {
                    let c = g.generate(ChunkPos::new(z.x.div_euclid(32) + cx, cy, z.z.div_euclid(32) + cz)).to_dense();
                    woods += c.iter().filter(|b| **b == wood).count();
                    crystals += c.iter().filter(|b| **b == crystal).count();
                }
            }
        }
        assert!(woods > 0 && crystals > 0, "silverwood {woods}, crystal {crystals}");
    }

    #[test]
    fn open_air_and_sky_islands_have_their_own_biomes() {
        let g = wg();
        let (cx, cz) = g.island_center();
        // Far past the coast: open air.
        let mut void = None;
        for d in (2400..6000).step_by(40) {
            if g.column(cx + d, cz).land == Land::Void {
                void = Some(cx + d);
                break;
            }
        }
        let vx = void.expect("void past the coast");
        assert_eq!(g.biome_at(vx, 100, cz).name, "open_sky");
        // High above the ground with no island there: open air too.
        let (x, _, z) = (cx, 0, cz);
        if g.island_top(x, z).is_none() {
            assert_eq!(g.biome_at(x, SKY_MAX, z).name, "open_sky");
        }
        // On a sky island: its sky biome.
        'found: for gz in (-2000..2000).step_by(16) {
            for gx in (-2000..2000).step_by(16) {
                if let Some(top) = g.island_top(cx + gx, cz + gz) {
                    assert_eq!(g.biome_at(cx + gx, top + 1, cz + gz).name, "skyreach");
                    break 'found;
                }
            }
        }
    }
}

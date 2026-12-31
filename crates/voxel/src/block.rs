//! Block ids and the data-driven block registry (`assets/data/blocks.ron`).

use serde::Deserialize;
use std::collections::HashMap;

use crate::{Face, TileSheet};

/// A block type. Index into the registry. `BlockId::AIR` is always 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BlockId(pub u16);

impl BlockId {
    pub const AIR: BlockId = BlockId(0);

    pub fn is_air(self) -> bool {
        self == Self::AIR
    }
}

/// One entry of `blocks.ron`.
#[derive(Debug, Clone, Deserialize)]
struct BlockSpec {
    name: String,
    #[serde(default)]
    top: Option<String>,
    #[serde(default)]
    bottom: Option<String>,
    #[serde(default)]
    side: Option<String>,
    #[serde(default = "yes")]
    solid: bool,
    #[serde(default = "yes")]
    opaque: bool,
    #[serde(default)]
    translucent: bool,
    #[serde(default)]
    foliage: bool,
    #[serde(default = "one")]
    hardness: f32,
    #[serde(default = "generic")]
    material: String,
    #[serde(default)]
    shape: Shape,
    /// For vines and twigs: the side of the cell they cling to.
    #[serde(default)]
    attach: Option<Side>,
    /// For `shape: model`: which box model it is drawn as.
    #[serde(default)]
    model: Option<Model>,
    /// Block light it gives off, 0..=15 (torches, campfires).
    #[serde(default)]
    light: u8,
    /// For `shape: layer`: how many eighths of the cell it fills (1..=8).
    #[serde(default)]
    level: u8,
    /// Logs: the way the grain runs (y = standing, x/z = lying on its side).
    #[serde(default)]
    axis: Axis,
    /// Part of a tree or giant mushroom (`trunk` holds it up, `crown` hangs off
    /// it); a trunk cut through topples the lot (`crate::fell`).
    #[serde(default)]
    tree: Option<TreePart>,
    /// Dug by hand (or a tool not made for its material), it doesn't go at once:
    /// it turns into this block, a lower layer of itself (dirt -> dirt_layer_6 -> ...).
    #[serde(default)]
    dig_to: Option<String>,
    /// Left open to the sky next to grass, it grows this grass-topped version
    /// of itself, the same height (dirt -> grass, dirt_layer_4 -> grass_layer_4).
    #[serde(default)]
    regrows: Option<String>,
    /// Ore: the rock it sits in, whose tile shows round the ore chunks when it's chipped (default stone).
    #[serde(default)]
    rock: Option<String>,
    /// Walking speed while you stand in it (brush), 0..1 (default 1).
    #[serde(default = "one")]
    slows: f32,
    /// For snow layers: plants and pebbles can stand in it (the registry adds a
    /// `<layer>+<detail>` block for each pair; see `BlockDef::inside`).
    #[serde(default)]
    fills_around: bool,
}

/// The direction a log's grain runs: its end tiles (`top`) face both ways along it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Axis {
    X,
    #[default]
    Y,
    Z,
}

impl Axis {
    pub fn index(self) -> usize {
        match self {
            Axis::X => 0,
            Axis::Y => 1,
            Axis::Z => 2,
        }
    }
}

/// What a block is to a tree (see `tree` in blocks.ron).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TreePart {
    /// Logs and stems: they hold the tree up and fall with it.
    Trunk,
    /// Leaves and caps: they fall with the trunk nearest them.
    Crown,
}

/// Small furniture drawn as a few boxes in the chunk's detail mesh
/// (`shape: model`); their facing comes from the solid blocks beside them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Model {
    Chair,
    Table,
    /// A door panel across the gap between two walls.
    Door,
    /// The same door swung open against its hinge side.
    DoorOpen,
    /// A plank chest: an open box with a lid on it.
    Chest,
    /// The chest without its lid (while the game swings the lid up).
    ChestOpen,
    /// An iron chain hanging down the middle of the cell.
    Chain,
    /// A round-ish barrel: two crossed upright boxes (side tile) under a lid (top tile).
    Barrel,
    /// A standing log with a stepped wedge chopped into one side, `depth`
    /// eighths deep (made by the registry for every standing trunk block;
    /// see [`Notch`]).
    Notch { side: Side, depth: u8 },
    /// A stone or ore block with chunks chipped out of `face`, `depth`
    /// stages in (made by the registry; see [`Chip`]).
    #[serde(skip)]
    Chips { face: Face, depth: u8 },
}

/// Stages of chunks a pick knocks out of a stone or ore block, a few more
/// each; the blow after the last breaks it.
pub const CHIP_STAGES: u8 = 7;

/// A stone or ore block with chunks chipped out of it: which face, how far
/// (1..=[`CHIP_STAGES`]) and the plain block it was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chip {
    pub face: Face,
    pub stage: u8,
    pub base: BlockId,
}

/// Stages of the wedge an axe chops into a standing trunk block, one eighth
/// deeper each; the blow after the last cuts it through.
pub const NOTCH_STAGES: u8 = 7;

/// A standing trunk block with a wedge chopped into it: which side, how deep
/// (1..=[`NOTCH_STAGES`]) and the plain log it was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Notch {
    pub side: Side,
    pub stage: u8,
    pub base: BlockId,
}

/// One of the four sides of a cell (north is -Z, east is +X).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    North,
    South,
    East,
    West,
}

impl Side {
    pub const ALL: [Side; 4] = [Side::North, Side::South, Side::East, Side::West];

    /// The side a horizontal step points to (`None` for up, down or diagonals).
    pub fn from_offset(d: [i32; 3]) -> Option<Side> {
        Side::ALL.into_iter().find(|s| s.offset() == d)
    }

    pub fn name(self) -> &'static str {
        match self {
            Side::North => "north",
            Side::South => "south",
            Side::East => "east",
            Side::West => "west",
        }
    }

    /// Step from the cell to the neighbour on this side.
    pub fn offset(self) -> [i32; 3] {
        match self {
            Side::North => [0, 0, -1],
            Side::South => [0, 0, 1],
            Side::East => [1, 0, 0],
            Side::West => [-1, 0, 0],
        }
    }
}

fn one() -> f32 {
    1.0
}

fn generic() -> String {
    "generic".into()
}

/// How a block is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Shape {
    /// A full textured cube, meshed with the chunk.
    #[default]
    Cube,
    /// Not meshed with the chunk; the game draws it as its own small model
    /// (and gives it a light).
    Torch,
    /// Two crossed see-through quads (grass, reeds, ferns), meshed with the
    /// chunk into their own mesh; the top sways in the wind.
    Plant,
    /// A flat hanging panel against one side of the cell (`attach`); its lower
    /// edge sways. Held up by what it clings to, or by the same vine above.
    Vine,
    /// A short stick poking out of the side it's attached to (`attach`), such
    /// as a twig on a trunk. Snaps off by hand.
    Twig,
    /// A small stone lying on the block below.
    Pebble,
    /// Furniture (`model`: chair, table, door): a few boxes meshed with the
    /// details; it collides as a whole block if `solid`.
    Model,
    /// A flat layer on the block below, `level` eighths of the cell high:
    /// snow cover (drawn with the details) and puddles (`translucent`, drawn
    /// with the water). See `game::cover`.
    Layer,
    /// A strand hanging free down the middle of the cell (rope, hanging
    /// vine), held up by the block above or the strand above. Not meshed with
    /// the chunk: the game draws each column of them as one swinging strand
    /// (`game::rope`).
    Rope,
}

impl Shape {
    /// Small details drawn with the plants mesh (not full cubes, not torches).
    pub fn is_detail(self) -> bool {
        matches!(self, Shape::Plant | Shape::Vine | Shape::Twig | Shape::Pebble)
    }
}

fn yes() -> bool {
    true
}

/// A resolved block definition.
#[derive(Debug, Clone)]
pub struct BlockDef {
    pub name: String,
    /// Texture layer per face, indexed by [`crate::Face`] order: +X, -X, +Y, -Y, +Z, -Z.
    pub textures: [u32; 6],
    pub solid: bool,
    pub opaque: bool,
    /// Drawn in the blended pass (water, ice).
    pub translucent: bool,
    /// Takes the season's colour (autumn leaves, winter frost): every face of a
    /// non-opaque block such as leaves, only the top of an opaque one such as grass.
    pub foliage: bool,
    /// Seconds to break with bare hands, before tool and material speeds.
    pub hardness: f32,
    /// Material class tools are rated against ("stone", "wood", "soil", ...).
    pub material: String,
    pub shape: Shape,
    /// Vines and twigs: the side they cling to.
    pub attach: Option<Side>,
    /// `shape: model`: which model.
    pub model: Option<Model>,
    /// Block light it gives off, 0..=15 (see `crate::light`).
    pub light: u8,
    /// `shape: layer`: eighths of the cell filled, 1..=8 (0 for other shapes).
    pub level: u8,
    /// Logs: the way the grain runs. The mesher turns side tiles to follow it.
    pub axis: Axis,
    /// Part of a tree (`crate::fell`), or not.
    pub tree: Option<TreePart>,
    /// What digging it without the right tool leaves behind (a lower layer).
    pub dig_to: Option<BlockId>,
    /// Ore: the rock it sits in (shown round the ore chunks when chipped), if not stone.
    pub rock: Option<BlockId>,
    /// What grass growing back over it turns it into (same height), if anything.
    pub regrows: Option<BlockId>,
    /// Walking speed while standing in it, 0..1 (brush slows you).
    pub slows: f32,
    /// A layer with a plant or pebble standing in it (`<layer>+<detail>`,
    /// made by the registry for layers with `fills_around`): the detail.
    pub inside: Option<BlockId>,
    /// A standing log with a wedge chopped into it (made by the registry as
    /// `<log>_notch_<side>_<stage>` for every standing trunk block).
    pub notch: Option<Notch>,
    /// A stone or ore block with chunks chipped out of it (made by the
    /// registry as `<block>_chip_<face>_<stage>`).
    pub chip: Option<Chip>,
}

impl BlockDef {
    /// Whether it can be part of a room's walls, floor or roof: a solid full
    /// cube that isn't foliage. Leaves, plants, water and torches are holes.
    pub fn is_wall(&self) -> bool {
        self.solid && matches!(self.shape, Shape::Cube | Shape::Model) && self.material != "plant"
    }

    /// Offsets to the blocks that can hold this one up (any one is enough):
    /// the ground for plants and pebbles, the attached side for twigs, and for
    /// vines the attached side or the vine above. Empty = needs no support.
    pub fn supports(&self) -> Vec<[i32; 3]> {
        match (self.shape, self.attach) {
            // Puddles aren't held up: when the ground goes they run (`game::cover::flow`).
            (Shape::Layer, _) if self.translucent => Vec::new(),
            (Shape::Plant | Shape::Pebble | Shape::Layer, _) => vec![[0, -1, 0]],
            (Shape::Twig, Some(a)) => vec![a.offset()],
            (Shape::Vine, Some(a)) => vec![a.offset(), [0, 1, 0]],
            (Shape::Rope, _) => vec![[0, 1, 0]],
            _ => Vec::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct BlockRegistry {
    defs: Vec<BlockDef>,
    by_name: HashMap<String, BlockId>,
}

#[derive(Debug)]
pub enum RegistryError {
    Parse(ron::error::SpannedError),
    UnknownTile { block: String, tile: String },
    Duplicate(String),
    FirstMustBeAir,
    UnknownDigTo { block: String, to: String },
}

impl std::fmt::Display for RegistryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Parse(e) => write!(f, "blocks.ron: {e}"),
            Self::UnknownTile { block, tile } => {
                write!(f, "block '{block}' uses tile '{tile}', which is not in textures/blocks.ron")
            }
            Self::Duplicate(n) => write!(f, "block '{n}' is defined twice"),
            Self::FirstMustBeAir => write!(f, "the first block in blocks.ron must be 'air'"),
            Self::UnknownDigTo { block, to } => write!(f, "block '{block}' digs to '{to}', which is not a block"),
        }
    }
}

impl std::error::Error for RegistryError {}

/// Plain breakable stone and ore cubes that you can see through nothing of
/// (not glass or ice, not soil that digs down in layers).
fn chippable(d: &BlockDef) -> bool {
    matches!(d.material.as_str(), "stone" | "ore") && d.shape == Shape::Cube && d.opaque && d.solid && d.hardness > 0.0 && d.dig_to.is_none()
}

fn chip_name(base: &str, face: Face, stage: u8) -> String {
    let f = ["east", "west", "up", "down", "south", "north"][face as usize];
    format!("{base}_chip_{f}_{stage}")
}

impl BlockRegistry {
    pub fn from_ron(text: &str, tiles: &TileSheet) -> Result<Self, RegistryError> {
        let specs: Vec<BlockSpec> = ron::Options::default()
            .with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME)
            .from_str(text)
            .map_err(RegistryError::Parse)?;
        if specs.first().map(|s| s.name.as_str()) != Some("air") {
            return Err(RegistryError::FirstMustBeAir);
        }
        let mut defs = Vec::with_capacity(specs.len());
        let mut by_name = HashMap::new();
        let mut digs = Vec::new();
        let mut rocks = Vec::new();
        let mut fills = Vec::new();
        let mut grows = Vec::new();
        for (i, s) in specs.into_iter().enumerate() {
            if s.fills_around && s.shape == Shape::Layer {
                fills.push(i);
            }
            let tile = |name: &Option<String>| -> Result<u32, RegistryError> {
                match name {
                    None => Ok(0),
                    Some(t) => tiles.index(t).ok_or_else(|| RegistryError::UnknownTile {
                        block: s.name.clone(),
                        tile: t.clone(),
                    }),
                }
            };
            let top = tile(&s.top)?;
            let bottom = if s.bottom.is_some() { tile(&s.bottom)? } else { top };
            let side = if s.side.is_some() { tile(&s.side)? } else { top };
            if by_name.insert(s.name.clone(), BlockId(i as u16)).is_some() {
                return Err(RegistryError::Duplicate(s.name));
            }
            // End tiles face along the grain: +axis gets `top`, -axis `bottom`.
            let textures = match s.axis {
                Axis::X => [top, bottom, side, side, side, side],
                Axis::Y => [side, side, top, bottom, side, side],
                Axis::Z => [side, side, side, side, top, bottom],
            };
            if let Some(to) = s.dig_to {
                digs.push((i, s.name.clone(), to));
            }
            if let Some(to) = s.rock {
                rocks.push((i, s.name.clone(), to));
            }
            if let Some(to) = s.regrows {
                grows.push((i, s.name.clone(), to));
            }
            defs.push(BlockDef {
                name: s.name,
                textures,
                solid: s.solid,
                opaque: s.opaque,
                translucent: s.translucent,
                foliage: s.foliage,
                hardness: s.hardness,
                material: s.material,
                shape: s.shape,
                attach: s.attach,
                model: s.model,
                light: s.light.min(crate::light::MAX),
                level: if s.shape == Shape::Layer { s.level.clamp(1, 8) } else { 0 },
                axis: s.axis,
                tree: s.tree,
                dig_to: None,
                rock: None,
                regrows: None,
                slows: s.slows.clamp(0.0, 1.0),
                inside: None,
                notch: None,
                chip: None,
            });
        }
        for (i, block, to) in digs {
            let id = *by_name.get(&to).ok_or(RegistryError::UnknownDigTo { block, to })?;
            defs[i].dig_to = Some(id);
        }
        for (i, block, to) in rocks {
            let id = *by_name.get(&to).ok_or(RegistryError::UnknownDigTo { block, to })?;
            defs[i].rock = Some(id);
        }
        for (i, block, to) in grows {
            let id = *by_name.get(&to).ok_or(RegistryError::UnknownDigTo { block, to })?;
            defs[i].regrows = Some(id);
        }
        // Snow that fills up around plants and pebbles: one block per layer and
        // detail, after every listed block so listed ids don't move (saves go by name).
        let details: Vec<usize> = (0..defs.len()).filter(|&i| matches!(defs[i].shape, Shape::Plant | Shape::Pebble)).collect();
        for &l in &fills {
            for &d in &details {
                let mut def = defs[l].clone();
                def.name = format!("{}+{}", defs[l].name, defs[d].name);
                def.inside = Some(BlockId(d as u16));
                def.light = def.light.max(defs[d].light);
                by_name.insert(def.name.clone(), BlockId(defs.len() as u16));
                defs.push(def);
            }
        }
        // Wedges chopped into standing trunks: one block per side and stage,
        // also after the listed ones. They stay trunk (they hold the tree up)
        // but are drawn as boxes, so they don't hide what's next to them.
        let trunks: Vec<usize> = (0..defs.len()).filter(|&i| defs[i].tree == Some(TreePart::Trunk) && defs[i].axis == Axis::Y && defs[i].shape == Shape::Cube).collect();
        for &t in &trunks {
            for side in Side::ALL {
                for stage in 1..=NOTCH_STAGES {
                    let mut def = defs[t].clone();
                    def.name = format!("{}_notch_{}_{stage}", defs[t].name, side.name());
                    def.shape = Shape::Model;
                    def.model = Some(Model::Notch { side, depth: stage });
                    def.opaque = false;
                    def.notch = Some(Notch { side, stage, base: BlockId(t as u16) });
                    by_name.insert(def.name.clone(), BlockId(defs.len() as u16));
                    defs.push(def);
                }
            }
        }
        // Chunks chipped out of stone and ore by a pick: one block per face
        // and stage, after everything else so no older id moves. Same
        // hardness and drops as the plain block; drawn as boxes.
        let rocks: Vec<usize> = (0..defs.len()).filter(|&i| chippable(&defs[i])).collect();
        for &r in &rocks {
            for face in Face::ALL {
                for stage in 1..=CHIP_STAGES {
                    let mut def = defs[r].clone();
                    def.name = chip_name(&defs[r].name, face, stage);
                    def.shape = Shape::Model;
                    def.model = Some(Model::Chips { face, depth: stage });
                    def.opaque = false;
                    def.chip = Some(Chip { face, stage, base: BlockId(r as u16) });
                    by_name.insert(def.name.clone(), BlockId(defs.len() as u16));
                    defs.push(def);
                }
            }
        }
        Ok(Self { defs, by_name })
    }

    /// The plain block under a chopped wedge or chipped stone (the block
    /// itself if it has neither).
    pub fn base(&self, id: BlockId) -> BlockId {
        let d = self.get(id);
        d.notch.map(|n| n.base).or(d.chip.map(|c| c.base)).unwrap_or(id)
    }

    /// `base` with chunks chipped `stage` deep out of `face` (`None` if it
    /// can't be chipped: not plain breakable stone or ore, or stage out of range).
    pub fn chipped(&self, base: BlockId, face: Face, stage: u8) -> Option<BlockId> {
        if stage == 0 || stage > CHIP_STAGES {
            return None;
        }
        self.id(&chip_name(&self.get(self.base(base)).name, face, stage))
    }

    /// `base` with a wedge `stage` deep chopped into its `side` (`None` if it
    /// can't be notched: not a standing trunk block, or stage out of range).
    pub fn notched(&self, base: BlockId, side: Side, stage: u8) -> Option<BlockId> {
        if stage == 0 || stage > NOTCH_STAGES {
            return None;
        }
        self.id(&format!("{}_notch_{}_{stage}", self.get(self.base(base)).name, side.name()))
    }

    pub fn get(&self, id: BlockId) -> &BlockDef {
        &self.defs[id.0 as usize]
    }

    pub fn id(&self, name: &str) -> Option<BlockId> {
        self.by_name.get(name).copied()
    }

    /// Like [`Self::id`] but panics with a clear message. For names hard-coded in the game.
    pub fn expect(&self, name: &str) -> BlockId {
        self.id(name).unwrap_or_else(|| panic!("block '{name}' missing from blocks.ron"))
    }

    pub fn len(&self) -> usize {
        self.defs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.defs.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (BlockId, &BlockDef)> {
        self.defs.iter().enumerate().map(|(i, d)| (BlockId(i as u16), d))
    }

    /// Per-block opaque flags, indexed by id. Cheap lookup table for the mesher.
    pub fn opaque_table(&self) -> Vec<bool> {
        self.defs.iter().map(|d| d.opaque).collect()
    }

    /// Per-block tables for the light flood fill (`crate::light`).
    pub fn light_tables(&self) -> crate::light::Tables {
        crate::light::Tables {
            // Opaque blocks and shut doors stop light; glass, leaves, water and plants let it through.
            blocks: self.defs.iter().map(|d| d.opaque || (d.solid && d.model == Some(Model::Door))).collect(),
            emit: self.defs.iter().map(|d| d.light).collect(),
        }
    }
}

#[cfg(test)]
pub(crate) fn test_registry() -> BlockRegistry {
    let tiles = TileSheet::from_ron(include_str!("../../../assets/textures/blocks.ron")).unwrap();
    BlockRegistry::from_ron(include_str!("../../../assets/data/blocks.ron"), &tiles).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_game_blocks() {
        let reg = test_registry();
        assert_eq!(reg.id("air"), Some(BlockId::AIR));
        let grass = reg.get(reg.expect("grass"));
        assert_ne!(grass.textures[2], grass.textures[3], "grass top and bottom differ");
        assert!(!reg.get(reg.expect("water")).solid);
        assert!(!reg.get(reg.expect("leaves")).opaque);
        assert!(reg.get(reg.expect("water")).translucent);
        assert!(!reg.get(reg.expect("leaves")).translucent);
    }

    #[test]
    fn snow_layers_fill_around_plants_and_pebbles() {
        let reg = test_registry();
        let id = reg.expect("snow_layer_3+fern");
        let d = reg.get(id);
        assert_eq!((d.shape, d.level, d.inside), (Shape::Layer, 3, Some(reg.expect("fern"))));
        assert_eq!(reg.get(reg.expect("snow_layer_8+pebble")).inside, Some(reg.expect("pebble")));
        assert!(reg.id("puddle_2+fern").is_none(), "only snow");
        assert!(reg.get(reg.expect("puddle_2")).supports().is_empty(), "puddles run, they don't fall off");
    }

    #[test]
    fn stone_and_ore_get_chip_blocks() {
        let reg = test_registry();
        let stone = reg.expect("stone");
        let c = reg.chipped(stone, Face::PosY, 3).expect("stone chips");
        let d = reg.get(c);
        assert_eq!(d.chip, Some(Chip { face: Face::PosY, stage: 3, base: stone }));
        assert_eq!((d.shape, d.solid, d.opaque, d.hardness), (Shape::Model, true, false, reg.get(stone).hardness), "same hardness: timing unchanged");
        assert_eq!(reg.base(c), stone);
        assert_eq!(reg.chipped(c, Face::PosY, 4), reg.chipped(stone, Face::PosY, 4), "deepening goes by the plain block");
        assert!(reg.chipped(stone, Face::PosY, CHIP_STAGES + 1).is_none(), "the next blow breaks it");
        assert!(reg.chipped(reg.expect("iron_ore"), Face::NegZ, 1).is_some());
        for name in ["glass", "ice", "dirt", "sand", "log", "rootstone"] {
            assert!(reg.chipped(reg.expect(name), Face::PosX, 1).is_none(), "{name} isn't chipped");
        }
    }

    #[test]
    fn standing_trunks_get_wedge_blocks() {
        let reg = test_registry();
        let log = reg.expect("log");
        let n = reg.notched(log, Side::East, 3).expect("log notch");
        let d = reg.get(n);
        assert_eq!(d.notch, Some(Notch { side: Side::East, stage: 3, base: log }));
        assert_eq!((d.shape, d.tree, d.solid, d.opaque), (Shape::Model, Some(TreePart::Trunk), true, false));
        assert_eq!(reg.base(n), log);
        assert_eq!(reg.notched(n, Side::East, 4), reg.notched(log, Side::East, 4), "deepening goes by the plain log");
        assert!(reg.notched(log, Side::East, NOTCH_STAGES + 1).is_none(), "the next blow cuts through");
        assert!(reg.notched(reg.expect("log_x"), Side::East, 1).is_none(), "lying logs aren't notched");
        assert!(reg.notched(reg.expect("leaves"), Side::East, 1).is_none());
        assert!(reg.notched(reg.expect("redwood_log"), Side::North, 1).is_some());
        assert_eq!(crate::fell::turned_block(&reg, n, [1, 0, 0]), reg.expect("log_x"), "falls as the plain log");
    }

    #[test]
    fn unknown_tile_is_an_error() {
        let tiles = TileSheet::from_ron(include_str!("../../../assets/textures/blocks.ron")).unwrap();
        let err = BlockRegistry::from_ron(r#"[(name: "air"), (name: "x", top: "nope")]"#, &tiles);
        assert!(matches!(err, Err(RegistryError::UnknownTile { .. })));
    }
}

//! Stations grow around urns. The ancestral urn stands by your bedroll and
//! moves with it; the others (tool, hearth, star, golem) are carried as items
//! and set down wherever you like (right click the ground), and picked back
//! up by crouching and right clicking them with an empty hand.
//!
//! Each urn has a tree of steps (`assets/data/urns.ron`, rules in `urns`).
//! Right click the urn to open its tree; things go in only from there ("Put in"
//! on a step moves what you carry for it). A finished step places a
//! station by the urn, upgrades one, teaches a bench recipes, or gives you
//! another urn. Marks around each urn's belly light up as its next step fills.
//!
//! The stations are models, not blocks. Benches with a board (camp mat, tool
//! bench, carpentry bench, carpentry table, machination table, cooking pot, cutting board, smoking rack, iron anvil,
//! sharpening stone, magical lens, cauldron) are worked by hand (`board`);
//! personal storage and the stone fridge open like chests; the telescope is
//! looked through at night (`telescope`); the golem wakes and walks (`golem`);
//! the bedframe and double bed change how you sleep (`survival::camp::Bed`).
//! F9 opens the dev menu (`dev`) to hand out urns and skip steps.

mod arrange;
pub mod bench;
pub mod board;
mod book;
mod float;
mod fly_in;
mod forge;
pub mod grab;
pub mod particles;
pub mod roll;
mod dev;
pub mod golem;
pub mod models;
pub mod skin;
pub mod telescope;
pub mod tree;
pub mod urns;

use std::collections::BTreeMap;

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};
use serde::{Deserialize, Serialize};
use voxel::room::{find_room, Cell, NotRoom, Room, MAX_ROOM};
use voxel::BlockPos;

use crate::blocks::Blocks;
use crate::camera::{FlyCamera, Menus};
use crate::interact::{ray_box, Wielded, REACH};
use crate::inventory::grid::{Grid, Stack};
use crate::inventory::{Chests, Inventory, Spill};
use crate::items::Items;
use crate::save::SaveDir;
use crate::survival::camp::Camp;
use crate::notice::Notice;
use crate::theme::{colors, sizes, Theme};
use crate::world::World;
use models::MARKS;
use urns::{Gives, Progress, UrnData};

pub struct StationPlugin;

impl Plugin for StationPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Urns>()
            .init_resource::<StationAim>()
            .init_resource::<board::AtBench>()
            .init_resource::<tree::TreeUi>()
            .init_resource::<grab::Grab>()
            .init_resource::<dev::DevMenu>()
            .init_resource::<telescope::Scope>()
            .init_resource::<arrange::Arrange>()
            .add_message::<StepDone>()
            .add_message::<MineStation>()
            .add_message::<particles::Burst>()
            .add_message::<board::Cooked>()
            .add_message::<board::Crafted>()
            .add_message::<fly_in::FlyIn>()
            .add_plugins(MaterialPlugin::<forge::GlintMaterial>::default())
            .add_plugins(MaterialPlugin::<grab::MouthMaterial>::default())
            .add_plugins(bevy::ui_render::UiMaterialPlugin::<tree::UrnVoid>::default())
            .add_systems(
                crate::menu::GameStartup,
                (
                    load_urns,
                    load_edges,
                    golem::load_golem,
                    telescope::load_constellations,
                    spawn_label,
                    board::spawn_board_ui,
                    book::spawn_book,
                    board::load_benches,
                    tree::spawn_tree_ui,
                    telescope::spawn_scope_ui,
                    dev::spawn_dev_ui,
                    arrange::spawn_arrange_ui,
                    particles::setup_pixels,
                    skin::load_station_art,
                )
                    .chain(),
            )
            .add_systems(
                crate::menu::GameUpdate,
                (
                    aim,
                    place_urn,
                    (place_station, placing_ghost, station_boxes),
                    use_station,
                    (mine_station, drop_unsupported_stations),
                    grab::grab_update,
                    steps_done,
                    sync_learned,
                    skin::slice_station_art,
                    place_stations,
                    show_label,
                    tree::tree_keys,
                    tree::tree_click,
                    tree::tree_build,
                    (tree::tree_animate, fly_in::launch, fly_in::fly).chain(),
                    grab::mouth_look,
                    dev::dev_keys,
                    dev::dev_click,
                    dev::dev_build,
                    (
                        board::board_for_screenshot,
                        board::board_keys,
                        board::board_camera,
                        board::board_hides,
                        board::board_tool,
                        board::board_click,
                        board::board_models,
                        forge::forge,
                        board::board_ui,
                        board::slot_marks,
                        book::board_book,
                    )
                        .chain(),
                )
                    .chain()
                    .before(crate::interact::InteractSet)
                    .after(crate::player::PlayerSet),
            )
            .add_systems(
                crate::menu::GameUpdate,
                (sync_bed, dull_edges, golem::golem_rebuild, golem::golem_walk, telescope::scope_view, telescope::draw_constellations)
                    .chain()
                    .after(board::board_ui)
                    .before(crate::interact::InteractSet)
                    .after(crate::player::PlayerSet),
            )
            .add_systems(
                crate::menu::GameUpdate,
                (arrange::arrange_start, arrange::arrange_input, arrange::arrange_camera, arrange::arrange_ghosts)
                    .chain()
                    .after(board::board_ui)
                    .after(place_stations)
                    .before(crate::interact::InteractSet)
                    .after(crate::player::PlayerSet),
            )
            .init_resource::<roll::MatRoll>()
            .add_systems(
                crate::menu::GameUpdate,
                (roll::roll_mat, roll::roll_model).chain().after(place_stations).before(board::board_for_screenshot).after(use_station),
            )
            .add_systems(crate::menu::GameUpdate, board::burner_flame.after(board::board_click))
            .add_systems(crate::menu::GameUpdate, (save_urns, urns_for_screenshot, (particles::spawn_bubbles, particles::move_particles, particles::spawn_bursts).chain()))
            .add_systems(Last, (save_urns_on_exit, save_edges_on_exit, golem::save_golem_on_exit).run_if(crate::menu::in_game));
    }
}

/// The urns and their trees, from `assets/data/urns.ron`.
#[derive(Resource)]
pub struct UrnBook(pub UrnData);

/// Where a carried urn was set down.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Placed {
    /// The middle of its foot.
    pub pos: (f32, f32, f32),
    /// Its stations line up along x (else along z).
    pub along_x: bool,
    /// Which way is "behind" it, away from where you stood (+1 or -1 on the other axis).
    pub back: f32,
}

/// Every urn's progress and where the carried ones stand. Saved to `urns.ron`.
#[derive(Resource, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Urns {
    #[serde(default)]
    pub progress: BTreeMap<String, Progress>,
    #[serde(default)]
    pub placed: BTreeMap<String, Placed>,
    /// Items studied under the magical lens (item names): they teach the cauldron.
    #[serde(default)]
    pub studied: std::collections::BTreeSet<String>,
    /// Constellations charted through the telescope.
    #[serde(default)]
    pub charted: std::collections::BTreeSet<String>,
    /// Recipe keys people taught you (`messler:...`; benches.ron `unlock`).
    #[serde(default)]
    pub taught: std::collections::BTreeSet<String>,
    /// Where you arranged each urn's stations (urn name -> station name -> spot), see `arrange`.
    #[serde(default)]
    pub arranged: BTreeMap<String, BTreeMap<String, Arranged>>,
    /// Stations set down from items (crafting mat, carpentry station, cooking pot, map table).
    #[serde(default)]
    pub stations: Vec<SetDown>,
}

/// A station set down from its item: which (`StationKind::step` name), where its foot is, its quarter turns.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetDown {
    pub kind: String,
    pub pos: (f32, f32, f32),
    pub turns: u8,
    /// The crafting mat you carry, rolled out for now (`roll`): it rolls back up, never drops an item.
    #[serde(default)]
    pub carried: bool,
}

/// The stations that are made as items and set down by hand; urns no longer place them.
pub fn set_by_hand(kind: StationKind) -> bool {
    matches!(kind, StationKind::CampMat | StationKind::CarpentryBench | StationKind::CookingPot | StationKind::MapTable | StationKind::AlchemyStation)
}

/// A station moved by hand round its urn: how far along and to the side of
/// the urn (in the urn's own frame, so it keeps its place if the urn moves),
/// and how many quarter turns past its usual facing.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Arranged {
    pub along: f32,
    pub side: f32,
    pub turns: u8,
}

/// Tools sharpened at the sharpening stone: item name -> seconds of edge left,
/// and how much faster a sharp tool works. Saved to `edges.ron`.
#[derive(Resource, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Edges {
    pub left: BTreeMap<String, f32>,
    #[serde(default)]
    pub speed: f32,
}

impl Edges {
    /// How much faster what's in hand works.
    pub fn speed(&self, items: &Items, held: Option<crate::items::ItemId>) -> f32 {
        held.filter(|i| self.left.get(&items.get(*i).name).is_some_and(|s| *s > 0.0)).map_or(1.0, |_| self.speed.max(1.0))
    }

    /// Time passes: edges dull. Returns the tools that just went dull.
    pub fn wear(&mut self, dt: f32) -> Vec<String> {
        let mut dull = Vec::new();
        self.left.retain(|name, s| {
            *s -= dt;
            if *s <= 0.0 {
                dull.push(name.clone());
            }
            *s > 0.0
        });
        dull
    }
}

fn load_edges(mut commands: Commands, dir: Res<SaveDir>) {
    let e = if screenshot_run() { None } else { std::fs::read_to_string(dir.file("edges.ron")).ok().and_then(|t| ron::from_str::<Edges>(&t).ok()) };
    commands.insert_resource(e.unwrap_or_default());
}

fn save_edges_on_exit(mut exit: MessageReader<AppExit>, dir: Res<SaveDir>, edges: Res<Edges>) {
    if exit.read().next().is_some() && !screenshot_run() {
        match ron::ser::to_string_pretty(&*edges, ron::ser::PrettyConfig::default()) {
            Ok(text) => {
                if let Err(e) = std::fs::write(dir.file("edges.ron"), text) {
                    warn!("saving edges.ron: {e}");
                }
            }
            Err(e) => warn!("edges.ron: {e}"),
        }
    }
}

fn dull_edges(time: Res<Time>, items: Res<Items>, mut edges: ResMut<Edges>, mut toast: MessageWriter<Notice>) {
    if edges.left.is_empty() {
        return;
    }
    for name in edges.wear(time.delta_secs()) {
        let title = items.id(&name).map_or(name.clone(), |i| items.get(i).title.clone());
        toast.write(Notice::info(format!("Your {title} has gone dull: sharpen it again at the sharpening stone")));
    }
}

/// The camp sleeps in whatever bed the sleeping station has built.
fn sync_bed(urns: Res<Urns>, mut camp: ResMut<Camp>) {
    let bed = crate::survival::camp::Bed { frame: urns.has("bedframe"), double: urns.has("double_bed") };
    if camp.bed != bed {
        camp.bed = bed;
    }
}

static NOTHING_YET: Progress = Progress { done: Vec::new(), given: BTreeMap::new() };

impl Urns {
    /// Whether a step is done, in any urn.
    /// Whether an urn step is done, or a station of that name has been set down by hand
    /// (so "map_table" holds once the map table item stands somewhere).
    pub fn has(&self, step: &str) -> bool {
        self.progress.values().any(|p| p.is_done(step)) || self.stations.iter().any(|s| s.kind == step)
    }

    pub fn of(&self, urn: &str) -> &Progress {
        self.progress.get(urn).unwrap_or(&NOTHING_YET)
    }

    pub fn of_mut(&mut self, urn: &str) -> &mut Progress {
        self.progress.entry(urn.to_string()).or_default()
    }
}

/// A step was finished (by items or the dev menu): hand out what it gives.
#[derive(Message, Debug, Clone)]
pub struct StepDone(pub String);

/// What can stand at a station.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StationKind {
    Urn,
    CampMat,
    ToolBench,
    CarpentryBench,
    CarpentryTable,
    MachinationTable,
    PersonalStorage,
    SharpeningStone,
    IronAnvil,
    CookingPot,
    CuttingBoard,
    SmokingRack,
    StoneFridge,
    Telescope,
    MagicalLens,
    Cauldron,
    GolemFrame,
    /// Drawn around the bedroll once the ancestral urn's bedframe is done.
    Bedframe,
    /// The golem once its heart is in: it walks (`golem`).
    Golem,
    JoinersTable,
    DoorFrame,
    GlassKiln,
    SewingTable,
    ArmorStand,
    BladesmithBench,
    GunsmithBench,
    /// Splits raw wood into wood slats (the ancestral urn, right after the camp mat).
    BlockCrafter,
    /// Bram's table: right click reads his map of the island (`map::OpenIslandMap`).
    MapTable,
    /// A glass beaker on a burner: 2-4 of one thing in the beaker, turn up the fire, a draught.
    AlchemyStation,
}

impl StationKind {
    /// By its name in urns.ron (`gives: Station("...")`).
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "camp_mat" => Self::CampMat,
            "tool_bench" => Self::ToolBench,
            "carpentry_bench" => Self::CarpentryBench,
            "carpentry_table" => Self::CarpentryTable,
            "machination_table" => Self::MachinationTable,
            "personal_storage" => Self::PersonalStorage,
            "sharpening_stone" => Self::SharpeningStone,
            "iron_anvil" => Self::IronAnvil,
            "cooking_pot" => Self::CookingPot,
            "cutting_board" => Self::CuttingBoard,
            "smoking_rack" => Self::SmokingRack,
            "stone_fridge" => Self::StoneFridge,
            "telescope" => Self::Telescope,
            "magical_lens" => Self::MagicalLens,
            "cauldron" => Self::Cauldron,
            "golem_frame" => Self::GolemFrame,
            "joiners_table" => Self::JoinersTable,
            "door_frame" => Self::DoorFrame,
            "glass_kiln" => Self::GlassKiln,
            "sewing_table" => Self::SewingTable,
            "armor_stand" => Self::ArmorStand,
            "bladesmith_bench" => Self::BladesmithBench,
            "gunsmith_bench" => Self::GunsmithBench,
            "block_crafter" => Self::BlockCrafter,
            "map_table" => Self::MapTable,
            "alchemy_station" => Self::AlchemyStation,
            _ => return None,
        })
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Urn => "Urn",
            Self::CampMat => "Crafting Mat",
            Self::ToolBench => "Tool Bench",
            Self::CarpentryBench => "Carpentry Station",
            Self::CarpentryTable => "Carpentry Table",
            Self::MachinationTable => "Machination Table",
            Self::PersonalStorage => "Personal Storage",
            Self::SharpeningStone => "Sharpening Stone",
            Self::IronAnvil => "Iron Anvil",
            Self::CookingPot => "Cooking Pot",
            Self::CuttingBoard => "Cutting Board",
            Self::SmokingRack => "Smoking Rack",
            Self::StoneFridge => "Stone Fridge",
            Self::Telescope => "Telescope",
            Self::MagicalLens => "Magical Lens",
            Self::Cauldron => "Cauldron",
            Self::GolemFrame => "Golem Frame",
            Self::Bedframe => "Bedframe",
            Self::Golem => "Golem",
            Self::JoinersTable => "Joiner's Table",
            Self::DoorFrame => "Door Frame",
            Self::GlassKiln => "Glass Kiln",
            Self::SewingTable => "Sewing Table",
            Self::ArmorStand => "Armor Stand",
            Self::BladesmithBench => "Bladesmith Bench",
            Self::GunsmithBench => "Gunsmith Bench",
            Self::BlockCrafter => "Block Crafter",
            Self::MapTable => "Map Table",
            Self::AlchemyStation => "Alchemy Station",
        }
    }

    /// Newer benches that work like an older one: they share its board
    /// layout, slots, tool and size, and add a few parts of their own
    /// (`models::parts`).
    pub fn base(self) -> Self {
        match self {
            Self::JoinersTable | Self::DoorFrame | Self::SewingTable | Self::ArmorStand => Self::CarpentryTable,
            Self::GlassKiln => Self::SmokingRack,
            Self::BlockCrafter => Self::CarpentryBench,
            Self::BladesmithBench | Self::GunsmithBench => Self::IronAnvil,
            k => k,
        }
    }

    /// The urns.ron step that places it.
    fn step(self) -> Option<&'static str> {
        Some(match self {
            Self::CampMat => "camp_mat",
            Self::ToolBench => "tool_bench",
            Self::CarpentryBench => "carpentry_bench",
            Self::CarpentryTable => "carpentry_table",
            Self::MachinationTable => "machination_table",
            Self::PersonalStorage => "personal_storage",
            Self::SharpeningStone => "sharpening_stone",
            Self::IronAnvil => "iron_anvil",
            Self::CookingPot => "cooking_pot",
            Self::CuttingBoard => "cutting_board",
            Self::SmokingRack => "smoking_rack",
            Self::StoneFridge => "stone_fridge",
            Self::Telescope => "telescope",
            Self::MagicalLens => "magical_lens",
            Self::Cauldron => "cauldron",
            Self::GolemFrame => "golem_frame",
            Self::Bedframe => "bedframe",
            Self::Golem => "golem_heart",
            Self::JoinersTable => "joiners_table",
            Self::DoorFrame => "door_frame",
            Self::GlassKiln => "glass_kiln",
            Self::SewingTable => "sewing_table",
            Self::ArmorStand => "armor_stand",
            Self::BladesmithBench => "bladesmith_bench",
            Self::GunsmithBench => "gunsmith_bench",
            Self::BlockCrafter => "block_crafter",
            Self::MapTable => "map_table",
            Self::AlchemyStation => "alchemy_station",
            Self::Urn => return None,
        })
    }
}

/// A station standing by an urn. `pos` is the middle of its foot.
#[derive(Component, Debug, Clone, Copy)]
pub struct Station {
    pub kind: StationKind,
    pub pos: Vec3,
    /// Quarter turns about y (odd: long side along z).
    pub turns: u8,
    /// Which urn it belongs to (index into urns.ron).
    pub urn: usize,
}

impl Station {
    fn bounds(&self) -> (Vec3, Vec3) {
        let mut h = models::half(self.kind);
        if self.turns % 2 == 1 {
            h = Vec3::new(h.z, h.y, h.x);
        }
        let c = self.pos + Vec3::Y * h.y;
        (c - h, c + h)
    }

    pub fn rotation(&self) -> Quat {
        Quat::from_rotation_y(std::f32::consts::FRAC_PI_2 * (self.turns % 4) as f32)
    }
}

/// The station under the crosshair and how far away, if it's nearer than
/// anything else you could aim at. `interact` leaves right clicks alone then.
#[derive(Resource, Default, Debug, Clone, Copy)]
pub struct StationAim(pub Option<(StationKind, f32)>, pub Option<Station>);

/// Everything spawned for the stations, rebuilt when they change.
#[derive(Component)]
pub(crate) struct StationModels;

#[derive(Component)]
struct StationLabel;

fn load_urns(mut commands: Commands, items: Res<Items>, dir: Res<SaveDir>) {
    let book = match UrnData::from_ron(include_str!("../../../../assets/data/urns.ron"), |n| items.id(n).is_some()) {
        Ok(d) => d,
        Err(e) => panic!("{e}"),
    };
    let mut urns = Urns::default();
    if !screenshot_run()
        && let Ok(text) = std::fs::read_to_string(dir.file("urns.ron"))
    {
        match ron::from_str::<Urns>(&text) {
            Ok(u) => urns = u,
            Err(e) => warn!("urns.ron: {e}"),
        }
    }
    // A carried mat left rolled out is back in your pack.
    urns.stations.retain(|s| !s.carried);
    // `BLOCKGAME_URN=camp_mat,tool_urn,tool_bench` starts with those steps done (screenshots).
    if let Ok(v) = std::env::var("BLOCKGAME_URN") {
        for step in v.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            match book.step(step) {
                Some((u, _)) => urns.of_mut(&u.name.clone()).finish(step),
                None => warn!("BLOCKGAME_URN: no step '{step}'"),
            }
        }
    }
    commands.insert_resource(urns);
    commands.insert_resource(UrnBook(book));
}

fn screenshot_run() -> bool {
    std::env::var_os("BLOCKGAME_SCREENSHOT").is_some() || std::env::var_os("BLOCKGAME_BENCH").is_some()
}

fn store(dir: &SaveDir, urns: &Urns) {
    match ron::ser::to_string_pretty(urns, ron::ser::PrettyConfig::default()) {
        Ok(text) => {
            if let Err(e) = std::fs::write(dir.file("urns.ron"), text) {
                warn!("saving urns.ron: {e}");
            }
        }
        Err(e) => warn!("urns.ron: {e}"),
    }
}

fn save_urns(dir: Res<SaveDir>, urns: Res<Urns>) {
    if urns.is_changed() && !urns.is_added() && !screenshot_run() {
        store(&dir, &urns);
    }
}

fn save_urns_on_exit(mut exit: MessageReader<AppExit>, dir: Res<SaveDir>, urns: Res<Urns>) {
    if exit.read().next().is_some() && !screenshot_run() {
        store(&dir, &urns);
    }
}

/// Screenshots: `BLOCKGAME_CAMP=1` unrolls the bedroll a few blocks in front
/// of you as soon as you stand on the ground; `BLOCKGAME_URNS=tool,hearth`
/// sets those urns down in a row further out (or around `BLOCKGAME_URNS_AT`).
fn urns_for_screenshot(
    player: Res<crate::player::Player>,
    cam: Single<&FlyCamera>,
    mut camp: ResMut<Camp>,
    mut urns: ResMut<Urns>,
    mut done: Local<bool>,
) {
    // `BLOCKGAME_URNS_AT=x,y,z` puts the row there instead (facing -z), for shots taken flying.
    let at: Option<Vec3> = std::env::var("BLOCKGAME_URNS_AT").ok().and_then(|v| {
        let n: Vec<f32> = v.split(',').filter_map(|s| s.trim().parse().ok()).collect();
        (n.len() == 3).then(|| Vec3::new(n[0], n[1], n[2]))
    });
    if *done || (!player.on_ground && at.is_none()) {
        return;
    }
    *done = true;
    let (sy, cy) = cam.yaw.sin_cos();
    let forward = if at.is_some() { Vec3::NEG_Z } else { Vec3::new(-sy, 0.0, -cy) };
    if std::env::var_os("BLOCKGAME_CAMP").is_some() {
        let at = player.pos + forward * 3.5;
        camp.bedroll = Some(crate::survival::camp::Bedroll {
            pos: (at.x.round(), player.pos.y.floor(), at.z.round()),
            along_x: forward.x.abs() <= forward.z.abs(),
        });
    }
    if let Ok(v) = std::env::var("BLOCKGAME_URNS") {
        let right = Vec3::new(-forward.z, 0.0, forward.x);
        let names: Vec<&str> = v.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
        for (i, name) in names.iter().enumerate() {
            let middle = at.unwrap_or(player.pos + forward * 7.0);
            let at = middle + right * ((i as f32 - (names.len() as f32 - 1.0) / 2.0) * 7.0);
            urns.placed.insert(name.to_string(), placed_facing(at, forward));
        }
    }
}

/// An urn set down at `at`, its stations spread across your view and behind it.
fn placed_facing(at: Vec3, forward: Vec3) -> Placed {
    let along_x = forward.z.abs() >= forward.x.abs();
    let back = if along_x { forward.z.signum() } else { forward.x.signum() };
    Placed { pos: (at.x, at.y, at.z), along_x, back: if back == 0.0 { 1.0 } else { back } }
}

/// The frame an urn's stations are laid out in: where the urn stands, its
/// "along" and "side" directions, and the quarter turns its stations face by default.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Frame {
    pub at: Vec3,
    pub along: Vec3,
    pub side: Vec3,
    pub turns: u8,
}

impl Frame {
    /// The spot for an arranged station.
    fn spot(&self, a: &Arranged) -> (Vec3, u8) {
        (self.at + self.along * a.along + self.side * a.side, (self.turns + a.turns) % 4)
    }

    /// A station standing at `pos` with `turns`, written in this frame.
    fn arranged(&self, pos: Vec3, turns: u8) -> Arranged {
        let d = pos - self.at;
        Arranged { along: d.dot(self.along), side: d.dot(self.side), turns: (turns + 4 - self.turns % 4) % 4 }
    }
}

/// Where urn `def` stands and which way, if it stands anywhere.
fn frame(camp: &Camp, urns: &Urns, def: &urns::UrnDef) -> Option<Frame> {
    if def.item.is_none() {
        // The ancestral urn: on the far side of the bedroll from where you wake.
        let b = camp.bedroll?;
        let (along, side) = if b.along_x { (Vec3::X, Vec3::Z) } else { (Vec3::Z, Vec3::X) };
        Some(Frame { at: b.center() - side * 1.6, along, side, turns: u8::from(!b.along_x) })
    } else {
        let p = urns.placed.get(&def.name)?;
        let (along, side) = if p.along_x { (Vec3::X, Vec3::Z * p.back) } else { (Vec3::Z, Vec3::X * p.back) };
        Some(Frame { at: Vec3::new(p.pos.0, p.pos.1, p.pos.2), along, side, turns: u8::from(!p.along_x) })
    }
}

/// Where everything stands: each urn, and the stations its finished steps placed.
fn layout(camp: &Camp, world: &World, blocks: &Blocks, urns: &Urns, book: &UrnData) -> Vec<Station> {
    let mut out = Vec::new();
    for (i, def) in book.urns.iter().enumerate() {
        let progress = urns.of(&def.name);
        let Some(f) = frame(camp, urns, def) else { continue };
        let (urn_at, along, side) = (f.at, f.along, f.side);
        let spots = if def.item.is_none() {
            // The ancestral urn's stations go along the bedroll on either side.
            let b = camp.bedroll.expect("the frame came from the bedroll");
            if urns.has("bedframe") {
                out.push(Station { kind: StationKind::Bedframe, pos: b.center(), turns: u8::from(b.along_x), urn: i });
            }
            vec![urn_at + along * 1.7, urn_at - along * 2.0, urn_at - side * 1.6, urn_at - side * 1.6 + along * 1.8]
        } else {
            vec![
                urn_at + along * 1.9,
                urn_at - along * 1.9,
                urn_at + side * 1.9,
                urn_at + side * 1.9 + along * 2.3,
                urn_at + side * 1.9 - along * 2.3,
                urn_at + side * 3.8,
            ]
        };
        out.push(Station { kind: StationKind::Urn, pos: ground(world, blocks, urn_at), turns: 0, urn: i });
        // Benches with a board and the map table are made as items now; the urn's old steps don't place them.
        let placed = progress.done.iter().filter_map(|d| def.step(d)).filter_map(|s| match &s.gives {
            Gives::Station(name) => StationKind::from_name(name).filter(|k| board::board_name(*k).is_none() && !set_by_hand(*k)).map(|k| (name, k)),
            _ => None,
        });
        let saved = urns.arranged.get(&def.name);
        for ((name, kind), spot) in placed.zip(spots) {
            let (spot, turns) = match saved.and_then(|m| m.get(name)) {
                Some(a) => f.spot(a),
                None => (spot, f.turns),
            };
            out.push(Station { kind, pos: ground(world, blocks, spot), turns, urn: i });
        }
    }
    for s in &urns.stations {
        if let Some(kind) = StationKind::from_name(&s.kind) {
            out.push(Station { kind, pos: Vec3::new(s.pos.0, s.pos.1, s.pos.2), turns: s.turns % 4, urn: 0 });
        }
    }
    out
}

/// Where a held station item would stand if set down now, and why it can't if it can't.
/// `None` when you aren't holding a station item or aren't aiming at a block.
fn planned(
    (items, wielded): (&Items, &Wielded),
    target: &crate::interact::Target,
    forward: Vec3,
    (world, blocks): (&World, &Blocks),
    stations: &Query<&Station>,
    feet: (Vec3, f32),
) -> Option<(Station, Result<(), String>)> {
    let (item, hit) = (wielded.0?, target.hit?);
    let it = items.get(item);
    let crate::items::ItemKind::Station(name) = &it.kind else { return None };
    let kind = StationKind::from_name(name)?;
    // Its long side across your view, its front towards you.
    let turns = if forward.x.abs() > forward.z.abs() { if forward.x > 0.0 { 1 } else { 3 } } else if forward.z > 0.0 { 2 } else { 0 };
    let at = Vec3::new(hit.before.x as f32 + 0.5, hit.before.y as f32, hit.before.z as f32 + 0.5);
    let new = Station { kind, pos: at, turns, urn: 0 };
    if hit.before.y != hit.block.y + 1 {
        return Some((new, Err(format!("Set the {} down on top of the ground", it.title))));
    }
    let (min, max) = new.bounds();
    let over = |a: Vec3, b: Vec3| a.x < max.x && b.x > min.x && a.z < max.z && b.z > min.z && a.y < max.y && b.y > min.y;
    // Nothing in its space but air (no grass or other plants), and flat full blocks under every cell it covers.
    let blocked = cells(min, max).any(|p| world.block(p).is_none_or(|b| !b.is_air()));
    if blocked || supported(world, blocks, &new) != Some(true) {
        return Some((new, Err(format!("The {} needs flat, bare ground under all of it and room above", it.title))));
    }
    if stations.iter().any(|s| {
        let (a, b) = s.bounds();
        over(a, b)
    }) {
        return Some((new, Err(format!("No room for the {} here", it.title))));
    }
    let (pos, height) = feet;
    let half = crate::player::HALF_WIDTH;
    if over(pos - Vec3::new(half, 0.0, half), pos + Vec3::new(half, height, half)) {
        return Some((new, Err(format!("You're standing where the {} would go", it.title))));
    }
    Some((new, Ok(())))
}

/// Right click the ground with a station item: set it down there, facing you.
#[allow(clippy::too_many_arguments)]
fn place_station(
    mouse: Res<ButtonInput<MouseButton>>,
    cursor: Single<&CursorOptions, With<PrimaryWindow>>,
    menus: Res<Menus>,
    aimed: Res<StationAim>,
    target: Res<crate::interact::Target>,
    cam: Single<&Transform, With<FlyCamera>>,
    (items, wielded): (Res<Items>, Res<Wielded>),
    (world, blocks, stations, player): (Res<World>, Res<Blocks>, Query<&Station>, Res<crate::player::Player>),
    mut inv: ResMut<Inventory>,
    mut urns: ResMut<Urns>,
    mut toast: MessageWriter<Notice>,
) {
    if !mouse.just_pressed(MouseButton::Right) || cursor.grab_mode == CursorGrabMode::None || menus.open || aimed.0.is_some() {
        return;
    }
    let mut forward = cam.forward().as_vec3();
    forward.y = 0.0;
    let feet = (player.pos, player.height());
    let Some((new, fits)) = planned((&items, &wielded), &target, forward, (&world, &blocks), &stations, feet) else { return };
    if let Err(why) = fits {
        toast.write(Notice::info(why));
        return;
    }
    let Some(item) = wielded.0 else { return };
    let it = items.get(item);
    let crate::items::ItemKind::Station(name) = &it.kind else { return };
    if !inv.take(item, 1) {
        return;
    }
    let at = new.pos;
    urns.stations.push(SetDown { kind: name.clone(), pos: (at.x, at.y, at.z), turns: new.turns, carried: false });
    toast.write(Notice::info(format!("Set down the {}. Right click it to use it; crouch and right click with an empty hand to pick it up", it.title)));
}

/// The see-through preview of a held station where it would be set down.
#[derive(Component)]
struct PlaceGhost(StationKind);

/// One box of the placing preview.
#[derive(Component)]
struct PlaceGhostPart;

/// Holding a station item: show where it would stand, blue if it fits there, red if not.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn placing_ghost(
    mut commands: Commands,
    looks: Option<Res<arrange::GhostLooks>>,
    (cursor, menus, aimed): (Single<&CursorOptions, With<PrimaryWindow>>, Res<Menus>, Res<StationAim>),
    target: Res<crate::interact::Target>,
    cam: Single<&Transform, With<FlyCamera>>,
    (items, wielded, urns): (Res<Items>, Res<Wielded>, Res<Urns>),
    (world, blocks, stations, player): (Res<World>, Res<Blocks>, Query<&Station>, Res<crate::player::Player>),
    mut meshes: ResMut<Assets<Mesh>>,
    mut ghost: Query<(Entity, &PlaceGhost, &mut Transform), Without<FlyCamera>>,
    mut parts: Query<&mut MeshMaterial3d<StandardMaterial>, With<PlaceGhostPart>>,
) {
    let Some(looks) = looks else { return };
    let mut forward = cam.forward().as_vec3();
    forward.y = 0.0;
    let plan = (cursor.grab_mode != CursorGrabMode::None && !menus.open && aimed.0.is_none())
        .then(|| planned((&items, &wielded), &target, forward, (&world, &blocks), &stations, (player.pos, player.height())))
        .flatten();
    let Some((st, fits)) = plan else {
        for (e, ..) in &ghost {
            commands.entity(e).despawn();
        }
        return;
    };
    let look = if fits.is_ok() { &looks.blue } else { &looks.red };
    let place = Transform::from_translation(st.pos).with_rotation(st.rotation());
    let mut have = false;
    for (e, g, mut tf) in &mut ghost {
        if g.0 != st.kind || have {
            commands.entity(e).despawn();
            continue;
        }
        have = true;
        *tf = place;
    }
    if have {
        for mut m in &mut parts {
            if m.0 != *look {
                m.0 = look.clone();
            }
        }
        return;
    }
    let has = |s: &str| urns.has(s);
    commands.spawn((PlaceGhost(st.kind), place, Visibility::default())).with_children(|c| {
        let mut boxes: Vec<(models::Part, Vec3, Quat)> = models::parts(st.kind, &has, 0).into_iter().map(|b| (b, Vec3::ZERO, Quat::IDENTITY)).collect();
        if let Some(tool) = models::tool(st.kind) {
            boxes.extend(tool.parts.into_iter().map(|b| (b, tool.rest, tool.rest_turn)));
        }
        for (b, at, turn) in boxes {
            c.spawn((
                PlaceGhostPart,
                Mesh3d(meshes.add(Cuboid::new(b.size.x, b.size.y, b.size.z))),
                MeshMaterial3d(look.clone()),
                Transform::from_translation(at + turn * b.at).with_rotation(turn * Quat::from_rotation_z(b.tilt)),
                bevy::light::NotShadowCaster,
            ));
        }
    });
}

/// Stations standing in the world stop movement like blocks (`collide::world_boxes`).
/// The golem walks and the bedframe is slept in, so they don't.
fn station_boxes(mut world: ResMut<World>, stations: Query<&Station, With<StationModels>>) {
    let boxes: Vec<crate::collide::Aabb> = stations
        .iter()
        .filter(|s| !matches!(s.kind, StationKind::Golem | StationKind::Bedframe))
        .map(|s| {
            let (min, max) = s.bounds();
            crate::collide::Aabb { min, max }
        })
        .collect();
    if world.station_boxes != boxes {
        world.station_boxes = boxes;
    }
}

/// A station set down by hand was mined (`interact`): it goes back into your pockets.
#[derive(Message, Debug, Clone, Copy)]
pub struct MineStation(pub Station);

/// Seconds of blows that knock a station loose, whatever is in hand.
pub const BREAK_SECONDS: f32 = 1.2;

/// The block cells a box covers.
fn cells(min: Vec3, max: Vec3) -> impl Iterator<Item = BlockPos> {
    let r = |a: f32, b: f32| a.floor() as i32..=(b - 1e-3).floor() as i32;
    let (xs, ys, zs) = (r(min.x, max.x), r(min.y, max.y), r(min.z, max.z));
    xs.flat_map(move |x| {
        let zs = zs.clone();
        ys.clone().flat_map(move |y| zs.clone().map(move |z| BlockPos::new(x, y, z)))
    })
}

/// Does every cell under a station's footprint hold a full block? `None` while some of it isn't loaded.
fn supported(world: &World, blocks: &Blocks, st: &Station) -> Option<bool> {
    let (min, max) = st.bounds();
    let y = min.y.floor() - 1.0;
    let mut all = true;
    for p in cells(Vec3::new(min.x, y, min.z), Vec3::new(max.x, y + 1.0, max.z)) {
        all &= blocks.registry.get(world.block(p)?).is_wall();
    }
    Some(all)
}

/// A mined station goes back into your pockets.
fn mine_station(
    mut mined: MessageReader<MineStation>,
    (items, player): (Res<Items>, Res<crate::player::Player>),
    (mut urns, mut inv): (ResMut<Urns>, ResMut<Inventory>),
    (mut spill, mut toast): (MessageWriter<Spill>, MessageWriter<Notice>),
) {
    for MineStation(st) in mined.read() {
        if let Some(title) = pick_up_station(&mut urns, &items, &mut inv, st, &mut spill, player.pos + Vec3::Y) {
            toast.write(Notice::info(format!("Picked up the {title}")));
        }
    }
}

/// A station set down by hand whose ground was taken away breaks: its item drops where it stood.
fn drop_unsupported_stations(world: Res<World>, blocks: Res<Blocks>, items: Res<Items>, mut urns: ResMut<Urns>, mut spill: MessageWriter<Spill>) {
    let mut i = 0;
    while i < urns.stations.len() {
        let s = &urns.stations[i];
        let pos = Vec3::new(s.pos.0, s.pos.1, s.pos.2);
        let st = StationKind::from_name(&s.kind).map(|kind| Station { kind, pos, turns: s.turns % 4, urn: 0 });
        if st.is_some_and(|st| supported(&world, &blocks, &st) == Some(false)) {
            let gone = urns.stations.remove(i);
            let name = gone.kind;
            if !gone.carried
                && let Some(item) = items.ids().find(|i| matches!(&items.get(*i).kind, crate::items::ItemKind::Station(n) if *n == name)) {
                spill.write(Spill { stack: Stack::new(item, 1), at: pos + Vec3::Y * 0.5 });
            }
        } else {
            i += 1;
        }
    }
}

/// Crouch and right click a set-down station with an empty hand: it goes back into your pockets.
fn pick_up_station(urns: &mut Urns, items: &Items, inv: &mut Inventory, st: &Station, spill: &mut MessageWriter<Spill>, feet: Vec3) -> Option<String> {
    let name = st.kind.step()?;
    let i = urns.stations.iter().position(|s| s.kind == name && Vec3::new(s.pos.0, s.pos.1, s.pos.2).distance(st.pos) < 0.01)?;
    if urns.stations[i].carried {
        return None;
    }
    let item = items.ids().find(|i| matches!(&items.get(*i).kind, crate::items::ItemKind::Station(n) if n == name))?;
    urns.stations.remove(i);
    if let Some(rest) = inv.add(items, Stack::new(item, 1)) {
        spill.write(Spill { stack: rest, at: feet });
    }
    Some(items.get(item).title.clone())
}

/// The top of the ground under a spot, near the given height.
fn ground(world: &World, blocks: &Blocks, at: Vec3) -> Vec3 {
    ground_at(world, blocks, at).unwrap_or(at)
}

/// The top of the ground under a spot, if there is some within a few blocks of its height.
fn ground_at(world: &World, blocks: &Blocks, at: Vec3) -> Option<Vec3> {
    let (x, z) = (at.x.floor() as i32, at.z.floor() as i32);
    let y0 = at.y.floor() as i32;
    for y in (y0 - 3..=y0 + 2).rev() {
        let solid = |y| world.block(BlockPos::new(x, y, z)).is_some_and(|b| blocks.registry.get(b).solid);
        if solid(y) && !solid(y + 1) {
            return Some(Vec3::new(at.x, (y + 1) as f32, at.z));
        }
    }
    None
}

/// Alchemy stations in the abandoned houses near you on the astral islands (not saved; they go with the visit).
fn house_alchemy(astral: &crate::world::AstralArea, at: Vec3) -> Vec<Station> {
    let Some(area) = &astral.0 else { return Vec::new() };
    area.houses_near(at.x, at.z, 3)
        .iter()
        .map(|h| Station { kind: StationKind::AlchemyStation, pos: Vec3::from_array(h.alchemy()), turns: h.turns, urn: 0 })
        .collect()
}

/// Keep the station models in step with the camp and the urns.
#[allow(clippy::too_many_arguments)]
fn place_stations(
    mut commands: Commands,
    camp: Res<Camp>,
    urns: Res<Urns>,
    book: Option<Res<UrnBook>>,
    world: Res<World>,
    blocks: Res<Blocks>,
    existing: Query<Entity, With<StationModels>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut mouths: ResMut<Assets<grab::MouthMaterial>>,
    art: Option<Res<skin::StationArt>>,
    (astral, player): (Res<crate::world::AstralArea>, Res<crate::player::Player>),
    mut last: Local<String>,
) {
    let Some(book) = book else { return };
    let mut stations = layout(&camp, &world, &blocks, &urns, &book.0);
    stations.extend(house_alchemy(&astral, player.pos));
    let lit: Vec<u32> = book.0.urns.iter().map(|u| (urns.of(&u.name).next_fill(u) * MARKS as f32).floor() as u32).collect();
    // Rebuild when anything moved (the ground under a spot can still be loading) or a mark lit.
    let ready = art.as_ref().is_some_and(|a| a.ready());
    let key = format!("{ready}{:?}{lit:?}{:?}", stations.iter().map(|s| (s.kind, (s.pos * 4.0).round().as_ivec3(), s.turns)).collect::<Vec<_>>(), urns.progress);
    if *last == key {
        return;
    }
    *last = key;
    for e in &existing {
        commands.entity(e).despawn();
    }
    let mut cache: BTreeMap<(usize, u8), Handle<StandardMaterial>> = BTreeMap::new();
    let mut cubes: BTreeMap<[u32; 3], Handle<Mesh>> = BTreeMap::new();
    let has = |s: &str| urns.has(s);
    for st in stations {
        let color = book.0.urns[st.urn].color;
        let rot = st.rotation();
        let parts = models::parts(st.kind, &has, lit[st.urn]);
        commands.spawn((StationModels, st, Transform::from_translation(st.pos).with_rotation(rot), Visibility::default())).with_children(|c| {
            let mut mat_for = |materials: &mut Assets<StandardMaterial>, p: models::Part| {
                cache.entry((st.urn, p.mat as u8)).or_insert_with(|| materials.add(skin::material(p.mat, color, art.as_deref()))).clone()
            };
            // Fire, crystals and glowing marks light what's round the station.
            if let Some((at, color, lumens)) = models::glow_light(&parts, color) {
                c.spawn((PointLight { color, intensity: lumens, range: models::GLOW_RANGE, shadow_maps_enabled: false, ..default() }, Transform::from_translation(at)));
            }
            for p in parts {
                let mat = mat_for(&mut materials, p);
                let key = [p.size.x.to_bits(), p.size.y.to_bits(), p.size.z.to_bits()];
                let mesh = cubes.entry(key).or_insert_with(|| meshes.add(skin::box_mesh(p.size))).clone();
                let mut part = c.spawn((Mesh3d(mesh), MeshMaterial3d(mat), Transform::from_translation(p.at).with_rotation(Quat::from_rotation_z(p.tilt)), NotShadowCaster));
                if st.kind == StationKind::AlchemyStation && p.mat == models::Mat::Fire {
                    part.insert(board::Burner);
                }
            }
            // The urn's mouth shows the dark its tree opens from (`grab`).
            if st.kind == StationKind::Urn {
                let quad = meshes.add(Plane3d::new(Vec3::Y, Vec2::splat(grab::MOUTH_HALF)));
                c.spawn((grab::Mouth, Mesh3d(quad), MeshMaterial3d(mouths.add(grab::mouth_material(color))), Transform::from_xyz(0.0, grab::MOUTH_Y, 0.0), NotShadowCaster));
            }
            // The bench's tool is its own thing, so it can be lifted or turned (`board`).
            if let Some(tool) = models::tool(st.kind) {
                c.spawn((board::BenchTool { rest: tool.rest, rest_turn: tool.rest_turn, how: tool.how }, Transform::from_translation(tool.rest).with_rotation(tool.rest_turn), Visibility::default())).with_children(|t| {
                    for p in tool.parts {
                        let mat = mat_for(&mut materials, p);
                        let key = [p.size.x.to_bits(), p.size.y.to_bits(), p.size.z.to_bits()];
                        let mesh = cubes.entry(key).or_insert_with(|| meshes.add(skin::box_mesh(p.size))).clone();
                        t.spawn((Mesh3d(mesh), MeshMaterial3d(mat), Transform::from_translation(p.at).with_rotation(Quat::from_rotation_z(p.tilt)), NotShadowCaster));
                    }
                });
            }
        });
    }
}

fn aim(cam: Single<&Transform, With<FlyCamera>>, stations: Query<&Station>, mut aimed: ResMut<StationAim>) {
    let (o, d) = (cam.translation, cam.forward().as_vec3());
    let best = stations
        .iter()
        .filter(|s| s.kind != StationKind::Bedframe)
        .filter_map(|s| {
            let (min, max) = s.bounds();
            ray_box(o, d, min, max).filter(|t| *t <= REACH).map(|t| (*s, t))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1));
    aimed.0 = best.map(|(s, t)| (s.kind, t));
    aimed.1 = best.map(|(s, _)| s);
}

/// Carried urns can be set down in the open this close to the bedroll.
pub const CAMP_URNS: f32 = 16.0;
/// How far apart urns set down at camp must stand, so their stations don't overlap.
pub const URN_SPACING: f32 = 8.0;

/// The closed room around a cell, if there is one (`voxel::room`).
pub fn room_at(world: &World, blocks: &Blocks, at: BlockPos) -> Result<Room, NotRoom> {
    find_room(at, |p| match world.block(p) {
        None => Cell::Unknown,
        Some(b) if blocks.registry.get(b).is_wall() => Cell::Wall,
        Some(_) => Cell::Open,
    })
}

/// Right click the ground with an urn in hand: set it down there, if it
/// stands by your camp (within `CAMP_URNS` of the bedroll, `URN_SPACING` from other urns),
/// or elsewhere in a closed room with a door and a torch, and no other urn.
#[allow(clippy::too_many_arguments)]
fn place_urn(
    mouse: Res<ButtonInput<MouseButton>>,
    cursor: Single<&CursorOptions, With<PrimaryWindow>>,
    menus: Res<Menus>,
    aimed: Res<StationAim>,
    target: Res<crate::interact::Target>,
    cam: Single<&Transform, With<FlyCamera>>,
    (book, items, wielded): (Option<Res<UrnBook>>, Res<Items>, Res<Wielded>),
    (world, blocks, camp): (Res<World>, Res<Blocks>, Res<Camp>),
    mut inv: ResMut<Inventory>,
    mut urns: ResMut<Urns>,
    mut toast: MessageWriter<Notice>,
) {
    if !mouse.just_pressed(MouseButton::Right) || cursor.grab_mode == CursorGrabMode::None || menus.open {
        return;
    }
    let (Some(book), Some(item), Some(hit)) = (book, wielded.0, target.hit) else {
        return;
    };
    let Some(def) = book.0.urn_of_item(&items.get(item).name) else {
        return;
    };
    if aimed.0.is_some() {
        return;
    }
    if hit.before.y != hit.block.y + 1 {
        toast.write(Notice::info(format!("Set the {} down on top of the ground", def.title)));
        return;
    }
    let free = world.block(hit.before).is_none_or(|b| !blocks.registry.get(b).solid);
    if !free {
        return;
    }
    let at = Vec3::new(hit.before.x as f32 + 0.5, hit.before.y as f32, hit.before.z as f32 + 0.5);
    let me = book.0.urns.iter().position(|u| u.name == def.name);
    let others: Vec<Station> = layout(&camp, &world, &blocks, &urns, &book.0).into_iter().filter(|s| s.kind == StationKind::Urn && Some(s.urn) != me).collect();
    if camp.bedroll.is_some_and(|b| b.center().distance(at) <= CAMP_URNS) {
        // At camp, out in the open: just keep clear of the other urns' stations.
        if let Some(other) = others.iter().find(|s| s.pos.distance(at) < URN_SPACING) {
            toast.write(Notice::info(format!("Too close to the {}: give it {URN_SPACING:.0} blocks", book.0.urns[other.urn].title)));
            return;
        }
    } else {
        // Away from camp a station needs a closed room of its own...
        let room = match room_at(&world, &blocks, hit.before) {
            Ok(room) => room,
            Err(NotRoom::Unknown) => return,
            Err(_) => {
                toast.write(Notice::info(format!("The {} goes by your camp, or in a closed room: walls, floor and roof all round (at most {} blocks inside)", def.title, MAX_ROOM)));
                return;
            }
        };
        // ...and a proper home: a door in its walls and a torch inside.
        let missing = crate::guide::home_missing(&room, &world, &blocks);
        if !missing.is_empty() {
            toast.write(Notice::info(format!("The {} needs a proper home: this room still needs {}", def.title, missing.join(" and "))));
            return;
        }
        if let Some(other) = others.iter().find(|s| room.contains(BlockPos::from_world(s.pos.to_array()))) {
            toast.write(Notice::info(format!("This room already has the {}. One station per room", book.0.urns[other.urn].title)));
            return;
        }
    }
    if !inv.take(item, 1) {
        return;
    }
    let mut forward = cam.forward().as_vec3();
    forward.y = 0.0;
    urns.placed.insert(def.name.clone(), placed_facing(at, forward));
    toast.write(Notice::info(format!("Set down the {}. Right click it to open it", def.title)));
}

/// Right click a station: an urn takes what you hold (or shows its tree);
/// benches open their boards; storage opens.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn use_station(
    mouse: Res<ButtonInput<MouseButton>>,
    cursor: Single<&CursorOptions, With<PrimaryWindow>>,
    (mut menus, mut at_bench, mode, player): (ResMut<Menus>, ResMut<board::AtBench>, Res<crate::player::MoveMode>, Res<crate::player::Player>),
    (aimed, target, cam): (Res<StationAim>, Res<crate::interact::Target>, Single<&Transform, With<FlyCamera>>),
    (book, wielded, items): (Option<Res<UrnBook>>, Res<Wielded>, Res<Items>),
    (mut inv, mut chests, mut urns, mut grab): (ResMut<Inventory>, ResMut<Chests>, ResMut<Urns>, ResMut<grab::Grab>),
    (mut toast, mut open_chest, mut spill): (MessageWriter<Notice>, MessageWriter<crate::interact::OpenChest>, MessageWriter<Spill>),
    (mut scope, mut golem, clock, conditions): (ResMut<telescope::Scope>, ResMut<golem::Golem>, Res<crate::clock::WorldClock>, Res<crate::weather::Conditions>),
    mut island_map: MessageWriter<crate::map::OpenIslandMap>,
) {
    if !mouse.just_pressed(MouseButton::Right) || cursor.grab_mode == CursorGrabMode::None || menus.open {
        return;
    }
    let (Some((kind, dist)), Some(st)) = (aimed.0, aimed.1) else {
        return;
    };
    // A block in front of the station takes the click instead.
    if let Some(hit) = target.hit {
        let min = Vec3::new(hit.block.x as f32, hit.block.y as f32, hit.block.z as f32);
        if ray_box(cam.translation, cam.forward().as_vec3(), min, min + Vec3::ONE).is_some_and(|t| t < dist) {
            return;
        }
    }
    // Crouch with an empty hand: a station set down by hand goes back into your pockets.
    if wielded.0.is_none()
        && player.crouching
        && set_by_hand(kind)
        && let Some(title) = pick_up_station(&mut urns, &items, &mut inv, &st, &mut spill, player.pos + Vec3::Y)
    {
        toast.write(Notice::info(format!("Picked up the {title}")));
        return;
    }
    let Some(book) = book else { return };
    let def = &book.0.urns[st.urn];
    match kind {
        StationKind::Urn => {
            // Crouch with an empty hand: pick the urn back up; what it holds stays with it.
            if wielded.0.is_none()
                && player.crouching
                && let Some(it) = def.item.as_deref().and_then(|n| items.id(n))
            {
                urns.placed.remove(&def.name);
                if let Some(rest) = inv.add(&items, Stack::new(it, 1)) {
                    spill.write(Spill { stack: rest, at: player.pos + Vec3::Y });
                }
                toast.write(Notice::info(format!("Picked up the {}", def.title)));
                return;
            }
            // Take hold of it and lean in; the tree opens from its mouth (`grab`). Things go in
            // only from the tree ("Put in"), never by clicking the urn with them.
            grab.start(st.urn, st.pos, cam.translation);
            menus.open = true;
            menus.still = true;
        }
        k if board::board_name(k).is_some() => {
            if *mode == crate::player::MoveMode::Fly {
                toast.write(Notice::info("Land to work at the bench"));
                return;
            }
            at_bench.enter(st, player.pos + Vec3::Y * player.eye);
            menus.open = true;
            menus.still = true;
        }
        StationKind::StoneFridge => {
            let at = BlockPos::new(crate::inventory::FRIDGE_AT.0, crate::inventory::FRIDGE_AT.1, crate::inventory::FRIDGE_AT.2);
            chests.map.entry(at).or_insert_with(|| Grid::new(crate::inventory::CHEST.0, crate::inventory::CHEST.1));
            open_chest.write(crate::interact::OpenChest(at));
        }
        StationKind::Telescope => {
            if *mode == crate::player::MoveMode::Fly {
                toast.write(Notice::info("Land to look through the telescope"));
                return;
            }
            telescope::look_through(&mut scope, &mut menus, clock.hour(), conditions.clouds, &mut toast);
        }
        StationKind::MapTable => {
            island_map.write(crate::map::OpenIslandMap);
        }
        StationKind::GolemFrame => {
            let line = if urns.has("golem_heart") { "The frame stands empty: its golem is up and about" } else { "A stone body waiting for a heart: put the golem heart into the golem urn" };
            toast.write(Notice::info(line));
        }
        StationKind::Golem => {
            if player.crouching && urns.has("golem_hands") {
                let at = BlockPos::new(crate::inventory::GOLEM_PACK_AT.0, crate::inventory::GOLEM_PACK_AT.1, crate::inventory::GOLEM_PACK_AT.2);
                let size = crate::inventory::GOLEM_PACK;
                chests.map.entry(at).or_insert_with(|| Grid::new(size.0, size.1));
                open_chest.write(crate::interact::OpenChest(at));
            } else {
                golem.follow = !golem.follow;
                let line = if golem.follow { "The golem follows you" } else { "The golem stays here" };
                toast.write(Notice::info(line));
            }
        }
        StationKind::PersonalStorage => {
            let at = BlockPos::new(crate::inventory::STORAGE_AT.0, crate::inventory::STORAGE_AT.1, crate::inventory::STORAGE_AT.2);
            let want = if urns.has("storage_shelf") { crate::inventory::STORAGE_BIG } else { crate::inventory::CHEST };
            let grid = chests.map.entry(at).or_insert_with(|| Grid::new(want.0, want.1));
            if (grid.w, grid.h) != want {
                // The shelf came (or the save loaded at full size): move everything into a grid of the right size.
                let old = std::mem::replace(grid, Grid::new(want.0, want.1));
                for p in old.items {
                    if !grid.place(&items, p.stack, p.x, p.y, p.rotated)
                        && let Some(rest) = grid.add(&items, p.stack)
                    {
                        spill.write(Spill { stack: rest, at: player.pos + Vec3::Y });
                    }
                }
            }
            open_chest.write(crate::interact::OpenChest(at));
        }
        _ => {
            let line = kind.step().and_then(|s| book.0.step(s)).map_or(String::new(), |(_, s)| s.desc.clone());
            toast.write(Notice::info(format!("{}: {line} Using it by hand comes in a later update.", kind.title())));
        }
    }
}

/// Hand out what finished steps give.
#[allow(clippy::too_many_arguments)]
fn steps_done(
    mut done: MessageReader<StepDone>,
    book: Option<Res<UrnBook>>,
    benches: Res<board::Benches>,
    items: Res<Items>,
    player: Res<crate::player::Player>,
    mut inv: ResMut<Inventory>,
    mut toast: MessageWriter<Notice>,
    (mut spill, mut gain): (MessageWriter<Spill>, MessageWriter<crate::progress::GainXp>),
) {
    let Some(book) = book else { return };
    for StepDone(name) in done.read() {
        let Some((urn, step)) = book.0.step(name) else {
            continue;
        };
        let line = match &step.gives {
            Gives::Station(_) => format!("The {} places a {} beside it", urn.title, step.title),
            Gives::Upgrade => format!("{} done", step.title),
            Gives::Recipes => {
                let taught: Vec<String> =
                    benches.0.recipes.iter().filter(|r| r.taught_by(name)).map(|r| items.get(r.makes.item).title.clone()).collect();
                if taught.is_empty() { format!("{} done", step.title) } else { format!("{}: you can now make {}", step.title, taught.join(", ")) }
            }
            Gives::Urn(other) => {
                let Some(def) = book.0.urn(other) else {
                    continue;
                };
                if let Some(it) = def.item.as_deref().and_then(|n| items.id(n))
                    && let Some(rest) = inv.add(&items, Stack::new(it, 1))
                {
                    spill.write(Spill { stack: rest, at: player.pos + Vec3::Y });
                }
                format!("The {} gives you the {}. Right click the ground to set it down", urn.title, def.title)
            }
        };
        toast.write(Notice::info(line));
        gain.write(crate::progress::GainXp { xp: 10.0 * step.tier as f32, why: step.title.clone() });
    }
}

/// Benches know the recipes finished steps teach.
fn sync_learned(urns: Res<Urns>, below: Option<Res<crate::delve::Below>>, mut benches: ResMut<board::Benches>) {
    if !urns.is_changed() && !benches.is_added() && !below.as_ref().is_some_and(|b| b.is_changed()) {
        return;
    }
    // Each spirit realm area cleared opens the next tier of recipes at every station.
    let cleared = below.as_ref().map_or(0, |b| b.chain_cleared());
    let learned: std::collections::BTreeSet<String> =
        urns.progress.values().flat_map(|p| p.done.iter().cloned()).chain(urns.studied.iter().map(|i| format!("lens:{i}")))
            .chain(urns.taught.iter().cloned())
            .chain((1..=cleared + 1).map(tier_key))
            .collect();
    if benches.0.learned != learned {
        benches.0.learned = learned;
    }
}

/// The `unlock` key of a recipe tier in benches.ron.
pub fn tier_key(n: u8) -> String {
    format!("tier:{n}")
}

fn spawn_label(mut commands: Commands, theme: Res<Theme>) {
    commands
        .spawn((
            Node { position_type: PositionType::Absolute, width: Val::Percent(100.0), top: Val::Percent(54.0), justify_content: JustifyContent::Center, ..default() },
            Visibility::Hidden,
            StationLabel,
        ))
        .with_children(|c| {
            c.spawn((Node { flex_direction: FlexDirection::Column, align_items: AlignItems::Center, padding: UiRect::axes(Val::Px(10.0), Val::Px(4.0)), ..default() }, theme.skin("tooltip")))
                .with_children(|c| {
                    c.spawn((theme.bold(sizes::BODY), Text::new(""), TextColor(colors::HEADING)));
                    c.spawn((crate::theme::text("", sizes::SMALL, colors::TEXT), Node::default()));
                });
        });
}

/// The name of the station you look at and how to use it (nothing on urns).
#[allow(clippy::too_many_arguments)]
fn show_label(
    aimed: Res<StationAim>,
    urns: Res<Urns>,
    book: Option<Res<UrnBook>>,
    menus: Res<Menus>,
    mut label: Query<(&mut Visibility, &Children), With<StationLabel>>,
    children: Query<&Children>,
    mut texts: Query<&mut Text>,
) {
    let Ok((mut vis, kids)) = label.single_mut() else {
        return;
    };
    let Some(book) = book else { return };
    let (title, line) = match aimed.1 {
        Some(st) if !menus.open => {
            match st.kind {
                // No label on urns: right click opens the tree.
                StationKind::Urn => {
                    if *vis != Visibility::Hidden {
                        *vis = Visibility::Hidden;
                    }
                    return;
                }
                k if board::board_name(k).is_some() => (k.title().to_string(), "Right click to work it with your hands".into()),
                StationKind::PersonalStorage | StationKind::StoneFridge => (st.kind.title().to_string(), "Right click to open".into()),
                StationKind::Telescope => (st.kind.title().to_string(), "Right click to look through it on a clear night".into()),
                StationKind::MapTable => (st.kind.title().to_string(), "Right click to look over Bram's map of the island".into()),
                StationKind::Golem => {
                    let what = if urns.has("golem_hands") { "Right click: follow / stay · crouch + right click: its pack" } else { "Right click: follow / stay" };
                    (st.kind.title().to_string(), what.into())
                }
                k => {
                    let desc = k.step().and_then(|s| book.0.step(s)).map_or(String::new(), |(_, s)| s.desc.clone());
                    (k.title().to_string(), desc)
                }
            }
        }
        _ => {
            if *vis != Visibility::Hidden {
                *vis = Visibility::Hidden;
            }
            return;
        }
    };
    if *vis != Visibility::Inherited {
        *vis = Visibility::Inherited;
    }
    let Some(panel) = kids.first() else { return };
    let Ok(lines) = children.get(*panel) else {
        return;
    };
    for (e, s) in lines.iter().zip([title, line]) {
        if let Ok(mut t) = texts.get_mut(e)
            && t.0 != s
        {
            t.0 = s;
        }
    }
}

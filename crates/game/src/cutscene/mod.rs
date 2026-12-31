//! Cutscenes, played in the world (`assets/data/cutscenes.ron`).
//!
//! The real NPCs around you are the actors. When one starts, any actor that isn't
//! there is placed on its mark (or walks to it when it's on its way), then the
//! steps run: lines said with mouth and voice (a recording from `assets/voice/` or
//! the babble), the camera turning or moving, actors walking and facing, waits,
//! fades, an encounter (you fight it out of the cutscene, then it goes on), flags,
//! clues, items, blocks swapped or placed. While it plays: the talk's black bars
//! and subtitle, your input locked and the HUD hidden; the world keeps running.
//! Click ends a line; holding Esc skips the cutscene (what it gives or changes
//! still happens). Each plays once per world (`Story.played`, saved to `story.ron`).
//! The camera can also leave you: cut to a spot, circle a target, fall, zoom, shake,
//! tip, flash white, or close and open your eyelids; airships that only live in the
//! cutscene (`props`) fly, fire and burn (the opening, C01).
//! The step runner and the trigger checks are pure, in `script`.
//! `BLOCKGAME_CUTSCENE=C03` plays one for screenshots.

pub mod props;
pub mod script;

use std::collections::{BTreeSet, HashMap};

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};
use serde::{Deserialize, Serialize};
use voxel::BlockPos;

use crate::blocks::Blocks;
use crate::camera::{FlyCamera, Menus};
use crate::npc::talk::Shot;
use crate::encounter::{EncounterBook, EncounterCleared, Encounters, StartEncounter};
use crate::inventory::{grid::Stack, Inventory, Spill};
use crate::items::Items;
use crate::npc::motion::Spring;
use crate::npc::talk::{KeepShown, SceneView, Talk};
use crate::npc::voice::{self, Speech};
use crate::npc::{body::SpawnNpc, ground_near, yaw_of, Npc, NpcBook, Order, CUE_NEAR, EYES};
use crate::player::Player;
use crate::save::SaveDir;
use crate::sound::PlaySound;
use crate::world::{Generator, World};
use props::PropCmd;
use script::{Cutscene, Facts, Mark, Runner, Status, Step, Target, PLAYER};

pub struct CutscenePlugin;

impl Plugin for CutscenePlugin {
    fn build(&self, app: &mut App) {
        let list = script::load(include_str!("../../../../assets/data/cutscenes.ron")).unwrap_or_else(|e| panic!("cutscenes.ron: {e}"));
        app.insert_resource(CutsceneBook(list))
            .init_resource::<Story>()
            .init_resource::<Playing>()
            .init_resource::<Places>()
            .add_message::<StartCutscene>()
            .add_message::<PropCmd>()
            .add_systems(crate::menu::GameStartup, spawn_fade)
            .add_systems(crate::menu::GamePostStartup, load)
            .add_systems(crate::menu::GameUpdate, (refresh_places, record, begin, direct, props::run, camera, gazes, show, apply_edits).chain().in_set(CutsceneSet).after(crate::npc::talk::TalkSet))
            .add_systems(crate::menu::GameUpdate, save_now_and_then)
            .add_systems(Last, save_on_exit.run_if(crate::menu::in_game));
    }
}

/// The cutscene systems (camera, bars); things that place the camera or the bars themselves run after.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct CutsceneSet;

const FILE: &str = "story.ron";
/// Actors further than this from you are placed on their mark; nearer ones walk there.
const PLACE_BEYOND: f32 = 24.0;
/// Actors nearer than this are close enough to start where they stand.
const NEARBY: f32 = 12.0;
/// An actor this near you hands over what a `Give` step gives.
const GIVE_REACH: f32 = 4.0;
/// Seconds to wait for actors to walk in before placing them.
const GATHER_MAX: f32 = 8.0;
/// A `Walk` actor that gets no nearer its mark for this long (a ledge or water too
/// deep in the way) is put on it, so the cutscene never waits forever.
const WALK_STUCK: f32 = 2.0;
/// A line stays up this long after it's said.
const LINE_HOLD: f32 = 1.2;
/// Hold Esc this long to skip.
const SKIP_HOLD: f32 = 1.0;
/// How often triggers are checked (seconds).
const CHECK_EVERY: f32 = 0.25;

#[derive(Resource)]
pub struct CutsceneBook(pub Vec<Cutscene>);

/// What the story has done in this world. Saved to `story.ron`.
#[derive(Resource, Debug, Default, Clone, Serialize, Deserialize)]
pub struct Story {
    #[serde(default)]
    pub flags: BTreeSet<String>,
    /// Clues for the journal, in the order found.
    #[serde(default)]
    pub clues: Vec<String>,
    /// Cutscenes played (once per world).
    #[serde(default)]
    pub played: BTreeSet<String>,
    /// Items made at benches and blocks placed (for triggers).
    #[serde(default)]
    pub made: BTreeSet<String>,
    #[serde(default)]
    pub placed: BTreeSet<String>,
    /// NPCs you have talked to (dialogue keys).
    #[serde(default)]
    pub met: BTreeSet<String>,
    /// The day each thing first came true (`flag:x`, `played:x`, `step:x`), for `DayAfter` beats.
    #[serde(default)]
    pub when: std::collections::BTreeMap<String, u32>,
    /// Block changes from cutscenes waiting for their area to be loaded.
    #[serde(default)]
    pub edits: Vec<Edit>,
}

/// A cutscene's change to the world's blocks, kept until it can be made.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Edit {
    Swap { at: [i32; 3], radius: i32, from: String, to: String },
    Place { at: [i32; 3], block: String },
}

/// Named places for marks and `Area` triggers: camp (the bedroll, else the ancestral urn),
/// gate, sporrow, castle, forge, map_table. Kept up to date each frame.
#[derive(Resource, Default)]
pub struct Places(pub HashMap<String, Vec3>);

/// Play a cutscene by id (from a story beat or an encounter's `then`).
#[derive(Message, Debug, Clone)]
pub struct StartCutscene(pub String);

/// The cutscene playing.
#[derive(Resource, Default)]
pub struct Playing(Option<Scene>, Vec<String>);

impl Playing {
    pub fn active(&self) -> bool {
        self.0.is_some()
    }

    /// Playing, or one waiting to start.
    pub fn busy(&self) -> bool {
        self.0.is_some() || !self.1.is_empty()
    }

    /// You were stood somewhere by a `Stand` step and the camera is away from your
    /// eyes: your body shows, facing this point.
    pub fn staged(&self) -> Option<Vec3> {
        self.0.as_ref().filter(|s| s.away).and_then(|s| s.stand)
    }
}

struct Scene {
    def: usize,
    runner: Runner,
    /// Seconds spent gathering the actors; `None` once they're all there.
    gathering: Option<f32>,
    actors: HashMap<String, Entity>,
    /// Actors asked to be spawned already.
    spawned: BTreeSet<String>,
    /// Where you stood and faced at the start (marks from `Player` hang off these).
    origin: Vec3,
    forward: Vec3,
    line: Option<Said>,
    look: Option<Target>,
    look_time: f32,
    cam: Option<[Spring; 2]>,
    /// The camera moving: from, to, seconds in, seconds.
    cam_move: Option<(Vec3, Vec3, f32, f32)>,
    /// The fade: from, to, seconds in, seconds.
    fade: (f32, f32, f32, f32),
    walker: Option<String>,
    /// The walker's nearest yet to its mark, and seconds since it last got nearer.
    walk_best: (f32, f32),
    encounter: Option<String>,
    cleared: bool,
    esc: f32,
    bars: Spring,
    ending: bool,
    /// Input is locked by us (false while you fight an encounter).
    locked: bool,
    /// The camera away from you: circling or falling (`None`: `cam_move` and `look` place it).
    free: Option<Free>,
    /// Where the camera was last put by the cutscene (a new move starts there).
    cam_at: Option<Vec3>,
    /// Turn to `look` at once this frame (a cut) instead of easing.
    snap: bool,
    /// Field of view in degrees (0 = the setting): from, to, seconds in, seconds.
    zoom: (f32, f32, f32, f32),
    /// Shake: strength, seconds in, seconds.
    shake: (f32, f32, f32),
    /// Sideways tip in degrees: from, to, seconds in, seconds.
    roll: (f32, f32, f32, f32),
    /// White flash: seconds in, seconds.
    flash: (f32, f32),
    /// Eyelids (1 open): from, to, seconds in, seconds.
    lids: (f32, f32, f32, f32),
    /// A `Stand` step put you somewhere: the point you face.
    stand: Option<Vec3>,
    /// The camera is away from your eyes this frame.
    away: bool,
    /// Dialogue camera (`npc::talk::Shot`) and the NPC it frames, while the
    /// cutscene hasn't placed the camera itself; and the one used last frame.
    shot: Option<(Shot, String)>,
    shot_was: Option<Shot>,
    /// Who is speaking (or spoke last) and who spoke before them: actors look at
    /// the speaker, and the speaker at whoever spoke before (`gazes`).
    speaker: Option<String>,
    heard: Option<String>,
    /// The actor the camera frames and its face, followed with drag (`FRAME_DRAG`)
    /// so a shaking or nodding head doesn't throw the view about.
    framed: Option<(String, Vec3)>,
}

#[derive(Clone, Debug)]
enum Free {
    Orbit { around: Target, radius: f32, height: f32, from: f32, turn: f32, t: f32, secs: f32 },
    Dive { from: Vec3, to: Vec3, t: f32, secs: f32 },
}

/// An eased value: (from, to, seconds in, seconds) at its current point.
fn eased((a, b, t, s): (f32, f32, f32, f32)) -> f32 {
    if s <= 0.0 { b } else { a + (b - a) * smooth(t / s) }
}

struct Said {
    actor: String,
    id: String,
    speech: Speech,
    text: String,
    name: String,
    title: String,
    t: f32,
    recorded: bool,
    pitch: f32,
    done: bool,
}

impl Scene {
    fn new(def: usize, origin: Vec3, forward: Vec3) -> Self {
        Self {
            def,
            runner: Runner::default(),
            gathering: Some(0.0),
            actors: HashMap::new(),
            spawned: BTreeSet::new(),
            origin,
            forward,
            line: None,
            look: None,
            look_time: 0.8,
            cam: None,
            cam_move: None,
            fade: (0.0, 0.0, 0.0, 0.0),
            walker: None,
            walk_best: (f32::INFINITY, 0.0),
            encounter: None,
            cleared: false,
            esc: 0.0,
            bars: Spring::default(),
            ending: false,
            locked: false,
            free: None,
            cam_at: None,
            snap: false,
            zoom: (0.0, 0.0, 0.0, 0.0),
            shake: (0.0, 0.0, 0.0),
            roll: (0.0, 0.0, 0.0, 0.0),
            flash: (0.0, 0.0),
            lids: (1.0, 1.0, 0.0, 0.0),
            stand: None,
            away: false,
            shot: None,
            shot_was: None,
            speaker: None,
            heard: None,
            framed: None,
        }
    }

    fn fade_now(&self) -> f32 {
        let (a, b, t, s) = self.fade;
        if s <= 0.0 { b } else { a + (b - a) * (t / s).clamp(0.0, 1.0) }
    }

    fn fighting(&self, steps: &[Step]) -> bool {
        !self.ending && self.gathering.is_none() && matches!(steps.get(self.runner.at), Some(Step::Encounter(_)))
    }
}

fn screenshot_run() -> bool {
    std::env::var_os("BLOCKGAME_SCREENSHOT").is_some() || std::env::var_os("BLOCKGAME_BENCH").is_some()
}

fn load(mut story: ResMut<Story>, dir: Res<SaveDir>) {
    if screenshot_run() {
        return;
    }
    if let Some(s) = std::fs::read_to_string(dir.file(FILE)).ok().and_then(|t| ron::from_str::<Story>(&t).map_err(|e| warn!("{FILE}: {e}")).ok()) {
        *story = s;
    }
}

#[derive(Component)]
struct FadeUi;

#[derive(Component)]
struct FlashUi;

/// An eyelid (top or bottom).
#[derive(Component)]
struct LidUi;

fn spawn_fade(mut commands: Commands) {
    commands.spawn((
        Node { position_type: PositionType::Absolute, width: Val::Percent(100.0), height: Val::Percent(100.0), ..default() },
        BackgroundColor(Color::BLACK.with_alpha(0.0)),
        GlobalZIndex(60),
        Pickable::IGNORE,
        KeepShown,
        FadeUi,
    ));
    commands.spawn((
        Node { position_type: PositionType::Absolute, width: Val::Percent(100.0), height: Val::Percent(100.0), ..default() },
        BackgroundColor(Color::WHITE.with_alpha(0.0)),
        GlobalZIndex(61),
        Pickable::IGNORE,
        KeepShown,
        FlashUi,
    ));
    for top in [true, false] {
        let mut node = Node { position_type: PositionType::Absolute, left: Val::Px(0.0), width: Val::Percent(100.0), height: Val::Percent(0.0), ..default() };
        if top {
            node.top = Val::Px(0.0);
        } else {
            node.bottom = Val::Px(0.0);
        }
        commands.spawn((node, BackgroundColor(Color::BLACK), Visibility::Hidden, GlobalZIndex(59), Pickable::IGNORE, KeepShown, LidUi));
    }
}

/// How much of the screen each eyelid covers (percent) when they are `open` (0 shut, 1 open):
/// the lids meet a little past the middle so no line shows, and ease off the last bit.
pub fn lid_cover(open: f32) -> f32 {
    let open = open.clamp(0.0, 1.0);
    52.0 * (1.0 - open * open * (3.0 - 2.0 * open))
}

/// Remembers what was made and placed, for the `Made` and `Placed` triggers.
fn record(mut story: ResMut<Story>, mut made: MessageReader<crate::station::board::Crafted>, mut placed: MessageReader<crate::interact::Placed>, blocks: Res<Blocks>) {
    for m in made.read() {
        if !story.made.contains(&m.0) {
            story.made.insert(m.0.clone());
        }
    }
    for p in placed.read() {
        let name = &blocks.registry.get(p.block).name;
        if !story.placed.contains(name) {
            story.placed.insert(name.clone());
        }
    }
}

fn refresh_places(
    mut out: ResMut<Places>,
    generator: Option<Res<Generator>>,
    camp: Res<crate::survival::camp::Camp>,
    urns: Res<crate::station::Urns>,
    stations: Query<&crate::station::Station>,
) {
    let m = &mut out.0;
    // Bram's map table, once the ancestral urn has built it.
    match stations.iter().find(|s| s.kind == crate::station::StationKind::MapTable) {
        Some(t) => {
            m.insert("map_table".into(), t.pos);
        }
        None => {
            m.remove("map_table");
        }
    }
    let v = |p: [i32; 3]| Vec3::new(p[0] as f32 + 0.5, p[1] as f32, p[2] as f32 + 0.5);
    match (&camp.bedroll, urns.placed.get("ancestral")) {
        (Some(b), _) => {
            m.insert("camp".into(), b.center());
        }
        (None, Some(u)) => {
            m.insert("camp".into(), Vec3::new(u.pos.0, u.pos.1, u.pos.2));
        }
        (None, None) => {
            m.remove("camp");
        }
    }
    if !m.contains_key("gate")
        && let Some(g) = generator
    {
        if let Some(gate) = g.0.rotting_gate() {
            m.insert("gate".into(), Vec3::from_array(gate.outside));
        }
        if let Some(s) = g.0.sporrow() {
            m.insert("sporrow".into(), v(s.center));
        }
        if let Some(s) = g.0.brindle_stones() {
            m.insert("stones".into(), Vec3::from_array(s.stand));
        }
        if let Some(k) = g.0.castle() {
            m.insert("castle".into(), v(k.center));
        }
        if let Some(f) = g.0.gilm_forge() {
            m.insert("forge".into(), v(f.pos));
        }
    }
}

fn key_of<'a>(book: &'a NpcBook, npc: &Npc) -> Option<&'a str> {
    book.kinds.get(npc.kind).map(|k| k.dialogue.as_str())
}

#[derive(SystemParam)]
struct Triggers<'w> {
    places: Res<'w, Places>,
    below: Option<Res<'w, crate::delve::Below>>,
    encounters: Res<'w, Encounters>,
    clock: Res<'w, crate::clock::WorldClock>,
    survival: Res<'w, crate::survival::Survival>,
    world: Res<'w, World>,
    blocks: Res<'w, Blocks>,
    enc_book: Res<'w, EncounterBook>,
}

/// Starts a cutscene: asked for, after an encounter, `BLOCKGAME_CUTSCENE`, or a trigger met.
#[allow(clippy::too_many_arguments)]
fn begin(
    time: Res<Time<Real>>,
    mut timer: Local<f32>,
    mut forced: Local<bool>,
    book: Res<CutsceneBook>,
    npc_book: Res<NpcBook>,
    story: Res<Story>,
    mut playing: ResMut<Playing>,
    (player, talk, menus): (Res<Player>, Res<Talk>, Res<Menus>),
    cam: Single<&Transform, With<FlyCamera>>,
    npcs: Query<(&Transform, &Npc), Without<FlyCamera>>,
    mut asked: MessageReader<StartCutscene>,
    mut cleared: MessageReader<EncounterCleared>,
    t: Triggers,
) {
    let mut want: Vec<String> = asked.read().map(|m| m.0.clone()).collect();
    for c in cleared.read() {
        if let Some(next) = t.enc_book.0.iter().find(|d| d.id == c.0).and_then(|d| d.then.cutscene.clone()) {
            want.push(next);
        }
    }
    if !*forced && player.ready {
        *forced = true;
        if let Ok(id) = std::env::var("BLOCKGAME_CUTSCENE") {
            want.push(id);
        }
    }
    for w in want {
        if !playing.1.contains(&w) {
            playing.1.push(w);
        }
    }
    if playing.active() || !player.ready || talk.active() || t.survival.dead_for.is_some() {
        return;
    }
    let start = |id: &str| book.0.iter().position(|c| c.id == id);
    let mut pick = None;
    while pick.is_none() && !playing.1.is_empty() {
        let id = playing.1.remove(0);
        pick = start(&id);
        if pick.is_none() {
            warn!("no cutscene `{id}`");
        }
    }
    *timer -= time.delta_secs();
    if pick.is_none() && *timer <= 0.0 && !menus.open {
        *timer = CHECK_EVERY;
        let seen = sight(&player, &npc_book, npcs.iter(), &t.world, &t.blocks);
        let facts = Facts {
            player: player.pos,
            npcs: seen,
            places: t.places.0.clone(),
            cleared: Some(&t.encounters.cleared),
            boss: t.below.as_ref().map_or(0, |b| b.chain_cleared()),
            made: Some(&story.made),
            placed: Some(&story.placed),
            hour: t.clock.hour(),
            flags: Some(&story.flags),
        };
        pick = book.0.iter().position(|c| script::ready(c, &story.played, &facts));
    }
    let Some(def) = pick else { return };
    info!("cutscene {} starts", book.0[def].id);
    let mut scene = Scene::new(def, player.pos, cam.forward().as_vec3());
    // Opening on a fade to black: black from the first frame, not after the actors gather.
    if let Some(Step::Fade(to, _)) = book.0[def].steps.first() {
        scene.fade = (*to, *to, 0.0, 0.0);
    }
    playing.0 = Some(scene);
}

/// NPCs near you by dialogue key: where they stand, and whether you can see them.
pub(crate) fn sight<'a>(player: &Player, book: &NpcBook, npcs: impl Iterator<Item = (&'a Transform, &'a Npc)>, world: &World, blocks: &Blocks) -> Vec<(String, Vec3, bool)> {
    let eye = player.pos + Vec3::Y * player.eye;
    let solid = |c: IVec3| world.block(BlockPos::new(c.x, c.y, c.z)).is_some_and(|id| blocks.registry.get(id).solid);
    npcs.filter(|(tf, _)| tf.translation.distance(player.pos) < 48.0)
        .filter_map(|(tf, n)| {
            let k = key_of(book, n)?;
            let head = tf.translation + Vec3::Y * (EYES - 0.1) * tf.scale.y;
            Some((k.to_string(), tf.translation, script::clear_line(eye, head, solid)))
        })
        .collect()
}

#[derive(SystemParam)]
struct Effects<'w> {
    story: ResMut<'w, Story>,
    inv: ResMut<'w, Inventory>,
    items: Res<'w, Items>,
    world: Res<'w, World>,
    blocks: Res<'w, Blocks>,
    spill: MessageWriter<'w, Spill>,
    encounter: MessageWriter<'w, StartEncounter>,
    hand_over: MessageWriter<'w, crate::npc::handover::HandOver>,
    portal: MessageWriter<'w, crate::portal::OpenPortal>,
}

impl Effects<'_> {
    /// The lasting part of a step (also done for skipped steps).
    fn apply(&mut self, step: &Step, player: Vec3, at: &dyn Fn(&Mark) -> Option<Vec3>) {
        match step {
            Step::Flag(f) => {
                self.story.flags.insert(f.clone());
            }
            Step::Clue(c) => {
                if !self.story.clues.contains(c) {
                    self.story.clues.push(c.clone());
                }
            }
            Step::Give(name, n) => match self.items.id(name) {
                Some(id) => {
                    if let Some(left) = self.inv.add(&self.items, Stack::new(id, *n)) {
                        self.spill.write(Spill { stack: left, at: player + Vec3::Y });
                    }
                }
                None => warn!("cutscene gives unknown item `{name}`"),
            },
            // Block changes wait (saved) until their area is loaded: `apply_edits`.
            Step::Swap { at: m, radius, from, to } => match at(m) {
                Some(c) => self.story.edits.push(Edit::Swap { at: c.floor().as_ivec3().to_array(), radius: *radius, from: from.clone(), to: to.clone() }),
                None => warn!("cutscene swap: no spot"),
            },
            Step::Place(m, block) => match at(m) {
                Some(c) => self.story.edits.push(Edit::Place { at: c.floor().as_ivec3().to_array(), block: block.clone() }),
                None => warn!("cutscene place: no spot"),
            },
            Step::Encounter(id) => {
                self.encounter.write(StartEncounter { id: id.clone(), at: player });
            }
            _ => {}
        }
    }
}

/// Gathers the actors, runs the steps, says the lines, ends the cutscene.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn direct(
    time: Res<Time>,
    book: Res<CutsceneBook>,
    npc_book: Res<NpcBook>,
    mut playing: ResMut<Playing>,
    (mut player, mut menus, keys, mouse): (ResMut<Player>, ResMut<Menus>, Res<ButtonInput<KeyCode>>, Res<ButtonInput<MouseButton>>),
    mut npcs: Query<(Entity, &mut Transform, &mut Npc), Without<FlyCamera>>,
    mut cursor: Single<&mut CursorOptions, With<PrimaryWindow>>,
    (mut spawn, mut sounds, mut cleared, mut ships): (MessageWriter<SpawnNpc>, MessageWriter<PlaySound>, MessageReader<EncounterCleared>, MessageWriter<PropCmd>),
    (mut commands, server, settings, places): (Commands, Res<AssetServer>, Option<Res<crate::settings::Settings>>, Res<Places>),
    mut fx: Effects,
) {
    let dt = time.delta_secs().min(0.05);
    let won: Vec<String> = cleared.read().map(|c| c.0.clone()).collect();
    let Some(scene) = playing.0.as_mut() else { return };
    let def = &book.0[scene.def];
    let steps = &def.steps;
    let place_at = &places.0;
    let mut where_is: HashMap<String, Vec3> = HashMap::new();
    for (e, tf, _) in &npcs {
        if let Some((k, _)) = scene.actors.iter().find(|(_, a)| **a == e) {
            where_is.insert(k.clone(), tf.translation);
        }
    }
    let (origin, forward) = (scene.origin, scene.forward);
    let resolve = |m: &Mark, where_is: &HashMap<String, Vec3>| script::resolve(m, origin, forward, |a| where_is.get(a).copied(), |p| place_at.get(p).copied());

    // Lock input (not while you fight an encounter).
    let lock = !scene.fighting(steps);
    if lock != scene.locked {
        scene.locked = lock;
        menus.open = lock;
        menus.still = lock;
        if !lock {
            cursor.grab_mode = CursorGrabMode::Locked;
            cursor.visible = false;
        }
    } else if lock {
        menus.open = true;
        menus.still = true;
    }

    // Gather the actors first.
    if let Some(waited) = scene.gathering.as_mut() {
        *waited += dt;
        let late = *waited > GATHER_MAX;
        let mut ready = true;
        for (key, mark) in &def.actors {
            let found = npcs
                .iter()
                .filter(|(_, _, n)| key_of(&npc_book, n) == Some(key.as_str()))
                .min_by(|a, b| a.1.translation.distance(player.pos).total_cmp(&b.1.translation.distance(player.pos)))
                .map(|(e, _, _)| e);
            let spot = resolve(mark, &where_is).and_then(|p| ground_near(&fx.world, &fx.blocks, p + Vec3::Y * 2.0).or(Some(p)));
            let Some(e) = found else {
                ready = false;
                if scene.spawned.insert(key.clone()) {
                    match (npc_book.kinds.iter().position(|k| &k.dialogue == key), spot) {
                        (Some(kind), Some(at)) => {
                            let mut npc = Npc::new(kind, yaw_of(player.pos - at));
                            npc.order = Order::Stay;
                            spawn.write(SpawnNpc { npc, at });
                        }
                        _ => warn!("cutscene {}: can't bring in `{key}`", def.id),
                    }
                } else if late {
                    // Never came (no such NPC): go on without it.
                    continue;
                }
                continue;
            };
            scene.actors.insert(key.clone(), e);
            let Ok((_, mut tf, mut npc)) = npcs.get_mut(e) else { continue };
            let d = tf.translation.distance(player.pos);
            let Some(spot) = spot else { continue };
            if d > PLACE_BEYOND || (late && d > NEARBY) {
                tf.translation = spot;
                npc.vel = Vec3::ZERO;
                npc.cue = Some(spot);
            } else if d > NEARBY {
                npc.cue = Some(spot);
                ready = false;
            } else if npc.cue.is_none() {
                npc.cue = Some(tf.translation);
            }
        }
        // Wait for the walkers.
        for e in scene.actors.values() {
            if let Ok((_, tf, npc)) = npcs.get(*e)
                && let Some(c) = npc.cue
                && Vec2::new(c.x - tf.translation.x, c.z - tf.translation.z).length() > CUE_NEAR * 2.0
            {
                ready = false;
            }
        }
        if ready || late {
            scene.gathering = None;
            scene.bars = Spring::default();
        } else {
            return;
        }
    }

    // How the step under way is doing.
    for w in &won {
        if scene.encounter.as_deref() == Some(w.as_str()) {
            scene.cleared = true;
        }
    }
    // A walker stuck short of its mark is put on it.
    if let Some(e) = scene.walker.as_ref().and_then(|a| scene.actors.get(a))
        && let Ok((_, mut tf, mut npc)) = npcs.get_mut(*e)
        && let Some(c) = npc.cue
    {
        let d = Vec2::new(c.x - tf.translation.x, c.z - tf.translation.z).length();
        if d < scene.walk_best.0 - 0.25 {
            scene.walk_best = (d, 0.0);
        } else {
            scene.walk_best.1 += dt;
        }
        if scene.walk_best.1 > WALK_STUCK && d > CUE_NEAR {
            tf.translation = c;
            npc.vel = Vec3::ZERO;
            scene.walk_best = (0.0, 0.0);
        }
    }
    let arrived = scene.walker.as_ref().and_then(|a| scene.actors.get(a)).and_then(|e| npcs.get(*e).ok()).is_none_or(|(_, tf, npc)| {
        npc.cue.is_none_or(|c| Vec2::new(c.x - tf.translation.x, c.z - tf.translation.z).length() <= CUE_NEAR * 1.6)
    });
    if mouse.just_pressed(MouseButton::Left)
        && let Some(l) = scene.line.as_mut()
    {
        l.done = true;
    }
    let status = Status { line_said: scene.line.as_ref().is_none_or(|l| l.done), arrived, cleared: scene.cleared };

    // Hold Esc to skip.
    scene.esc = if keys.pressed(KeyCode::Escape) && !scene.ending { scene.esc + dt } else { 0.0 };
    let player_pos = player.pos;
    let mut begun = Vec::new();
    if !scene.ending {
        if scene.esc >= SKIP_HOLD {
            for i in scene.runner.skip(steps) {
                if !cast(&steps[i], &scene.actors, &mut npcs, &mut commands) {
                    fx.apply(&steps[i], player_pos, &|m| resolve(m, &where_is));
                }
            }
            scene.ending = true;
        } else {
            begun = scene.runner.tick(steps, dt, status);
        }
    }

    for i in begun {
        let step = &steps[i];
        match step {
            Step::Say(actor, id) => {
                cast(step, &scene.actors, &mut npcs, &mut commands);
                let line = npc_book.lines.get(id);
                let text = npc_book.lines.text(id).to_string();
                let speaker = line.map_or(actor.as_str(), |l| l.speaker.as_str());
                let kind = npc_book.kinds.iter().find(|k| k.dialogue == speaker);
                let name = kind.map_or_else(|| capitalised(speaker), |k| k.name.clone());
                let title = kind.map_or(String::new(), |k| k.title.clone());
                let (pitch, rate) = kind.map_or((1.0, 6.0), |k| (k.voice.pitch, k.voice.rate));
                let recorded = matches!(crate::lines::voice(id), crate::lines::Voice::Recorded(_));
                // Turn to the speaker (an orbit keeps circling what it looks at).
                if actor != PLAYER && scene.free.is_none() {
                    scene.look = Some(Target::Actor(actor.clone()));
                    scene.look_time = 0.6;
                }
                // Left at your eyes, the camera cuts between the two dialogue
                // shots: over your shoulder when they speak, over theirs when you do.
                if scene.free.is_none() && scene.cam_move.is_none() && scene.cam_at.is_none() {
                    if actor != PLAYER {
                        scene.shot = Some((Shot::Yours, actor.clone()));
                    } else if let Some((_, them)) = scene.shot.take() {
                        scene.shot = Some((Shot::Theirs, them));
                    }
                }
                if scene.speaker.as_deref() != Some(actor.as_str()) {
                    scene.heard = scene.speaker.replace(actor.clone());
                }
                scene.line = Some(Said { actor: actor.clone(), id: id.clone(), speech: voice::speak(&text, rate), text, name, title, t: -0.25, recorded, pitch, done: false });
            }
            Step::Camera(target, secs) => {
                scene.shot = None;
                scene.look = Some(target.clone());
                scene.look_time = *secs;
            }
            Step::CameraMove(mark, target, secs) => {
                scene.shot = None;
                if let Some(to) = resolve(mark, &where_is) {
                    let from = scene.cam_at.unwrap_or(player.pos + Vec3::Y * player.eye);
                    scene.cam_move = Some((from, to, 0.0, secs.max(0.01)));
                    scene.free = None;
                }
                scene.look = Some(target.clone());
                scene.look_time = *secs;
            }
            Step::Cut(mark, target) => {
                scene.shot = None;
                if let Some(to) = resolve(mark, &where_is) {
                    scene.cam_move = Some((to, to, 0.0, 0.01));
                    scene.cam_at = Some(to);
                    scene.free = None;
                }
                scene.look = Some(target.clone());
                scene.snap = true;
            }
            Step::Orbit { around, radius, height, from, turn, secs } => {
                scene.shot = None;
                scene.free = Some(Free::Orbit { around: around.clone(), radius: *radius, height: *height, from: *from, turn: *turn, t: 0.0, secs: secs.max(0.01) });
                scene.look = Some(around.clone());
                scene.snap = true;
            }
            Step::Dive(mark, target, secs) => {
                scene.shot = None;
                if let Some(to) = resolve(mark, &where_is) {
                    let from = scene.cam_at.unwrap_or(player.pos + Vec3::Y * player.eye);
                    scene.free = Some(Free::Dive { from, to, t: 0.0, secs: secs.max(0.01) });
                }
                scene.look = Some(target.clone());
                scene.snap = true;
            }
            Step::Zoom(deg, secs) => {
                scene.zoom = (eased(scene.zoom), *deg, 0.0, *secs);
            }
            Step::Shake(strength, secs) => {
                scene.shake = (*strength, 0.0, secs.max(0.01));
            }
            Step::Roll(deg, secs) => {
                scene.roll = (eased(scene.roll), *deg, 0.0, *secs);
            }
            Step::Flash(secs) => {
                scene.flash = (0.0, secs.max(0.01));
            }
            Step::Lids(open, secs) => {
                scene.lids = (eased(scene.lids), *open, 0.0, *secs);
            }
            Step::Sound(name) => {
                sounds.write(PlaySound::new(name.clone()));
            }
            Step::Portal(mark, w, h, hold) => {
                if let Some(at) = resolve(mark, &where_is) {
                    let cam = scene.cam_at.unwrap_or(player.pos + Vec3::Y * player.eye);
                    let yaw = yaw_of(Vec3::new(cam.x - at.x, 0.0, cam.z - at.z));
                    fx.portal.write(crate::portal::OpenPortal { centre: at, lie: crate::portal::Lie::Upright { yaw }, size: Vec2::new(*w, *h), hold: *hold });
                }
            }
            Step::Ship { name, at, yaw, look } => {
                if let Some(at) = resolve(at, &where_is) {
                    ships.write(PropCmd::Ship { name: name.clone(), at, dir: script::turned(forward, *yaw), look: *look });
                }
            }
            Step::ShipTo(name, mark, secs) => {
                if let Some(to) = resolve(mark, &where_is) {
                    ships.write(PropCmd::To { name: name.clone(), to, secs: *secs });
                }
            }
            Step::Fire(from, to) => {
                ships.write(PropCmd::Fire { from: from.clone(), to: to.clone() });
            }
            Step::Unship(name) => {
                ships.write(PropCmd::Remove(name.clone()));
            }
            Step::Walk(actor, mark) => {
                let to = resolve(mark, &where_is).map(|p| ground_near(&fx.world, &fx.blocks, p + Vec3::Y * 2.0).unwrap_or(p));
                if let (Some(e), Some(to)) = (scene.actors.get(actor), to)
                    && let Ok((_, _, mut npc)) = npcs.get_mut(*e)
                {
                    npc.cue = Some(to);
                    npc.face = None;
                }
                scene.walker = Some(actor.clone());
                scene.walk_best = (f32::INFINITY, 0.0);
            }
            Step::Stand(mark, target) => {
                scene.shot = None;
                if let Some(to) = resolve(mark, &where_is) {
                    let to = ground_near(&fx.world, &fx.blocks, to + Vec3::Y * 2.0).unwrap_or(to);
                    player.pos = to;
                    player.vel = Vec3::ZERO;
                }
                scene.stand = match target {
                    Target::Player => None,
                    Target::Actor(a) => where_is.get(a).copied(),
                    Target::Mark(m) => resolve(m, &where_is),
                    Target::Ship(n) => place_at.get(&script::ship_key(n)).copied(),
                }
                .or(Some(player.pos + forward));
            }
            Step::Face(actor, target) => {
                let at = match target {
                    Target::Player => Some(player.pos),
                    Target::Actor(a) => where_is.get(a).copied(),
                    Target::Mark(m) => resolve(m, &where_is),
                    Target::Ship(n) => place_at.get(&script::ship_key(n)).copied(),
                };
                if let (Some(e), Some(at)) = (scene.actors.get(actor), at)
                    && let Ok((_, _, mut npc)) = npcs.get_mut(*e)
                {
                    npc.face = Some(at);
                }
            }
            Step::Fade(to, secs) => {
                scene.fade = (scene.fade_now(), *to, 0.0, *secs);
            }
            Step::Encounter(id) => {
                scene.encounter = Some(id.clone());
                scene.cleared = false;
                fx.apply(step, player_pos, &|m| resolve(m, &where_is));
            }
            Step::Wait(_) => {}
            Step::Follow(_) | Step::Crew(_) | Step::Remove(_) => {
                cast(step, &scene.actors, &mut npcs, &mut commands);
            }
            Step::Give(name, _) => {
                // The nearest actor within reach hands it over in person (`npc::handover`).
                let giver = scene
                    .actors
                    .values()
                    .filter_map(|e| npcs.get(*e).ok())
                    .map(|(e, tf, _)| (e, tf.translation.distance(player_pos)))
                    .filter(|(_, d)| *d < GIVE_REACH)
                    .min_by(|a, b| a.1.total_cmp(&b.1));
                if let (Some((npc, _)), Some(item)) = (giver, fx.items.id(name)) {
                    fx.hand_over.write(crate::npc::handover::HandOver { npc, item });
                }
                fx.apply(step, player_pos, &|m| resolve(m, &where_is));
            }
            _ => fx.apply(step, player_pos, &|m| resolve(m, &where_is)),
        }
    }

    // The line being said: voice, mouth, and done after a moment.
    if let Some(l) = scene.line.as_mut() {
        let before = l.t;
        l.t += dt;
        let speaker = scene.actors.get(&l.actor).copied();
        let at = speaker.and_then(|e| npcs.get(e).ok()).map(|(_, tf, _)| tf.translation + Vec3::Y * EYES);
        if l.recorded && before < 0.0 && l.t >= 0.0 {
            let volume = settings.as_ref().map_or(1.0, |s| s.volume);
            crate::lines::play_recording(&mut commands, &server, &l.id, volume, at);
        }
        if !l.recorded {
            for s in l.speech.starting(before, l.t) {
                let lilt = 1.0 + 0.07 * ((s.start * 7.3).sin() + 0.5 * (s.start * 2.1).cos());
                sounds.write(PlaySound { at, ..PlaySound::new(format!("voice_{}", s.vowel)).speed(l.pitch * lilt) });
            }
        }
        let speaking = !l.done && l.t >= 0.0 && l.t < l.speech.length;
        if let Some(e) = speaker
            && let Ok((_, _, mut npc)) = npcs.get_mut(e)
        {
            npc.mouth = if speaking { l.speech.mouth(l.t) } else { (0.0, 0.8) };
            npc.speaking = if speaking { 1.0 } else { 0.0 };
        }
        if l.t >= l.speech.length + LINE_HOLD {
            l.done = true;
        }
    }
    scene.fade.2 += dt;
    if let Some(m) = scene.cam_move.as_mut() {
        m.2 += dt;
    }
    scene.zoom.2 += dt;
    scene.shake.1 += dt;
    scene.roll.2 += dt;
    scene.flash.0 += dt;
    scene.lids.2 += dt;
    match scene.free.as_mut() {
        Some(Free::Orbit { t, .. }) | Some(Free::Dive { t, .. }) => *t += dt,
        None => {}
    }

    if !scene.ending && scene.runner.over(steps) {
        scene.ending = true;
    }
    if scene.ending {
        scene.line = None;
        if scene.fade.1 > 0.0 {
            scene.fade = (scene.fade_now(), 0.0, 0.0, 0.6);
        }
        if scene.lids.1 < 1.0 {
            scene.lids = (eased(scene.lids), 1.0, 0.0, 0.4);
        }
        if scene.bars.x < 0.02 && scene.fade_now() < 0.02 {
            // Over: everyone back to what they were doing.
            for e in scene.actors.values() {
                if let Ok((_, _, mut npc)) = npcs.get_mut(*e) {
                    npc.cue = None;
                    npc.face = None;
                    npc.mouth = (0.0, 0.8);
                    npc.speaking = 0.0;
                }
            }
            if scene.locked {
                menus.open = false;
                menus.still = false;
                cursor.grab_mode = CursorGrabMode::Locked;
                cursor.visible = false;
            }
            info!("cutscene {} done", def.id);
            fx.story.played.insert(def.id.clone());
            ships.write(PropCmd::Clear);
            playing.0 = None;
        }
    }
}

/// Steps that change an actor for good: follow you, or leave the world (true), or say a line,
/// which marks them met (false, so the line still plays). False for other steps.
fn cast(step: &Step, actors: &HashMap<String, Entity>, npcs: &mut Query<(Entity, &mut Transform, &mut Npc), Without<FlyCamera>>, commands: &mut Commands) -> bool {
    match step {
        // Someone who speaks in a cutscene has met you: their next talk opens on `again`,
        // not their first-meeting greeting.
        Step::Say(a, _) => {
            if let Some(e) = actors.get(a)
                && let Ok((_, _, mut npc)) = npcs.get_mut(*e)
            {
                npc.flags.insert(crate::npc::dialogue::MET.to_string());
            }
            false
        }
        Step::Follow(a) => {
            if let Some(e) = actors.get(a)
                && let Ok((_, _, mut npc)) = npcs.get_mut(*e)
            {
                npc.order = Order::Follow;
                npc.post = None;
                npc.flags.insert(crate::npc::dialogue::FOLLOWING.to_string());
            }
            true
        }
        Step::Crew(a) => {
            if let Some(e) = actors.get(a)
                && let Ok((_, _, mut npc)) = npcs.get_mut(*e)
            {
                npc.order = Order::Follow;
                npc.post = None;
                npc.flags.insert(crate::npc::dialogue::FOLLOWING.to_string());
                npc.flags.insert(crate::npc::homes::CREW.to_string());
                npc.flags.remove(crate::npc::homes::HOMEWARD);
            }
            true
        }
        Step::Remove(a) => {
            if let Some(e) = actors.get(a) {
                commands.entity(*e).despawn();
            }
            true
        }
        _ => false,
    }
}

fn capitalised(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Turns (and moves) the camera to what the cutscene looks at, then zooms, tips and shakes it.
#[allow(clippy::too_many_arguments)]
fn camera(
    time: Res<Time<Real>>,
    book: Res<CutsceneBook>,
    mut playing: ResMut<Playing>,
    player: Res<Player>,
    npcs: Query<(&Transform, Option<&crate::npc::body::Rig>), (With<Npc>, Without<FlyCamera>)>,
    globals: Query<&GlobalTransform>,
    cam: Single<(&mut Transform, &mut FlyCamera, &mut Projection)>,
    places: Res<Places>,
    settings: Option<Res<crate::settings::Settings>>,
    mut zoomed: Local<bool>,
    mut view: ResMut<crate::camera::View>,
) {
    let (mut tf, mut fly, mut proj) = cam.into_inner();
    let setting = settings.as_ref().map_or(70.0, |s| s.fov);
    let set_fov = |proj: &mut Projection, deg: f32| {
        if let Projection::Perspective(p) = proj {
            p.fov = deg.to_radians();
        }
    };
    let Some(scene) = playing.0.as_mut() else {
        if *zoomed {
            *zoomed = false;
            set_fov(&mut proj, setting);
        }
        return;
    };
    // The field of view eases between zooms; 0 is the setting.
    let fov = |v: f32| if v <= 0.0 { setting } else { v };
    let (z0, z1, zt, zs) = scene.zoom;
    if z0 > 0.0 || z1 > 0.0 || *zoomed {
        let k = if zs <= 0.0 { 1.0 } else { smooth(zt / zs) };
        set_fov(&mut proj, fov(z0) + (fov(z1) - fov(z0)) * k);
        *zoomed = true;
    }
    if scene.gathering.is_some() && scene.look.is_none() || scene.fighting(&book.0[scene.def].steps) {
        scene.cam = None;
        return;
    }
    let dt = time.delta_secs().min(0.05);
    let at = |key: &str| scene.actors.get(key).and_then(|e| npcs.get(*e).ok()).map(|(t, _)| t.translation);
    let raw_face = |key: &str| scene.actors.get(key).and_then(|e| npcs.get(*e).ok()).map(|(t, rig)| crate::npc::focus(t, rig, &globals));
    // The actor the camera is on: its face is followed with drag, not 1:1.
    let framed_key = match (&scene.shot, &scene.free, &scene.look) {
        (Some((_, them)), None, _) if scene.cam_move.is_none() => Some(them.clone()),
        (_, Some(Free::Orbit { around: Target::Actor(a), .. }), _) => Some(a.clone()),
        (_, _, Some(Target::Actor(a))) => Some(a.clone()),
        _ => None,
    };
    let framed = framed_key.and_then(|k| {
        let now = raw_face(&k)?;
        let kept = match &scene.framed {
            Some((was, p)) if *was == k => crate::npc::talk::drag(*p, now, dt),
            _ => now,
        };
        Some((k, kept))
    });
    let face = |key: &str| match &framed {
        Some((k, p)) if k == key => Some(*p),
        _ => raw_face(key),
    };
    let place_at = &places.0;
    let aim = |t: &Target| match t {
        Target::Player => Some(player.pos + Vec3::Y * 1.4),
        Target::Actor(a) => face(a),
        Target::Mark(m) => script::resolve(m, scene.origin, scene.forward, |a| at(a), |p| place_at.get(p).copied()),
        Target::Ship(n) => place_at.get(&script::ship_key(n)).copied(),
    };
    // Where the camera is: circling, falling, moving, or left where it was.
    let pos = match &scene.free {
        Some(Free::Orbit { around, radius, height, from, turn, t, secs }) => aim(around).map(|c| script::orbit_point(c, scene.forward, *radius, *height, *from, *turn, t / secs)),
        Some(Free::Dive { from, to, t, secs }) => Some(from.lerp(*to, script::fall(t / secs))),
        None => scene.cam_move.map(|(a, b, t, s)| a.lerp(b, smooth(t / s))),
    };
    if let Some(p) = pos {
        tf.translation = p;
        scene.cam_at = Some(p);
    }
    scene.away = tf.translation.distance(player.pos + Vec3::Y * player.eye) > 0.6;
    let mut point = scene.look.as_ref().and_then(aim);
    // A dialogue shot: drawn from beside a shoulder (`camera::pull_back`), aimed from there.
    let mut from = tf.translation;
    let mut frame = 0.0;
    let mut shot_now = None;
    if let Some((which, them)) = &scene.shot
        && scene.free.is_none()
        && scene.cam_move.is_none()
        && let Some(them) = face(them)
    {
        let (offset, look, f) = crate::npc::talk::shot(*which, tf.translation, them);
        view.shoulder = Some(crate::camera::Shoulder { offset, toward: them });
        from += offset;
        point = Some(look);
        frame = f;
        shot_now = Some(*which);
    }
    if shot_now.is_some() && shot_now != scene.shot_was {
        scene.snap = true;
    }
    scene.shot_was = shot_now;
    if let Some(point) = point {
        let d = point - from;
        if d.length_squared() >= 0.01 {
            let yaw = yaw_of(d) + frame;
            let pitch = d.y.atan2(Vec2::new(d.x, d.z).length()).clamp(-1.5, 1.5);
            // Cuts, orbits and falls look straight at it; otherwise the view eases round.
            if scene.snap || scene.free.is_some() {
                scene.snap = false;
                scene.cam = Some([Spring { x: yaw, v: 0.0 }, Spring { x: pitch, v: 0.0 }]);
                fly.yaw += crate::npc::motion::wrap(yaw - fly.yaw);
                fly.pitch = pitch.clamp(-1.54, 1.54);
            } else {
                let springs = scene.cam.get_or_insert_with(|| [Spring { x: fly.yaw, v: 0.0 }, Spring { x: fly.pitch, v: 0.0 }]);
                let ease = (scene.look_time * 0.35).max(0.15);
                let y = springs[0].step_angle(yaw, ease, dt);
                let p = springs[1].step(pitch, ease, dt);
                fly.yaw += crate::npc::motion::wrap(y - fly.yaw);
                fly.pitch = p.clamp(-1.54, 1.54);
            }
        }
    }
    scene.framed = framed;
    // Tip and shake on top.
    let roll = eased(scene.roll).to_radians();
    let (strength, st, ss) = scene.shake;
    let k = if st < ss { strength * (1.0 - st / ss) } else { 0.0 };
    let w = time.elapsed_secs() * 31.0;
    let jolt = Vec3::new((w * 1.3).sin() + (w * 0.7).cos() * 0.5, (w * 1.7).cos() + (w * 0.9).sin() * 0.5, (w * 1.1).sin()) * k;
    tf.rotation = Quat::from_euler(EulerRot::YXZ, fly.yaw + jolt.x * 0.03, fly.pitch + jolt.y * 0.03, roll + jolt.z * 0.04);
    if k > 0.0 {
        tf.translation += jolt * 0.12;
    }
}

/// Eye contact: the actors look at whoever is speaking, and the speaker at whoever
/// spoke before them (you, if nobody else has), never at the camera.
#[allow(clippy::type_complexity)]
fn gazes(
    playing: Res<Playing>,
    player: Res<Player>,
    npcs: Query<(&Transform, Option<&crate::npc::body::Rig>), (With<Npc>, Without<FlyCamera>)>,
    globals: Query<&GlobalTransform>,
    mut look_at: ResMut<crate::npc::body::LookAt>,
) {
    look_at.0.clear();
    let Some(scene) = playing.0.as_ref() else { return };
    let Some(speaker) = scene.speaker.as_deref() else { return };
    let you = player.pos + Vec3::Y * player.eye;
    let face = |key: &str| {
        if key == PLAYER {
            return Some(you);
        }
        scene.actors.get(key).and_then(|e| npcs.get(*e).ok()).map(|(t, rig)| crate::npc::focus(t, rig, &globals))
    };
    let spoken_to = scene.heard.as_deref().filter(|h| *h != speaker).and_then(face).unwrap_or(you);
    let speaking = face(speaker).unwrap_or(you);
    for (key, e) in &scene.actors {
        let at = if key == speaker { spoken_to } else { speaking };
        look_at.0.insert(*e, at);
    }
}

/// Bars and subtitle (through the talk's), the fade, the flash and the eyelids.
#[allow(clippy::type_complexity)]
fn show(
    time: Res<Time<Real>>,
    book: Res<CutsceneBook>,
    mut playing: ResMut<Playing>,
    mut talk: ResMut<Talk>,
    mut fade: Single<&mut BackgroundColor, (With<FadeUi>, Without<FlashUi>)>,
    mut flash: Single<&mut BackgroundColor, (With<FlashUi>, Without<FadeUi>)>,
    mut lids: Query<(&mut Node, &mut Visibility), With<LidUi>>,
) {
    let dt = time.delta_secs().min(0.05);
    let cover = playing.0.as_ref().map_or(0.0, |s| lid_cover(eased(s.lids)));
    for (mut node, mut vis) in &mut lids {
        let want = if cover > 0.01 { Visibility::Inherited } else { Visibility::Hidden };
        if *vis != want {
            *vis = want;
        }
        if node.height != Val::Percent(cover) {
            node.height = Val::Percent(cover);
        }
    }
    let white = playing.0.as_ref().map_or(0.0, |s| if s.flash.1 > 0.0 { (1.0 - s.flash.0 / s.flash.1).clamp(0.0, 1.0) } else { 0.0 });
    let white = white * 0.9;
    if flash.0.alpha() != white {
        flash.0 = Color::WHITE.with_alpha(white);
    }
    let Some(scene) = playing.0.as_mut() else {
        if talk.scene.is_some() {
            talk.scene = None;
        }
        if fade.0.alpha() > 0.0 {
            fade.0 = Color::BLACK.with_alpha(0.0);
        }
        return;
    };
    let fighting = scene.fighting(&book.0[scene.def].steps);
    let target = if scene.ending || fighting { 0.0 } else { 1.0 };
    let bars = scene.bars.step(target, 0.16, dt);
    fade.0 = Color::BLACK.with_alpha(scene.fade_now().clamp(0.0, 1.0));
    if fighting {
        talk.scene = None;
        return;
    }
    let (name, title, text) = match &scene.line {
        Some(l) => {
            let n = if l.done { l.text.chars().count() } else if l.t < 0.0 { 0 } else { l.speech.shown(l.t) };
            (l.name.clone(), l.title.clone(), l.text.chars().take(n).collect())
        }
        None => Default::default(),
    };
    talk.scene = Some(SceneView { bars, name, title, text });
}

/// Makes the cutscenes' block changes once their area is loaded (they wait in `Story.edits`, saved).
fn apply_edits(time: Res<Time<Real>>, mut timer: Local<f32>, mut story: ResMut<Story>, mut world: ResMut<World>, blocks: Res<Blocks>) {
    *timer -= time.delta_secs();
    if *timer > 0.0 || story.edits.is_empty() {
        return;
    }
    *timer = 0.5;
    let reg = &blocks.registry;
    story.edits.retain(|e| match e {
        Edit::Swap { at, radius, from, to } => {
            let (Some(a), Some(b)) = (reg.id(from), reg.id(to)) else {
                warn!("cutscene swap: no block `{from}` or `{to}`");
                return false;
            };
            let r = *radius;
            let c = IVec3::from_array(*at);
            // Every chunk in the box must be there.
            let step = voxel::CHUNK_SIZE as i32;
            let span = |lo: i32, hi: i32| (lo..=hi).step_by(step as usize).chain(std::iter::once(hi));
            for x in span(c.x - r, c.x + r) {
                for y in span(c.y - r, c.y + r) {
                    for z in span(c.z - r, c.z + r) {
                        if world.block(BlockPos::new(x, y, z)).is_none() {
                            return true;
                        }
                    }
                }
            }
            for x in -r..=r {
                for y in -r..=r {
                    for z in -r..=r {
                        let p = BlockPos::new(c.x + x, c.y + y, c.z + z);
                        if world.block(p) == Some(a) {
                            world.set_block(p, b);
                        }
                    }
                }
            }
            false
        }
        Edit::Place { at, block } => {
            let Some(id) = reg.id(block) else {
                warn!("cutscene place: no block `{block}`");
                return false;
            };
            let p = BlockPos::new(at[0], at[1], at[2]);
            if world.block(p).is_none() {
                return true;
            }
            world.set_block(p, id);
            false
        }
    });
}

fn store(dir: &SaveDir, story: &Story) {
    match ron::ser::to_string_pretty(story, ron::ser::PrettyConfig::default()) {
        Ok(text) => {
            if let Err(e) = std::fs::write(dir.file(FILE), text) {
                warn!("saving {FILE}: {e}");
            }
        }
        Err(e) => warn!("{FILE}: {e}"),
    }
}

fn save_now_and_then(time: Res<Time<Real>>, mut since: Local<f32>, dir: Res<SaveDir>, story: Res<Story>) {
    *since += time.delta_secs();
    if *since < 30.0 || screenshot_run() {
        return;
    }
    *since = 0.0;
    store(&dir, &story);
}

fn save_on_exit(mut exit: MessageReader<AppExit>, dir: Res<SaveDir>, story: Res<Story>) {
    if exit.read().next().is_some() && !screenshot_run() {
        store(&dir, &story);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eyelids_and_easing() {
        assert_eq!(lid_cover(1.0), 0.0);
        assert!(lid_cover(0.0) > 50.0, "shut lids overlap");
        assert!(lid_cover(0.5) > 0.0 && lid_cover(0.5) < 50.0);
        assert_eq!(eased((0.0, 10.0, 0.0, 0.0)), 10.0, "no time: straight there");
        assert_eq!(eased((0.0, 10.0, 1.0, 2.0)), 5.0);
        assert_eq!(eased((0.0, 10.0, 3.0, 2.0)), 10.0);
    }

    #[test]
    fn names_for_speakers_without_an_npc() {
        assert_eq!(capitalised("nayphen"), "Nayphen");
        assert_eq!(smooth(0.0), 0.0);
        assert_eq!(smooth(1.0), 1.0);
    }

    /// C15: two actors gathered from marks, walked in, facing, lines in order.
    #[test]
    fn a_cutscene_with_two_actors_runs_through() {
        let list = script::load(include_str!("../../../../assets/data/cutscenes.ron")).unwrap();
        let c = list.iter().find(|c| c.id == "C15").unwrap();
        let origin = Vec3::new(0.0, 10.0, 0.0);
        let at = |m: &Mark| script::resolve(m, origin, Vec3::NEG_Z, |_| None, |_| None).unwrap();
        // Wren starts on the right, Liora on the left, both ahead of you.
        let (w, l) = (at(&c.actors["wren"]), at(&c.actors["liora"]));
        assert!(w.x > 0.0 && l.x < 0.0 && w.z < 0.0 && l.z < 0.0);
        let mut r = Runner::default();
        let mut said = Vec::new();
        let mut walked = Vec::new();
        let mut status = Status::default();
        for _ in 0..200 {
            for i in r.tick(&c.steps, 0.1, status) {
                match &c.steps[i] {
                    Step::Say(a, id) => said.push((a.clone(), id.clone())),
                    Step::Walk(a, _) => walked.push(a.clone()),
                    _ => {}
                }
            }
            // Each walk arrives and each line is said a tick later.
            status = Status { line_said: true, arrived: true, cleared: false };
            if r.over(&c.steps) {
                break;
            }
        }
        assert!(r.over(&c.steps));
        assert_eq!(walked, vec!["wren", "liora"]);
        let who: Vec<&str> = said.iter().map(|(a, _)| a.as_str()).collect();
        assert_eq!(who, vec!["wren", "player", "wren", "liora", "wren", "liora", "player"]);
        assert!(matches!(c.steps.last(), Some(Step::Flag(f)) if f == "airship_built"));
        // Both join your crew.
        let crew: Vec<&str> = c.steps.iter().filter_map(|s| if let Step::Crew(a) = s { Some(a.as_str()) } else { None }).collect();
        assert_eq!(crew, vec!["wren", "liora"]);
    }
}

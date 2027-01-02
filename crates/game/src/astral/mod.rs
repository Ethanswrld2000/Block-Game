//! The astral plane: Brindlespheimer's vision and the island fields the court
//! hides its enemies in.
//!
//! Talk to Brindlespheimer (one, at his mossy stones, `cast`) and ask for the
//! vision: a menu of places (`vision`, `assets/data/astral.ron`) opening in story
//! order. A Dungeon place casts the spirit form and warps you into that dungeon's
//! run (`delve`) as before. An Islands place does the same, but the warp drops
//! you onto a field of floating islands joined by bridges (`worldgen::astral`,
//! laid out fresh each visit, built in the astral region by `world::AstralArea`
//! and never saved), dressed in the dungeon's theme.
//!
//! On the islands: waves of the theme's foes come over the bridges, faster,
//! bigger and tougher the longer you stay (`rules::pressure`). Boss islands are
//! rare; setting foot on one wakes its boss. The first boss you put down there
//! frees the place's prisoner (chained at the island's far side), counts as
//! clearing that story dungeon (story beats, `Delve`) and drops its urn.
//!
//! You fall in the way you used to fall into a dungeon (cutscene `D_enter`
//! after the warp). The ways out are blue flames (`flames`): one in the start
//! island's circle of posts and a few on islands further out; stand within the
//! ring round one and it lifts you, and after `flames::HOLD` seconds you're back
//! with Brindlespheimer. Falling off, or your spirit falling
//! (`dungeon::spirit`), also wakes you at the stones.
//!
//! The Flooded Crypt has poisonous water instead of the void, with a tide (`sea`).
//!
//! Screenshots: `BLOCKGAME_VISION=1` opens the vision, `BLOCKGAME_ASTRAL=2` starts on
//! the islands of story place 2 (`=2:boss` beside a boss island).

pub mod flames;
pub mod cult;
pub mod rules;
pub mod sea;
pub mod vision;
pub mod weather;

use std::collections::HashSet;
use std::sync::Arc;

use bevy::prelude::*;
use worldgen::{Area, Dungeon, IsleKind};

use crate::camera::FlyCamera;
use crate::combat::{Foe, FoeBook, FoeSlain, SpawnFoe};
use crate::delve::Below;
use crate::dungeon::spirit::Spirit;
use crate::inventory::grid::Stack;
use crate::inventory::loot::Loot;
use crate::inventory::Spill;
use crate::items::Items;
use crate::npc::body::SpawnNpc;
use crate::npc::{Npc, NpcBook, Order};
use crate::player::Player;
use crate::save::SaveDir;
use crate::notice::Notice;
use crate::survival::Survival;
use crate::world::{AstralArea, Generator, World};

pub struct AstralPlugin;

impl Plugin for AstralPlugin {
    fn build(&self, app: &mut App) {
        let data = rules::load(include_str!("../../../../assets/data/astral.ron")).unwrap_or_else(|e| panic!("{e}"));
        app.insert_resource(Data(data))
            .init_resource::<Astral>()
            .init_resource::<Arrive>()
            .add_plugins((vision::VisionPlugin, weather::plugin, cult::plugin, sea::plugin))
            // Before a screenshot's `BLOCKGAME_CAMERA`, so it can look round the islands.
            .add_systems(crate::menu::GamePostStartup, start_here.after(crate::world::setup_generator).after(crate::delve::DelveStartup).before(crate::autoshot::place_camera))
            .add_systems(
                crate::menu::GameUpdate,
                (arrive, flames::rise, run_visit, slain, rewake).chain().after(crate::delve::DelveSet),
            )
            .add_systems(crate::menu::GameUpdate, (motes, flames::draw));
    }
}

#[derive(Resource)]
pub struct Data(pub rules::AstralData);

/// Set by the warp (`delve::warp`) when it lands you on story place n's islands.
#[derive(Resource, Default)]
pub struct Arrive(pub Option<u8>);

/// Every foe of a visit carries `TAG` in its tag's top byte; a boss also has
/// `BOSS` and its island's cell below.
pub const TAG: u32 = 0xA500_0000;
const BOSS: u32 = 0x0080_0000;
/// A cultist (`cult`), with its island's cell below.
const CULT: u32 = 0x0040_0000;

fn cell_bits(cell: (i32, i32)) -> u32 {
    (((cell.0 + 64) as u32 & 0x7F) << 8) | ((cell.1 + 64) as u32 & 0x7F)
}

fn bits_cell(t: u32) -> (i32, i32) {
    (((t >> 8) & 0x7F) as i32 - 64, (t & 0x7F) as i32 - 64)
}

pub(crate) fn cult_tag(cell: (i32, i32)) -> u32 {
    TAG | CULT | cell_bits(cell)
}

pub(crate) fn cult_cell(t: u32) -> Option<(i32, i32)> {
    (t & 0xFF00_0000 == TAG && t & CULT != 0 && t & BOSS == 0).then(|| bits_cell(t))
}

fn boss_tag(cell: (i32, i32)) -> u32 {
    TAG | BOSS | cell_bits(cell)
}

fn tag_cell(t: u32) -> Option<(i32, i32)> {
    (t & 0xFF00_0000 == TAG && t & BOSS != 0).then(|| bits_cell(t))
}

pub fn is_astral(t: u32) -> bool {
    t & 0xFF00_0000 == TAG
}

/// One visit to an island field.
pub struct Visit {
    pub chain: u8,
    pub dungeon: Arc<Dungeon>,
    pub area: Arc<Area>,
    /// Seconds spent there (the plane pushes harder as they add up).
    pub seconds: f32,
    next_wave: f32,
    /// Boss islands whose boss has woken / fallen.
    woke: HashSet<(i32, i32)>,
    down: HashSet<(i32, i32)>,
    /// The prisoner has been chained on a boss island this visit.
    chained: bool,
    /// The threat level last told (`rules::threat`).
    threat: u8,
}

#[derive(Resource, Default)]
pub struct Astral {
    pub visit: Option<Visit>,
    /// Visits made this session (each lays the field out afresh).
    pub visits: u32,
}

/// Is this point on an astral island field?
pub fn in_astral(p: Vec3) -> bool {
    p.y > worldgen::SKY_MAX as f32 && worldgen::in_astral(p.x as i32, p.z as i32)
}

/// The prisoner waiting on a boss island (not saved; goes with the visit).
pub const PRISON_POST: u64 = crate::story::PRISON_POST;

/// Where you wake after the plane: Brindlespheimer's stones (or the spawn).
fn home(below: &Below, generator: &Generator) -> Vec3 {
    crate::delve::wake_spot(below.home, &generator.0)
}

fn put_at(player: &mut Player, cam: &mut Query<(&mut Transform, &mut FlyCamera)>, to: Vec3, look: Option<Vec3>) {
    player.pos = to;
    player.vel = Vec3::ZERO;
    player.ready = false;
    for (mut tf, mut fly) in cam.iter_mut() {
        tf.translation = to + Vec3::Y * crate::player::EYE;
        if let Some(at) = look {
            let d = at - tf.translation;
            fly.yaw = (-d.x).atan2(-d.z);
            fly.pitch = 0.0;
            tf.rotation = Quat::from_euler(EulerRot::YXZ, fly.yaw, 0.0, 0.0);
        }
    }
}

/// Everything a visit's start and end touch.
#[derive(bevy::ecs::system::SystemParam)]
struct Trip<'w, 's> {
    commands: Commands<'w, 's>,
    astral: ResMut<'w, Astral>,
    area: ResMut<'w, AstralArea>,
    world: ResMut<'w, World>,
    player: ResMut<'w, Player>,
    cam: Query<'w, 's, (&'static mut Transform, &'static mut FlyCamera)>,
    foes: Query<'w, 's, (Entity, &'static Foe)>,
    npcs: Query<'w, 's, (Entity, &'static Npc)>,
    generator: Res<'w, Generator>,
    story: Res<'w, crate::cutscene::Story>,
    data: Res<'w, Data>,
    chests: ResMut<'w, crate::inventory::Chests>,
    gorilla: MessageWriter<'w, crate::gorilla::SpawnGorilla>,
}

impl Trip<'_, '_> {
    /// Lay a fresh field out for story place `chain` and put you on its start island.
    fn begin(&mut self, chain: u8) -> Option<String> {
        let g = &self.generator.0;
        let d = g.chain_dungeon(chain)?;
        self.astral.visits += 1;
        let salt = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.subsec_nanos());
        let area = Arc::new(Area::new(g.seed() ^ salt as u64, chain, self.astral.visits, d.theme).with_sea(g.delves.themes[d.theme].sea.as_ref()));
        self.forget();
        self.area.0 = Some(area.clone());
        // Facing the start island's flame: the way back out.
        let exit = Vec3::from_array(area.exit());
        put_at(&mut self.player, &mut self.cam, Vec3::from_array(area.entry()), Some(exit));
        self.astral.visit = Some(Visit { chain, dungeon: d, area, seconds: 0.0, next_wave: rules::FIRST_WAVE, woke: HashSet::new(), down: HashSet::new(), chained: false, threat: 1 });
        self.data.0.areas.iter().find(|a| a.chain == chain).map(|a| a.title.clone())
    }

    /// Drop the field's chunks so the next area (or none) is built there.
    fn forget(&mut self) {
        for e in self.world.forget_pocket() {
            self.commands.entity(e).despawn();
        }
        // The abandoned houses' chests fill afresh with the next field.
        self.chests.map.retain(|p, _| !worldgen::in_astral(p.x, p.z));
    }

    /// End the visit: its foes and an unfreed prisoner go; `to` = where you wake.
    fn end(&mut self, to: Option<Vec3>) {
        let Some(v) = self.astral.visit.take() else { return };
        for (e, f) in &self.foes {
            if is_astral(f.tag) {
                self.commands.entity(e).despawn();
            }
        }
        let place = self.data.0.areas.iter().find(|a| a.chain == v.chain);
        let freed = place.and_then(|p| p.found.as_ref()).is_some_and(|f| self.story.flags.contains(f));
        if !freed {
            for (e, n) in &self.npcs {
                if n.post == Some(PRISON_POST) {
                    self.commands.entity(e).despawn();
                }
            }
        }
        self.area.0 = None;
        self.forget();
        if let Some(at) = to {
            put_at(&mut self.player, &mut self.cam, at, None);
        }
    }
}

/// `BLOCKGAME_ASTRAL=n[:boss]`, and never wake up on the islands with no visit (a save made there).
fn start_here(mut trip: Trip, below: Res<Below>, mut spirit: ResMut<Spirit>, mut s: ResMut<Survival>) {
    if let Ok(v) = std::env::var("BLOCKGAME_ASTRAL") {
        let mut parts = v.split(':');
        let n = parts.next().and_then(|p| p.parse::<u8>().ok()).unwrap_or(2);
        if let Some(d) = trip.generator.0.chain_dungeon(n) {
            spirit.enter_as_spirit(d, &mut s);
            trip.begin(n);
            if parts.next() == Some("boss")
                && let Some(v) = &trip.astral.visit
            {
                let b = v.area.isle(v.area.sure_boss.0, v.area.sure_boss.1).expect("the sure boss island");
                let at = Vec3::from_array(b.spot(0.3, 1.0));
                let edge = Vec3::from_array(b.spot(std::f32::consts::PI, 0.7));
                put_at(&mut trip.player, &mut trip.cam, edge, Some(at));
            }
            return;
        }
    }
    if in_astral(trip.player.pos) {
        let to = home(&below, &trip.generator);
        put_at(&mut trip.player, &mut trip.cam, to, None);
    }
}

/// The warp has landed you: lay the field out, stand you on it and drop you in
/// (the old dungeon fall, cutscene `D_enter`; it waits for the ground to load).
fn arrive(mut trip: Trip, mut arrive: ResMut<Arrive>, mut toast: MessageWriter<Notice>, mut cutscene: MessageWriter<crate::cutscene::StartCutscene>) {
    let Some(n) = arrive.0.take() else { return };
    if let Some(title) = trip.begin(n) {
        cutscene.write(crate::cutscene::StartCutscene(crate::delve::warp::ENTER_CUTSCENE.into()));
        toast.write(Notice::place(title, "The Astral Plane"));
        toast.write(Notice::info("Stand by a blue flame to go back. The longer you stay, the more come"));
    }
}

/// The visit itself: waves, boss islands, the way back, and falling off.
#[allow(clippy::too_many_arguments)]
fn run_visit(
    mut trip: Trip,
    time: Res<Time>,
    below: Res<Below>,
    warp: Res<crate::delve::warp::Warp>,
    book: Res<FoeBook>,
    mut spawn: MessageWriter<SpawnFoe>,
    mut toast: MessageWriter<Notice>,
    mut dice: Local<u32>,
) {
    if warp.busy() {
        return;
    }
    let pos = trip.player.pos;
    let to = home(&below, &trip.generator);
    // The plane is a realm of its own: there's no way in but the vision. Found
    // there with no visit (flown over to it), you wake by the stones.
    if trip.astral.visit.is_none() {
        if in_astral(pos) {
            put_at(&mut trip.player, &mut trip.cam, to, None);
            toast.write(Notice::info("The plane lets no one in uninvited").detail("You wake by the stones"));
        }
        return;
    }
    // Flown out past the plane's edge: the vision lets go and you wake by the
    // stones, never out in the overworld's sky.
    if !in_astral(pos) {
        let edge = worldgen::astral::ASTRAL_HALF as f32 + 400.0;
        let near = (pos.x - worldgen::ASTRAL[0] as f32).abs() < edge && (pos.z - worldgen::ASTRAL[2] as f32).abs() < edge && pos.y > worldgen::SKY_MAX as f32;
        // Gone some other way (a respawn, a teleport): the visit ends where you are.
        trip.end(near.then_some(to));
        if near {
            toast.write(Notice::warn("The vision breaks").detail("You left the plane"));
        }
        return;
    }
    let strength = trip.astral.visit.as_ref().map_or(1.0, |v| trip.data.0.strength(v.chain));
    let Some(v) = trip.astral.visit.as_mut() else { return };
    let area = v.area.clone();
    // Off the edge: the vision lets go of you.
    if pos.y < (worldgen::ASTRAL[1] - 60) as f32 {
        trip.end(Some(to));
        toast.write(Notice::warn("The vision breaks").detail("You fell from the plane"));
        return;
    }
    if !trip.player.ready {
        return;
    }
    v.seconds += time.delta_secs();
    let (level, _) = rules::threat(v.seconds);
    if level > v.threat {
        v.threat = level;
        toast.write(Notice::warn(format!("Threat level {level}: {}", rules::threat_name(level))).detail("More come, and they hit harder"));
    }
    let theme = &trip.generator.0.delves.themes[v.dungeon.theme].def;
    let find = |name: &str| book.kinds.iter().position(|k| k.name == name);
    let mut rand = || {
        *dice = dice.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (*dice >> 8) as f32 / (1u32 << 24) as f32
    };
    // A boss island wakes its boss when you set foot on it.
    if let Some(isle) = area.isle_at(pos.x, pos.z)
        && isle.kind == IsleKind::Boss
        && pos.y >= (isle.top - 1) as f32
        && v.woke.insert(isle.cell)
    {
        let at = Vec3::from_array(area.boss_spot(&isle));
        if theme.boss == crate::gorilla::BOSS {
            // The jungle's boss is a fight of its own (`game::gorilla`), opened by the evil ancestor's cutscene.
            trip.gorilla.write(crate::gorilla::SpawnGorilla { at, tag: boss_tag(isle.cell), boost: strength * rules::boss_boost(v.seconds), intro: true });
        } else if let Some(kind) = find(&theme.boss) {
            spawn.write(SpawnFoe { boost: strength * rules::boss_boost(v.seconds), tag: boss_tag(isle.cell), ..SpawnFoe::new(kind, at) });
            toast.write(Notice::warn(book.kinds[kind].title.clone()).detail("Something the court keeps here wakes"));
        }
    }
    // Waves: from the islands round you, over the bridges.
    // Foes left far behind go (so new waves can come).
    let mut live = 0;
    for (e, f) in &trip.foes {
        // Bosses and cultists keep to their islands; they don't count as a wave.
        if !is_astral(f.tag) || tag_cell(f.tag).is_some() || cult_cell(f.tag).is_some() {
            continue;
        }
        live += 1;
        if f.home.distance(pos) > rules::WAVE_GONE && f.health > 0.0 {
            trip.commands.entity(e).despawn();
        }
    }
    let p = rules::pressure(v.seconds);
    if v.seconds < v.next_wave {
        return;
    }
    let first = v.next_wave == rules::FIRST_WAVE;
    v.next_wave = v.seconds + p.every;
    if live >= p.cap {
        return;
    }
    let here = area.nearest(pos.x, pos.z);
    let mut from: Vec<worldgen::Isle> = here.map(|i| area.neighbours(i.cell)).unwrap_or_default();
    from.retain(|i| i.kind != IsleKind::Start);
    if from.is_empty()
        && let Some(i) = here.filter(|i| i.kind == IsleKind::Plain)
    {
        from.push(i);
    }
    let list: Vec<usize> = theme.foes.iter().chain(&trip.data.0.foes).filter_map(|n| find(n)).collect();
    if from.is_empty() || list.is_empty() {
        return;
    }
    let n = (if first { rules::FIRST_GROUP } else { p.group } as usize).min(p.cap - live);
    // Your own island (the start one too) can send them, so a foe isn't always an island or more away,
    // past where it can see you (the islands round the start are 50-90 blocks off).
    if let Some(i) = here.filter(|i| i.kind != IsleKind::Boss && !from.iter().any(|f| f.cell == i.cell)) {
        from.push(i);
    }
    for k in 0..n {
        // Off the trunks of an overgrown place's trees; near enough that it sees you and comes.
        let flora = trip.generator.0.delves.themes[v.dungeon.theme].def.astral.as_ref();
        let spots: Vec<[f32; 3]> = from
            .iter()
            .flat_map(|isle| (0..rules::WAVE_TRIES).map(|_| (*isle, rand() * std::f32::consts::TAU, 0.35 + 0.4 * rand())).collect::<Vec<_>>())
            .map(|(isle, angle, along)| area.open_spot(&isle, flora, angle, along))
            .collect();
        let Some(best) = rules::wave_spot(&spots, pos.to_array(), rand()) else { continue };
        let at = Vec3::from_array(spots[best]);
        let kind = list[(rand() * list.len() as f32) as usize % list.len()];
        spawn.write(SpawnFoe { boost: strength * p.boost, tag: TAG | (k as u32 & 0xFF), elite: rand() < p.elite, hunt: true, ..SpawnFoe::new(kind, at + Vec3::Y * 0.1) });
    }
    if n > 0 && v.seconds > 240.0 && rand() < 0.3 {
        toast.write(Notice::info("The plane grows restless. More are coming"));
    }
}

/// A boss that fell off into the void (not slain) sleeps again: setting foot
/// on its island wakes it once more.
fn rewake(mut lost: MessageReader<crate::combat::FoeLost>, mut astral: ResMut<Astral>) {
    for l in lost.read() {
        if let (Some(cell), Some(v)) = (tag_cell(l.tag), astral.visit.as_mut())
            && !v.down.contains(&cell)
        {
            v.woke.remove(&cell);
        }
    }
}

/// Foes of the plane fall: loot, and a boss frees the prisoner and clears the place.
#[allow(clippy::too_many_arguments)]
fn slain(
    mut fell: MessageReader<FoeSlain>,
    mut astral: ResMut<Astral>,
    mut below: ResMut<Below>,
    data: Res<Data>,
    story: Res<crate::cutscene::Story>,
    (items, loot, npc_book): (Res<Items>, Res<Loot>, Res<NpcBook>),
    npcs: Query<&Npc>,
    dir: Res<SaveDir>,
    mut dice: Local<u32>,
    (mut spill, mut toast, mut gain, mut spawn_npc): (MessageWriter<Spill>, MessageWriter<Notice>, MessageWriter<crate::progress::GainXp>, MessageWriter<SpawnNpc>),
) {
    for s in fell.read() {
        if !is_astral(s.tag) {
            continue;
        }
        let mut rand = || {
            *dice = dice.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (*dice >> 8) as f32 / (1u32 << 24) as f32
        };
        let boss = tag_cell(s.tag);
        for stack in loot.roll(&loot.table_for(if boss.is_some() { "rotting_warden" } else { "rotting" }, astral.visit.as_ref().map(|v| v.chain)), &mut rand) {
            spill.write(Spill { stack, at: s.at });
        }
        let (Some(cell), Some(v)) = (boss, astral.visit.as_mut()) else { continue };
        if !v.down.insert(cell) {
            continue;
        }
        gain.write(crate::progress::GainXp { xp: 60.0, why: "boss".into() });
        // The place counts as cleared (story beats) and drops its urn, once.
        let d = v.dungeon.clone();
        if below.delve.clear(d.id, d.floors) {
            toast.write(Notice::info(format!("{} is cleared", data.0.areas.iter().find(|a| a.chain == v.chain).map_or(d.name.clone(), |a| a.title.clone()))));
            if let Some(trophy) = crate::delve::rules::trophy_for(v.chain)
                && let Some(item) = items.id(trophy)
            {
                spill.write(Spill { stack: Stack::new(item, 1), at: s.at });
                toast.write(Notice::info(format!("The boss drops the {}", items.get(item).title)));
            }
            if let Some(urn) = below.delve.claim_urn(v.chain)
                && let Some(item) = items.id(urn)
            {
                spill.write(Spill { stack: Stack::new(item, 1), at: s.at });
                toast.write(Notice::info(format!("The boss drops the {}", items.get(item).title)));
            }
            if !crate::save::screenshot_run() {
                crate::save::write_ron(&dir, "delve.ron", &below.delve);
            }
        }
        // The prisoner, chained at the island's far side, is free to talk to.
        let Some(place) = data.0.areas.iter().find(|a| a.chain == v.chain) else { continue };
        let (Some(who), found) = (place.prisoner.as_deref(), place.found.as_deref()) else { continue };
        if v.chained || found.is_some_and(|f| story.flags.contains(f)) {
            continue;
        }
        let Some(kind) = npc_book.kinds.iter().position(|k| k.dialogue == who) else { continue };
        if npcs.iter().any(|n| n.kind == kind) {
            continue;
        }
        let Some(isle) = v.area.isle(cell.0, cell.1) else { continue };
        v.chained = true;
        let at = Vec3::from_array(v.area.prison(&isle));
        let mut npc = Npc::new(kind, crate::npc::yaw_of(Vec3::from_array(v.area.boss_spot(&isle)) - at));
        npc.order = Order::Stay;
        npc.post = Some(PRISON_POST);
        spawn_npc.write(SpawnNpc { npc, at });
        toast.write(Notice::info(format!("Someone is chained at the far side of the island: {}", npc_book.kinds[kind].name)));
    }
}

/// The plane's air: motes of light and wisps drift round you, thicker round the
/// return circle and in a Mote Tide, and blown in from upwind in a gale (the sky
/// itself is in `sky`: violet, starry, sunless).
fn motes(
    time: Res<Time>,
    astral: Res<Astral>,
    sky: Res<weather::AstralWeather>,
    wind: Res<crate::wind::Wind>,
    cam: Query<&Transform, With<FlyCamera>>,
    mut bursts: MessageWriter<crate::station::particles::Burst>,
    (mut wait, mut dice): (Local<f32>, Local<u32>),
) {
    use crate::station::particles::{Burst, BurstKind};
    let Some(v) = &astral.visit else { return };
    let Ok(tf) = cam.single() else { return };
    if !in_astral(tf.translation) {
        return;
    }
    *wait -= time.delta_secs();
    if *wait > 0.0 {
        return;
    }
    *wait = 0.07 / sky.look.motes.max(0.2);
    let mut rand = || {
        *dice = dice.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (*dice >> 8) as f32 / (1u32 << 24) as f32
    };
    let a = rand() * std::f32::consts::TAU;
    let r = 3.0 + rand() * 16.0;
    // In a strong wind they come in from upwind of you.
    let d = wind.dir();
    let upwind = -Vec3::new(d.x, 0.0, d.y) * (wind.speed.min(20.0) * 0.6);
    let at = tf.translation + upwind + Vec3::new(a.cos() * r, rand() * 10.0 - 4.0, a.sin() * r);
    bursts.write(Burst::new(at, if rand() < 0.65 { BurstKind::AstralMote } else { BurstKind::Wisp }, 1));
    // The circle of lights shimmers.
    let exit = Vec3::from_array(v.area.exit());
    if exit.distance(tf.translation) < 40.0 {
        let a = rand() * std::f32::consts::TAU;
        bursts.write(Burst::new(exit + Vec3::new(a.cos() * 2.0, 0.3 + rand() * 2.5, a.sin() * 2.0), BurstKind::Wisp, 1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cult_tags_carry_their_island() {
        for cell in [(0, 0), (-14, 14), (3, -7)] {
            assert_eq!(cult_cell(cult_tag(cell)), Some(cell));
            assert_eq!(tag_cell(cult_tag(cell)), None);
            assert_eq!(cult_cell(boss_tag(cell)), None);
            assert!(is_astral(cult_tag(cell)));
        }
    }

    #[test]
    fn boss_tags_carry_their_island() {
        for cell in [(0, 0), (-14, 14), (3, -7), (14, -14)] {
            let t = boss_tag(cell);
            assert!(is_astral(t));
            assert_eq!(tag_cell(t), Some(cell));
        }
        assert!(is_astral(TAG | 3));
        assert_eq!(tag_cell(TAG | 3), None);
        assert!(crate::delve::tag_room(boss_tag((1, 1))).is_none(), "not a dungeon run's foe");
        assert!(!is_astral(crate::delve::tag(4, 1, true)));
    }
}


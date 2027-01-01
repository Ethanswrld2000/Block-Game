//! NPCs and their urns (npcs.ron `urn`). Nobody follows you around: once you've
//! met or freed someone (a `Follow` reply or a cutscene's `Follow` step), they say
//! "let me know when you've got your ... urn" (bark `wait_urn`; `to_urn` when it's
//! already down), walk off and leave (Messler gets out of the dungeon that way).
//! Their talk memory waits in `Homes` (saved to `homes.ron`). Once that urn stands
//! in the world they turn up 30-45 blocks from it and walk over; within `LINK`
//! blocks (and once their `home_after` step is done: Bram waits for the map table)
//! they say their moving-in line (bark `join_urn`) and live there: flag `RECRUITED`,
//! a bedroll of their own by the urn, never more than `LEASH` blocks from it.
//! `Residents` tells the urn's tree who lives there. Bram, the guide, is the
//! exception: after the opening he walks with you through day one, up to the
//! Rotting Gate step (`guiding`), keeping a few blocks back, and has his own bedroll
//! by the ancestral urn from the start; then he heads for the urn like the rest.
//! Anyone asked along within `WALK_HOME` of their urn walks there rather than leaving,
//! and one who left never turns up next to you: it walks in from the urn's far side.

use std::collections::{BTreeMap, HashMap};

use bevy::prelude::*;
use bevy::light::NotShadowCaster;
use serde::{Deserialize, Serialize};

use super::people::Memory;
use super::{dialogue, ground_near, Npc, NpcBook, Order, RECRUITED};
use crate::blocks::Blocks;
use crate::lines::Bark;
use crate::player::Player;
use crate::save::{read_ron, screenshot_run, write_ron, SaveDir};
use crate::station::{Station, StationKind, UrnBook, Urns};
use crate::notice::Notice;
use crate::world::World;

pub struct HomesPlugin;

impl Plugin for HomesPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Homes>()
            .init_resource::<Residents>()
            .add_systems(crate::menu::GamePostStartup, load)
            .add_systems(
                crate::menu::GameUpdate,
                (join, leave, arrive, move_in, keep_home, super::routine::plan, super::routine::chat, residents, bedrolls)
                    .chain()
                    .after(super::talk::TalkSet),
            )
            .add_systems(crate::menu::GameUpdate, save_now_and_then)
            .add_systems(Last, save_on_exit.run_if(crate::menu::in_game));
    }
}

/// Within this many blocks (across the ground) of its urn, an NPC moves in.
pub const LINK: f32 = 10.0;
/// One that lives by its urn never strays further than this.
pub const LEASH: f32 = 15.0;
/// Further than this from its urn (it was moved), it's fetched over at once.
const FETCH: f32 = 40.0;
/// Where one turns up once you have its urn: this far from it (blocks).
const ARRIVE: (f32, f32) = (30.0, 45.0);
/// Asked to come along with its urn this close (blocks across the ground), it
/// walks over to it instead of leaving: camp is right there.
pub const WALK_HOME: f32 = 80.0;
/// Leaving: gone once this far from you (out of sight), or after this many seconds.
const GONE_AFTER: f32 = 60.0;
const GONE_DIST: f32 = 40.0;
/// One waiting for its urn never turns up closer to you than this (blocks).
const ARRIVE_CLEAR: f32 = 30.0;
/// You're this far from its urn: it's simply there already, by the urn.
const AWAY_FROM_URN: f32 = 64.0;
/// Seconds an NPC heading for its urn may take before it's put there.
const STUCK: f32 = 60.0;
/// How far from the urn its residents lay their bedrolls.
const BED_RING: f32 = 4.5;
/// The guide NPC (dialogue key): while the getting-started guide runs it stays with
/// you instead of leaving, and settles by its urn once the guide is done.
pub const GUIDE: &str = "bram";

/// Whether an NPC keeps following you: only the guide, and only while the guide runs (pure).
pub fn guiding(dialogue: &str, flags: &std::collections::BTreeSet<String>) -> bool {
    dialogue == GUIDE && crate::guide::rules::day_one(flags)
}

/// Flag on an NPC in your crew (`cutscene` step `Crew`: Liora and Wren once the
/// airship is built). Crew follow you everywhere and board your airship with you
/// (`airship::crew`); they never head home, so `join`, `move_in`, `keep_home` and
/// `arrive` leave them be. "Wait here" (dialogue) has them stand, "Come with me" follow.
pub const CREW: &str = "crew";

/// Flag on an NPC on its way to its urn (not moved in yet).
pub const HOMEWARD: &str = "homeward";
const FILE: &str = "homes.ron";

/// NPCs that left to wait for their urn: dialogue key -> what they remember of your talks.
#[derive(Resource, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Homes {
    pub waiting: BTreeMap<String, Memory>,
}

/// Who belongs to each urn (urns.ron name): (name, lives there now).
#[derive(Resource, Debug, Clone, Default, PartialEq)]
pub struct Residents(pub BTreeMap<String, Vec<(String, bool)>>);

/// What becomes of an NPC asked to come along.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Join {
    /// It has no urn: it stays where it is.
    Stay,
    /// Its urn stands close by: it heads straight for it.
    Home(Vec3),
    /// It leaves for now; `urn_down` says whether its urn is set down already.
    Leave { urn_down: bool },
}

pub(super) fn flat(a: Vec3, b: Vec3) -> f32 {
    Vec2::new(a.x - b.x, a.z - b.z).length()
}

/// What an NPC asked to come along does (pure).
pub fn on_join(has_urn: bool, urn: Option<Vec3>, at: Vec3) -> Join {
    if !has_urn {
        return Join::Stay;
    }
    match urn {
        Some(u) if flat(u, at) <= WALK_HOME => Join::Home(u),
        Some(_) => Join::Leave { urn_down: true },
        None => Join::Leave { urn_down: false },
    }
}

/// Whether one on its way moves in: near enough, and its step (if any) is done (pure).
pub fn moves_in(at: Vec3, urn: Vec3, step_done: bool) -> bool {
    step_done && flat(at, urn) <= LINK
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Keep {
    Fine,
    /// Strayed past the leash: walk back.
    WalkBack,
    /// Far off (the urn was moved): put it by the urn.
    Fetch,
}

/// Keeping a resident by its urn (pure).
pub fn keep(at: Vec3, urn: Vec3) -> Keep {
    match flat(at, urn) {
        d if d <= LEASH => Keep::Fine,
        d if d <= FETCH => Keep::WalkBack,
        _ => Keep::Fetch,
    }
}

/// Where one turns up near its urn, for two numbers 0..1 (pure): on the far side
/// of the urn from you (within a quarter turn either way), so it walks in from a
/// distance rather than popping up beside you. With you well away from the urn it's
/// simply by the urn already (`None`: put it there).
pub fn arrival_spot(urn: Vec3, you: Vec3, a: f32, r: f32) -> Option<Vec3> {
    if flat(urn, you) > AWAY_FROM_URN {
        return None;
    }
    let mut away = Vec2::new(urn.x - you.x, urn.z - you.z);
    if away.length_squared() < 0.01 {
        away = Vec2::X;
    }
    let ang = away.y.atan2(away.x) + (a - 0.5) * std::f32::consts::FRAC_PI_2;
    let dist = ARRIVE.0 + (ARRIVE.1 - ARRIVE.0) * r;
    Some(urn + Vec3::new(ang.cos() * dist, 0.0, ang.sin() * dist))
}

/// Where a resident's bedroll lies, by its kind (spread round the urn) (pure).
pub fn bedroll_spot(urn: Vec3, kind: usize) -> (Vec3, f32) {
    let ang = 0.6 + kind as f32 * 2.39996;
    (urn + Vec3::new(ang.cos() * BED_RING, 0.0, ang.sin() * BED_RING), ang)
}

/// The urns set down in the world: name -> where.
pub(super) fn urns_down(book: &Option<Res<UrnBook>>, stations: &Query<&Station>) -> HashMap<String, Vec3> {
    let Some(book) = book else { return HashMap::new() };
    stations.iter().filter(|s| s.kind == StationKind::Urn).filter_map(|s| Some((book.0.urns.get(s.urn)?.name.clone(), s.pos))).collect()
}

/// Feet on the ground somewhere near `at`, trying a few heights round it.
fn ground_round(world: &World, blocks: &Blocks, at: Vec3) -> Option<Vec3> {
    [20.0, 8.0, -4.0, -16.0].into_iter().find_map(|dy| ground_near(world, blocks, at + Vec3::Y * dy))
}

/// Asked to come along: leave (or head home), never follow. The exception is the
/// guide (Bram), who walks with you until the getting-started guide is done.
#[allow(clippy::too_many_arguments)]
fn join(
    playing: Res<crate::cutscene::Playing>,
    story: Res<crate::cutscene::Story>,
    talk: Res<super::talk::Talk>,
    book: Res<NpcBook>,
    urn_book: Option<Res<UrnBook>>,
    stations: Query<&Station>,
    mut q: Query<(&Transform, &mut Npc)>,
    mut homes: ResMut<Homes>,
    mut bark: MessageWriter<Bark>,
) {
    if playing.active() || talk.active() {
        return;
    }
    let mut down = None;
    for (tf, mut npc) in &mut q {
        if npc.order != Order::Follow || npc.talking || npc.cue.is_some() {
            continue;
        }
        let Some(kind) = book.kinds.get(npc.kind) else { continue };
        if guiding(&kind.dialogue, &story.flags) || npc.flags.contains(CREW) {
            continue;
        }
        let down = down.get_or_insert_with(|| urns_down(&urn_book, &stations));
        npc.flags.remove(dialogue::FOLLOWING);
        let urn = kind.urn.as_ref().and_then(|u| down.get(u)).copied();
        let pos = tf.translation;
        if npc.flags.contains(RECRUITED) {
            npc.order = Order::Wander { home: urn.unwrap_or(pos) };
            continue;
        }
        match on_join(kind.urn.is_some(), urn, pos) {
            Join::Stay => npc.order = Order::Stay,
            Join::Home(u) => {
                npc.order = Order::Wander { home: u };
                npc.post = None;
                npc.flags.insert(HOMEWARD.to_string());
            }
            Join::Leave { urn_down } => {
                bark.write(Bark { speaker: kind.dialogue.clone(), trigger: if urn_down { "to_urn" } else { "wait_urn" }.into(), at: Some(pos) });
                npc.order = Order::Leave;
                npc.post = None;
                let memory = Memory { flags: npc.flags.iter().cloned().collect(), asked: npc.asked.iter().cloned().collect() };
                homes.waiting.insert(kind.dialogue.clone(), memory);
            }
        }
    }
}

/// Leaving NPCs walk off and are gone a few seconds later (or once well away).
fn leave(mut commands: Commands, time: Res<Time>, player: Res<Player>, q: Query<(Entity, &Transform, &Npc)>, mut gone: Local<HashMap<Entity, f32>>) {
    let dt = time.delta_secs();
    gone.retain(|e, _| q.get(*e).is_ok_and(|(_, _, n)| n.order == Order::Leave));
    for (e, tf, npc) in &q {
        if npc.order != Order::Leave {
            continue;
        }
        let t = gone.entry(e).or_insert(0.0);
        *t += dt;
        if *t > GONE_AFTER || flat(tf.translation, player.pos) > GONE_DIST {
            commands.entity(e).despawn();
        }
    }
}

/// Once its urn stands in the world, a waiting NPC turns up near it and heads over.
#[allow(clippy::too_many_arguments)]
fn arrive(
    time: Res<Time>,
    mut wait: Local<f32>,
    book: Res<NpcBook>,
    urn_book: Option<Res<UrnBook>>,
    stations: Query<&Station>,
    (world, blocks, player): (Res<World>, Res<Blocks>, Res<Player>),
    mut homes: ResMut<Homes>,
    mut q: Query<&mut Npc>,
    mut spawn: MessageWriter<super::body::SpawnNpc>,
    mut dice: ResMut<super::NpcDice>,
) {
    *wait -= time.delta_secs();
    if *wait > 0.0 || homes.waiting.is_empty() {
        return;
    }
    *wait = 1.0;
    let down = urns_down(&urn_book, &stations);
    let keys: Vec<String> = homes.waiting.keys().cloned().collect();
    for key in keys {
        let Some(k) = book.kinds.iter().position(|kind| kind.dialogue == key) else {
            homes.waiting.remove(&key);
            continue;
        };
        let Some(u) = book.kinds[k].urn.as_ref().and_then(|n| down.get(n)).copied() else { continue };
        // Still walking off: wait till it's gone.
        if q.iter().any(|n| n.kind == k && n.order == Order::Leave) {
            continue;
        }
        let memory = homes.waiting.get(&key).cloned().unwrap_or_default();
        // In your crew: it stays with you, and keeps what it remembered.
        if let Some(mut npc) = q.iter_mut().find(|n| n.kind == k && n.flags.contains(CREW)) {
            npc.flags.extend(memory.flags.into_iter().filter(|f| f.as_str() != HOMEWARD));
            homes.waiting.remove(&key);
            continue;
        }
        // Already about (a cutscene brought it in): send that one.
        if let Some(mut npc) = q.iter_mut().find(|n| n.kind == k) {
            npc.order = Order::Wander { home: u };
            npc.post = None;
            npc.flags.extend(memory.flags);
            npc.flags.insert(HOMEWARD.to_string());
            homes.waiting.remove(&key);
            continue;
        }
        let spot = arrival_spot(u, player.pos, dice.0.range(0.0, 1.0), dice.0.range(0.0, 1.0)).unwrap_or(u + Vec3::new(2.5, 0.0, 2.5));
        let Some(at) = ground_round(&world, &blocks, Vec3::new(spot.x, u.y, spot.z)) else { continue };
        if flat(at, player.pos) < ARRIVE_CLEAR.min(flat(u, player.pos)) {
            continue;
        }
        let mut npc = Npc::new(k, super::yaw_of(u - at));
        npc.order = Order::Wander { home: u };
        npc.flags = memory.flags.into_iter().collect();
        npc.flags.insert(HOMEWARD.to_string());
        npc.asked = memory.asked.into_iter().collect();
        spawn.write(super::body::SpawnNpc { npc, at });
        homes.waiting.remove(&key);
    }
}

/// On its way: within `LINK` of its urn (and its step done), it moves in.
#[allow(clippy::too_many_arguments)]
fn move_in(
    time: Res<Time>,
    book: Res<NpcBook>,
    urn_book: Option<Res<UrnBook>>,
    urns: Res<Urns>,
    stations: Query<&Station>,
    (world, blocks, player): (Res<World>, Res<Blocks>, Res<Player>),
    mut q: Query<(Entity, &mut Transform, &mut Npc)>,
    mut stuck: Local<HashMap<Entity, f32>>,
    (mut bark, mut toast): (MessageWriter<Bark>, MessageWriter<Notice>),
) {
    let dt = time.delta_secs();
    stuck.retain(|e, _| q.get(*e).is_ok_and(|(_, _, n)| n.flags.contains(HOMEWARD)));
    let mut down = None;
    for (e, mut tf, mut npc) in &mut q {
        if !npc.flags.contains(HOMEWARD) || npc.flags.contains(CREW) || npc.talking || npc.cue.is_some() {
            continue;
        }
        let Some(kind) = book.kinds.get(npc.kind) else { continue };
        let down = down.get_or_insert_with(|| urns_down(&urn_book, &stations));
        let Some(u) = kind.urn.as_ref().and_then(|n| down.get(n)).copied() else { continue };
        if npc.order != (Order::Wander { home: u }) && npc.order != Order::Leave {
            npc.order = Order::Wander { home: u };
        }
        let step_done = kind.home_after.as_ref().is_none_or(|s| urns.has(s));
        if moves_in(tf.translation, u, step_done) {
            npc.flags.remove(HOMEWARD);
            npc.flags.insert(RECRUITED.to_string());
            bark.write(Bark { speaker: kind.dialogue.clone(), trigger: "join_urn".into(), at: Some(tf.translation) });
            let title = urn_book.as_ref().and_then(|b| b.0.urns.iter().find(|d| Some(&d.name) == kind.urn.as_ref())).map_or("urn".to_string(), |d| d.title.clone());
            toast.write(Notice::info(format!("{} lives by the {title} now", kind.name)));
            continue;
        }
        if flat(tf.translation, u) <= LINK {
            continue;
        }
        let t = stuck.entry(e).or_insert(0.0);
        *t += dt;
        // Stuck on the way: put it by the urn, but never where you'd see it vanish or appear.
        if *t > STUCK
            && flat(tf.translation, player.pos) > ARRIVE_CLEAR
            && flat(u, player.pos) > ARRIVE_CLEAR
            && let Some(at) = ground_round(&world, &blocks, u + Vec3::new(2.5, 0.0, 2.5))
        {
            tf.translation = at;
            npc.vel = Vec3::ZERO;
            *t = 0.0;
        }
    }
}

/// Residents stay by their urn (it can move: the ancestral urn goes with the bedroll).
fn keep_home(
    time: Res<Time>,
    mut wait: Local<f32>,
    book: Res<NpcBook>,
    urn_book: Option<Res<UrnBook>>,
    stations: Query<&Station>,
    (world, blocks): (Res<World>, Res<Blocks>),
    mut q: Query<(&mut Transform, &mut Npc)>,
) {
    *wait -= time.delta_secs();
    if *wait > 0.0 {
        return;
    }
    *wait = 0.5;
    let down = urns_down(&urn_book, &stations);
    for (mut tf, mut npc) in &mut q {
        if !npc.flags.contains(RECRUITED) || npc.flags.contains(CREW) || npc.talking || npc.cue.is_some() {
            continue;
        }
        let Some(u) = book.kinds.get(npc.kind).and_then(|k| k.urn.as_ref()).and_then(|n| down.get(n)).copied() else { continue };
        if npc.order != (Order::Wander { home: u }) {
            npc.order = Order::Wander { home: u };
            npc.goal = None;
        }
        match keep(tf.translation, u) {
            Keep::Fine => {}
            Keep::WalkBack => {
                if npc.goal.is_none_or(|g| flat(g, u) > LEASH) {
                    npc.goal = Some(u + Vec3::new(1.5, 0.0, 1.5));
                    npc.rest = 0.0;
                }
            }
            Keep::Fetch => {
                if let Some(at) = ground_round(&world, &blocks, u + Vec3::new(2.5, 0.0, 2.5)) {
                    tf.translation = at;
                    npc.vel = Vec3::ZERO;
                    npc.goal = None;
                }
            }
        }
    }
}

/// Who lives by each urn, for the urn's tree.
fn residents(time: Res<Time>, mut wait: Local<f32>, book: Res<NpcBook>, q: Query<&Npc>, mut out: ResMut<Residents>) {
    *wait -= time.delta_secs();
    if *wait > 0.0 {
        return;
    }
    *wait = 1.0;
    let mut map: BTreeMap<String, Vec<(String, bool)>> = BTreeMap::new();
    for (k, kind) in book.kinds.iter().enumerate() {
        let Some(urn) = &kind.urn else { continue };
        let lives = q.iter().any(|n| n.kind == k && n.flags.contains(RECRUITED));
        map.entry(urn.clone()).or_default().push((kind.name.clone(), lives));
    }
    if out.0 != map {
        out.0 = map;
    }
}

#[derive(Component)]
struct NpcBedroll;

/// Roll and pillow meshes, cloth and linen.
type BedrollLook = (Handle<Mesh>, Handle<Mesh>, Handle<StandardMaterial>, Handle<StandardMaterial>);

/// Each resident's own bedroll by its urn (and the guide's, while he walks with you).
#[allow(clippy::too_many_arguments)]
fn bedrolls(
    mut commands: Commands,
    time: Res<Time>,
    mut wait: Local<f32>,
    book: Res<NpcBook>,
    urn_book: Option<Res<UrnBook>>,
    stations: Query<&Station>,
    (world, blocks, story): (Res<World>, Res<Blocks>, Res<crate::cutscene::Story>),
    q: Query<&Npc>,
    shown: Query<Entity, With<NpcBedroll>>,
    (mut meshes, mut materials): (ResMut<Assets<Mesh>>, ResMut<Assets<StandardMaterial>>),
    mut last: Local<Vec<(usize, IVec3)>>,
    mut assets: Local<Option<BedrollLook>>,
) {
    *wait -= time.delta_secs();
    if *wait > 0.0 {
        return;
    }
    *wait = 1.0;
    let down = urns_down(&urn_book, &stations);
    let mut want: Vec<(usize, Vec3, f32)> = Vec::new();
    for npc in &q {
        let Some(kind) = book.kinds.get(npc.kind) else { continue };
        // Residents, and the guide on day one: he lays his own out by the ancestral urn too.
        let has_bed = npc.flags.contains(RECRUITED) || guiding(&kind.dialogue, &story.flags);
        if !has_bed || want.iter().any(|w| w.0 == npc.kind) {
            continue;
        }
        let Some(u) = kind.urn.as_ref().and_then(|n| down.get(n)).copied() else { continue };
        let (spot, ang) = bedroll_spot(u, npc.kind);
        let Some(at) = ground_near(&world, &blocks, Vec3::new(spot.x, u.y, spot.z)) else { continue };
        want.push((npc.kind, at, ang));
    }
    want.sort_by_key(|w| w.0);
    let key: Vec<(usize, IVec3)> = want.iter().map(|w| (w.0, (w.1 * 4.0).as_ivec3())).collect();
    if *last == key {
        return;
    }
    *last = key;
    for e in &shown {
        commands.entity(e).despawn();
    }
    let (roll, pillow, cloth, linen) = assets
        .get_or_insert_with(|| {
            (
                meshes.add(Cuboid::new(0.9, 0.12, 1.9)),
                meshes.add(Cuboid::new(0.72, 0.14, 0.36)),
                materials.add(StandardMaterial { base_color: Color::srgb(0.42, 0.33, 0.22), perceptual_roughness: 1.0, ..default() }),
                materials.add(StandardMaterial { base_color: Color::srgb(0.78, 0.72, 0.58), perceptual_roughness: 1.0, ..default() }),
            )
        })
        .clone();
    for (_, at, ang) in want {
        // Lying along the ring, head towards the urn's side.
        let rot = Quat::from_rotation_y(-ang);
        commands
            .spawn((NpcBedroll, Transform::from_translation(at).with_rotation(rot), Visibility::default()))
            .with_children(|c| {
                c.spawn((Mesh3d(roll.clone()), MeshMaterial3d(cloth.clone()), Transform::from_xyz(0.0, 0.06, 0.0), NotShadowCaster));
                c.spawn((Mesh3d(pillow.clone()), MeshMaterial3d(linen.clone()), Transform::from_xyz(0.0, 0.14, -0.72), NotShadowCaster));
            });
    }
}

fn load(dir: Res<SaveDir>, mut homes: ResMut<Homes>) {
    if screenshot_run() {
        return;
    }
    if let Some(h) = read_ron(&dir, FILE) {
        *homes = h;
    }
}

fn save_now_and_then(time: Res<Time<Real>>, mut since: Local<f32>, dir: Res<SaveDir>, homes: Res<Homes>) {
    *since += time.delta_secs();
    if *since < 30.0 || screenshot_run() {
        return;
    }
    *since = 0.0;
    write_ron(&dir, FILE, &*homes);
}

fn save_on_exit(mut exit: MessageReader<AppExit>, dir: Res<SaveDir>, homes: Res<Homes>) {
    if exit.read().next().is_some() && !screenshot_run() {
        write_ron(&dir, FILE, &*homes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn met_npcs_leave_or_head_home_but_never_follow() {
        let urn = Vec3::new(0.0, 64.0, 0.0);
        assert_eq!(on_join(false, None, urn), Join::Stay, "no urn: stays put");
        assert_eq!(on_join(true, None, urn), Join::Leave { urn_down: false }, "\"let me know when you've got it\"");
        assert_eq!(on_join(true, Some(urn), Vec3::new(200.0, 64.0, 0.0)), Join::Leave { urn_down: true });
        assert_eq!(on_join(true, Some(urn), Vec3::new(6.0, 70.0, 6.0)), Join::Home(urn), "close by: straight there");
        assert_eq!(on_join(true, Some(urn), Vec3::new(60.0, 64.0, 0.0)), Join::Home(urn), "camp in sight: walks there, doesn't run off");
    }

    #[test]
    fn moving_in_needs_ten_blocks_and_the_step() {
        let urn = Vec3::new(10.0, 64.0, 10.0);
        assert!(moves_in(Vec3::new(18.0, 66.0, 14.0), urn, true));
        assert!(!moves_in(Vec3::new(25.0, 64.0, 10.0), urn, true), "too far");
        assert!(!moves_in(urn, urn, false), "Bram waits for the map table");
    }

    #[test]
    fn bram_walks_with_you_only_while_the_guide_runs() {
        use crate::guide::rules::{DONE, ON};
        let flags = |f: &[&str]| f.iter().map(|s| s.to_string()).collect::<std::collections::BTreeSet<_>>();
        assert!(guiding("bram", &flags(&[ON])));
        assert!(!guiding("bram", &flags(&[ON, DONE])), "settles once the guide is done");
        assert!(!guiding("bram", &flags(&[ON, "guide:gate"])), "settles after day one, while the house steps go on");
        assert!(!guiding("bram", &flags(&[])), "not before the opening");
        assert!(!guiding("messler", &flags(&[ON])), "only the guide");
    }

    #[test]
    fn residents_keep_within_fifteen_blocks() {
        let urn = Vec3::ZERO;
        assert_eq!(keep(Vec3::new(14.0, 0.0, 0.0), urn), Keep::Fine);
        assert_eq!(keep(Vec3::new(16.0, 0.0, 0.0), urn), Keep::WalkBack);
        assert_eq!(keep(Vec3::new(300.0, 0.0, 0.0), urn), Keep::Fetch);
    }

    #[test]
    fn they_turn_up_within_fifty_blocks_and_sleep_near_the_urn() {
        let urn = Vec3::new(5.0, 60.0, -5.0);
        let you = urn + Vec3::new(6.0, 0.0, 0.0);
        for (a, r) in [(0.0, 0.0), (0.3, 1.0), (0.99, 0.5), (1.0, 1.0)] {
            let at = arrival_spot(urn, you, a, r).expect("you're at camp");
            let d = flat(at, urn);
            assert!((ARRIVE.0 - 0.01..=50.0).contains(&d), "{d}");
            assert!(flat(at, you) >= ARRIVE_CLEAR, "turns up on the far side, not next to you");
        }
        assert_eq!(arrival_spot(urn, urn + Vec3::new(200.0, 0.0, 0.0), 0.5, 0.5), None, "you're away: it's just there");
        for k in 0..8 {
            let d = flat(bedroll_spot(urn, k).0, urn);
            assert!(d < LINK && d > 2.0, "{d}");
        }
    }

    #[test]
    fn everyone_with_an_urn_has_their_lines() {
        let kinds = super::super::data::load(include_str!("../../../../assets/data/npcs.ron")).expect("npcs.ron");
        let lines = crate::lines::load();
        for k in kinds.iter().filter(|k| k.urn.is_some()) {
            for trigger in ["wait_urn", "to_urn", "join_urn"] {
                assert!(lines.bark(&k.dialogue, trigger, 0).is_some(), "{} has no `{trigger}` line", k.name);
            }
        }
        let bram = kinds.iter().find(|k| k.dialogue == "bram").unwrap();
        assert_eq!(bram.home_after.as_deref(), Some("map_table"), "Bram stays once the map table is built");
    }

    #[test]
    fn waiting_memories_round_trip() {
        let mut h = Homes::default();
        h.waiting.insert("messler".into(), Memory { flags: ["met".to_string()].into(), asked: Default::default() });
        let text = ron::to_string(&h).unwrap();
        assert_eq!(ron::from_str::<Homes>(&text).unwrap(), h);
    }
}

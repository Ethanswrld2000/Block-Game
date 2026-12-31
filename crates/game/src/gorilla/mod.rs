//! The great jungle gorilla (numbers in `assets/data/gorilla.ron`, pure rules
//! in `rules`): the jungle place's boss. When its boss island wakes, the evil
//! ancestor's cutscene (`J_ancestor` in cutscenes.ron) plays first; he slips
//! away through a telepathic portal and the gorilla drops in from the canopy.
//!
//! It knuckle-runs at you, swipes, and now and then lunges to grab you, holds
//! you over its head and throws you (hit it while it holds you and it lets go).
//! When you're far off it leaps to a hanging vine, swings with no damping and
//! lets go aimed at you a little faster than it was going. It's a musical
//! boss: its bongo track (`sound::BossMusic`) builds to a drop every loop, and
//! it stops to beat the ground on the two beats before the drop and on the
//! drop itself; the third boom launches you up and staggers you if you're on
//! the ground near it.
//!
//! `SpawnGorilla` puts one down (the astral plane sends it for a theme whose
//! `boss` is `BOSS`; the dev menu's Creatures tab and Ctrl+Shift+G spawn one
//! ahead of you). Its fall writes `combat::FoeSlain` with its tag, so an
//! astral boss clears its place like any other. Not saved.

pub mod rules;

use bevy::prelude::*;
use voxel::{BlockId, BlockPos};

use crate::blocks::Blocks;
use crate::camera::FlyCamera;
use crate::combat::feel::{Impact, Kick};
use crate::creatures::brain::Rng;
use crate::interact::{Aimed, InteractSet, Strike, Swung};
use crate::notice::Notice;
use crate::player::{Damage, DamageCause, MoveMode, Player};
use crate::sound::{BossMusic, PlaySound};
use crate::station::particles::{Burst, BurstKind};
use crate::world::World;
use rules::{Event, Gorilla, GorillaKind, Mode, Vine};

/// The foes.ron-style boss name a dungeon theme uses for this fight.
pub const BOSS: &str = "great_gorilla";
/// The cutscene that opens the fight (once per world).
pub const INTRO: &str = "J_ancestor";
/// The place the intro's marks hang from (`cutscene::Places`).
pub const ARENA: &str = "jungle_arena";
/// It drops in from this high over its spot once the intro is done.
const DROP_FROM: f32 = 14.0;
/// Gives up waiting for the intro after this many seconds.
const INTRO_MAX: f32 = 120.0;
/// Seconds a struck gorilla flashes.
const HURT_FLASH: f32 = 0.25;
/// Longest step it takes in one frame.
const STEP_MAX: f32 = 1.0 / 20.0;
/// The health bar and music while it's within this of you.
const NEAR: f32 = 90.0;
/// Vines it looks for within this, re-found this often.
const VINE_SCAN: i32 = 26;
const VINE_EVERY: f32 = 1.0;
/// A vine needs this many blocks hanging free to swing on.
const VINE_MIN_LEN: i32 = 3;
/// After a throw, you're staggered when you land (or this long after at most).
const LAND_WAIT: f32 = 2.5;
/// Dev: how far ahead it's put.
const DEV_AHEAD: f32 = 14.0;

pub struct GorillaPlugin;

impl Plugin for GorillaPlugin {
    fn build(&self, app: &mut App) {
        let kind = rules::load(include_str!("../../../../assets/data/gorilla.ron")).unwrap_or_else(|e| panic!("gorilla.ron: {e}"));
        app.insert_resource(GorillaBook { kind })
            .insert_resource(Dice(Rng(0x60_7111A)))
            .init_resource::<Fight>()
            .add_message::<SpawnGorilla>()
            .add_systems(crate::menu::GameStartup, (setup, spawn_bar))
            .add_systems(crate::menu::GameUpdate, aim.after(crate::creatures::aim).after(crate::player::PlayerSet).before(InteractSet))
            .add_systems(crate::menu::GameUpdate, (dev_key, spawn, intro, take_hits, think, music, draw, bar).chain().after(InteractSet).after(crate::player::PlayerSet));
    }
}

/// Put a gorilla down at `at` (feet). `tag` comes back in its `FoeSlain`;
/// `boost` scales its health; `intro` plays the ancestor's cutscene first.
#[derive(Message, Debug, Clone, Copy)]
pub struct SpawnGorilla {
    pub at: Vec3,
    pub tag: u32,
    pub boost: f32,
    pub intro: bool,
}

#[derive(Resource)]
pub struct GorillaBook {
    pub kind: GorillaKind,
}

#[derive(Resource)]
struct Dice(Rng);

/// The fight with you: being held, thrown, the music's beat.
#[derive(Resource, Default)]
struct Fight {
    holding: Option<Entity>,
    /// Seconds since you were thrown (None = not flying).
    thrown: Option<f32>,
    /// The music's beat last frame.
    beat: Option<f32>,
}

#[derive(Resource)]
struct Kit {
    cube: Handle<Mesh>,
    skin: Handle<StandardMaterial>,
    chest: Handle<StandardMaterial>,
    eyes: Handle<StandardMaterial>,
    dark: Handle<StandardMaterial>,
}

/// One gorilla.
#[derive(Component)]
pub struct GorillaBody {
    pub g: Gorilla,
    tag: u32,
    /// Where it stands to start (it drops in over it).
    home: Vec3,
    /// Seconds waiting for its intro (None = no intro asked for).
    waiting: Option<f32>,
    vines: Vec<Vine>,
    vine_scan: f32,
    rig: Rig,
    mat: Handle<StandardMaterial>,
    base: Color,
    flash: f32,
}

/// The jointed parts it's posed by.
struct Rig {
    torso: Entity,
    head: Entity,
    shoulders: [Entity; 2],
    elbows: [Entity; 2],
    hips: [Entity; 2],
}

fn rgb(c: (f32, f32, f32)) -> Color {
    Color::srgb(c.0, c.1, c.2)
}

fn flat(v: Vec3) -> Vec3 {
    Vec3::new(v.x, 0.0, v.z)
}

fn setup(mut commands: Commands, book: Res<GorillaBook>, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<StandardMaterial>>) {
    let k = &book.kind;
    let (r, g, b) = k.eyes;
    commands.insert_resource(Kit {
        cube: meshes.add(Cuboid::new(1.0, 1.0, 1.0)),
        skin: materials.add(StandardMaterial { base_color: rgb(k.skin), perceptual_roughness: 0.8, ..default() }),
        chest: materials.add(StandardMaterial { base_color: rgb(k.chest), perceptual_roughness: 0.9, ..default() }),
        eyes: materials.add(StandardMaterial { base_color: rgb(k.eyes), emissive: LinearRgba::rgb(r * 3.0, g * 3.0, b * 3.0), ..default() }),
        dark: materials.add(StandardMaterial { base_color: Color::srgb(0.04, 0.03, 0.03), perceptual_roughness: 1.0, ..default() }),
    });
}

/// Ctrl+Shift+G (Cmd on a Mac): a gorilla ahead of you, no intro.
fn dev_key(keys: Res<ButtonInput<KeyCode>>, player: Res<Player>, cam: Single<&Transform, With<FlyCamera>>, mut spawn: MessageWriter<SpawnGorilla>, mut toast: MessageWriter<Notice>) {
    let ctrl = keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight, KeyCode::SuperLeft, KeyCode::SuperRight]);
    let shift = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    if !(ctrl && shift && keys.just_pressed(KeyCode::KeyG)) {
        return;
    }
    spawn.write(dev_spawn(&player, cam.forward().as_vec3()));
    toast.write(Notice::info("Dev: a great jungle gorilla drops in ahead of you"));
}

/// Spawn one ahead of you (dev menu).
pub fn dev_spawn(player: &Player, forward: Vec3) -> SpawnGorilla {
    let f = flat(forward).normalize_or(Vec3::NEG_Z);
    SpawnGorilla { at: player.pos + f * DEV_AHEAD, tag: 0, boost: 1.0, intro: false }
}

#[allow(clippy::too_many_arguments)]
fn spawn(
    mut commands: Commands,
    mut msgs: MessageReader<SpawnGorilla>,
    book: Res<GorillaBook>,
    kit: Option<Res<Kit>>,
    story: Res<crate::cutscene::Story>,
    mut places: ResMut<crate::cutscene::Places>,
    mut start: MessageWriter<crate::cutscene::StartCutscene>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let Some(kit) = kit else { return };
    let k = &book.kind;
    for m in msgs.read() {
        let intro = m.intro && !story.played.contains(INTRO);
        if intro {
            places.0.insert(ARENA.into(), m.at);
            start.write(crate::cutscene::StartCutscene(INTRO.into()));
        }
        let mut g = Gorilla::new(k, m.at, m.boost);
        if !intro {
            g.pos = m.at + Vec3::Y * DROP_FROM;
            g.wake();
        }
        let base = rgb(k.fur);
        let mat = materials.add(StandardMaterial { base_color: base, perceptual_roughness: 0.95, ..default() });
        let (root, rig) = build(&mut commands, &kit, &mat, k.scale);
        commands.entity(root).insert((
            GorillaBody { g, tag: m.tag, home: m.at, waiting: intro.then_some(0.0), vines: Vec::new(), vine_scan: 0.0, rig, mat, base, flash: 0.0 },
            Name::new(k.name.clone()),
            if intro { Visibility::Hidden } else { Visibility::Inherited },
        ));
    }
}

/// The model: a hunched furred body, a heavy brow and muzzle, long arms that
/// reach the ground, short legs. Shoulders, elbows and hips are pivots.
fn build(commands: &mut Commands, kit: &Kit, fur: &Handle<StandardMaterial>, s: f32) -> (Entity, Rig) {
    let cube = kit.cube.clone();
    let boxed = |c: &mut Commands, parent: Entity, m: &Handle<StandardMaterial>, at: Vec3, size: Vec3| {
        let e = c.spawn((Mesh3d(cube.clone()), MeshMaterial3d(m.clone()), Transform::from_translation(at * s).with_scale(size * s))).id();
        c.entity(parent).add_child(e);
    };
    let pivot = |c: &mut Commands, parent: Entity, at: Vec3| {
        let e = c.spawn((Transform::from_translation(at * s), Visibility::Inherited)).id();
        c.entity(parent).add_child(e);
        e
    };
    let root = commands.spawn((Transform::default(), Visibility::Inherited)).id();
    // Torso: pivots at the hips, leaning forward.
    let torso = pivot(commands, root, Vec3::new(0.0, 1.05, 0.15));
    boxed(commands, torso, fur, Vec3::new(0.0, 0.7, -0.15), Vec3::new(1.7, 1.5, 1.2));
    boxed(commands, torso, &kit.chest, Vec3::new(0.0, 0.75, -0.76), Vec3::new(1.1, 1.0, 0.06));
    // The hump of the shoulders.
    boxed(commands, torso, fur, Vec3::new(0.0, 1.45, 0.0), Vec3::new(1.9, 0.5, 1.0));
    let head = pivot(commands, torso, Vec3::new(0.0, 1.55, -0.55));
    boxed(commands, head, fur, Vec3::new(0.0, 0.2, -0.15), Vec3::new(0.8, 0.8, 0.75));
    // A crest on top, the brow ridge, the face and a jutting muzzle.
    boxed(commands, head, fur, Vec3::new(0.0, 0.66, -0.05), Vec3::new(0.4, 0.2, 0.55));
    boxed(commands, head, &kit.dark, Vec3::new(0.0, 0.38, -0.55), Vec3::new(0.78, 0.14, 0.14));
    boxed(commands, head, &kit.skin, Vec3::new(0.0, 0.12, -0.53), Vec3::new(0.62, 0.4, 0.06));
    boxed(commands, head, &kit.skin, Vec3::new(0.0, -0.08, -0.66), Vec3::new(0.5, 0.3, 0.28));
    boxed(commands, head, &kit.dark, Vec3::new(0.0, -0.02, -0.81), Vec3::new(0.3, 0.06, 0.02));
    for x in [-1.0, 1.0] {
        boxed(commands, head, &kit.eyes, Vec3::new(x * 0.17, 0.25, -0.57), Vec3::new(0.12, 0.08, 0.04));
        boxed(commands, head, &kit.skin, Vec3::new(x * 0.42, 0.22, -0.1), Vec3::new(0.06, 0.18, 0.16));
    }
    let mut shoulders = [root; 2];
    let mut elbows = [root; 2];
    let mut hips = [root; 2];
    for (i, x) in [-1.0f32, 1.0].into_iter().enumerate() {
        let sh = pivot(commands, root, Vec3::new(x * 1.05, 2.3, -0.1));
        boxed(commands, sh, fur, Vec3::new(0.0, -0.55, 0.0), Vec3::new(0.6, 1.2, 0.6));
        let el = pivot(commands, sh, Vec3::new(0.0, -1.1, 0.0));
        boxed(commands, el, fur, Vec3::new(0.0, -0.5, 0.0), Vec3::new(0.52, 1.0, 0.52));
        boxed(commands, el, &kit.skin, Vec3::new(0.0, -1.08, -0.04), Vec3::new(0.55, 0.3, 0.6));
        let hip = pivot(commands, root, Vec3::new(x * 0.5, 1.0, 0.35));
        boxed(commands, hip, fur, Vec3::new(0.0, -0.42, 0.0), Vec3::new(0.55, 0.85, 0.6));
        boxed(commands, hip, &kit.skin, Vec3::new(0.0, -0.92, -0.12), Vec3::new(0.55, 0.16, 0.8));
        shoulders[i] = sh;
        elbows[i] = el;
        hips[i] = hip;
    }
    (root, Rig { torso, head, shoulders, elbows, hips })
}

/// Before the fight: wait for the ancestor's cutscene to end, then drop in.
fn intro(time: Res<Time>, story: Res<crate::cutscene::Story>, playing: Res<crate::cutscene::Playing>, mut bodies: Query<(&mut GorillaBody, &mut Visibility)>, mut toast: MessageWriter<Notice>, book: Res<GorillaBook>) {
    for (mut b, mut vis) in &mut bodies {
        let Some(w) = b.waiting.as_mut() else { continue };
        *w += time.delta_secs();
        let done = story.played.contains(INTRO) && !playing.busy();
        if !(done || *w > INTRO_MAX) {
            continue;
        }
        b.waiting = None;
        b.g.pos = b.home + Vec3::Y * DROP_FROM;
        b.g.wake();
        *vis = Visibility::Inherited;
        toast.write(Notice::warn(book.kind.name.clone()).detail("It drops from the canopy"));
    }
}

/// Point at it to hit it with a fist, tool or axe (`Strike`).
fn aim(cam: Single<&Transform, With<FlyCamera>>, mode: Res<MoveMode>, book: Res<GorillaBook>, bodies: Query<(Entity, &GorillaBody)>, mut aimed: ResMut<Aimed>) {
    let origin = cam.translation;
    let dir = cam.forward().as_vec3();
    let reach = if *mode == MoveMode::Fly { crate::interact::FLY_REACH } else { crate::interact::REACH } + rules::half(&book.kind);
    for (e, b) in &bodies {
        if !b.g.alive() || b.waiting.is_some() {
            continue;
        }
        let (lo, hi) = bounds(&book.kind, &b.g);
        if let Some(t) = crate::interact::ray_box(origin, dir, lo, hi)
            && t <= reach
            && t < aimed.dist
        {
            *aimed = Aimed { entity: Some(e), dist: t };
        }
    }
}

fn bounds(k: &GorillaKind, g: &Gorilla) -> (Vec3, Vec3) {
    let h = rules::half(k);
    (g.pos - Vec3::new(h, 0.0, h), g.pos + Vec3::new(h, rules::height(k), h))
}

/// Blows: fists, tools (`Strike`) and sword cuts (`Swung`).
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn take_hits(
    mut commands: Commands,
    mut strikes: MessageReader<Strike>,
    mut swung: MessageReader<Swung>,
    aimed: Res<Aimed>,
    book: Res<GorillaBook>,
    mut fight: ResMut<Fight>,
    mut bodies: Query<(Entity, &mut GorillaBody)>,
    (mut sound, mut bursts, mut impact, mut gain, mut slain): (MessageWriter<PlaySound>, MessageWriter<Burst>, MessageWriter<Impact>, MessageWriter<crate::progress::GainXp>, MessageWriter<crate::combat::FoeSlain>),
) {
    let k = &book.kind;
    let mut blows: Vec<(Entity, f32)> = strikes.read().filter(|s| bodies.contains(s.entity)).map(|s| (s.entity, s.damage)).collect();
    for s in swung.read() {
        for (e, b) in &bodies {
            let mid = b.g.pos + Vec3::Y * rules::height(k) * 0.5;
            let to = mid - s.origin;
            let inside = flat(to).length() <= s.reach + rules::half(k) && to.y.abs() <= 2.2 + rules::height(k) * 0.5 && crate::combat::ahead_of(s.dir, to, s.arc);
            if inside || (aimed.entity == Some(e) && aimed.dist <= s.reach) {
                blows.push((e, s.damage));
            }
        }
    }
    for (e, damage) in blows {
        let Ok((_, mut b)) = bodies.get_mut(e) else { continue };
        if !b.g.alive() || b.waiting.is_some() {
            continue;
        }
        let at = b.g.pos + Vec3::Y * rules::height(k) * 0.6;
        let mut ev = Vec::new();
        let dead = b.g.hit(damage, &mut ev);
        if ev.contains(&Event::Dropped) && fight.holding == Some(e) {
            fight.holding = None;
            fight.thrown = Some(0.0);
        }
        b.flash = HURT_FLASH;
        sound.write(PlaySound::new("hit").at(at).speed(0.8));
        bursts.write(Burst::new(at, BurstKind::Chips, 5));
        impact.write(Impact { strength: if dead { 1.0 } else { 0.55 } });
        if dead {
            if fight.holding == Some(e) {
                fight.holding = None;
            }
            sound.write(PlaySound::new("growl_1").at(at).speed(0.6).gain(1.5));
            gain.write(crate::progress::GainXp { xp: k.xp, why: "kill".into() });
            slain.write(crate::combat::FoeSlain { tag: b.tag, at });
            commands.entity(e).despawn();
        }
    }
}

/// The vines hanging near it: strands of rope or vine blocks with their top
/// under something solid and at least `VINE_MIN_LEN` hanging free.
fn find_vines(world: &World, blocks: &Blocks, ids: &[BlockId], near: Vec3) -> Vec<Vine> {
    let c = BlockPos::from_world(near.to_array());
    let (min, max) = (BlockPos::new(c.x - VINE_SCAN, c.y - 8, c.z - VINE_SCAN), BlockPos::new(c.x + VINE_SCAN, c.y + 30, c.z + VINE_SCAN));
    let mut cells: Vec<BlockPos> = ids.iter().flat_map(|id| world.find_blocks(min, max, *id)).collect();
    cells.sort_by_key(|p| (p.x, p.z, -p.y));
    let is_vine = |p: BlockPos| world.block(p).is_some_and(|b| ids.contains(&b));
    let solid = |p: BlockPos| world.block(p).is_some_and(|b| blocks.registry.get(b).solid);
    let mut out = Vec::new();
    for p in cells {
        // Only from the top of each strand.
        if is_vine(BlockPos::new(p.x, p.y + 1, p.z)) {
            continue;
        }
        let mut low = p.y;
        while is_vine(BlockPos::new(p.x, low - 1, p.z)) && p.y - low < 30 {
            low -= 1;
        }
        if p.y - low + 1 < VINE_MIN_LEN || solid(BlockPos::new(p.x, low - 1, p.z)) {
            continue;
        }
        let x = p.x as f32 + 0.5;
        let z = p.z as f32 + 0.5;
        out.push(Vine { anchor: Vec3::new(x, p.y as f32 + 1.0, z), bottom: Vec3::new(x, low as f32 + 0.3, z) });
    }
    out
}

/// The blocks it can swing on: ropes and hanging vines (`shape: rope`), and the
/// wall vines trees already hang.
fn vine_ids(blocks: &Blocks) -> Vec<BlockId> {
    blocks.registry.iter().filter(|(_, d)| d.name == "rope" || d.name.starts_with("hanging_vine") || d.name.starts_with("vine_")).map(|(id, _)| id).collect()
}

/// Steer and move; swipes, grabs, throws and landings reach you.
#[allow(clippy::too_many_arguments)]
fn think(
    mut commands: Commands,
    mut lost: MessageWriter<crate::combat::FoeLost>,
    time: Res<Time>,
    book: Res<GorillaBook>,
    (world, blocks): (Res<World>, Res<Blocks>),
    mut player: ResMut<Player>,
    mode: Res<MoveMode>,
    mut fight: ResMut<Fight>,
    mut dice: ResMut<Dice>,
    mut kick: ResMut<Kick>,
    mut bodies: Query<(Entity, &mut GorillaBody)>,
    mut ids: Local<Option<Vec<BlockId>>>,
    (mut damage, mut sound, mut bursts): (MessageWriter<Damage>, MessageWriter<PlaySound>, MessageWriter<Burst>),
) {
    let k = &book.kind;
    let dt = time.delta_secs().min(STEP_MAX);
    let ids = ids.get_or_insert_with(|| vine_ids(&blocks));
    let solid = |x: i32, y: i32, z: i32| world.block(BlockPos::new(x, y, z)).is_some_and(|b| blocks.registry.get(b).solid);
    let top = |x: f32, z: f32, y: f32| {
        let (cx, cz) = (x.floor() as i32, z.floor() as i32);
        let from = (y - 1.0).floor() as i32;
        (0..48).map(|d| from - d).find(|cy| solid(cx, *cy, cz)).map(|cy| cy as f32 + 1.0)
    };
    let you = (*mode != MoveMode::Fly).then_some(player.pos);
    // Thrown: staggered when you come down.
    if let Some(t) = fight.thrown.as_mut() {
        *t += dt;
        if (*t > 0.25 && player.on_ground) || *t > LAND_WAIT {
            fight.thrown = None;
            stagger(&mut kick, 1.0);
        }
    }
    for (e, mut b) in &mut bodies {
        if b.waiting.is_some() || !b.g.alive() {
            continue;
        }
        // Fallen into the void: gone (an astral boss sleeps again on its island).
        if b.g.pos.y < crate::lost::lost_below(b.g.pos.x, b.g.pos.z) {
            lost.write(crate::combat::FoeLost { tag: b.tag });
            commands.entity(e).despawn();
            continue;
        }
        b.vine_scan -= dt;
        if b.vine_scan <= 0.0 {
            b.vine_scan = VINE_EVERY;
            b.vines = find_vines(&world, &blocks, ids, b.g.pos);
        }
        let vines = std::mem::take(&mut b.vines);
        let dice = &mut dice.0;
        let events = b.g.step(k, dt, you, &vines, top, || dice.unit());
        b.vines = vines;
        let at = b.g.pos;
        for ev in events {
            match ev {
                Event::Swiped(d) => {
                    damage.write(Damage { amount: d, cause: DamageCause::Blunt });
                    sound.write(PlaySound::new("hit").at(at).speed(0.7).gain(1.3));
                    kick.shake(0.4);
                }
                Event::Grabbed => {
                    fight.holding = Some(e);
                    sound.write(PlaySound::new("growl_0").at(at).speed(0.7).gain(1.3));
                }
                Event::Thrown(v, d) => {
                    fight.holding = None;
                    fight.thrown = Some(0.0);
                    player.vel = v;
                    player.on_ground = false;
                    damage.write(Damage { amount: d, cause: DamageCause::Blunt });
                }
                Event::Dropped => {
                    fight.holding = None;
                    fight.thrown = Some(0.0);
                }
                Event::Gripped => {
                    sound.write(PlaySound::new("hit").at(b.g.hands(k)).speed(1.6).gain(0.6));
                }
                Event::LetGo => {
                    sound.write(PlaySound::new("growl_0").at(at).speed(0.9));
                }
                Event::Landed => {
                    sound.write(PlaySound::new("hit").at(at).speed(0.5).gain(1.2));
                    bursts.write(Burst::new(at, BurstKind::Chips, 8));
                    if you.is_some_and(|p| p.distance(at) < 12.0) {
                        kick.shake(0.3);
                    }
                }
                Event::Roar => {
                    sound.write(PlaySound::new("growl_1").at(at).speed(0.55).gain(1.4));
                }
                // Booms come from `music`.
                Event::Boom(..) => {}
            }
        }
        // Held over its head.
        if fight.holding == Some(e) {
            player.pos = b.g.held_at(k) - Vec3::Y * 0.9;
            player.vel = Vec3::ZERO;
        }
    }
    if fight.holding.is_some_and(|e| !bodies.contains(e)) {
        fight.holding = None;
    }
}

/// A stagger: a hard camera jolt for now.
// TODO: also write `combat::stagger::Staggered { strength }` once the player stagger lands.
fn stagger(kick: &mut Kick, strength: f32) {
    kick.shake(strength);
}

/// The boss track plays while a gorilla fights near you; its drops time the
/// ground pounds.
#[allow(clippy::too_many_arguments)]
fn music(
    book: Res<GorillaBook>,
    mut boss: ResMut<BossMusic>,
    mut fight: ResMut<Fight>,
    mut player: ResMut<Player>,
    mode: Res<MoveMode>,
    mut kick: ResMut<Kick>,
    mut bodies: Query<&mut GorillaBody>,
    (mut damage, mut sound, mut bursts): (MessageWriter<Damage>, MessageWriter<PlaySound>, MessageWriter<Burst>),
) {
    let k = &book.kind;
    let fighting = bodies.iter().any(|b| b.waiting.is_none() && b.g.alive() && !matches!(b.g.mode, Mode::Asleep) && b.g.pos.distance(player.pos) < NEAR);
    let want = fighting.then(|| k.track.name.clone());
    if boss.track != want && (want.is_some() || boss.track.as_deref() == Some(k.track.name.as_str())) {
        boss.track = want;
        fight.beat = None;
    }
    let Some(clock) = boss.clock.filter(|_| fighting) else { return };
    let beat = k.track.beat(clock);
    let last = fight.beat.replace(beat).unwrap_or(beat);
    let next = k.track.next_drop(beat);
    for mut b in &mut bodies {
        if let Some(d) = next
            && d - beat <= rules::PREP_BEATS
            && d > b.g.drop
            && b.g.can_pound()
        {
            b.g.start_pound(d);
        }
        for (d, n) in k.track.booms(last, beat) {
            if b.g.mode != Mode::Pound || d != b.g.drop {
                continue;
            }
            let grounded = (*mode != MoveMode::Fly && player.on_ground).then_some(player.pos);
            let mut ev = Vec::new();
            b.g.boom(k, n, grounded, &mut ev);
            let at = b.g.pos;
            sound.write(PlaySound::new("hit").at(at).speed(0.45).gain(1.0 + 0.3 * n as f32));
            bursts.write(Burst::new(at + rules::facing(b.g.yaw) * 1.2, BurstKind::Chips, 6 + 4 * n as u32));
            let near = player.pos.distance(at) < k.pound_radius * 1.5;
            if near {
                kick.shake(0.25 * n as f32);
            }
            if ev.contains(&Event::Boom(3, true)) {
                player.vel.y = k.pound_launch;
                player.on_ground = false;
                damage.write(Damage { amount: k.pound_damage, cause: DamageCause::Blunt });
                stagger(&mut kick, 1.0);
            }
        }
    }
}

/// Pose the rig from what it's doing; hurt flashes fade.
fn draw(time: Res<Time>, book: Res<GorillaBook>, mut bodies: Query<(Entity, &mut GorillaBody)>, mut tfs: Query<&mut Transform>, mut materials: ResMut<Assets<StandardMaterial>>) {
    use std::f32::consts::PI;
    let k = &book.kind;
    let dt = time.delta_secs();
    let t = time.elapsed_secs();
    for (e, mut b) in &mut bodies {
        let g = &b.g;
        if let Ok(mut tf) = tfs.get_mut(e) {
            *tf = Transform::from_translation(g.pos).with_rotation(Quat::from_rotation_y(g.yaw));
        }
        let phase = g.stride * 1.4 / k.scale;
        let swing = phase.sin();
        // Shoulder pitch (0 hanging, positive forward/up), elbow bend, hip pitch, torso lean, head pitch.
        let (mut arm, mut elbow, mut hip, mut lean, mut nod) = ([swing * 0.6, -swing * 0.6], [0.2, 0.2], [-swing * 0.5, swing * 0.5], 0.45, -0.25);
        match g.mode {
            Mode::Leap | Mode::Swing => {
                arm = [PI * 0.95, PI * 0.95];
                elbow = [0.0, 0.0];
                lean = 0.0;
                hip = [0.3, 0.3];
                nod = 0.0;
            }
            Mode::Air => {
                arm = [PI * 0.6, PI * 0.6];
                lean = 0.2;
            }
            Mode::Swipe => {
                let f = (g.timer / k.swipe_windup).clamp(0.0, 1.0);
                arm[1] = if f > 0.15 { -0.8 * (1.0 - f) - 0.6 } else { 2.0 };
                elbow[1] = 0.6;
            }
            Mode::Grab => {
                arm = [1.4, 1.4];
                elbow = [0.4, 0.4];
                lean = 0.6;
            }
            Mode::Hold => {
                arm = [PI * 0.9, PI * 0.9];
                elbow = [0.3, 0.3];
                lean = 0.05;
                nod = 0.3;
            }
            Mode::Pound => {
                // Fists come down on each boom and climb back up for the next.
                let up = if g.booms == 0 { 1.0 } else { (g.since_boom / 0.35).clamp(0.0, 1.0) };
                let a = 0.3 + up * 2.5;
                arm = [a, a];
                elbow = [0.5 - 0.3 * up, 0.5 - 0.3 * up];
                lean = 0.2 + 0.4 * (1.0 - up);
                nod = 0.2;
                hip = [0.0, 0.0];
            }
            Mode::Recover => {
                // A roar: chest out, head back, arms wide.
                arm = [0.9, 0.9];
                lean = 0.0;
                nod = 0.5 + 0.05 * (t * 30.0).sin();
            }
            Mode::Chase if g.vel.length() < 0.2 => {
                // Standing: breathing, the odd chest beat.
                let beat = ((t * 1.7).sin() * 0.5 + 0.5).powi(8);
                arm = [0.9 * beat, 0.9 * beat];
                elbow = [1.6 * beat, 1.6 * beat];
            }
            _ => {}
        }
        let r = &b.rig;
        let set = |tfs: &mut Query<&mut Transform>, e: Entity, q: Quat| {
            if let Ok(mut tf) = tfs.get_mut(e) {
                tf.rotation = tf.rotation.slerp(q, 1.0 - (-14.0 * dt).exp());
            }
        };
        set(&mut tfs, r.torso, Quat::from_rotation_x(-lean));
        set(&mut tfs, r.head, Quat::from_rotation_x(lean + nod));
        for i in 0..2 {
            let side = if i == 0 { 1.0 } else { -1.0 };
            set(&mut tfs, r.shoulders[i], Quat::from_rotation_x(arm[i]) * Quat::from_rotation_z(side * 0.15));
            set(&mut tfs, r.elbows[i], Quat::from_rotation_x(elbow[i]));
            set(&mut tfs, r.hips[i], Quat::from_rotation_x(hip[i]));
        }
        if b.flash > 0.0 {
            b.flash = (b.flash - dt).max(0.0);
            let f = b.flash / HURT_FLASH;
            if let Some(mut m) = materials.get_mut(&b.mat) {
                m.base_color = b.base.mix(&Color::srgb(0.9, 0.2, 0.15), f);
            }
        }
    }
}

/// The gorilla's health bar.
#[derive(Component)]
struct Bar;
#[derive(Component)]
struct BarFill;

fn spawn_bar(mut commands: Commands, book: Res<GorillaBook>) {
    commands
        .spawn((
            Bar,
            Visibility::Hidden,
            Node {
                position_type: PositionType::Absolute,
                top: Val::Px(190.0),
                width: Val::Percent(100.0),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                row_gap: Val::Px(4.0),
                ..default()
            },
        ))
        .with_children(|c| {
            c.spawn((Text::new(book.kind.name.clone()), TextFont { font_size: FontSize::Px(crate::theme::sizes::HEADING), ..default() }, TextColor(Color::srgb(1.0, 0.82, 0.55))));
            c.spawn((Node { width: Val::Px(420.0), height: Val::Px(14.0), border: UiRect::all(Val::Px(2.0)), ..default() }, BackgroundColor(Color::srgba(0.08, 0.05, 0.03, 0.85)), BorderColor::all(Color::srgb(0.45, 0.32, 0.2))))
                .with_child((BarFill, Node { width: Val::Percent(100.0), height: Val::Percent(100.0), ..default() }, BackgroundColor(Color::srgb(0.85, 0.35, 0.15))));
        });
}

fn bar(player: Res<Player>, bodies: Query<&GorillaBody>, mut ui: Query<&mut Visibility, With<Bar>>, mut fill: Query<&mut Node, With<BarFill>>) {
    let near = bodies.iter().filter(|b| b.waiting.is_none() && b.g.alive() && b.g.pos.distance(player.pos) < NEAR).min_by(|a, b| a.g.pos.distance(player.pos).total_cmp(&b.g.pos.distance(player.pos)));
    for mut v in &mut ui {
        v.set_if_neq(if near.is_some() { Visibility::Inherited } else { Visibility::Hidden });
    }
    let Some(b) = near else { return };
    let w = Val::Percent(b.g.share() * 100.0);
    for mut n in &mut fill {
        if n.width != w {
            n.width = w;
        }
    }
}

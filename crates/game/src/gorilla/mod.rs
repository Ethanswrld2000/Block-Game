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
use crate::combat::stagger::Staggered;
use crate::creatures::brain::Rng;
use crate::interact::{Aimed, InteractSet, Strike, Swung};
use crate::notice::Notice;
use crate::player::{Damage, DamageCause, MoveMode, Player};
use crate::sound::{BossMusic, PlaySound};
use crate::station::particles::{Burst, BurstKind};
use crate::world::World;
use crate::fur::{Coat, FurMaterial, FurStyle, ShellMeshes};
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
            .init_resource::<Pose>()
            .add_message::<SpawnGorilla>()
            .add_systems(crate::menu::GameStartup, (setup, spawn_bar))
            .add_systems(crate::menu::GameUpdate, aim.after(crate::creatures::aim).after(crate::player::PlayerSet).before(InteractSet))
            .add_systems(crate::menu::GameUpdate, (pose, dev_key, spawn, intro, take_hits, think, music, draw, bar).chain().after(InteractSet).after(crate::player::PlayerSet));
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
    face: Handle<StandardMaterial>,
    eyes: Handle<StandardMaterial>,
    dark: Handle<StandardMaterial>,
    teeth: Handle<StandardMaterial>,
    spirit: Handle<StandardMaterial>,
    wood: Handle<StandardMaterial>,
    hide: Handle<StandardMaterial>,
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
    /// Its coats of fur (dark body, silver back) and their own colours.
    coats: Vec<(Coat, Color)>,
    flash: f32,
    /// Held still for a screenshot (`BLOCKGAME_GORILLA`).
    held: bool,
}

/// The jointed parts it's posed by.
struct Rig {
    torso: Entity,
    head: Entity,
    jaw: Entity,
    shoulders: [Entity; 2],
    elbows: [Entity; 2],
    hands: [Entity; 2],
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
    let glow = |c: (f32, f32, f32), m: f32| LinearRgba::rgb(c.0 * m, c.1 * m, c.2 * m);
    let plain = |c: (f32, f32, f32), rough: f32| StandardMaterial { base_color: rgb(c), perceptual_roughness: rough, ..default() };
    commands.insert_resource(Kit {
        cube: meshes.add(Cuboid::new(1.0, 1.0, 1.0)),
        skin: materials.add(plain(k.skin, 0.8)),
        face: materials.add(plain(k.chest, 0.85)),
        eyes: materials.add(StandardMaterial { base_color: rgb(k.eyes), emissive: glow(k.eyes, 4.0), ..default() }),
        dark: materials.add(plain((0.03, 0.025, 0.025), 1.0)),
        teeth: materials.add(plain((0.86, 0.8, 0.66), 0.5)),
        spirit: materials.add(StandardMaterial { base_color: rgb(k.spirit), emissive: glow(k.spirit, 3.0), ..default() }),
        wood: materials.add(plain(k.wood, 0.9)),
        hide: materials.add(plain(k.hide, 0.7)),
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

/// `BLOCKGAME_GORILLA=<blocks ahead>[:roar|pound|swipe|hold]`: one standing on the
/// ground that far ahead of the camera, turned to it and held still.
#[derive(Resource, Default)]
struct Pose(Option<Mode>);

#[allow(clippy::too_many_arguments)]
fn pose(
    mut done: Local<bool>,
    mut wait: Local<f32>,
    time: Res<Time<Real>>,
    player: Res<Player>,
    cam: Single<&Transform, With<FlyCamera>>,
    (world, blocks): (Res<World>, Res<Blocks>),
    mut held: ResMut<Pose>,
    mut spawn: MessageWriter<SpawnGorilla>,
) {
    if *done {
        return;
    }
    let Ok(arg) = std::env::var("BLOCKGAME_GORILLA") else {
        *done = true;
        return;
    };
    // Wait till you stand where the shot is taken (flying with BLOCKGAME_CAMERA you never do),
    // and the camera has been put there.
    if !player.ready && std::env::var("BLOCKGAME_CAMERA").is_err() {
        return;
    }
    *wait += time.delta_secs();
    if *wait < 1.0 {
        return;
    }
    *done = true;
    let mut parts = arg.split(':');
    let ahead = parts.next().and_then(|a| a.parse::<f32>().ok()).unwrap_or(8.0);
    held.0 = Some(match parts.next() {
        Some("roar") => Mode::Recover,
        Some("pound") => Mode::Pound,
        Some("swipe") => Mode::Swipe,
        Some("hold") => Mode::Hold,
        _ => Mode::Chase,
    });
    let f = flat(cam.forward().as_vec3()).normalize_or(Vec3::NEG_Z);
    let mut at = cam.translation + f * ahead;
    let (x, z) = (at.x.floor() as i32, at.z.floor() as i32);
    let from = at.y.floor() as i32 + 4;
    if let Some(y) = (0..40).map(|d| from - d).find(|y| world.block(BlockPos::new(x, *y, z)).is_some_and(|b| blocks.registry.get(b).solid)) {
        at.y = y as f32 + 1.0;
    }
    info!("BLOCKGAME_GORILLA: one held at {at} (camera {})", cam.translation);
    spawn.write(SpawnGorilla { at, tag: 0, boost: 1.0, intro: false });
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
    (mut meshes, mut furs, mut cache): (ResMut<Assets<Mesh>>, ResMut<Assets<FurMaterial>>, ResMut<ShellMeshes>),
    (mut held, cam): (ResMut<Pose>, Single<&Transform, With<FlyCamera>>),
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
        let hold = held.0.take();
        if let Some(mode) = hold {
            g.wake();
            g.mode = mode;
            g.pos = m.at;
            g.yaw = rules::yaw_of(flat(cam.translation - m.at));
            g.booms = 1;
            g.timer = k.swipe_windup * 0.4;
        } else if !intro {
            g.pos = m.at + Vec3::Y * DROP_FROM;
            g.wake();
        }
        let seed = m.at.x.abs().fract() * 7.0;
        let coats = vec![
            (Coat::new(k.coat, rgb(k.fur), seed, &mut furs), rgb(k.fur)),
            (Coat::new(FurStyle { length: k.coat.length * 0.8, ..k.coat }, rgb(k.silver), seed + 3.0, &mut furs), rgb(k.silver)),
        ];
        let mut parts = Parts { kit: &kit, meshes: &mut meshes, cache: &mut cache, coats: &coats, s: k.scale };
        let (root, rig) = build(&mut commands, &mut parts);
        commands.entity(root).insert((
            GorillaBody { g, tag: m.tag, home: m.at, waiting: intro.then_some(0.0), vines: Vec::new(), vine_scan: 0.0, rig, coats, flash: 0.0, held: hold.is_some() },
            Name::new(k.name.clone()),
            if intro { Visibility::Hidden } else { Visibility::Inherited },
        ));
    }
}

/// What the model is built from.
struct Parts<'a> {
    kit: &'a Kit,
    meshes: &'a mut Assets<Mesh>,
    cache: &'a mut ShellMeshes,
    coats: &'a [(Coat, Color)],
    s: f32,
}

/// Which coat a furred box wears.
#[derive(Clone, Copy)]
enum Pelt {
    Dark,
    Silver,
}

impl Parts<'_> {
    fn plain(&self, c: &mut Commands, parent: Entity, m: &Handle<StandardMaterial>, at: Vec3, size: Vec3) {
        self.turned(c, parent, m, at, size, Quat::IDENTITY);
    }

    fn turned(&self, c: &mut Commands, parent: Entity, m: &Handle<StandardMaterial>, at: Vec3, size: Vec3, rot: Quat) {
        let s = self.s;
        let e = c.spawn((Mesh3d(self.kit.cube.clone()), MeshMaterial3d(m.clone()), Transform::from_translation(at * s).with_rotation(rot).with_scale(size * s))).id();
        c.entity(parent).add_child(e);
    }

    /// A furred box; `long` scales its strands.
    fn fur(&mut self, c: &mut Commands, parent: Entity, pelt: Pelt, at: Vec3, size: Vec3, long: f32) {
        let coat = &self.coats[pelt as usize].0;
        coat.spawn_box(c, self.meshes, self.cache, parent, at * self.s, size * self.s, long * self.s);
    }

    fn pivot(&self, c: &mut Commands, parent: Entity, at: Vec3) -> Entity {
        let e = c.spawn((Transform::from_translation(at * self.s), Visibility::Inherited)).id();
        c.entity(parent).add_child(e);
        e
    }
}

/// The model: a silverback. A huge furred chest and shoulders over a short
/// belly, a silver saddle down the back, a tall crest over a black face with
/// a heavy brow, sunk amber eyes and a jaw with fangs that opens to roar.
/// Long shaggy arms end in knuckle pads it walks on; short legs. Its spirit
/// marks glow teal (cuffs, chest chevrons), and two bongo drums hang from its
/// belt: the music it fights to. Torso, head, jaw, shoulders, elbows, hands
/// and hips are pivots.
fn build(c: &mut Commands, p: &mut Parts) -> (Entity, Rig) {
    use Pelt::{Dark, Silver};
    let v = Vec3::new;
    let k = p.kit;
    let root = c.spawn((Transform::default(), Visibility::Inherited)).id();
    // Torso: pivots at the hips, leaning forward.
    let torso = p.pivot(c, root, v(0.0, 1.05, 0.15));
    p.fur(c, torso, Dark, v(0.0, 0.42, -0.1), v(1.45, 0.95, 1.1), 1.0);
    p.fur(c, torso, Dark, v(0.0, 1.2, -0.2), v(2.0, 1.1, 1.35), 1.0);
    // Shoulder hump and the mound of the neck.
    p.fur(c, torso, Dark, v(0.0, 1.84, 0.02), v(1.5, 0.45, 0.95), 1.2);
    // Silver saddle down the back.
    p.fur(c, torso, Silver, v(0.0, 1.15, 0.36), v(1.7, 0.95, 0.5), 1.0);
    p.fur(c, torso, Silver, v(0.0, 0.5, 0.3), v(1.3, 0.7, 0.45), 1.0);
    // Bare chest: two slabs of dark skin, spirit chevrons under them.
    for x in [-1.0f32, 1.0] {
        p.plain(c, torso, &k.face, v(x * 0.4, 1.28, -0.93), v(0.72, 0.52, 0.12));
        p.turned(c, torso, &k.spirit, v(x * 0.17, 0.85, -0.9), v(0.36, 0.06, 0.05), Quat::from_rotation_z(x * 0.5));
        p.turned(c, torso, &k.spirit, v(x * 0.17, 0.7, -0.88), v(0.3, 0.05, 0.05), Quat::from_rotation_z(x * 0.5));
    }
    // Belt, a string of teeth, and two bongo drums on the left hip.
    p.plain(c, torso, &k.hide, v(0.0, 0.05, -0.1), v(1.62, 0.16, 1.26));
    for i in 0..7 {
        let x = (i as f32 - 3.0) * 0.18;
        p.plain(c, torso, &k.teeth, v(x, -0.07 - 0.03 * (3.0 - (i as f32 - 3.0).abs()), -0.76), v(0.06, 0.12, 0.05));
    }
    p.plain(c, torso, &k.wood, v(-0.9, -0.05, -0.25), v(0.4, 0.5, 0.4));
    p.plain(c, torso, &k.skin, v(-0.9, 0.22, -0.25), v(0.42, 0.05, 0.42));
    p.plain(c, torso, &k.wood, v(-0.88, 0.0, 0.2), v(0.32, 0.42, 0.32));
    p.plain(c, torso, &k.skin, v(-0.88, 0.22, 0.2), v(0.34, 0.05, 0.34));
    for z in [-0.25f32, 0.2] {
        p.plain(c, torso, &k.spirit, v(-0.9, -0.05, z), v(if z < 0.0 { 0.42 } else { 0.34 }, 0.04, if z < 0.0 { 0.42 } else { 0.34 }));
    }
    // Head: a furred skull with a tall crest.
    let head = p.pivot(c, torso, v(0.0, 1.95, -0.82));
    p.fur(c, head, Dark, v(0.0, 0.15, 0.0), v(0.85, 0.8, 0.8), 0.8);
    p.fur(c, head, Dark, v(0.0, 0.62, 0.12), v(0.4, 0.36, 0.6), 0.9);
    p.fur(c, head, Dark, v(0.0, 0.84, 0.18), v(0.22, 0.14, 0.4), 0.7);
    // Black face, heavy brow, sunk eyes that glow.
    p.plain(c, head, &k.face, v(0.0, 0.08, -0.43), v(0.72, 0.56, 0.1));
    p.plain(c, head, &k.face, v(0.0, 0.36, -0.48), v(0.84, 0.15, 0.22));
    for x in [-1.0f32, 1.0] {
        p.plain(c, head, &k.dark, v(x * 0.17, 0.23, -0.49), v(0.2, 0.11, 0.04));
        p.plain(c, head, &k.eyes, v(x * 0.17, 0.23, -0.505), v(0.09, 0.055, 0.03));
        p.plain(c, head, &k.face, v(x * 0.45, 0.16, -0.04), v(0.07, 0.17, 0.15));
    }
    // Broad nose with flared nostrils, and the upper muzzle with its fangs.
    p.plain(c, head, &k.face, v(0.0, 0.08, -0.52), v(0.32, 0.17, 0.12));
    for x in [-1.0f32, 1.0] {
        p.plain(c, head, &k.dark, v(x * 0.08, 0.03, -0.585), v(0.09, 0.05, 0.02));
        p.plain(c, head, &k.teeth, v(x * 0.17, -0.22, -0.6), v(0.06, 0.13, 0.06));
    }
    p.plain(c, head, &k.face, v(0.0, -0.1, -0.53), v(0.58, 0.18, 0.32));
    // Lower jaw: a pivot so it opens.
    let jaw = p.pivot(c, head, v(0.0, -0.17, -0.3));
    p.plain(c, jaw, &k.face, v(0.0, -0.1, -0.22), v(0.52, 0.17, 0.42));
    p.plain(c, jaw, &k.dark, v(0.0, 0.0, -0.24), v(0.44, 0.04, 0.34));
    for x in [-1.0f32, 1.0] {
        p.plain(c, jaw, &k.teeth, v(x * 0.13, 0.03, -0.38), v(0.05, 0.08, 0.05));
    }
    p.fur(c, jaw, Dark, v(0.0, -0.13, 0.0), v(0.6, 0.14, 0.22), 0.7);
    let mut shoulders = [root; 2];
    let mut elbows = [root; 2];
    let mut hands = [root; 2];
    let mut hips = [root; 2];
    for (i, x) in [-1.0f32, 1.0].into_iter().enumerate() {
        // Arms: a thick deltoid, a long shaggy upper arm and forearm.
        let sh = p.pivot(c, root, v(x * 1.2, 2.35, -0.35));
        p.fur(c, sh, Dark, v(0.0, -0.1, 0.0), v(0.9, 0.7, 0.9), 1.3);
        p.fur(c, sh, Dark, v(0.0, -0.65, 0.0), v(0.78, 1.15, 0.78), 1.4);
        let el = p.pivot(c, sh, v(0.0, -1.15, 0.0));
        p.fur(c, el, Dark, v(0.0, -0.34, 0.0), v(0.72, 0.74, 0.72), 1.3);
        // A glowing spirit cuff at the wrist.
        p.plain(c, el, &k.hide, v(0.0, -0.8, 0.0), v(0.98, 0.16, 0.98));
        p.plain(c, el, &k.spirit, v(0.0, -0.8, 0.0), v(1.0, 0.06, 1.0));
        // Hand: the palm, four knuckles it walks on and a thumb.
        let hand = p.pivot(c, el, v(0.0, -0.9, 0.0));
        p.plain(c, hand, &k.face, v(0.0, -0.1, 0.0), v(0.62, 0.3, 0.66));
        for f in 0..4 {
            let fx = (f as f32 - 1.5) * 0.15;
            p.plain(c, hand, &k.skin, v(fx, -0.27, -0.2), v(0.13, 0.18, 0.17));
        }
        p.plain(c, hand, &k.skin, v(-x * 0.33, -0.17, -0.12), v(0.12, 0.14, 0.2));
        // Legs: short thigh and shin, broad dark feet.
        let hip = p.pivot(c, root, v(x * 0.52, 1.0, 0.35));
        p.fur(c, hip, Dark, v(0.0, -0.27, 0.0), v(0.62, 0.6, 0.66), 1.0);
        p.fur(c, hip, Dark, v(0.0, -0.66, -0.02), v(0.5, 0.36, 0.55), 0.9);
        p.plain(c, hip, &k.face, v(0.0, -0.92, -0.14), v(0.56, 0.16, 0.86));
        for f in 0..3 {
            p.plain(c, hip, &k.skin, v((f as f32 - 1.0) * 0.17, -0.94, -0.6), v(0.14, 0.12, 0.1));
        }
        shoulders[i] = sh;
        elbows[i] = el;
        hands[i] = hand;
        hips[i] = hip;
    }
    (root, Rig { torso, head, jaw, shoulders, elbows, hands, hips })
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
    (mut kick, mut staggered): (ResMut<Kick>, MessageWriter<Staggered>),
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
            staggered.write(Staggered { strength: 1.0 });
        }
    }
    for (e, mut b) in &mut bodies {
        if b.held {
            // Held for a screenshot: just kept standing on the ground once it's loaded.
            if let Some(y) = top(b.g.pos.x, b.g.pos.z, b.g.pos.y + 6.0) {
                b.g.pos.y = y;
            }
            continue;
        }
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

/// The boss track plays while a gorilla fights near you; its drops time the
/// ground pounds.
#[allow(clippy::too_many_arguments)]
fn music(
    book: Res<GorillaBook>,
    mut boss: ResMut<BossMusic>,
    mut fight: ResMut<Fight>,
    mut player: ResMut<Player>,
    mode: Res<MoveMode>,
    (mut kick, mut staggered): (ResMut<Kick>, MessageWriter<Staggered>),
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
                staggered.write(Staggered { strength: 1.0 });
            }
        }
    }
}

/// Pose the rig from what it's doing; hurt flashes fade.
fn draw(time: Res<Time>, book: Res<GorillaBook>, mut bodies: Query<(Entity, &mut GorillaBody)>, mut tfs: Query<&mut Transform>, mut materials: ResMut<Assets<FurMaterial>>) {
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
        // Jaw open (radians) and wrist bend.
        let (mut jaw, mut wrist) = (0.05 + 0.03 * (t * 1.3).sin(), [0.0f32, 0.0]);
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
                wrist[1] = -0.5;
                jaw = 0.35;
            }
            Mode::Grab => {
                arm = [1.4, 1.4];
                elbow = [0.4, 0.4];
                lean = 0.6;
                wrist = [-0.6, -0.6];
                jaw = 0.25;
            }
            Mode::Hold => {
                arm = [PI * 0.9, PI * 0.9];
                elbow = [0.3, 0.3];
                lean = 0.05;
                nod = 0.3;
                jaw = 0.45;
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
                jaw = 0.15 + 0.4 * (1.0 - up);
            }
            Mode::Recover => {
                // A roar: chest out, head back, arms wide.
                arm = [0.9, 0.9];
                lean = 0.0;
                nod = 0.5 + 0.05 * (t * 30.0).sin();
                jaw = 0.6;
            }
            Mode::Chase if g.vel.length() < 0.2 && !b.held => {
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
        set(&mut tfs, r.jaw, Quat::from_rotation_x(jaw));
        for i in 0..2 {
            let side = if i == 0 { 1.0 } else { -1.0 };
            set(&mut tfs, r.shoulders[i], Quat::from_rotation_x(arm[i]) * Quat::from_rotation_z(-side * 0.22));
            set(&mut tfs, r.elbows[i], Quat::from_rotation_x(elbow[i]));
            // Knuckles stay under the hand while it walks.
            set(&mut tfs, r.hands[i], Quat::from_rotation_x(wrist[i] - (arm[i] - elbow[i]).clamp(-0.8, 0.8) * 0.5));
            set(&mut tfs, r.hips[i], Quat::from_rotation_x(hip[i]));
        }
        if b.flash > 0.0 {
            b.flash = (b.flash - dt).max(0.0);
            let f = b.flash / HURT_FLASH;
            for (coat, base) in &b.coats {
                coat.set_color(base.mix(&Color::srgb(0.9, 0.2, 0.15), f), &mut materials);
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

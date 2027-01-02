//! The mermaid (kind in `assets/data/mermaid.ron`, pure rules in `rules`): a
//! drowned spirit of the Flooded Crypt that swims through the air a little
//! over the stone, tail beating, a trident in its right hand. It keeps its
//! distance and every few seconds draws the trident back over its shoulder
//! (the tell) and throws it, aimed a little ahead of where you're going. A
//! raised guard blocks it; otherwise step aside. A new trident forms in its
//! hand before the next throw. Hitting it knocks it back and breaks the throw.
//! Thrown tridents stick where they land for a while, then fade.
//!
//! On the astral plane it comes to the places listed in mermaid.ron
//! `spawn.areas` (astral.ron `chain`; 2 = the Flooded Crypt), up through a
//! portal near you once the calm start is over, one at first; they go when
//! the visit ends and their fall rolls the astral loot. The dev menu's
//! Creatures tab puts one ahead of you. Not saved.
//!
//! Screenshots: `BLOCKGAME_MERMAID=stalk|windup|throw` puts one 8 blocks ahead
//! of the camera, held still (`throw` also holds a trident on its way).

pub mod rules;

use bevy::prelude::*;
use voxel::BlockPos;

use crate::blocks::Blocks;
use crate::camera::FlyCamera;
use crate::combat::feel::Impact;
use crate::combat::{Guard, ahead_of, stamina};
use crate::creatures::brain::Rng;
use crate::interact::{Aimed, InteractSet, Strike, Swung};
use crate::items::Items;
use crate::player::{Damage, DamageCause, MoveMode, Player};
use crate::portal::{Emerging, OpenPortal};
use crate::sound::PlaySound;
use crate::station::particles::{Burst, BurstKind};
use crate::survival::Survival;
use crate::world::World;
use rules::{Event, Flight, Mermaid, MermaidKind, Mode};

/// Seconds a hurt mermaid flashes red.
const HURT_FLASH: f32 = 0.25;
/// Its body: half width and height (from the tail's tip), for being hit.
const HALF: f32 = 0.4;
const HEIGHT: f32 = 1.95;
/// Where the hips, shoulders and head sit over the tail's tip.
const HIP_Y: f32 = 1.06;
const SHOULDER_Y: f32 = 1.46;
const SHOULDER_X: f32 = 0.27;
const HEAD_Y: f32 = 1.72;
const ARM: f32 = 0.52;
/// The tail's joints, top to bottom: (length, width, depth).
const TAIL: [(f32, f32, f32); 4] = [(0.3, 0.36, 0.26), (0.28, 0.3, 0.22), (0.26, 0.23, 0.17), (0.22, 0.15, 0.11)];
/// From the grip to the trident's points.
const TIP: f32 = 1.37;
/// Your body, for being hit by a trident.
const YOU_HALF: f32 = 0.3;
const YOU_HEIGHT: f32 = 1.8;
/// Seconds of follow-through after a throw.
const FOLLOW: f32 = 0.35;
/// Astral mermaids this far from you go.
const LOST_AT: f32 = 140.0;
const STEP_MAX: f32 = 1.0 / 20.0;
/// Tags its fall on the astral plane (`astral::slain` rolls the loot).
const SLAIN_TAG: u32 = crate::astral::TAG | 0x60;

pub struct MermaidPlugin;

impl Plugin for MermaidPlugin {
    fn build(&self, app: &mut App) {
        let kind = rules::load(include_str!("../../../../assets/data/mermaid.ron")).unwrap_or_else(|e| panic!("mermaid.ron: {e}"));
        app.insert_resource(MermaidBook { kind })
            .insert_resource(MermaidDice(Rng(0x3E7A_1D5E_A5E5)))
            .add_message::<SpawnMermaid>()
            .add_systems(crate::menu::GameStartup, setup)
            .add_systems(crate::menu::GameUpdate, aim.after(crate::creatures::aim).after(crate::player::PlayerSet).before(InteractSet))
            .add_systems(crate::menu::GameUpdate, (pose, arrivals, spawn, take_hits, think, fly, draw).chain().after(InteractSet));
    }
}

/// Put a mermaid at `at` (on the ground; it rises out of a portal on the astral plane).
#[derive(Message, Debug, Clone, Copy)]
pub struct SpawnMermaid {
    pub at: Vec3,
    /// Health and damage scale.
    pub boost: f32,
    /// Part of an astral visit (it goes when the visit ends, and its fall rolls the loot).
    pub astral: bool,
}

#[derive(Resource)]
pub struct MermaidBook {
    pub kind: MermaidKind,
}

#[derive(Resource)]
struct MermaidDice(Rng);

/// Meshes and the materials every mermaid shares.
#[derive(Resource)]
struct Kit {
    cube: Handle<Mesh>,
    fin: Handle<StandardMaterial>,
    hair: Handle<StandardMaterial>,
    eye: Handle<StandardMaterial>,
    shell: Handle<StandardMaterial>,
    trident: Handle<StandardMaterial>,
    glint: Handle<StandardMaterial>,
}

/// One mermaid: its rules state and how it's drawn.
#[derive(Component)]
pub struct Swimmer {
    pub m: Mermaid,
    visit: Option<u32>,
    tail: Handle<StandardMaterial>,
    skin: Handle<StandardMaterial>,
    flash: f32,
    yaw: f32,
    /// Seconds since it threw (for the follow-through).
    thrown: f32,
}

#[derive(Component)]
struct Head {
    owner: Entity,
}

#[derive(Component)]
struct Arm {
    owner: Entity,
    right: bool,
}

/// The trident's grip in the right hand.
#[derive(Component)]
struct Grip {
    owner: Entity,
}

#[derive(Component)]
struct TailJoint {
    owner: Entity,
    i: usize,
}

/// A thrown trident: flying, or stuck where it landed.
#[derive(Component)]
struct Thrown {
    f: Flight,
    stuck: Option<f32>,
    /// Held still for screenshots.
    held: bool,
}

/// Held still for screenshots (`BLOCKGAME_MERMAID`).
#[derive(Resource)]
struct Posed;

fn rgb(c: (f32, f32, f32)) -> Color {
    Color::srgb(c.0, c.1, c.2)
}

fn setup(mut commands: Commands, book: Res<MermaidBook>, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<StandardMaterial>>) {
    let k = &book.kind;
    let glow = |c: (f32, f32, f32), g: f32, rough: f32| StandardMaterial { base_color: rgb(c), emissive: rgb(c).to_linear() * g, perceptual_roughness: rough, ..default() };
    commands.insert_resource(Kit {
        cube: meshes.add(Cuboid::new(1.0, 1.0, 1.0)),
        fin: materials.add(glow(k.fin_color, 0.5, 0.5)),
        hair: materials.add(glow(k.hair_color, 0.2, 0.9)),
        eye: materials.add(StandardMaterial { base_color: rgb(k.eye_color), emissive: rgb(k.eye_color).to_linear() * 4.0, unlit: true, ..default() }),
        shell: materials.add(glow(k.shell_color, 0.3, 0.5)),
        trident: materials.add(StandardMaterial { base_color: rgb(k.trident_color), emissive: rgb(k.trident_color).to_linear() * 0.15, metallic: 0.7, perceptual_roughness: 0.35, ..default() }),
        glint: materials.add(StandardMaterial { base_color: rgb(k.glint_color), emissive: rgb(k.glint_color).to_linear() * 3.0, ..default() }),
    });
}

fn part(c: &mut ChildSpawnerCommands, kit: &Kit, mat: &Handle<StandardMaterial>, at: Vec3, size: Vec3) {
    c.spawn((Mesh3d(kit.cube.clone()), MeshMaterial3d(mat.clone()), Transform::from_translation(at).with_scale(size)));
}

fn part_turned(c: &mut ChildSpawnerCommands, kit: &Kit, mat: &Handle<StandardMaterial>, at: Vec3, size: Vec3, rot: Quat) {
    c.spawn((Mesh3d(kit.cube.clone()), MeshMaterial3d(mat.clone()), Transform::from_translation(at).with_rotation(rot).with_scale(size)));
}

/// A trident's boxes: the grip at `y` 0, pointing up +Y, its points at `TIP + base`.
fn trident_parts(c: &mut ChildSpawnerCommands, kit: &Kit, base: f32) {
    let at = |x: f32, y: f32| Vec3::new(x, y + base, 0.0);
    part(c, kit, &kit.trident, at(0.0, 0.15), Vec3::new(0.05, 1.7, 0.05));
    part(c, kit, &kit.shell, at(0.0, -0.72), Vec3::new(0.08, 0.06, 0.08));
    part(c, kit, &kit.shell, at(0.0, 0.98), Vec3::new(0.09, 0.08, 0.09));
    part(c, kit, &kit.trident, at(0.0, 1.03), Vec3::new(0.34, 0.05, 0.05));
    part(c, kit, &kit.trident, at(0.0, 1.2), Vec3::new(0.05, 0.34, 0.05));
    for x in [-0.15, 0.15] {
        part(c, kit, &kit.trident, at(x, 1.16), Vec3::new(0.045, 0.26, 0.045));
        part(c, kit, &kit.trident, at(x * 0.78, 1.21), Vec3::new(0.05, 0.03, 0.03));
        part(c, kit, &kit.glint, at(x, 1.3), Vec3::new(0.03, 0.04, 0.03));
    }
    part(c, kit, &kit.glint, at(0.0, TIP - 0.02), Vec3::new(0.03, 0.05, 0.03));
}

/// Build one mermaid (its transform is the tail's tip, facing -Z).
fn build(commands: &mut Commands, kit: &Kit, materials: &mut Assets<StandardMaterial>, k: &MermaidKind, m: Mermaid, visit: Option<u32>) -> Entity {
    // Faint glows of their own, so it reads against the plane's dark sky.
    let tail = materials.add(StandardMaterial { base_color: rgb(k.tail_color), emissive: rgb(k.tail_color).to_linear() * 0.35, metallic: 0.3, perceptual_roughness: 0.45, ..default() });
    let skin = materials.add(StandardMaterial { base_color: rgb(k.skin_color), emissive: rgb(k.skin_color).to_linear() * 0.2, perceptual_roughness: 0.8, ..default() });
    let at = m.pos;
    let e = commands
        .spawn((Swimmer { m, visit, tail: tail.clone(), skin: skin.clone(), flash: 0.0, yaw: 0.0, thrown: 9.0 }, Transform::from_translation(at), Visibility::default(), Name::new(k.name.clone())))
        .id();
    commands.entity(e).with_children(|c| {
        // Waist, chest, a belt and top of shells.
        part(c, kit, &skin, Vec3::new(0.0, 1.16, 0.0), Vec3::new(0.32, 0.22, 0.22));
        part(c, kit, &skin, Vec3::new(0.0, 1.37, 0.0), Vec3::new(0.42, 0.3, 0.26));
        part(c, kit, &kit.shell, Vec3::new(0.0, HIP_Y, 0.0), Vec3::new(0.38, 0.06, 0.28));
        for x in [-0.1, 0.1] {
            part(c, kit, &kit.shell, Vec3::new(x, 1.39, -0.135), Vec3::new(0.14, 0.11, 0.03));
        }
        part(c, kit, &skin, Vec3::new(0.0, 1.56, 0.0), Vec3::new(0.12, 0.08, 0.12));
        // Fin frills at the hips.
        for x in [-1.0f32, 1.0] {
            part_turned(c, kit, &kit.fin, Vec3::new(x * 0.2, HIP_Y - 0.08, 0.02), Vec3::new(0.03, 0.2, 0.2), Quat::from_rotation_z(x * 0.5));
        }
        // The head: hair over the top, sides and down the back, fin ears, glowing eyes, a coral crown.
        c.spawn((Head { owner: e }, Transform::from_xyz(0.0, HEAD_Y, 0.0), Visibility::default())).with_children(|hd| {
            part(hd, kit, &skin, Vec3::ZERO, Vec3::splat(0.3));
            for x in [-0.07, 0.07] {
                part(hd, kit, &kit.eye, Vec3::new(x, 0.02, -0.152), Vec3::new(0.07, 0.04, 0.01));
            }
            part(hd, kit, &kit.hair, Vec3::new(0.0, 0.165, 0.01), Vec3::new(0.32, 0.05, 0.32));
            part(hd, kit, &kit.hair, Vec3::new(0.0, 0.1, -0.15), Vec3::new(0.32, 0.08, 0.02));
            part(hd, kit, &kit.hair, Vec3::new(0.0, -0.05, 0.155), Vec3::new(0.32, 0.36, 0.04));
            part(hd, kit, &kit.hair, Vec3::new(0.0, -0.36, 0.17), Vec3::new(0.3, 0.42, 0.05));
            for x in [-1.0f32, 1.0] {
                part(hd, kit, &kit.hair, Vec3::new(x * 0.16, -0.02, 0.03), Vec3::new(0.03, 0.34, 0.26));
                part_turned(hd, kit, &kit.fin, Vec3::new(x * 0.19, 0.03, 0.02), Vec3::new(0.02, 0.14, 0.12), Quat::from_rotation_z(-x * 0.35));
            }
            for (x, h) in [(-0.09, 0.08), (0.0, 0.12), (0.09, 0.08)] {
                part(hd, kit, &kit.shell, Vec3::new(x, 0.19 + h / 2.0, -0.06), Vec3::new(0.035, h, 0.035));
            }
        });
        // Arms: bare, shell bracelets; the right one holds the trident.
        for right in [false, true] {
            let x = if right { SHOULDER_X } else { -SHOULDER_X };
            c.spawn((Arm { owner: e, right }, Transform::from_xyz(x, SHOULDER_Y, 0.0), Visibility::default())).with_children(|a| {
                part(a, kit, &skin, Vec3::new(0.0, -ARM * 0.47, 0.0), Vec3::new(0.11, ARM * 0.94, 0.11));
                part(a, kit, &kit.shell, Vec3::new(0.0, -ARM * 0.8, 0.0), Vec3::new(0.13, 0.05, 0.13));
                part(a, kit, &skin, Vec3::new(0.0, -ARM, 0.0), Vec3::new(0.12, 0.1, 0.12));
                if right {
                    a.spawn((Grip { owner: e }, Transform::from_xyz(0.0, -ARM, 0.0), Visibility::default())).with_children(|g| trident_parts(g, kit, 0.0));
                }
            });
        }
        // The tail: a chain of joints down from the hips, a fin down its back, flukes at the end.
        fn joint(c: &mut ChildSpawnerCommands, kit: &Kit, tail: &Handle<StandardMaterial>, owner: Entity, i: usize, y: f32) {
            let (len, w, d) = TAIL[i];
            c.spawn((TailJoint { owner, i }, Transform::from_xyz(0.0, y, 0.0), Visibility::default())).with_children(|j| {
                part(j, kit, tail, Vec3::new(0.0, -len / 2.0, 0.0), Vec3::new(w, len + 0.02, d));
                // A darker band of scales across the front.
                part(j, kit, &kit.fin, Vec3::new(0.0, -len * 0.75, -d / 2.0 - 0.005), Vec3::new(w * 0.8, 0.03, 0.01));
                if i == 1 || i == 2 {
                    part(j, kit, &kit.fin, Vec3::new(0.0, -len / 2.0, d / 2.0 + 0.05), Vec3::new(0.025, len * 0.8, 0.1));
                }
                if i + 1 < TAIL.len() {
                    joint(j, kit, tail, owner, i + 1, -len);
                } else {
                    for x in [-1.0f32, 1.0] {
                        part_turned(j, kit, &kit.fin, Vec3::new(x * 0.15, -len - 0.08, 0.0), Vec3::new(0.32, 0.2, 0.035), Quat::from_rotation_z(x * 0.6));
                    }
                }
            });
        }
        joint(c, kit, &tail, e, 0, HIP_Y);
        c.spawn((PointLight { color: rgb(k.glint_color), intensity: 2_500.0, range: 5.0, shadow_maps_enabled: false, ..default() }, Transform::from_xyz(0.0, 1.4, -0.5)));
    });
    e
}

#[allow(clippy::too_many_arguments)]
fn spawn(
    mut commands: Commands,
    mut msgs: MessageReader<SpawnMermaid>,
    book: Res<MermaidBook>,
    kit: Option<Res<Kit>>,
    astral: Res<crate::astral::Astral>,
    (world, blocks): (Res<World>, Res<Blocks>),
    cam: Single<&Transform, With<FlyCamera>>,
    mut dice: ResMut<MermaidDice>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut open: MessageWriter<OpenPortal>,
) {
    let Some(kit) = kit else { return };
    let k = &book.kind;
    for s in msgs.read() {
        let to = cam.translation - s.at;
        let yaw = to.x.atan2(to.z) + std::f32::consts::PI;
        let (at, emerging) = crate::portal::arrive(&world, &blocks, s.at, HEIGHT, HALF * 2.0, yaw, &mut open);
        let m = Mermaid::new(k, at, s.boost, dice.0.unit());
        let e = build(&mut commands, &kit, &mut materials, k, m, s.astral.then_some(astral.visits));
        commands.entity(e).insert(emerging);
    }
}

/// The top of the ground under `p` (searching from a little above it down
/// `depth` blocks), if there's room over it for a mermaid.
fn ground_under(world: &World, blocks: &Blocks, p: Vec3, depth: f32) -> Option<f32> {
    let solid = |y: i32| world.block(BlockPos::new(p.x.floor() as i32, y, p.z.floor() as i32)).map(|b| blocks.registry.get(b).solid);
    let top = (p.y + 1.2).floor() as i32;
    let low = (p.y - depth).floor() as i32;
    let y = (low..=top).rev().find(|y| solid(*y) != Some(false))?;
    if solid(y) != Some(true) || (1..=2).any(|d| solid(y + d) != Some(false)) {
        return None;
    }
    Some(y as f32 + 1.0)
}

/// On the astral plane: mermaids come to the places mermaid.ron lists, up out
/// of a portal near you once the calm start is over, one at first.
#[allow(clippy::too_many_arguments)]
fn arrivals(
    astral: Res<crate::astral::Astral>,
    data: Res<crate::astral::Data>,
    book: Res<MermaidBook>,
    player: Res<Player>,
    (world, blocks): (Res<World>, Res<Blocks>),
    swimmers: Query<&Swimmer>,
    mut dice: ResMut<MermaidDice>,
    mut spawn: MessageWriter<SpawnMermaid>,
    mut next: Local<Option<(u32, f32)>>,
) {
    let Some(v) = &astral.visit else {
        *next = None;
        return;
    };
    let s = &book.kind.spawn;
    if !player.ready || !crate::astral::in_astral(player.pos) || !s.areas.contains(&v.chain) {
        return;
    }
    let due = match *next {
        Some((n, at)) if n == astral.visits => at,
        _ => {
            *next = Some((astral.visits, s.first));
            s.first
        }
    };
    // Nothing comes before the calm start of a visit is over (threat 4); times count from then.
    let secs = crate::astral::rules::clock(v.seconds);
    if secs < due {
        return;
    }
    let p = crate::astral::rules::late(secs);
    *next = Some((astral.visits, secs + rules::next_in(s, p.every, crate::astral::rules::late(0.0).every)));
    let live = swimmers.iter().filter(|c| c.visit == Some(astral.visits)).count() as u32;
    if live >= rules::cap(s, secs) {
        return;
    }
    for _ in 0..16 {
        let a = dice.0.unit() * std::f32::consts::TAU;
        let r = dice.0.range(s.near, s.far);
        let probe = player.pos + Vec3::new(a.cos() * r, 4.0, a.sin() * r);
        if let Some(g) = ground_under(&world, &blocks, probe, 14.0) {
            spawn.write(SpawnMermaid { at: Vec3::new(probe.x, g, probe.z), boost: data.0.strength(v.chain) * p.boost, astral: true });
            return;
        }
    }
}

/// `BLOCKGAME_MERMAID=stalk|windup|throw`: one held still ahead of the camera.
#[allow(clippy::too_many_arguments)]
fn pose(
    mut commands: Commands,
    mut done: Local<bool>,
    book: Res<MermaidBook>,
    kit: Option<Res<Kit>>,
    (world, blocks): (Res<World>, Res<Blocks>),
    cam: Single<&Transform, With<FlyCamera>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    if *done {
        return;
    }
    let Some(arg) = std::env::var("BLOCKGAME_MERMAID").ok() else {
        *done = true;
        return;
    };
    let Some(kit) = kit else { return };
    let k = &book.kind;
    let fwd = cam.forward().as_vec3();
    let flat = Vec3::new(fwd.x, 0.0, fwd.z).normalize_or(Vec3::NEG_Z);
    let side = Vec3::new(-flat.z, 0.0, flat.x);
    let probe = cam.translation + flat * 7.0 + side * if arg == "throw" { 2.0 } else { 0.0 };
    let Some(g) = ground_under(&world, &blocks, probe + Vec3::Y * 4.0, 20.0) else { return };
    *done = true;
    let mut m = Mermaid::new(k, Vec3::new(probe.x, g + k.hover, probe.z), 1.0, 0.0);
    m.ground = g;
    m.look = cam.translation;
    m.age = 0.7;
    match arg.as_str() {
        "windup" => {
            m.mode = Mode::Windup;
            m.timer = k.windup * 0.9;
        }
        "throw" => {
            m.mode = Mode::Rearm;
            m.timer = k.rearm * 0.05;
        }
        _ => m.mode = Mode::Stalk,
    }
    let from = m.pos + Vec3::Y * (SHOULDER_Y + 0.5);
    let e = build(&mut commands, &kit, &mut materials, k, m, None);
    if arg == "throw" {
        commands.entity(e).insert(Recent(0.12));
        let to = cam.translation - Vec3::Y * 0.3 + side * 0.6;
        let mut f = Flight::new(&k.trident, from, to, 1.0);
        f.step(&k.trident, 0.15);
        spawn_trident(&mut commands, &kit, f, true);
    }
    commands.insert_resource(Posed);
}

/// Sets how long ago a posed mermaid threw (so the arm is mid follow-through).
#[derive(Component)]
struct Recent(f32);

fn spawn_trident(commands: &mut Commands, kit: &Kit, f: Flight, held: bool) {
    let rot = Quat::from_rotation_arc(Vec3::Y, f.vel.normalize_or(Vec3::Y));
    commands
        .spawn((Transform::from_translation(f.pos).with_rotation(rot), Visibility::default(), Thrown { f, stuck: None, held }))
        .with_children(|c| trident_parts(c, kit, -TIP));
}

/// Point at a mermaid to hit it with a fist or tool (`Strike`).
fn aim(cam: Single<&Transform, With<FlyCamera>>, mode: Res<MoveMode>, swimmers: Query<(Entity, &Swimmer)>, mut aimed: ResMut<Aimed>) {
    let origin = cam.translation;
    let dir = cam.forward().as_vec3();
    let reach = if *mode == MoveMode::Fly { crate::interact::FLY_REACH } else { crate::interact::REACH };
    for (e, s) in &swimmers {
        let p = s.m.pos;
        if let Some(t) = crate::interact::ray_box(origin, dir, p - Vec3::new(HALF, 0.0, HALF), p + Vec3::new(HALF, HEIGHT, HALF))
            && t <= reach
            && t < aimed.dist
        {
            *aimed = Aimed { entity: Some(e), dist: t };
        }
    }
}

/// Blows knock it back and break its throw; enough of them put it down.
#[allow(clippy::too_many_arguments)]
fn take_hits(
    mut commands: Commands,
    mut strikes: MessageReader<Strike>,
    mut swung: MessageReader<Swung>,
    aimed: Res<Aimed>,
    book: Res<MermaidBook>,
    player: Res<Player>,
    mut swimmers: Query<(Entity, &mut Swimmer)>,
    (mut sound, mut bursts, mut impact): (MessageWriter<PlaySound>, MessageWriter<Burst>, MessageWriter<Impact>),
    (mut slain, mut gain): (MessageWriter<crate::combat::FoeSlain>, MessageWriter<crate::progress::GainXp>),
) {
    let k = &book.kind;
    let mut blows: Vec<(Entity, f32)> = strikes.read().filter(|s| swimmers.contains(s.entity)).map(|s| (s.entity, s.damage)).collect();
    for s in swung.read() {
        let mut hit_aimed = false;
        for (e, c) in &swimmers {
            let to = c.m.pos + Vec3::Y * (HEIGHT / 2.0) - s.origin;
            if Vec3::new(to.x, 0.0, to.z).length() <= s.reach + HALF && to.y.abs() <= 2.2 && ahead_of(s.dir, to, s.arc) {
                hit_aimed |= aimed.entity == Some(e);
                blows.push((e, s.damage));
            }
        }
        if !hit_aimed
            && let Some(e) = aimed.entity
            && swimmers.contains(e)
            && aimed.dist <= s.reach
        {
            blows.push((e, s.damage));
        }
    }
    for (e, damage) in blows {
        let Ok((_, mut c)) = swimmers.get_mut(e) else { continue };
        if c.m.health <= 0.0 {
            continue;
        }
        let at = c.m.pos + Vec3::Y * (HEIGHT / 2.0);
        let dead = c.m.hit(k, damage, player.pos);
        c.flash = HURT_FLASH;
        impact.write(Impact { strength: if dead { 1.0 } else { 0.55 } });
        bursts.write(Burst::new(at, BurstKind::Splash, if dead { 24 } else { 8 }));
        if dead {
            bursts.write(Burst::new(at, BurstKind::AstralMote, 20));
            sound.write(PlaySound::new("creature_hurt").at(at).speed(0.7).gain(1.2));
            gain.write(crate::progress::GainXp { xp: k.xp, why: "kill".into() });
            if c.visit.is_some() {
                slain.write(crate::combat::FoeSlain { tag: SLAIN_TAG, at });
            }
            commands.entity(e).despawn();
        } else {
            sound.write(PlaySound::new("creature_hurt").at(at).speed(1.3));
        }
    }
}

/// Swim, keep away, and throw.
#[allow(clippy::too_many_arguments)]
fn think(
    mut commands: Commands,
    time: Res<Time>,
    book: Res<MermaidBook>,
    kit: Option<Res<Kit>>,
    (world, blocks, tide): (Res<World>, Res<Blocks>, Res<crate::astral::sea::Tide>),
    player: Res<Player>,
    mode: Res<MoveMode>,
    astral: Res<crate::astral::Astral>,
    survival: Res<Survival>,
    mut dice: ResMut<MermaidDice>,
    mut swimmers: Query<(Entity, &mut Swimmer), Without<Emerging>>,
    mut sound: MessageWriter<PlaySound>,
    posed: Option<Res<Posed>>,
) {
    let Some(kit) = kit else { return };
    if posed.is_some() {
        return;
    }
    let k = &book.kind;
    let dt = time.delta_secs().min(STEP_MAX);
    let you = (*mode != MoveMode::Fly && survival.dead_for.is_none() && player.ready).then_some((player.pos, player.vel));
    let dice = &mut dice.0;
    for (e, mut c) in &mut swimmers {
        if c.visit.is_some_and(|n| astral.visit.is_none() || astral.visits != n) || (c.visit.is_some() && c.m.pos.distance(player.pos) > LOST_AT) {
            commands.entity(e).despawn();
            continue;
        }
        c.thrown += dt;
        // Over the tide the water's top is the floor to hover over, so they stay out of it.
        let ground = |p: Vec3| {
            ground_under(&world, &blocks, p, k.hover + k.ledge + 1.0).map(|g| match tide.level {
                Some(l) if l > g && tide.water_at(Vec3::new(p.x, g, p.z)) => l,
                _ => g,
            })
        };
        let mut roll = || dice.unit();
        let ev = c.m.step(k, dt, you, ground, &mut roll);
        let at = c.m.pos + Vec3::Y * HEAD_Y;
        match ev {
            Some(Event::Noticed) => {
                sound.write(PlaySound::new("watcher_scream").at(at).speed(1.9).gain(0.35));
            }
            Some(Event::Windup) => {
                sound.write(PlaySound::new("swing").at(at).speed(0.6).gain(0.8));
            }
            Some(Event::Throw(target)) => {
                // From the raised hand, at your chest.
                let turn = Quat::from_rotation_y(c.yaw);
                let hand = c.m.pos + turn * Vec3::new(SHOULDER_X, SHOULDER_Y + ARM * 0.9, 0.1);
                let to = target + Vec3::Y * 1.0;
                let dir = (to - hand).normalize_or(Vec3::NEG_Z);
                spawn_trident(&mut commands, &kit, Flight::new(&k.trident, hand + dir * TIP, to, c.m.boost), false);
                sound.write(PlaySound::new("tensillator_throw").at(at).speed(1.3));
                c.thrown = 0.0;
            }
            None => {}
        }
    }
}

/// Tridents fly, hit you (a raised guard blocks them), and stick where they land a while.
#[allow(clippy::too_many_arguments)]
fn fly(
    mut commands: Commands,
    time: Res<Time>,
    book: Res<MermaidBook>,
    (world, blocks): (Res<World>, Res<Blocks>),
    player: Res<Player>,
    mode: Res<MoveMode>,
    cam: Single<&Transform, (With<FlyCamera>, Without<Thrown>)>,
    (guard, items, mut survival): (Res<Guard>, Res<Items>, ResMut<Survival>),
    mut q: Query<(Entity, &mut Thrown, &mut Transform)>,
    (mut sound, mut bursts, mut hits): (MessageWriter<PlaySound>, MessageWriter<Burst>, MessageWriter<Damage>),
) {
    let k = &book.kind.trident;
    let dt = time.delta_secs().min(STEP_MAX);
    let solid = |p: Vec3| world.block(BlockPos::from_world(p.to_array())).is_some_and(|b| blocks.registry.get(b).solid);
    let body = player.pos + Vec3::Y * (YOU_HEIGHT / 2.0);
    let alive = *mode != MoveMode::Fly && survival.dead_for.is_none();
    for (e, mut th, mut tf) in &mut q {
        if th.held {
            continue;
        }
        if let Some(stuck) = &mut th.stuck {
            *stuck += dt;
            let left = k.stick - *stuck;
            if left <= 0.0 {
                bursts.write(Burst::new(tf.translation, BurstKind::AstralMote, 6));
                commands.entity(e).despawn();
            } else {
                tf.scale = Vec3::splat(left.min(0.5) / 0.5);
            }
            continue;
        }
        if th.f.spent(k) {
            commands.entity(e).despawn();
            continue;
        }
        // Small pieces, so it can't pass through a block or you in one frame.
        let pieces = ((th.f.vel.length() * dt) / 0.25).ceil().max(1.0) as usize;
        let mut landed = false;
        for _ in 0..pieces {
            let next = th.f.step(k, dt / pieces as f32);
            if solid(next) {
                th.stuck = Some(0.0);
                bursts.write(Burst::new(next, BurstKind::Chips, 5));
                sound.write(PlaySound::new("hit").at(next).speed(1.5).gain(0.5));
                landed = true;
                break;
            }
            if th.f.damage <= 0.0 || !alive {
                continue;
            }
            let d = (next - body).abs();
            if d.x > YOU_HALF + 0.1 || d.z > YOU_HALF + 0.1 || d.y > YOU_HEIGHT / 2.0 + 0.1 {
                continue;
            }
            if guard.up && ahead_of(cam.forward().as_vec3(), next - player.pos, guard.arc(&items)) && stamina::block(&mut survival.vitals.health, guard.cost(&items)) {
                sound.write(PlaySound::new("clash").at(next));
                bursts.write(Burst::new(next, BurstKind::Sparks, 10));
            } else {
                hits.write(Damage { amount: th.f.damage, cause: DamageCause::Piercing });
                sound.write(PlaySound::new("hit").at(next));
            }
            // Either way it glances off and falls.
            th.f.damage = 0.0;
            th.f.vel = Vec3::new(-th.f.vel.x, 2.0, -th.f.vel.z) * 0.2;
            break;
        }
        tf.translation = th.f.pos;
        if !landed {
            tf.rotation = Quat::from_rotation_arc(Vec3::Y, th.f.vel.normalize_or(Vec3::Y));
        }
    }
}

/// Turn it to you, beat the tail, move the arms and trident, fade hurt flashes.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn draw(
    mut commands: Commands,
    time: Res<Time>,
    book: Res<MermaidBook>,
    mut swimmers: Query<(Entity, &mut Swimmer, &mut Transform, Option<&Recent>), (Without<Head>, Without<Arm>, Without<Grip>, Without<TailJoint>, Without<Emerging>)>,
    mut heads: Query<(&Head, &mut Transform), (Without<Arm>, Without<Grip>, Without<TailJoint>)>,
    mut arms: Query<(&Arm, &mut Transform), (Without<Grip>, Without<TailJoint>)>,
    mut grips: Query<(&Grip, &mut Transform, &mut Visibility), Without<TailJoint>>,
    mut joints: Query<(&TailJoint, &mut Transform)>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    posed: Option<Res<Posed>>,
) {
    let k = &book.kind;
    let dt = time.delta_secs();
    let ease = |rate: f32| 1.0 - (-rate * dt).exp();
    // Each mermaid's (right arm raise, left arm raise, javelin hold 0..1, trident size, tail phase, tail beat).
    let mut pose = std::collections::HashMap::new();
    for (e, mut c, mut tf, recent) in &mut swimmers {
        if let Some(r) = recent {
            c.thrown = r.0;
            commands.entity(e).remove::<Recent>();
        }
        let m = c.m.clone();
        let to = m.look - m.pos;
        let want = to.x.atan2(to.z) + std::f32::consts::PI;
        let mut d = (want - c.yaw).rem_euclid(std::f32::consts::TAU);
        if d > std::f32::consts::PI {
            d -= std::f32::consts::TAU;
        }
        c.yaw += if posed.is_some() { d } else { d * ease(if m.mode.hunting() { 6.0 } else { 2.5 }) };
        let back = m.draw_back(k).unwrap_or(0.0);
        let follow = (1.0 - c.thrown / FOLLOW).clamp(0.0, 1.0);
        // Leans into its swim, back as it draws, forward as it throws.
        let local = Quat::from_rotation_y(-c.yaw) * m.vel;
        let lean = Quat::from_rotation_x((-local.z * 0.05 + back * 0.25 - follow * 0.3).clamp(-0.4, 0.4)) * Quat::from_rotation_z((local.x * 0.05 + (m.age * 1.1).sin() * 0.04).clamp(-0.25, 0.25));
        tf.translation = m.pos;
        tf.rotation = Quat::from_rotation_y(c.yaw) * lean;
        let (r_up, l_up, javelin) = match m.mode {
            Mode::Windup => (0.3 + 3.1 * (back * 2.5).min(1.0), 1.1 * (back * 2.0).min(1.0), (back * 2.5).min(1.0)),
            Mode::Hurt => (-0.4, -0.4, 0.0),
            _ if follow > 0.0 => (1.4 + 2.0 * follow * follow, 0.6 * follow, 1.0),
            _ => (0.3 + (m.age * 1.3).sin() * 0.05, 0.15 + (m.age * 1.1).sin() * 0.06, 0.0),
        };
        let beat = 0.2 + (m.vel.length() * 0.05).min(0.25);
        let phase = m.age * (3.0 + m.vel.length() * 0.8);
        pose.insert(e, (r_up, l_up, javelin, m.armed(k), phase, beat));
        if c.flash > 0.0 {
            c.flash = (c.flash - dt).max(0.0);
            let f = c.flash / HURT_FLASH;
            let red = Color::srgb(0.9, 0.12, 0.1);
            if let Some(mut mat) = materials.get_mut(&c.tail) {
                mat.base_color = rgb(k.tail_color).mix(&red, f);
            }
            if let Some(mut mat) = materials.get_mut(&c.skin) {
                mat.base_color = rgb(k.skin_color).mix(&red, f);
            }
        }
    }
    for (head, mut tf) in &mut heads {
        let Ok((_, c, btf, _)) = swimmers.get(head.owner) else { continue };
        let from = btf.translation + Vec3::Y * HEAD_Y;
        let to = c.m.look - from;
        let pitch = (to.y / Vec2::new(to.x, to.z).length().max(0.1)).atan().clamp(-0.6, 0.6);
        tf.rotation = Quat::from_rotation_x(pitch);
    }
    let mut arm_rot = std::collections::HashMap::new();
    for (arm, mut tf) in &mut arms {
        let Some(&(r_up, l_up, _, _, _, _)) = pose.get(&arm.owner) else { continue };
        let (up, out) = if arm.right { (r_up, -0.12) } else { (l_up, 0.15) };
        let want = Quat::from_rotation_z(-out) * Quat::from_rotation_x(up);
        tf.rotation = if posed.is_some() { want } else { tf.rotation.slerp(want, ease(14.0)) };
        if arm.right {
            arm_rot.insert(arm.owner, tf.rotation);
        }
    }
    for (grip, mut tf, mut vis) in &mut grips {
        let (Some(&(_, _, javelin, armed, _, _)), Some(rot)) = (pose.get(&grip.owner), arm_rot.get(&grip.owner)) else { continue };
        // Upright at its side; held level and pointing at you to throw.
        let hold = Quat::from_rotation_x(-0.1).slerp(Quat::from_rotation_x(-1.37), javelin);
        tf.rotation = rot.inverse() * hold;
        // A new one forms in its hand after a throw.
        let grow = ((armed - 0.3) / 0.7).clamp(0.0, 1.0);
        *vis = if grow <= 0.0 { Visibility::Hidden } else { Visibility::Inherited };
        tf.scale = Vec3::splat(grow.max(0.01));
    }
    for (j, mut tf) in &mut joints {
        let Some(&(_, _, _, _, phase, beat)) = pose.get(&j.owner) else { continue };
        // Curls back and beats front to back, the wave running down to the flukes.
        let i = j.i as f32;
        let bend = -0.16 - (phase - i * 0.9).sin() * beat * (0.6 + i * 0.3);
        tf.rotation = Quat::from_rotation_x(bend);
    }
}

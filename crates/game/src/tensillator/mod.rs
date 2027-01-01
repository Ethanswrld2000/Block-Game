//! The tensillator (kind in `assets/data/tensillator.ron`, pure rules in
//! `rules`): a walking heap of parts grown together, with pieces (bones, a
//! rusty blade, a plank, a rock, a pipe) sticking out of it. Close by it rips
//! one out and swings it at you; further off it rips one out and throws it.
//! Thrown pieces grow back. Hard blows knock pieces off.
//!
//! On the astral plane it comes in the places listed in tensillator.ron
//! `spawning.areas` (the jungle), rising out of a flat portal, and goes when
//! the visit ends. The dev menu's Creatures tab puts one ahead of you. Not saved.

pub mod rules;

use bevy::prelude::*;
use voxel::BlockPos;

use crate::blocks::Blocks;
use crate::camera::FlyCamera;
use crate::combat::feel::{Impact, SlowMo};
use crate::combat::{Guard, ahead_of, stamina};
use crate::creatures::brain::Rng;
use crate::interact::{Aimed, InteractSet, Strike, Swung};
use crate::items::Items;
use crate::player::{Damage, DamageCause, MoveMode, Player};
use crate::portal::{Emerging, Lie, OpenPortal};
use crate::sound::PlaySound;
use crate::station::particles::{Burst, BurstKind};
use crate::survival::Survival;
use crate::world::World;
use rules::{Event, Kind, Look, Mode, Senses, Slot, Tensillator, v};

/// Seconds a hurt body flashes red.
const HURT_FLASH: f32 = 0.25;
/// Your body's half width and height, for a thrown piece meeting you.
const YOU_HALF: f32 = 0.3;
const YOU_HEIGHT: f32 = 1.8;
/// Astral ones this far from you go.
const LOST_AT: f32 = 160.0;
/// Longest step in one frame.
const STEP_MAX: f32 = 1.0 / 20.0;
/// Ledges it walks up without a hop, and the hop.
const STEP_UP: f32 = 0.5;
const HOP: f32 = 8.0;
/// How long a thrown piece lies where it fell.
const LIE_FOR: f32 = 3.0;
/// Tags its fall on the astral plane (`astral::slain` rolls the loot).
const SLAIN_TAG: u32 = crate::astral::TAG | 0x60;

pub struct TensillatorPlugin;

impl Plugin for TensillatorPlugin {
    fn build(&self, app: &mut App) {
        let kind = rules::load(include_str!("../../../../assets/data/tensillator.ron"))
            .unwrap_or_else(|e| panic!("tensillator.ron: {e}"));
        app.insert_resource(Book { kind })
            .insert_resource(Dice(Rng(0x7E45_111A_7012)))
            .add_message::<SpawnTensillator>()
            .add_systems(crate::menu::GameStartup, setup)
            .add_systems(
                crate::menu::GameUpdate,
                aim.after(crate::creatures::aim)
                    .after(crate::player::PlayerSet)
                    .before(InteractSet),
            )
            .add_systems(
                crate::menu::GameUpdate,
                (spawning, spawn, take_hits, think, fly, draw)
                    .chain()
                    .after(InteractSet),
            )
            .add_systems(
                crate::menu::GameUpdate,
                (crate::lost::cull::<Tens>, crate::lost::cull::<Thrown>),
            );
    }
}

/// Put a tensillator with its feet at `at`.
#[derive(Message, Debug, Clone, Copy)]
pub struct SpawnTensillator {
    pub at: Vec3,
    /// Health and damage scale.
    pub boost: f32,
    /// Part of an astral visit (it goes when the visit ends, and its fall rolls the loot).
    pub astral: bool,
}

#[derive(Resource)]
pub struct Book {
    pub kind: Kind,
}

#[derive(Resource)]
struct Dice(Rng);

#[derive(Resource)]
struct Kit {
    cube: Handle<Mesh>,
    eye: Handle<StandardMaterial>,
    arm: Handle<StandardMaterial>,
    /// One per piece (thrown ones share it).
    pieces: Vec<Handle<StandardMaterial>>,
    dark: Handle<StandardMaterial>,
}

#[derive(Component)]
pub struct Tens {
    pub t: Tensillator,
    visit: Option<u32>,
    /// Its own lump materials (they flash red when hurt) and their colours.
    mats: Vec<(Handle<StandardMaterial>, Color)>,
    flash: f32,
}

#[derive(Component)]
struct PieceOf {
    body: Entity,
    i: usize,
}

#[derive(Component)]
struct LegOf {
    body: Entity,
    i: usize,
}

#[derive(Component)]
struct ArmOf {
    body: Entity,
}

/// A piece in flight (or lying where it fell).
#[derive(Component)]
pub struct Thrown {
    vel: Vec3,
    spin: Vec3,
    damage: f32,
    piece: usize,
    /// Seconds lying still; it hurts only while flying.
    lying: Option<f32>,
}

fn rgb(c: (f32, f32, f32)) -> Color {
    Color::srgb(c.0, c.1, c.2)
}

fn setup(
    mut commands: Commands,
    book: Res<Book>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let k = &book.kind;
    let e = rgb(k.eye_color);
    commands.insert_resource(Kit {
        cube: meshes.add(Cuboid::new(1.0, 1.0, 1.0)),
        eye: materials.add(StandardMaterial {
            base_color: e,
            emissive: e.to_linear() * 3.0,
            unlit: true,
            ..default()
        }),
        arm: materials.add(StandardMaterial {
            base_color: rgb(k.arm_color),
            perceptual_roughness: 0.9,
            ..default()
        }),
        pieces: k
            .pieces
            .iter()
            .map(|p| {
                materials.add(StandardMaterial {
                    base_color: rgb(p.color),
                    perceptual_roughness: if p.look == Look::Blade { 0.5 } else { 0.85 },
                    ..default()
                })
            })
            .collect(),
        dark: materials.add(StandardMaterial {
            base_color: Color::srgb(0.12, 0.09, 0.07),
            perceptual_roughness: 0.9,
            ..default()
        }),
    });
}

/// A piece's boxes along +Y from 0 to its length (the end it's held by at 0).
fn piece_boxes(c: &mut ChildSpawnerCommands, kit: &Kit, k: &Kind, i: usize) {
    let p = &k.pieces[i];
    let (l, w) = (p.length, p.width);
    let mat = kit.pieces[i].clone();
    let mut add = |at: Vec3, size: Vec3, m: &Handle<StandardMaterial>| {
        c.spawn((
            Mesh3d(kit.cube.clone()),
            MeshMaterial3d(m.clone()),
            Transform::from_translation(at).with_scale(size),
        ));
    };
    match p.look {
        Look::Bone => {
            add(Vec3::Y * l * 0.5, Vec3::new(w, l * 0.8, w), &mat);
            for y in [0.08, 0.92] {
                add(
                    Vec3::new(w * 0.3, y * l, 0.0),
                    Vec3::new(w * 1.1, w * 1.2, w * 1.4),
                    &mat,
                );
                add(
                    Vec3::new(-w * 0.3, y * l, 0.0),
                    Vec3::new(w * 1.1, w * 1.2, w * 1.4),
                    &mat,
                );
            }
        }
        Look::Blade => {
            add(
                Vec3::Y * l * 0.12,
                Vec3::new(w * 0.6, l * 0.24, w * 0.6),
                &kit.dark,
            );
            add(
                Vec3::Y * l * 0.25,
                Vec3::new(w * 2.2, w * 0.4, w * 0.6),
                &kit.dark,
            );
            add(
                Vec3::Y * l * 0.62,
                Vec3::new(w * 1.4, l * 0.72, w * 0.18),
                &mat,
            );
            // A jagged chip out of its edge.
            add(
                Vec3::new(w * 0.6, l * 0.7, 0.0),
                Vec3::new(w * 0.5, w * 0.5, w * 0.2),
                &kit.dark,
            );
        }
        Look::Plank => {
            add(Vec3::Y * l * 0.5, Vec3::new(w * 1.6, l, w * 0.5), &mat);
            add(
                Vec3::Y * l * 0.85,
                Vec3::new(w * 0.2, w * 0.2, w * 1.4),
                &kit.dark,
            );
        }
        Look::Rock => {
            add(Vec3::Y * l * 0.5, Vec3::new(w, l, w * 0.9), &mat);
            add(
                Vec3::new(w * 0.2, l * 0.75, w * 0.2),
                Vec3::new(w * 0.6, l * 0.5, w * 0.6),
                &mat,
            );
        }
        Look::Pipe => {
            add(Vec3::Y * l * 0.45, Vec3::new(w, l * 0.9, w), &mat);
            add(
                Vec3::new(0.0, l * 0.92, w * 0.6),
                Vec3::new(w * 1.2, w * 1.2, w * 2.2),
                &mat,
            );
        }
    }
}

fn piece_rot(dir: Vec3) -> Quat {
    Quat::from_rotation_arc(Vec3::Y, dir.normalize_or(Vec3::Y))
}

/// Build one at its feet `t.pos`.
fn build(
    commands: &mut Commands,
    kit: &Kit,
    materials: &mut Assets<StandardMaterial>,
    k: &Kind,
    t: Tensillator,
    visit: Option<u32>,
) -> Entity {
    let at = t.pos;
    let yaw = t.turn();
    let mut mats = Vec::new();
    let e = commands
        .spawn((
            Transform::from_translation(at).with_rotation(yaw),
            Visibility::default(),
            Name::new(k.name.clone()),
        ))
        .id();
    commands.entity(e).with_children(|c| {
        for lump in &k.body {
            let col = rgb(lump.color);
            let m = materials.add(StandardMaterial {
                base_color: col,
                perceptual_roughness: 0.9,
                ..default()
            });
            mats.push((m.clone(), col));
            let tilt = Quat::from_euler(
                EulerRot::XYZ,
                lump.tilt.0.to_radians(),
                lump.tilt.1.to_radians(),
                lump.tilt.2.to_radians(),
            );
            c.spawn((
                Mesh3d(kit.cube.clone()),
                MeshMaterial3d(m),
                Transform::from_translation(v(lump.at))
                    .with_rotation(tilt)
                    .with_scale(v(lump.size)),
            ));
        }
        // One sunk glowing eye on the front, and a dark hollow round it.
        c.spawn((
            Mesh3d(kit.cube.clone()),
            MeshMaterial3d(kit.dark.clone()),
            Transform::from_xyz(-0.1, 1.8, -0.56).with_scale(Vec3::new(0.42, 0.3, 0.06)),
        ));
        c.spawn((
            Mesh3d(kit.cube.clone()),
            MeshMaterial3d(kit.eye.clone()),
            Transform::from_xyz(-0.1, 1.8, -0.6).with_scale(Vec3::new(0.2, 0.14, 0.04)),
        ));
        for (i, leg) in k.legs.iter().enumerate() {
            let m = materials.add(StandardMaterial {
                base_color: rgb(leg.color),
                perceptual_roughness: 0.9,
                ..default()
            });
            c.spawn((
                LegOf { body: e, i },
                Transform::from_translation(v(leg.hip)),
                Visibility::default(),
            ))
            .with_children(|l| {
                l.spawn((
                    Mesh3d(kit.cube.clone()),
                    MeshMaterial3d(m.clone()),
                    Transform::from_xyz(0.0, -leg.length / 2.0, 0.0)
                        .with_scale(Vec3::new(leg.width, leg.length, leg.width)),
                ));
                // A splayed foot.
                l.spawn((
                    Mesh3d(kit.cube.clone()),
                    MeshMaterial3d(m),
                    Transform::from_xyz(0.0, -leg.length + 0.05, -0.08).with_scale(Vec3::new(
                        leg.width * 1.4,
                        0.1,
                        leg.width * 1.8,
                    )),
                ));
            });
        }
        c.spawn((
            ArmOf { body: e },
            Mesh3d(kit.cube.clone()),
            MeshMaterial3d(kit.arm.clone()),
            Transform::from_translation(v(k.shoulder)),
        ));
        for i in 0..k.pieces.len() {
            c.spawn((
                PieceOf { body: e, i },
                Transform::default(),
                Visibility::default(),
            ))
            .with_children(|p| piece_boxes(p, kit, k, i));
        }
    });
    commands.entity(e).insert(Tens {
        t,
        visit,
        mats,
        flash: 0.0,
    });
    e
}

#[allow(clippy::too_many_arguments)]
fn spawn(
    mut commands: Commands,
    mut msgs: MessageReader<SpawnTensillator>,
    book: Res<Book>,
    kit: Option<Res<Kit>>,
    astral: Res<crate::astral::Astral>,
    (world, blocks): (Res<World>, Res<Blocks>),
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut open: MessageWriter<OpenPortal>,
) {
    let Some(kit) = kit else { return };
    let k = &book.kind;
    for m in msgs.read() {
        let m = &SpawnTensillator { at: crate::collide::fit_in(&world, &blocks, m.at, k.half, k.height), ..*m };
        let t = Tensillator::new(k, m.at, m.boost);
        let e = build(
            &mut commands,
            &kit,
            &mut materials,
            k,
            t,
            m.astral.then_some(astral.visits),
        );
        if crate::astral::in_astral(m.at) {
            open.write(OpenPortal {
                centre: m.at + Vec3::Y * 0.05,
                lie: Lie::Flat,
                size: Vec2::splat(k.half * 4.0),
                hold: crate::portal::rules::spawn_hold(),
            });
            commands
                .entity(e)
                .insert(Emerging::new(m.at, k.height * 1.05));
        } else {
            commands.entity(e).insert(Emerging::there(m.at));
        }
    }
}

/// The feet spot on ground near `p` (searching down from a little above), if there's room to stand.
pub fn ground_near(world: &World, blocks: &Blocks, p: Vec3, height: f32) -> Option<Vec3> {
    let solid = |x: i32, y: i32, z: i32| {
        world
            .block(BlockPos::new(x, y, z))
            .is_some_and(|b| blocks.registry.get(b).solid)
    };
    let (x, z) = (p.x.floor() as i32, p.z.floor() as i32);
    let top = p.y.floor() as i32 + 8;
    let room = height.ceil() as i32;
    (0..24)
        .map(|d| top - d)
        .find(|y| solid(x, *y - 1, z) && (0..room).all(|h| !solid(x, y + h, z)))
        .map(|y| Vec3::new(x as f32 + 0.5, y as f32, z as f32 + 0.5))
}

/// On the astral plane, in its places: one now and then on ground round you.
#[allow(clippy::too_many_arguments)]
fn spawning(
    astral: Res<crate::astral::Astral>,
    data: Res<crate::astral::Data>,
    book: Res<Book>,
    player: Res<Player>,
    (world, blocks): (Res<World>, Res<Blocks>),
    up: Query<&Tens>,
    mut dice: ResMut<Dice>,
    mut spawn: MessageWriter<SpawnTensillator>,
    mut next: Local<Option<(u32, f32)>>,
) {
    let Some(visit) = &astral.visit else {
        *next = None;
        return;
    };
    let s = &book.kind.spawning;
    if !rules::comes(s, visit.chain) || !player.ready || !crate::astral::in_astral(player.pos) {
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
    let secs = crate::astral::rules::clock(visit.seconds);
    if secs < due {
        return;
    }
    *next = Some((astral.visits, secs + s.every));
    if up.iter().filter(|t| t.visit == Some(astral.visits)).count() as u32 >= s.most {
        return;
    }
    let p = crate::astral::rules::pressure(visit.seconds);
    for _ in 0..16 {
        let a = dice.0.unit() * std::f32::consts::TAU;
        let r = dice.0.range(s.near, s.far);
        let try_at = player.pos + Vec3::new(a.cos() * r, 0.0, a.sin() * r);
        if let Some(at) = ground_near(&world, &blocks, try_at, book.kind.height) {
            spawn.write(SpawnTensillator {
                at,
                boost: data.0.strength(visit.chain) * p.boost,
                astral: true,
            });
            return;
        }
    }
}

fn body_box(k: &Kind, t: &Tensillator) -> (Vec3, Vec3) {
    (
        t.pos - Vec3::new(k.half, 0.0, k.half),
        t.pos + Vec3::new(k.half, k.height, k.half),
    )
}

/// Point at it to hit it with a fist or tool (`Strike`).
fn aim(
    book: Res<Book>,
    cam: Single<&Transform, With<FlyCamera>>,
    mode: Res<MoveMode>,
    q: Query<(Entity, &Tens)>,
    mut aimed: ResMut<Aimed>,
) {
    let origin = cam.translation;
    let dir = cam.forward().as_vec3();
    let reach = if *mode == MoveMode::Fly {
        crate::interact::FLY_REACH
    } else {
        crate::interact::REACH
    };
    for (e, t) in &q {
        let (lo, hi) = body_box(&book.kind, &t.t);
        if let Some(d) = crate::interact::ray_box(origin, dir, lo, hi)
            && d <= reach
            && d < aimed.dist
        {
            *aimed = Aimed {
                entity: Some(e),
                dist: d,
            };
        }
    }
}

/// Send a piece flying from `from` at `vel` (harmless when `damage` is 0).
#[allow(clippy::too_many_arguments)]
fn launch(
    commands: &mut Commands,
    kit: &Kit,
    k: &Kind,
    piece: usize,
    from: Vec3,
    vel: Vec3,
    spin: Vec3,
    damage: f32,
) {
    commands
        .spawn((
            Thrown {
                vel,
                spin,
                damage,
                piece,
                lying: None,
            },
            Transform::from_translation(from).with_rotation(piece_rot(v(k.pieces[piece].dir))),
            Visibility::default(),
        ))
        .with_children(|c| piece_boxes(c, kit, k, piece));
}

/// Blows make it reel; hard ones knock pieces off; enough put it down.
#[allow(clippy::too_many_arguments)]
fn take_hits(
    mut commands: Commands,
    mut strikes: MessageReader<Strike>,
    mut swung: MessageReader<Swung>,
    aimed: Res<Aimed>,
    book: Res<Book>,
    kit: Option<Res<Kit>>,
    player: Res<Player>,
    mut q: Query<(Entity, &mut Tens)>,
    mut dice: ResMut<Dice>,
    (mut sound, mut bursts, mut impact): (
        MessageWriter<PlaySound>,
        MessageWriter<Burst>,
        MessageWriter<Impact>,
    ),
    (mut slain, mut gain): (
        MessageWriter<crate::combat::FoeSlain>,
        MessageWriter<crate::progress::GainXp>,
    ),
) {
    let Some(kit) = kit else { return };
    let k = &book.kind;
    let mut blows: Vec<(Entity, f32)> = strikes
        .read()
        .filter(|s| q.contains(s.entity))
        .map(|s| (s.entity, s.damage))
        .collect();
    for s in swung.read() {
        let mut hit_aimed = false;
        for (e, t) in &q {
            let to = t.t.pos + Vec3::Y * k.height * 0.5 - s.origin;
            if Vec3::new(to.x, 0.0, to.z).length() <= s.reach + k.half
                && to.y.abs() <= 2.2 + k.height * 0.5
                && ahead_of(s.dir, to, s.arc)
            {
                hit_aimed |= aimed.entity == Some(e);
                blows.push((e, s.damage));
            }
        }
        if !hit_aimed
            && let Some(e) = aimed.entity
            && q.contains(e)
            && aimed.dist <= s.reach
        {
            blows.push((e, s.damage));
        }
    }
    for (e, damage) in blows {
        let Ok((_, mut t)) = q.get_mut(e) else {
            continue;
        };
        if t.t.health <= 0.0 {
            continue;
        }
        let roll = dice.0.unit();
        let (dead, shed) = t.t.hit(k, damage, player.pos, roll);
        t.flash = HURT_FLASH;
        let mid = t.t.pos + Vec3::Y * k.height * 0.55;
        impact.write(Impact {
            strength: if dead { 1.0 } else { 0.55 },
        });
        bursts.write(Burst::new(
            mid,
            BurstKind::Chips,
            if dead { 30 } else { 10 },
        ));
        let turn = t.t.turn();
        // A piece knocked off flies away from the blow.
        let fling = |i: usize, t: &Tensillator, dice: &mut Rng| {
            let at = t.pos + turn * v(k.pieces[i].at);
            let out = turn * v(k.pieces[i].dir).normalize_or(Vec3::Y);
            (
                at,
                out * dice.range(3.0, 6.0) + Vec3::Y * 4.0,
                Vec3::new(
                    dice.range(-8.0, 8.0),
                    dice.range(-8.0, 8.0),
                    dice.range(-8.0, 8.0),
                ),
            )
        };
        if let Some(i) = shed {
            let (at, vel, spin) = fling(i, &t.t, &mut dice.0);
            launch(&mut commands, &kit, k, i, at, vel, spin, 0.0);
            sound.write(PlaySound::new("tensillator_rip").at(at).speed(1.2));
        }
        if dead {
            // It comes apart: every piece it still has flies off.
            for i in 0..k.pieces.len() {
                if t.t.slots[i] != Slot::Stuck && t.t.held != Some(i) {
                    continue;
                }
                let (at, vel, spin) = fling(i, &t.t, &mut dice.0);
                launch(&mut commands, &kit, k, i, at, vel, spin, 0.0);
            }
            sound.write(
                PlaySound::new("tensillator_hurt")
                    .at(mid)
                    .speed(0.6)
                    .gain(1.4),
            );
            gain.write(crate::progress::GainXp {
                xp: k.xp,
                why: "kill".into(),
            });
            if t.visit.is_some() {
                slain.write(crate::combat::FoeSlain {
                    tag: SLAIN_TAG,
                    at: mid,
                });
            }
            commands.entity(e).despawn();
        } else {
            sound.write(PlaySound::new("tensillator_hurt").at(mid));
        }
    }
}

/// Run its rules, walk it against the blocks, and land its swings and throws.
#[allow(clippy::too_many_arguments)]
fn think(
    mut commands: Commands,
    time: Res<Time>,
    book: Res<Book>,
    kit: Option<Res<Kit>>,
    (world, blocks): (Res<World>, Res<Blocks>),
    player: Res<Player>,
    mode: Res<MoveMode>,
    astral: Res<crate::astral::Astral>,
    cam: Single<&Transform, With<FlyCamera>>,
    (mut guard, items, mut survival): (ResMut<Guard>, Res<Items>, ResMut<Survival>),
    mut dice: ResMut<Dice>,
    mut q: Query<(Entity, &mut Tens), Without<Emerging>>,
    (mut sound, mut bursts, mut hits, mut slow): (
        MessageWriter<PlaySound>,
        MessageWriter<Burst>,
        MessageWriter<Damage>,
        MessageWriter<SlowMo>,
    ),
) {
    let Some(kit) = kit else { return };
    let k = &book.kind;
    let dt = time.delta_secs().min(STEP_MAX);
    let alive = *mode != MoveMode::Fly && survival.dead_for.is_none();
    let senses = Senses {
        you: alive.then_some(player.pos),
    };
    let ahead = cam.forward().as_vec3();
    let cells = crate::collide::world_boxes(&world, &blocks);
    for (e, mut tens) in &mut q {
        if tens
            .visit
            .is_some_and(|n| astral.visit.is_none() || astral.visits != n)
            || (tens.visit.is_some() && tens.t.pos.distance(player.pos) > LOST_AT)
        {
            commands.entity(e).despawn();
            continue;
        }
        let t = &mut tens.t;
        let mut roll = || dice.0.unit();
        let events = t.step(k, dt, &senses, &mut roll);
        for ev in events {
            match ev {
                Event::Noticed => {
                    sound.write(
                        PlaySound::new("tensillator_hurt")
                            .at(t.chest(k))
                            .speed(0.5)
                            .gain(0.8),
                    );
                }
                Event::Ripped(i) => {
                    let at = t.pos + t.turn() * v(k.pieces[i].at);
                    sound.write(PlaySound::new("tensillator_rip").at(at));
                    bursts.write(Burst::new(at, BurstKind::Chips, 8));
                }
                Event::Reattached(i) | Event::Regrown(i) => {
                    let at = t.pos + t.turn() * v(k.pieces[i].at);
                    sound.write(
                        PlaySound::new("tensillator_rip")
                            .at(at)
                            .speed(0.7)
                            .gain(0.6),
                    );
                }
                Event::Throw { piece, from, vel } => {
                    sound.write(PlaySound::new("tensillator_throw").at(from));
                    let spin = Vec3::new(dice.0.range(6.0, 12.0), dice.0.range(-3.0, 3.0), 0.0);
                    launch(
                        &mut commands,
                        &kit,
                        k,
                        piece,
                        from,
                        vel,
                        spin,
                        k.throw_damage * t.boost,
                    );
                }
                Event::Swing { piece, damage } => {
                    let Some(you) = senses.you else { continue };
                    let to = you - t.pos;
                    let facing = t.turn() * Vec3::NEG_Z;
                    sound.write(
                        PlaySound::new("tensillator_throw")
                            .at(t.chest(k))
                            .speed(0.7)
                            .gain(0.6),
                    );
                    if Vec3::new(to.x, 0.0, to.z).length() > k.reach + 0.8
                        || to.y.abs() > 2.5
                        || !ahead_of(facing, to, 70.0)
                    {
                        continue;
                    }
                    let at = t.chest(k);
                    let parried = guard.up && guard.held < crate::combat::ai::PARRY_WINDOW;
                    if guard.up
                        && ahead_of(ahead, at - player.pos, guard.arc(&items))
                        && (parried
                            || stamina::block(&mut survival.vitals.health, guard.cost(&items)))
                    {
                        sound.write(PlaySound::new("clash").at(at).speed(if parried {
                            1.2
                        } else {
                            0.9
                        }));
                        bursts.write(Burst::new(
                            at,
                            BurstKind::Sparks,
                            if parried { 20 } else { 10 },
                        ));
                        if parried {
                            slow.write(SlowMo);
                            guard.since_parry = 0.0;
                            t.hit(k, 0.0, player.pos, 0.0);
                        }
                    } else {
                        let cause = if piece.is_some_and(|i| k.pieces[i].look == Look::Blade) {
                            DamageCause::Piercing
                        } else {
                            DamageCause::Blunt
                        };
                        hits.write(Damage {
                            amount: damage,
                            cause,
                        });
                        sound.write(PlaySound::new("hit").at(at).speed(0.8));
                    }
                }
            }
        }
        // Walk: steer to the wanted pace on the ground, carried by knockback in the air.
        let blend = if t.on_ground {
            (10.0 * dt).min(1.0)
        } else {
            (1.5 * dt).min(1.0)
        };
        t.vel.x += (t.want.x - t.vel.x) * blend;
        t.vel.z += (t.want.z - t.vel.z) * blend;
        t.vel.y = (t.vel.y - k.gravity * dt).max(-40.0);
        let mut pos = t.pos;
        let mut bumped = false;
        for axis in [0usize, 2] {
            if crate::collide::slide(&cells, &mut pos, k.half, k.height, axis, t.vel[axis] * dt) {
                let mut ahead = pos;
                ahead[axis] += t.vel[axis] * dt;
                match crate::collide::step_up(&cells, ahead, k.half, k.height, STEP_UP)
                    .filter(|_| t.on_ground)
                {
                    Some(y) => pos = Vec3::new(ahead.x, y, ahead.z),
                    None => {
                        bumped = true;
                        t.vel[axis] = 0.0;
                    }
                }
            }
        }
        t.on_ground = false;
        if crate::collide::slide(&cells, &mut pos, k.half, k.height, 1, t.vel.y * dt) {
            if t.vel.y < 0.0 {
                t.on_ground = true;
            }
            t.vel.y = 0.0;
        }
        if bumped && t.on_ground && t.want.length_squared() > 0.01 {
            t.vel.y = HOP;
        }
        t.stride += Vec3::new(pos.x - t.pos.x, 0.0, pos.z - t.pos.z).length();
        t.pos = pos;
    }
}

/// Thrown pieces fly, spin, hit you (a raised guard blocks them), and lie a while where they fall.
#[allow(clippy::too_many_arguments)]
fn fly(
    mut commands: Commands,
    time: Res<Time>,
    book: Res<Book>,
    (world, blocks): (Res<World>, Res<Blocks>),
    player: Res<Player>,
    mode: Res<MoveMode>,
    cam: Single<&Transform, (With<FlyCamera>, Without<Thrown>)>,
    (guard, items, mut survival): (Res<Guard>, Res<Items>, ResMut<Survival>),
    mut q: Query<(Entity, &mut Thrown, &mut Transform)>,
    (mut sound, mut bursts, mut hits): (
        MessageWriter<PlaySound>,
        MessageWriter<Burst>,
        MessageWriter<Damage>,
    ),
) {
    let k = &book.kind;
    let dt = time.delta_secs().min(STEP_MAX);
    let solid = |p: Vec3| {
        world
            .block(BlockPos::from_world(p.to_array()))
            .is_some_and(|b| blocks.registry.get(b).solid)
    };
    let body = player.pos + Vec3::Y * (YOU_HEIGHT / 2.0);
    let alive = *mode != MoveMode::Fly && survival.dead_for.is_none();
    for (e, mut th, mut tf) in &mut q {
        if let Some(lie) = &mut th.lying {
            *lie += dt;
            if *lie > LIE_FOR {
                bursts.write(Burst::new(tf.translation, BurstKind::Chips, 6));
                commands.entity(e).despawn();
            }
            continue;
        }
        let mut vel = th.vel;
        let next = rules::fly(tf.translation, &mut vel, k.gravity, dt);
        th.vel = vel;
        let spin = th.spin * dt;
        tf.rotation =
            (Quat::from_euler(EulerRot::XYZ, spin.x, spin.y, spin.z) * tf.rotation).normalize();
        if solid(next) {
            th.lying = Some(0.0);
            bursts.write(Burst::new(next, BurstKind::Chips, 5));
            sound.write(PlaySound::new("hit").at(next).speed(1.3).gain(0.5));
            continue;
        }
        tf.translation = next;
        if th.damage <= 0.0 || !alive {
            continue;
        }
        let d = (next - body).abs();
        let r = k.pieces[th.piece].width;
        if d.x > r + YOU_HALF || d.z > r + YOU_HALF || d.y > r + YOU_HEIGHT / 2.0 {
            continue;
        }
        if guard.up
            && ahead_of(
                cam.forward().as_vec3(),
                next - player.pos,
                guard.arc(&items),
            )
            && stamina::block(&mut survival.vitals.health, guard.cost(&items))
        {
            sound.write(PlaySound::new("clash").at(next));
            bursts.write(Burst::new(next, BurstKind::Sparks, 10));
        } else {
            let cause = if k.pieces[th.piece].look == Look::Blade {
                DamageCause::Piercing
            } else {
                DamageCause::Blunt
            };
            hits.write(Damage {
                amount: th.damage,
                cause,
            });
            sound.write(PlaySound::new("hit").at(next));
        }
        // Either way it drops off you.
        th.damage = 0.0;
        th.vel = Vec3::new(-th.vel.x, 2.0, -th.vel.z) * 0.2;
    }
}

/// Pose the body, legs, arm and pieces, and fade hurt flashes.
#[allow(clippy::type_complexity)]
fn draw(
    time: Res<Time>,
    book: Res<Book>,
    mut bodies: Query<
        (&mut Tens, &mut Transform, Has<Emerging>),
        (Without<PieceOf>, Without<LegOf>, Without<ArmOf>),
    >,
    mut pieces: Query<
        (&PieceOf, &mut Transform, &mut Visibility),
        (Without<LegOf>, Without<ArmOf>),
    >,
    mut legs: Query<(&LegOf, &mut Transform), (Without<PieceOf>, Without<ArmOf>)>,
    mut arms: Query<(&ArmOf, &mut Transform), (Without<PieceOf>, Without<LegOf>)>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let k = &book.kind;
    let dt = time.delta_secs();
    for (mut tens, mut tf, emerging) in &mut bodies {
        if !emerging {
            // It lurches as it walks and shudders as it rips.
            let lurch = (tens.t.stride * 2.4).sin() * 0.06;
            let shudder = if tens.t.mode == Mode::Rip {
                (tens.t.age * 50.0).sin() * 0.03
            } else {
                0.0
            };
            tf.translation = tens.t.pos;
            tf.rotation = tens.t.turn()
                * Quat::from_rotation_z(lurch + shudder)
                * Quat::from_rotation_x(if tens.t.mode == Mode::Stagger {
                    0.25
                } else {
                    0.0
                });
        }
        if tens.flash > 0.0 {
            tens.flash = (tens.flash - dt).max(0.0);
            let f = tens.flash / HURT_FLASH;
            for (m, c) in &tens.mats {
                if let Some(mut m) = materials.get_mut(m) {
                    m.base_color = c.mix(&Color::srgb(0.9, 0.12, 0.1), f);
                }
            }
        }
    }
    for (leg, mut tf) in &mut legs {
        let Ok((tens, _, _)) = bodies.get(leg.body) else {
            continue;
        };
        // Diagonal pairs swing together; each leg a little off its partner, being mismatched.
        let phase = if leg.i % 3 == 0 {
            0.0
        } else {
            std::f32::consts::PI
        } + leg.i as f32 * 0.3;
        let swing = (tens.t.stride * 2.4 + phase).sin() * 0.55;
        tf.translation = v(k.legs[leg.i].hip);
        tf.rotation = Quat::from_rotation_x(swing);
    }
    for (arm, mut tf) in &mut arms {
        let Ok((tens, _, _)) = bodies.get(arm.body) else {
            continue;
        };
        let (hand, _) = tens.t.hand(k);
        let sh = v(k.shoulder);
        let d = hand - sh;
        tf.translation = sh + d / 2.0;
        tf.rotation = piece_rot(d);
        tf.scale = Vec3::new(k.arm_width, d.length().max(0.2), k.arm_width);
    }
    for (p, mut tf, mut vis) in &mut pieces {
        let Ok((tens, _, _)) = bodies.get(p.body) else {
            continue;
        };
        let def = &k.pieces[p.i];
        match tens.t.slots[p.i] {
            Slot::Gone(_) => *vis = Visibility::Hidden,
            Slot::Stuck => {
                *vis = Visibility::Inherited;
                let dir = v(def.dir).normalize_or(Vec3::Y);
                tf.translation = v(def.at) - dir * def.length * 0.3;
                tf.rotation = piece_rot(dir);
            }
            Slot::Held => {
                *vis = Visibility::Inherited;
                let (hand, dir) = tens.t.hand(k);
                tf.translation = hand - dir * def.length * 0.1;
                tf.rotation = piece_rot(dir);
            }
        }
    }
}

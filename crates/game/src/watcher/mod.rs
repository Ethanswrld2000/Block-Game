//! The watcher angel (kind in `assets/data/watcher.ron`, pure rules in
//! `rules`): one big eye with feathered wings and a halo that floats through
//! the air. It wanders, circles you watching your guard, screams and lunges
//! hard if your guard stays down, lunges plainly if it doesn't, and is thrown
//! away tumbling when hit, drifts dazed, finds you again and comes back.
//!
//! On the astral plane flocks of 1-3 come in from the open sky round you, at
//! about your height, more and more often the longer you stay (`flocks`,
//! following `astral::rules::pressure`). They go when the visit ends.
//! Ctrl+Shift+Y (Cmd on a Mac) or the dev menu's Creatures tab puts a flock
//! ahead of you. Not saved.
//!
//! Screenshots: `BLOCKGAME_WATCHER=3[:circle|scream|lunge|hurt|dazed]` puts that
//! many 6 blocks ahead of the camera, held still in that state.

pub mod rules;

use bevy::prelude::*;
use voxel::BlockPos;

use crate::portal::{Emerging, Lie, OpenPortal};
use crate::blocks::Blocks;
use crate::camera::FlyCamera;
use crate::combat::feel::{Impact, SlowMo};
use crate::combat::{Guard, ahead_of, stamina};
use crate::creatures::brain::Rng;
use crate::interact::{Aimed, InteractSet, Strike, Swung};
use crate::items::Items;
use crate::player::{Damage, DamageCause, MoveMode, Player};
use crate::sound::PlaySound;
use crate::station::particles::{Burst, BurstKind};
use crate::survival::Survival;
use crate::world::World;
use rules::{Event, Mode, Senses, Watcher, WatcherKind};

/// Seconds a hurt eye flashes red.
const HURT_FLASH: f32 = 0.25;
/// Your body's half width and height, for a lunge meeting you.
const YOU_HALF: f32 = 0.3;
const YOU_HEIGHT: f32 = 1.8;
/// Eyes keep this far apart (blocks).
const ROOM: f32 = 2.2;
/// Astral eyes this far from you go.
const LOST_AT: f32 = 160.0;
/// Longest step in one frame.
const STEP_MAX: f32 = 1.0 / 20.0;
/// Tags its fall on the astral plane (`astral::slain` rolls the loot).
const SLAIN_TAG: u32 = crate::astral::TAG | 0x40;

pub struct WatcherPlugin;

impl Plugin for WatcherPlugin {
    fn build(&self, app: &mut App) {
        let kind = rules::load(include_str!("../../../../assets/data/watcher.ron")).unwrap_or_else(|e| panic!("watcher.ron: {e}"));
        app.insert_resource(WatcherBook { kind })
            .insert_resource(WatcherDice(Rng(0x005E_EA11_0E7E)))
            .add_message::<SpawnWatchers>()
            .add_systems(crate::menu::GameStartup, setup)
            .add_systems(crate::menu::GameUpdate, aim.after(crate::creatures::aim).after(crate::player::PlayerSet).before(InteractSet))
            .add_systems(crate::menu::GameUpdate, (spawn_key, pose, flocks, spawn, take_hits, think, draw).chain().after(InteractSet));
    }
}

/// Put `count` watchers round `at` (a point in the air).
#[derive(Message, Debug, Clone, Copy)]
pub struct SpawnWatchers {
    pub at: Vec3,
    pub count: u32,
    /// Health and damage scale.
    pub boost: f32,
    /// Part of an astral visit (they go when it ends, and their fall rolls its loot).
    pub astral: bool,
}

#[derive(Resource)]
pub struct WatcherBook {
    pub kind: WatcherKind,
}

#[derive(Resource)]
struct WatcherDice(Rng);

/// Meshes and the materials every eye shares.
#[derive(Resource)]
struct Kit {
    cube: Handle<Mesh>,
    vein: Handle<StandardMaterial>,
    iris: Handle<StandardMaterial>,
    pupil: Handle<StandardMaterial>,
    lid: Handle<StandardMaterial>,
    wing: Handle<StandardMaterial>,
    halo: Handle<StandardMaterial>,
}

/// One watcher: its rules state and how it's drawn.
#[derive(Component)]
pub struct Eye {
    pub w: Watcher,
    /// The visit it belongs to (`Astral::visits`), if it came with one.
    visit: Option<u32>,
    mat: Handle<StandardMaterial>,
    base: Color,
    flash: f32,
    /// How open the lids are (0..1, eased) and seconds to the next blink.
    open: f32,
    blink: f32,
    /// Its turn, eased towards what it looks at.
    rot: Quat,
    /// The tumble of a thrown eye.
    tumble: Quat,
}

#[derive(Component)]
struct Iris {
    eye: Entity,
}

#[derive(Component)]
struct Lid {
    eye: Entity,
    upper: bool,
}

#[derive(Component)]
struct Wing {
    eye: Entity,
    side: f32,
}

#[derive(Component)]
struct Halo {
    eye: Entity,
}

/// The eyes are held still for screenshots (`BLOCKGAME_WATCHER`).
#[derive(Resource)]
struct Posed;

fn rgb(c: (f32, f32, f32)) -> Color {
    Color::srgb(c.0, c.1, c.2)
}

fn setup(mut commands: Commands, book: Res<WatcherBook>, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<StandardMaterial>>) {
    let k = &book.kind;
    let mat = |c: Color, rough: f32| StandardMaterial { base_color: c, perceptual_roughness: rough, ..default() };
    let lid = {
        let e = rgb(k.eye_color).to_srgba();
        Color::srgb(e.red * 0.78, e.green * 0.72, e.blue * 0.74)
    };
    let h = rgb(k.halo_color).to_linear();
    commands.insert_resource(Kit {
        cube: meshes.add(Cuboid::new(1.0, 1.0, 1.0)),
        vein: materials.add(mat(rgb(k.vein_color), 0.7)),
        iris: materials.add(StandardMaterial { base_color: rgb(k.iris_color), emissive: rgb(k.iris_color).to_linear() * 0.6, perceptual_roughness: 0.3, ..default() }),
        pupil: materials.add(mat(Color::srgb(0.03, 0.02, 0.05), 0.2)),
        lid: materials.add(mat(lid, 0.8)),
        wing: materials.add(StandardMaterial { base_color: rgb(k.wing_color), emissive: rgb(k.wing_color).to_linear() * 0.3, perceptual_roughness: 0.9, ..default() }),
        halo: materials.add(StandardMaterial { base_color: rgb(k.halo_color), emissive: LinearRgba::rgb(h.red * 4.0, h.green * 4.0, h.blue * 4.0), unlit: true, ..default() }),
    });
}

/// Build one eye at `at`.
fn build(commands: &mut Commands, kit: &Kit, materials: &mut Assets<StandardMaterial>, k: &WatcherKind, w: Watcher, visit: Option<u32>) -> Entity {
    let base = rgb(k.eye_color);
    // A faint glow of its own, so it reads against the plane's dark sky.
    let mat = materials.add(StandardMaterial { base_color: base, emissive: base.to_linear() * 0.35, perceptual_roughness: 0.45, ..default() });
    let s = k.size;
    let h = s / 2.0;
    let at = w.pos;
    let e = commands
        .spawn((Eye { w, visit, mat: mat.clone(), base, flash: 0.0, open: 0.8, blink: 2.0, rot: Quat::IDENTITY, tumble: Quat::IDENTITY }, Transform::from_translation(at), Visibility::default(), Name::new(k.name.clone())))
        .id();
    commands.entity(e).with_children(|c| {
        // The eyeball, a little deeper than wide, with red veins running back from the front over its sides.
        c.spawn((Mesh3d(kit.cube.clone()), MeshMaterial3d(mat), Transform::from_scale(Vec3::new(s, s, s * 1.05))));
        for (x, y, len) in [(1.0, 0.35, 0.7), (1.0, -0.3, 0.5), (-1.0, 0.2, 0.6), (-1.0, -0.4, 0.45), (0.3, 1.0, 0.55), (-0.25, -1.0, 0.5)] {
            let side = Vec3::new(x * (h + 0.005) * f32::from(x.abs() == 1.0), y * (h + 0.005) * f32::from(y.abs() == 1.0), 0.0);
            let along = Vec3::new(if x.abs() == 1.0 { 0.0 } else { x * h }, if y.abs() == 1.0 { 0.0 } else { y * h }, -h * 1.05 + len * s * 0.5);
            let thin = if x.abs() == 1.0 { Vec3::new(0.02, 0.05, len * s) } else { Vec3::new(0.05, 0.02, len * s) };
            c.spawn((Mesh3d(kit.cube.clone()), MeshMaterial3d(kit.vein.clone()), Transform::from_translation(side + along).with_scale(thin)));
        }
        // A trailing knot of nerve at the back.
        c.spawn((Mesh3d(kit.cube.clone()), MeshMaterial3d(kit.vein.clone()), Transform::from_xyz(0.0, 0.0, h * 1.05 + 0.08).with_scale(Vec3::new(s * 0.3, s * 0.3, 0.18))));
        // Iris and pupil on the front (-Z) face; they move to look.
        c.spawn((Iris { eye: e }, Mesh3d(kit.cube.clone()), MeshMaterial3d(kit.iris.clone()), Transform::from_xyz(0.0, 0.0, -h * 1.05 - 0.01).with_scale(Vec3::new(s * 0.46, s * 0.46, 0.02))))
            .with_children(|i| {
                i.spawn((Mesh3d(kit.cube.clone()), MeshMaterial3d(kit.pupil.clone()), Transform::from_xyz(0.0, 0.0, -0.6).with_scale(Vec3::new(0.45, 0.45, 1.0))));
            });
        // Lids close over the front face from above and below.
        for upper in [true, false] {
            c.spawn((Lid { eye: e, upper }, Mesh3d(kit.cube.clone()), MeshMaterial3d(kit.lid.clone()), Transform::from_xyz(0.0, 0.0, -h * 1.05 - 0.04)));
        }
        // Wings: three feathers each, longest on top, swept back.
        for side in [-1.0f32, 1.0] {
            c.spawn((Wing { eye: e, side }, Transform::from_xyz(side * h, h * 0.25, h * 0.2), Visibility::default())).with_children(|w| {
                for (n, (len, drop)) in [(1.0, 0.0), (0.82, 0.2), (0.6, 0.38)].into_iter().enumerate() {
                    let len = len * s * 1.1;
                    w.spawn((
                        Mesh3d(kit.cube.clone()),
                        MeshMaterial3d(kit.wing.clone()),
                        Transform::from_xyz(side * len / 2.0, -drop * s, n as f32 * 0.08 * s).with_rotation(Quat::from_rotation_y(side * 0.25)).with_scale(Vec3::new(len, s * 0.16, s * 0.32)),
                    ));
                }
            });
        }
        // A halo of small gold blocks over it.
        c.spawn((Halo { eye: e }, Transform::from_xyz(0.0, h + s * 0.3, 0.0), Visibility::default())).with_children(|r| {
            // Eight thin bars laid round in a ring.
            let (n, rad) = (8, s * 0.36);
            let bar = 2.0 * rad * (std::f32::consts::PI / n as f32).tan() * 1.02;
            for i in 0..n {
                let a = i as f32 * std::f32::consts::TAU / n as f32;
                r.spawn((
                    Mesh3d(kit.cube.clone()),
                    MeshMaterial3d(kit.halo.clone()),
                    Transform::from_xyz(a.cos() * rad, 0.0, a.sin() * rad).with_rotation(Quat::from_rotation_y(-a)).with_scale(Vec3::new(s * 0.07, s * 0.05, bar)),
                ));
            }
        });
    });
    e
}

#[allow(clippy::too_many_arguments)]
fn spawn(mut commands: Commands, mut msgs: MessageReader<SpawnWatchers>, book: Res<WatcherBook>, kit: Option<Res<Kit>>, astral: Res<crate::astral::Astral>, mut dice: ResMut<WatcherDice>, mut materials: ResMut<Assets<StandardMaterial>>, mut open: MessageWriter<OpenPortal>) {
    let Some(kit) = kit else { return };
    let k = &book.kind;
    for m in msgs.read() {
        let start = dice.0.unit() * std::f32::consts::TAU;
        for (off, orbit) in rules::seats(m.count, start) {
            let w = Watcher::new(k, m.at + off, m.boost, orbit);
            let at = w.pos;
            let e = build(&mut commands, &kit, &mut materials, k, w, m.astral.then_some(astral.visits));
            // In the air: each comes up through a flat portal of its own.
            open.write(OpenPortal { centre: at, lie: Lie::Flat, size: Vec2::splat(k.size * 1.6), hold: crate::portal::rules::spawn_hold() });
            commands.entity(e).insert(Emerging::new(at, k.size * 1.05));
        }
    }
}

/// Ctrl+Shift+Y (Cmd+Shift+Y): a flock of three 10 blocks ahead, at eye height.
fn spawn_key(keys: Res<ButtonInput<KeyCode>>, cam: Single<&Transform, With<FlyCamera>>, mut spawn: MessageWriter<SpawnWatchers>) {
    let held = |a, b| keys.pressed(a) || keys.pressed(b);
    let combo = (held(KeyCode::ControlLeft, KeyCode::ControlRight) || held(KeyCode::SuperLeft, KeyCode::SuperRight)) && held(KeyCode::ShiftLeft, KeyCode::ShiftRight);
    if combo && keys.just_pressed(KeyCode::KeyY) {
        spawn.write(ahead(&cam, 10.0, 3));
    }
}

/// A flock `dist` blocks ahead of the camera at eye height.
pub fn ahead(cam: &Transform, dist: f32, count: u32) -> SpawnWatchers {
    let fwd = cam.forward().as_vec3();
    let flat = Vec3::new(fwd.x, 0.0, fwd.z).normalize_or(Vec3::NEG_Z);
    SpawnWatchers { at: cam.translation + flat * dist + Vec3::Y * 0.5, count, boost: 1.0, astral: false }
}

/// `BLOCKGAME_WATCHER=n[:mode]`: eyes held still in front of the camera.
#[allow(clippy::too_many_arguments)]
fn pose(
    mut commands: Commands,
    mut done: Local<bool>,
    book: Res<WatcherBook>,
    kit: Option<Res<Kit>>,
    player: Res<Player>,
    cam: Single<&Transform, With<FlyCamera>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    if *done {
        return;
    }
    let Some(arg) = std::env::var("BLOCKGAME_WATCHER").ok() else {
        *done = true;
        return;
    };
    let Some(kit) = kit else { return };
    // Wait till you stand where the shot is taken.
    if !player.ready {
        return;
    }
    *done = true;
    let mut parts = arg.split(':');
    let n = parts.next().and_then(|a| a.parse::<u32>().ok()).unwrap_or(1).clamp(1, 3);
    let mode = match parts.next() {
        Some("circle") => Mode::Circle,
        Some("scream") => Mode::Scream,
        Some("lunge") => Mode::Lunge,
        Some("hurt") => Mode::Hurt,
        Some("dazed") => Mode::Dazed,
        _ => Mode::Wander,
    };
    let k = &book.kind;
    let m = ahead(&cam, 6.0, n);
    let side = cam.right().as_vec3();
    for i in 0..n {
        let off = side * (i as f32 - (n as f32 - 1.0) / 2.0) * 2.6 + Vec3::Y * ((i % 2) as f32 * 0.6);
        let mut w = Watcher::new(k, m.at + off, 1.0, i as f32);
        w.mode = mode;
        // Turned to look at you, a little off to one side each.
        w.look = cam.translation + side * (i as f32 - 1.0) * 1.5;
        if mode == Mode::Lunge {
            w.vel = (cam.translation - w.pos).normalize() * k.lunge_speed;
        }
        let e = build(&mut commands, &kit, &mut materials, k, w, None);
        let to = cam.translation - (m.at + off);
        let rot = Transform::IDENTITY.looking_to(to.normalize(), Vec3::Y).rotation;
        commands.entity(e).insert(Transform::from_translation(m.at + off).with_rotation(rot));
    }
    commands.insert_resource(Posed);
}

/// Flocks on the astral plane: in from the open air round you at about your
/// height, sooner and more of them the longer you stay.
#[allow(clippy::too_many_arguments)]
fn flocks(
    astral: Res<crate::astral::Astral>,
    data: Res<crate::astral::Data>,
    book: Res<WatcherBook>,
    player: Res<Player>,
    world: Res<World>,
    blocks: Res<Blocks>,
    eyes: Query<&Eye>,
    mut dice: ResMut<WatcherDice>,
    mut spawn: MessageWriter<SpawnWatchers>,
    // (visit number, seconds into it the next flock comes)
    mut next: Local<Option<(u32, f32)>>,
) {
    let Some(v) = &astral.visit else {
        *next = None;
        return;
    };
    if !player.ready || !crate::astral::in_astral(player.pos) {
        return;
    }
    let f = &book.kind.flock;
    if !f.areas.contains(&v.chain) {
        return;
    }
    let due = match *next {
        Some((n, at)) if n == astral.visits => at,
        _ => {
            *next = Some((astral.visits, f.first));
            f.first
        }
    };
    // Nothing comes before the calm start of a visit is over (threat 4); times count from then.
    let secs = crate::astral::rules::clock(v.seconds);
    if secs < due {
        return;
    }
    let p = crate::astral::rules::late(secs);
    let gap = rules::next_in(f, p.every, crate::astral::rules::late(0.0).every);
    *next = Some((astral.visits, secs + gap));
    let live = eyes.iter().filter(|e| e.visit == Some(astral.visits)).count() as u32;
    let room = rules::cap(f, secs).saturating_sub(live);
    let count = rules::size(secs, dice.0.unit()).min(room);
    if count == 0 {
        return;
    }
    let clear = |c: Vec3| {
        (-1..=1).all(|dx| (-1..=1).all(|dy| (-1..=1).all(|dz| world.block(BlockPos::from_world((c + Vec3::new(dx as f32, dy as f32, dz as f32) * 1.5).to_array())).is_some_and(|b| !blocks.registry.get(b).solid))))
    };
    for _ in 0..12 {
        let a = dice.0.unit() * std::f32::consts::TAU;
        let r = dice.0.range(f.near, f.far);
        let at = player.pos + Vec3::new(a.cos() * r, crate::player::EYE + dice.0.range(-1.0, 2.0), a.sin() * r);
        if clear(at) {
            spawn.write(SpawnWatchers { at, count, boost: data.0.strength(v.chain) * p.boost, astral: true });
            return;
        }
    }
}

/// Point at an eye to hit it with a fist or tool (`Strike`).
fn aim(book: Res<WatcherBook>, cam: Single<&Transform, With<FlyCamera>>, mode: Res<MoveMode>, eyes: Query<(Entity, &Eye)>, mut aimed: ResMut<Aimed>) {
    let origin = cam.translation;
    let dir = cam.forward().as_vec3();
    let reach = if *mode == MoveMode::Fly { crate::interact::FLY_REACH } else { crate::interact::REACH };
    let half = Vec3::splat(book.kind.size * 0.6);
    for (e, eye) in &eyes {
        if let Some(t) = crate::interact::ray_box(origin, dir, eye.w.pos - half, eye.w.pos + half)
            && t <= reach
            && t < aimed.dist
        {
            *aimed = Aimed { entity: Some(e), dist: t };
        }
    }
}

/// Blows throw it back; enough of them put it down.
#[allow(clippy::too_many_arguments)]
fn take_hits(
    mut commands: Commands,
    mut strikes: MessageReader<Strike>,
    mut swung: MessageReader<Swung>,
    aimed: Res<Aimed>,
    book: Res<WatcherBook>,
    player: Res<Player>,
    mut eyes: Query<(Entity, &mut Eye)>,
    (mut sound, mut bursts, mut impact): (MessageWriter<PlaySound>, MessageWriter<Burst>, MessageWriter<Impact>),
    (mut slain, mut gain): (MessageWriter<crate::combat::FoeSlain>, MessageWriter<crate::progress::GainXp>),
) {
    let k = &book.kind;
    let mut blows: Vec<(Entity, f32)> = strikes.read().filter(|s| eyes.contains(s.entity)).map(|s| (s.entity, s.damage)).collect();
    for s in swung.read() {
        let r = k.size / 2.0;
        let mut hit_aimed = false;
        for (e, eye) in &eyes {
            let to = eye.w.pos - s.origin;
            if Vec3::new(to.x, 0.0, to.z).length() <= s.reach + r && to.y.abs() <= 2.2 + r && ahead_of(s.dir, to, s.arc) {
                hit_aimed |= aimed.entity == Some(e);
                blows.push((e, s.damage));
            }
        }
        if !hit_aimed
            && let Some(e) = aimed.entity
            && eyes.contains(e)
            && aimed.dist <= s.reach
        {
            blows.push((e, s.damage));
        }
    }
    let you = player.pos + Vec3::Y * crate::player::EYE;
    for (e, damage) in blows {
        let Ok((_, mut eye)) = eyes.get_mut(e) else { continue };
        if eye.w.health <= 0.0 {
            continue;
        }
        let at = eye.w.pos;
        let dead = eye.w.hit(k, damage, you);
        eye.flash = HURT_FLASH;
        impact.write(Impact { strength: if dead { 1.0 } else { 0.55 } });
        bursts.write(Burst::new(at, BurstKind::Sparkle, if dead { 24 } else { 8 }));
        if dead {
            bursts.write(Burst::new(at, BurstKind::Wisp, 12));
            sound.write(PlaySound::new("watcher_hurt").at(at).speed(0.7).gain(1.3));
            gain.write(crate::progress::GainXp { xp: k.xp, why: "kill".into() });
            if eye.visit.is_some() {
                slain.write(crate::combat::FoeSlain { tag: SLAIN_TAG, at });
            }
            commands.entity(e).despawn();
        } else {
            sound.write(PlaySound::new("watcher_hurt").at(at));
        }
    }
}

/// Steer, keep apart, and lunge into (or off the guard of) you.
#[allow(clippy::too_many_arguments)]
fn think(
    mut commands: Commands,
    time: Res<Time>,
    book: Res<WatcherBook>,
    (world, blocks): (Res<World>, Res<Blocks>),
    player: Res<Player>,
    mode: Res<MoveMode>,
    astral: Res<crate::astral::Astral>,
    cam: Single<&Transform, With<FlyCamera>>,
    (mut guard, items, mut survival): (ResMut<Guard>, Res<Items>, ResMut<Survival>),
    mut dice: ResMut<WatcherDice>,
    mut eyes: Query<(Entity, &mut Eye), Without<Emerging>>,
    (mut sound, mut bursts, mut hits, mut slow): (MessageWriter<PlaySound>, MessageWriter<Burst>, MessageWriter<Damage>, MessageWriter<SlowMo>),
    posed: Option<Res<Posed>>,
) {
    if posed.is_some() {
        return;
    }
    let k = &book.kind;
    let dt = time.delta_secs().min(STEP_MAX);
    let solid = |p: Vec3| world.block(BlockPos::from_world(p.to_array())).is_some_and(|b| blocks.registry.get(b).solid);
    let you = player.pos + Vec3::Y * crate::player::EYE;
    let senses = Senses { you: (*mode != MoveMode::Fly && survival.dead_for.is_none()).then_some(you), guarding: guard.up };
    let dice = &mut dice.0;
    let mut roll = || dice.unit();
    // Keep apart so a flock spreads round you.
    let at: Vec<(Entity, Vec3)> = eyes.iter().map(|(e, eye)| (e, eye.w.pos)).collect();
    let ahead = cam.forward().as_vec3();
    for (e, mut eye) in &mut eyes {
        // An astral eye goes with its visit, or when left far behind.
        if eye.visit.is_some_and(|n| astral.visit.is_none() || astral.visits != n) || (eye.visit.is_some() && eye.w.pos.distance(you) > LOST_AT) {
            commands.entity(e).despawn();
            continue;
        }
        for (o, p) in &at {
            let d = eye.w.pos - *p;
            if *o != e && d.length() < ROOM {
                eye.w.vel += d.normalize_or(Vec3::X) * (ROOM - d.length()) * 6.0 * dt;
            }
        }
        let sfx = match eye.w.step(k, dt, &senses, solid, &mut roll) {
            Some(Event::Noticed) => Some(PlaySound::new("watcher_lunge").speed(1.6).gain(0.5)),
            Some(Event::Scream) => Some(PlaySound::new("watcher_scream").gain(1.4)),
            Some(Event::Lunge { heavy }) => Some(PlaySound::new("watcher_lunge").speed(if heavy { 0.8 } else { 1.0 })),
            None => None,
        };
        if let Some(p) = sfx {
            sound.write(p.at(eye.w.pos));
        }
        if !eye.w.biting() || senses.you.is_none() {
            continue;
        }
        // The lunge meets you.
        let body = player.pos + Vec3::Y * (YOU_HEIGHT / 2.0);
        let d = (eye.w.pos - body).abs();
        let r = k.size / 2.0;
        if d.x > r + YOU_HALF || d.z > r + YOU_HALF || d.y > r + YOU_HEIGHT / 2.0 {
            continue;
        }
        let pos = eye.w.pos;
        let heavy = eye.w.heavy;
        let parried = guard.up && guard.held < crate::combat::ai::PARRY_WINDOW;
        let cost = guard.cost(&items) * if heavy { 2.0 } else { 1.0 };
        if guard.up && ahead_of(ahead, pos - player.pos, guard.arc(&items)) && (parried || stamina::block(&mut survival.vitals.health, cost)) {
            // Caught on your guard: it bounces off reeling (further off a parry).
            eye.w.thrown(k, you, if parried { 1.2 } else { 0.7 });
            sound.write(PlaySound::new("clash").at(pos).speed(if parried { 1.2 } else { 0.9 }));
            bursts.write(Burst::new(pos, BurstKind::Sparks, if parried { 20 } else { 10 }));
            if parried {
                slow.write(SlowMo);
                guard.since_parry = 0.0;
            }
        } else {
            hits.write(Damage { amount: eye.w.damage(k), cause: DamageCause::Blunt });
            sound.write(PlaySound::new("hit").at(pos).speed(if heavy { 0.7 } else { 1.0 }));
            eye.w.landed(body);
        }
    }
}

/// Turn each eye to what it looks at, move its iris, lids, wings and halo, and fade hurt flashes.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn draw(
    time: Res<Time>,
    book: Res<WatcherBook>,
    mut eyes: Query<(&mut Eye, &mut Transform), (Without<Iris>, Without<Lid>, Without<Wing>, Without<Halo>, Without<Emerging>)>,
    mut irises: Query<(&Iris, &mut Transform), (Without<Lid>, Without<Wing>, Without<Halo>)>,
    mut lids: Query<(&Lid, &mut Transform, &mut Visibility), (Without<Iris>, Without<Wing>, Without<Halo>)>,
    mut wings: Query<(&Wing, &mut Transform), (Without<Iris>, Without<Lid>, Without<Halo>)>,
    mut halos: Query<(&Halo, &mut Transform), (Without<Iris>, Without<Lid>, Without<Wing>)>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut dice: ResMut<WatcherDice>,
    posed: Option<Res<Posed>>,
) {
    let k = &book.kind;
    let dt = time.delta_secs();
    let s = k.size;
    let h = s / 2.0;
    for (mut eye, mut tf) in &mut eyes {
        let w = eye.w.clone();
        let to = (w.look - w.pos).normalize_or(Vec3::NEG_Z);
        let want = Transform::IDENTITY.looking_to(to, if to.y.abs() > 0.98 { Vec3::X } else { Vec3::Y }).rotation;
        // It turns quickly when hunting, lazily when wandering.
        let ease = if w.mode.hunting() { 7.0 } else { 2.5 };
        if posed.is_none() {
            eye.rot = eye.rot.slerp(want, 1.0 - (-ease * dt).exp()).normalize();
        } else {
            eye.rot = tf.rotation;
        }
        // Thrown, it tumbles; it rights itself as it comes round.
        if w.mode == Mode::Hurt {
            eye.tumble = (Quat::from_rotation_x(-9.0 * dt) * Quat::from_rotation_z(4.0 * dt) * eye.tumble).normalize();
        } else {
            eye.tumble = eye.tumble.slerp(Quat::IDENTITY, 1.0 - (-6.0 * dt).exp());
        }
        // The scream shakes it.
        let shake = if w.mode == Mode::Scream { Vec3::new(dice.0.range(-1.0, 1.0), dice.0.range(-1.0, 1.0), dice.0.range(-1.0, 1.0)) * 0.06 } else { Vec3::ZERO };
        tf.translation = w.pos + shake;
        tf.rotation = eye.rot * eye.tumble;
        // Lids: wide in a scream, narrowed while it watches you circle, squeezed when hit; it blinks now and then.
        let mut want_open: f32 = match w.mode {
            Mode::Scream | Mode::Lunge => 1.0,
            Mode::Circle | Mode::Windup => 0.55,
            Mode::Hurt => 0.1,
            Mode::Dazed => 0.5,
            Mode::Regain | Mode::Wander => 0.8,
        };
        eye.blink -= dt;
        if eye.blink < 0.0 {
            want_open = 0.0;
            if eye.blink < -0.12 {
                eye.blink = dice.0.range(2.5, 5.5);
            }
        }
        eye.open += (want_open - eye.open) * (1.0 - (-18.0 * dt).exp());
        if posed.is_some() {
            eye.open = want_open.max(0.1);
        }
        if eye.flash > 0.0 {
            eye.flash = (eye.flash - dt).max(0.0);
            let f = eye.flash / HURT_FLASH;
            if let Some(mut m) = materials.get_mut(&eye.mat) {
                m.base_color = eye.base.mix(&Color::srgb(0.9, 0.12, 0.1), f);
            }
        }
    }
    for (iris, mut tf) in &mut irises {
        let Ok((eye, etf)) = eyes.get(iris.eye) else { continue };
        // Where it looks, seen from inside the eye: the iris leads the body's turn.
        let local = etf.rotation.inverse() * (eye.w.look - eye.w.pos).normalize_or(Vec3::NEG_Z);
        let lead = if local.z < 0.0 { Vec2::new(local.x, local.y) / (-local.z).max(0.4) } else { Vec2::new(local.x, local.y).normalize_or_zero() };
        let lead = lead.clamp_length_max(1.0) * h * 0.42;
        tf.translation = Vec3::new(lead.x, lead.y, -h * 1.05 - 0.01);
        // The pupil widens in a scream.
        let wide = if eye.w.mode == Mode::Scream { 1.3 } else { 1.0 };
        tf.scale = Vec3::new(s * 0.46 * wide, s * 0.46 * wide, 0.02);
    }
    for (lid, mut tf, mut vis) in &mut lids {
        let Ok((eye, _)) = eyes.get(lid.eye) else { continue };
        let shut = (1.0 - eye.open).clamp(0.0, 1.0) * h;
        *vis = if shut < 0.01 { Visibility::Hidden } else { Visibility::Inherited };
        let y = if lid.upper { h - shut / 2.0 } else { -h + shut / 2.0 };
        *tf = Transform::from_xyz(0.0, y, -h * 1.05 - 0.04).with_scale(Vec3::new(s * 1.02, shut.max(0.01), 0.04));
    }
    for (wing, mut tf) in &mut wings {
        let Ok((eye, _)) = eyes.get(wing.eye) else { continue };
        let rate = match eye.w.mode {
            Mode::Lunge => 0.0,
            Mode::Hurt => 3.0,
            m if m.hunting() => 9.0,
            _ => 5.0,
        };
        // Swept back flat in a lunge, beating otherwise.
        let beat = if eye.w.mode == Mode::Lunge { -0.9 } else { (eye.w.age * rate).sin() * 0.7 };
        let back = if eye.w.mode == Mode::Lunge { 0.9 } else { 0.25 };
        tf.rotation = Quat::from_rotation_y(wing.side * back) * Quat::from_rotation_z(wing.side * beat);
    }
    for (halo, mut tf) in &mut halos {
        let Ok((eye, _)) = eyes.get(halo.eye) else { continue };
        tf.rotation = Quat::from_rotation_y(eye.w.age * 0.8) * Quat::from_rotation_x(0.12);
    }
}

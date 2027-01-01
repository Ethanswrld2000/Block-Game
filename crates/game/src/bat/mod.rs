//! Bats (kinds in `assets/data/bats.ron`, pure rules in `rules`): small box
//! fliers that circle your head in a jinking orbit and dive to bite.
//!
//! - Spirit bats: glowing, see-through blue-green swarms of 4-7.
//! - Night bats: big and dark, one or two. A dive that meets you with your
//!   guard down clamps onto your face: it covers the view, wings wrapped round
//!   your head, and drinks straight from the Blood bar until you click the
//!   attack button fast enough (`Latch.clicks`, fading at `fade` a second) to
//!   tear it off, or it lets go full after `hold`. While it's on you, clicks
//!   only punch at it (`FaceBat`, read by `interact`).
//!
//! On the astral places listed in bats.ron `places` (the jungle) flocks of
//! each kind come in from the air round you during a visit and go with it.
//! The dev menu's Creatures tab puts either ahead of you. Not saved.
//! Sounds `bat_*` (`gen_placeholder_sounds.py --only bat_`).
//!
//! Screenshots: `BLOCKGAME_BAT=spirit|night|face` holds bats still ahead of
//! the camera (`face`: a night bat on your face).

pub mod rules;

use bevy::prelude::*;
use voxel::BlockPos;

use crate::blocks::Blocks;
use crate::camera::FlyCamera;
use crate::combat::feel::{Impact, SlowMo};
use crate::combat::{Guard, ahead_of, stamina};
use crate::creatures::brain::Rng;
use crate::interact::{Aimed, Hand, HandAnim, InteractSet, Strike, Swung};
use crate::items::Items;
use crate::notice::Notice;
use crate::player::{Damage, DamageCause, MoveMode, Player};
use crate::portal::{Emerging, Lie, OpenPortal};
use crate::sound::PlaySound;
use crate::station::particles::{Burst, BurstKind};
use crate::survival::Survival;
use crate::survival::health::Layer;
use crate::world::World;
use rules::{Bat, BatKind, Book, Event, Mode, Senses};

const HURT_FLASH: f32 = 0.2;
/// Bats keep this far apart.
const ROOM: f32 = 0.9;
/// Astral bats this far from you go.
const LOST_AT: f32 = 140.0;
const STEP_MAX: f32 = 1.0 / 20.0;
/// How near your eyes a dive has to come to meet you.
const HEAD: f32 = 0.45;
/// How far in front of your eyes a bat on your face sits.
const FACE: f32 = 0.72;
/// Seconds between sucking sounds.
const SUCK_EVERY: f32 = 0.7;
/// Tags a fall on the astral plane (`astral::slain` rolls the loot).
const SLAIN_TAG: u32 = crate::astral::TAG | 0x60;

pub struct BatPlugin;

impl Plugin for BatPlugin {
    fn build(&self, app: &mut App) {
        let book = rules::load(include_str!("../../../../assets/data/bats.ron")).unwrap_or_else(|e| panic!("{e}"));
        app.insert_resource(BatBook(book))
            .insert_resource(BatDice(Rng(0x0BA7_5EED_0F00)))
            .init_resource::<FaceBat>()
            .add_message::<SpawnBats>()
            .add_systems(crate::menu::GameStartup, setup)
            .add_systems(crate::menu::GameUpdate, aim.after(crate::creatures::aim).after(crate::player::PlayerSet).before(InteractSet))
            .add_systems(crate::menu::GameUpdate, shake_off.after(crate::player::PlayerSet).before(InteractSet))
            .add_systems(crate::menu::GameUpdate, (pose, flocks, spawn, take_hits, think, draw).chain().after(InteractSet));
    }
}

/// Put `count` bats of `kind` (bats.ron name) round `at`.
#[derive(Message, Debug, Clone)]
pub struct SpawnBats {
    pub at: Vec3,
    pub kind: String,
    pub count: u32,
    /// Health and damage scale.
    pub boost: f32,
    /// Part of an astral visit (they go when it ends, and their fall rolls its loot).
    pub astral: bool,
}

impl SpawnBats {
    /// A flock `dist` blocks ahead of the camera, a little over eye height.
    pub fn ahead(cam: &Transform, kind: &str, dist: f32, count: u32) -> Self {
        let fwd = cam.forward().as_vec3();
        let flat = Vec3::new(fwd.x, 0.0, fwd.z).normalize_or(Vec3::NEG_Z);
        SpawnBats { at: cam.translation + flat * dist + Vec3::Y * 1.5, kind: kind.into(), count, boost: 1.0, astral: false }
    }
}

#[derive(Resource)]
pub struct BatBook(pub Book);

impl BatBook {
    fn find(&self, name: &str) -> Option<usize> {
        self.0.kinds.iter().position(|k| k.name == name)
    }
}

#[derive(Resource)]
struct BatDice(Rng);

/// The bat on your face, if one is: `interact` lets clicks do nothing else meanwhile.
#[derive(Resource, Default)]
pub struct FaceBat {
    pub on: Option<Entity>,
}

/// Materials per kind (body, wing, eye, fang), sharing one cube.
#[derive(Resource)]
struct Kit {
    cube: Handle<Mesh>,
    wing: Vec<Handle<StandardMaterial>>,
    eye: Vec<Handle<StandardMaterial>>,
    fang: Handle<StandardMaterial>,
    mouth: Handle<StandardMaterial>,
}

#[derive(Component)]
pub struct Flyer {
    pub b: Bat,
    visit: Option<u32>,
    mat: Handle<StandardMaterial>,
    base: Color,
    flash: f32,
    rot: Quat,
    tumble: Quat,
    /// Seconds to the next sucking sound or flap.
    sfx: f32,
}

/// A wing's shoulder (the inner half) or its elbow (the outer half, a child of the shoulder).
#[derive(Component)]
struct Wing {
    bat: Entity,
    side: f32,
    outer: bool,
}

/// Bats held still for screenshots.
#[derive(Resource)]
struct Posed;

fn rgb(c: (f32, f32, f32)) -> Color {
    Color::srgb(c.0, c.1, c.2)
}

fn setup(mut commands: Commands, book: Res<BatBook>, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<StandardMaterial>>) {
    let mut wing = vec![];
    let mut eye = vec![];
    for k in &book.0.kinds {
        let w = rgb(k.wing);
        wing.push(materials.add(StandardMaterial {
            base_color: w,
            emissive: if k.ghost { w.to_linear() * 1.4 } else { LinearRgba::BLACK },
            perceptual_roughness: 0.85,
            double_sided: true,
            cull_mode: None,
            ..default()
        }));
        let e = rgb(k.eye).to_linear();
        eye.push(materials.add(StandardMaterial { base_color: rgb(k.eye), emissive: LinearRgba::rgb(e.red * 5.0, e.green * 5.0, e.blue * 5.0), unlit: true, ..default() }));
    }
    commands.insert_resource(Kit {
        cube: meshes.add(Cuboid::new(1.0, 1.0, 1.0)),
        wing,
        eye,
        fang: materials.add(StandardMaterial { base_color: Color::srgb(0.95, 0.93, 0.86), perceptual_roughness: 0.4, ..default() }),
        mouth: materials.add(StandardMaterial { base_color: Color::srgb(0.32, 0.04, 0.06), perceptual_roughness: 0.6, ..default() }),
    });
}

/// Build one bat. Its front (head) faces -Z.
fn build(commands: &mut Commands, kit: &Kit, materials: &mut Assets<StandardMaterial>, k: &BatKind, b: Bat, visit: Option<u32>) -> Entity {
    let base = rgb(k.body);
    let mat = materials.add(StandardMaterial {
        base_color: base,
        emissive: if k.ghost { base.to_linear() * 1.2 } else { LinearRgba::BLACK },
        perceptual_roughness: 0.9,
        ..default()
    });
    let (s, kind) = (k.size, b.kind);
    let at = b.pos;
    let e = commands
        .spawn((Flyer { b, visit, mat: mat.clone(), base, flash: 0.0, rot: Quat::IDENTITY, tumble: Quat::IDENTITY, sfx: 0.5 }, Transform::from_translation(at), Visibility::default(), Name::new(k.name.clone())))
        .id();
    let cube = kit.cube.clone();
    let part = |c: &mut ChildSpawnerCommands, m: &Handle<StandardMaterial>, at: Vec3, size: Vec3| {
        c.spawn((Mesh3d(cube.clone()), MeshMaterial3d(m.clone()), Transform::from_translation(at * s).with_scale(size * s)));
    };
    commands.entity(e).with_children(|c| {
        // A furry body, a bit longer than wide, and a short rump.
        part(c, &mat, Vec3::ZERO, Vec3::new(0.62, 0.55, 0.95));
        part(c, &mat, Vec3::new(0.0, -0.05, 0.55), Vec3::new(0.42, 0.38, 0.3));
        // The head, pushed forward, with tall pointed ears, a blunt snout, eyes and two fangs.
        part(c, &mat, Vec3::new(0.0, 0.08, -0.62), Vec3::new(0.5, 0.45, 0.42));
        part(c, &mat, Vec3::new(0.0, -0.02, -0.88), Vec3::new(0.26, 0.2, 0.14));
        // An open red mouth under the snout, the fangs hanging over it.
        part(c, &kit.mouth, Vec3::new(0.0, -0.14, -0.955), Vec3::new(0.2, 0.07, 0.02));
        // A pug nose.
        part(c, &kit.mouth, Vec3::new(0.0, 0.03, -0.955), Vec3::new(0.08, 0.04, 0.02));
        for x in [-1.0f32, 1.0] {
            part(c, &mat, Vec3::new(x * 0.16, 0.42, -0.6), Vec3::new(0.12, 0.34, 0.1));
            part(c, &mat, Vec3::new(x * 0.18, 0.62, -0.6), Vec3::new(0.07, 0.12, 0.07));
            part(c, &kit.eye[kind], Vec3::new(x * 0.13, 0.15, -0.84), Vec3::new(0.11, 0.09, 0.03));
            part(c, &kit.fang, Vec3::new(x * 0.07, -0.17, -0.965), Vec3::new(0.045, 0.14, 0.03));
            // Little hooked feet under the rump.
            part(c, &mat, Vec3::new(x * 0.12, -0.3, 0.6), Vec3::new(0.06, 0.12, 0.08));
        }
        // Wings: an inner half on the shoulder and an outer half hung from its elbow, each a thin membrane
        // with a darker finger bone along its front edge.
        for side in [-1.0f32, 1.0] {
            c.spawn((Wing { bat: e, side, outer: false }, Transform::from_xyz(side * 0.3 * s, 0.1 * s, -0.1 * s), Visibility::default())).with_children(|w| {
                let half = k.span * 0.5;
                w.spawn((Mesh3d(kit.cube.clone()), MeshMaterial3d(kit.wing[kind].clone()), Transform::from_xyz(side * half / 2.0, 0.0, 0.12 * s).with_scale(Vec3::new(half, 0.03, s * 0.8))));
                w.spawn((Mesh3d(kit.cube.clone()), MeshMaterial3d(mat.clone()), Transform::from_xyz(side * half / 2.0, 0.01, -0.25 * s).with_scale(Vec3::new(half, 0.05, 0.05))));
                w.spawn((Wing { bat: e, side, outer: true }, Transform::from_xyz(side * half, 0.0, -0.25 * s), Visibility::default())).with_children(|o| {
                    // The outer half tapers to points at the back, like a bat's scalloped trailing edge.
                    o.spawn((Mesh3d(kit.cube.clone()), MeshMaterial3d(kit.wing[kind].clone()), Transform::from_xyz(side * half / 2.0, 0.0, 0.3 * s).with_scale(Vec3::new(half, 0.03, s * 0.6))));
                    o.spawn((Mesh3d(kit.cube.clone()), MeshMaterial3d(kit.wing[kind].clone()), Transform::from_xyz(side * half * 0.3, 0.0, 0.72 * s).with_scale(Vec3::new(half * 0.4, 0.03, s * 0.3))));
                    o.spawn((Mesh3d(kit.cube.clone()), MeshMaterial3d(mat.clone()), Transform::from_xyz(side * half / 2.0, 0.01, 0.0).with_scale(Vec3::new(half, 0.05, 0.05))));
                    o.spawn((Mesh3d(kit.cube.clone()), MeshMaterial3d(mat.clone()), Transform::from_xyz(side * half, 0.02, -0.02).with_scale(Vec3::new(0.05, 0.05, 0.1))));
                });
            });
        }
    });
    e
}

#[allow(clippy::too_many_arguments)]
fn spawn(mut commands: Commands, mut msgs: MessageReader<SpawnBats>, book: Res<BatBook>, kit: Option<Res<Kit>>, astral: Res<crate::astral::Astral>, mut dice: ResMut<BatDice>, mut materials: ResMut<Assets<StandardMaterial>>, mut open: MessageWriter<OpenPortal>) {
    let Some(kit) = kit else { return };
    for m in msgs.read() {
        let Some(kind) = book.find(&m.kind) else {
            warn!("bats.ron has no kind {}", m.kind);
            continue;
        };
        let k = &book.0.kinds[kind];
        for i in 0..m.count {
            let a = dice.0.unit() * std::f32::consts::TAU;
            let off = if m.count == 1 { Vec3::ZERO } else { Vec3::new(a.cos(), dice.0.range(-0.4, 0.4), a.sin()) * 1.4 };
            let b = Bat::new(k, kind, m.at + off, m.boost, i as f32 * 1.7 + a);
            let at = b.pos;
            let e = build(&mut commands, &kit, &mut materials, k, b, m.astral.then_some(astral.visits));
            // On the astral plane they come up through small flat portals; elsewhere they're just there.
            if crate::astral::in_astral(at) {
                open.write(OpenPortal { centre: at, lie: Lie::Flat, size: Vec2::splat(k.span * 2.4), hold: crate::portal::rules::spawn_hold() });
                commands.entity(e).insert(Emerging::new(at, k.size));
            }
        }
    }
}

/// `BLOCKGAME_BAT=spirit|night|face`: bats held still in front of the camera.
#[allow(clippy::too_many_arguments)]
fn pose(mut commands: Commands, mut done: Local<bool>, book: Res<BatBook>, kit: Option<Res<Kit>>, (player, mode): (Res<Player>, Res<MoveMode>), cam: Single<&Transform, With<FlyCamera>>, mut materials: ResMut<Assets<StandardMaterial>>, mut face: ResMut<FaceBat>) {
    if *done {
        return;
    }
    let Ok(arg) = std::env::var("BLOCKGAME_BAT") else {
        *done = true;
        return;
    };
    let Some(kit) = kit else { return };
    // Wait till you stand where the shot is taken (a flying camera is there at once).
    if !player.ready && *mode != MoveMode::Fly {
        return;
    }
    *done = true;
    let (name, n, latched) = match arg.as_str() {
        "night" => ("night_bat", 2, false),
        "face" => ("night_bat", 1, true),
        "spirit_face" => ("spirit_night_bat", 1, true),
        _ => ("spirit_bat", 5, false),
    };
    let Some(kind) = book.find(name) else { return };
    let k = &book.0.kinds[kind];
    let m = SpawnBats::ahead(&cam, name, 3.0, n);
    let side = cam.right().as_vec3();
    for i in 0..n {
        let off = side * (i as f32 - (n as f32 - 1.0) / 2.0) * 0.9 + Vec3::Y * ((i % 2) as f32 * 0.4 - 1.2);
        let mut b = Bat::new(k, kind, m.at + off, 1.0, i as f32);
        b.mode = Mode::Circle;
        b.age = i as f32 * 0.37;
        if latched {
            b.latch();
        }
        let e = build(&mut commands, &kit, &mut materials, k, b, None);
        if latched {
            face.on = Some(e);
        }
        let rot = Transform::IDENTITY.looking_to((cam.translation - (m.at + off) + side * (i as f32 - 2.0)).normalize(), Vec3::Y).rotation;
        commands.entity(e).insert(Transform::from_translation(m.at + off).with_rotation(rot));
    }
    commands.insert_resource(Posed);
}

/// Flocks on the listed astral places: in from the air round you, each kind on its own clock.
#[allow(clippy::too_many_arguments)]
fn flocks(
    astral: Res<crate::astral::Astral>,
    data: Res<crate::astral::Data>,
    book: Res<BatBook>,
    player: Res<Player>,
    world: Res<World>,
    blocks: Res<Blocks>,
    bats: Query<&Flyer>,
    mut dice: ResMut<BatDice>,
    mut spawn: MessageWriter<SpawnBats>,
    // (visit number, seconds into it each kind's next flock comes)
    mut next: Local<Option<(u32, Vec<f32>)>>,
) {
    let Some(v) = &astral.visit else {
        *next = None;
        return;
    };
    if !player.ready || !crate::astral::in_astral(player.pos) {
        return;
    }
    if next.as_ref().is_none_or(|(n, _)| *n != astral.visits) {
        *next = Some((astral.visits, book.0.kinds.iter().map(|k| k.flock.first).collect()));
    }
    let Some((_, due)) = next.as_mut() else { return };
    // Nothing before the calm start is over (threat 4).
    let secs = crate::astral::rules::clock(v.seconds);
    let p = crate::astral::rules::late(secs);
    let first = crate::astral::rules::late(0.0).every.max(1.0);
    let clear = |c: Vec3| (-1..=1).all(|dy| world.block(BlockPos::from_world((c + Vec3::Y * dy as f32).to_array())).is_some_and(|b| !blocks.registry.get(b).solid));
    for (kind, k) in book.0.kinds.iter().enumerate() {
        if !k.comes(&book.0, v.chain) || secs < due[kind] {
            continue;
        }
        // They come sooner the longer you stay, like the plane's waves.
        due[kind] = secs + (k.flock.every * p.every / first).max(k.flock.every * 0.3);
        let live = bats.iter().filter(|b| b.b.kind == kind && b.visit == Some(astral.visits)).count() as u32;
        let count = rules::flock_size(&k.flock, live, dice.0.unit());
        if count == 0 {
            continue;
        }
        for _ in 0..12 {
            let a = dice.0.unit() * std::f32::consts::TAU;
            let r = dice.0.range(k.flock.near, k.flock.far);
            let at = player.pos + Vec3::new(a.cos() * r, crate::player::EYE + dice.0.range(1.0, 4.0), a.sin() * r);
            if clear(at) {
                spawn.write(SpawnBats { at, kind: k.name.clone(), count, boost: data.0.strength(v.chain) * p.boost, astral: true });
                break;
            }
        }
    }
}

/// Point at a bat to hit it with a fist or tool (`Strike`).
fn aim(book: Res<BatBook>, cam: Single<&Transform, With<FlyCamera>>, mode: Res<MoveMode>, bats: Query<(Entity, &Flyer)>, mut aimed: ResMut<Aimed>) {
    let origin = cam.translation;
    let dir = cam.forward().as_vec3();
    let reach = if *mode == MoveMode::Fly { crate::interact::FLY_REACH } else { crate::interact::REACH };
    for (e, f) in &bats {
        if f.b.mode == Mode::Latched {
            continue;
        }
        // A little bigger than it is: small and quick, it'd be a misery to hit otherwise.
        let half = Vec3::splat(book.0.kinds[f.b.kind].size * 0.9);
        if let Some(t) = crate::interact::ray_box(origin, dir, f.b.pos - half, f.b.pos + half)
            && t <= reach
            && t < aimed.dist
        {
            *aimed = Aimed { entity: Some(e), dist: t };
        }
    }
}

/// While a bat is on your face, attack clicks punch at it; enough of them quickly tear it off.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn shake_off(
    mut commands: Commands,
    mouse: Res<ButtonInput<MouseButton>>,
    menus: Res<crate::camera::Menus>,
    book: Res<BatBook>,
    player: Res<Player>,
    cam: Single<&Transform, With<FlyCamera>>,
    mut face: ResMut<FaceBat>,
    mut anim: ResMut<HandAnim>,
    mut bats: Query<&mut Flyer>,
    (mut sound, mut bursts, mut impact, mut gain, mut slain): (MessageWriter<PlaySound>, MessageWriter<Burst>, MessageWriter<Impact>, MessageWriter<crate::progress::GainXp>, MessageWriter<crate::combat::FoeSlain>),
) {
    let Some(e) = face.on else { return };
    let Ok(mut f) = bats.get_mut(e) else {
        face.on = None;
        return;
    };
    if f.b.mode != Mode::Latched {
        face.on = None;
        return;
    }
    if menus.open || !mouse.just_pressed(MouseButton::Left) {
        return;
    }
    let k = &book.0.kinds[f.b.kind];
    anim.start(Hand::Right, crate::swing::Swing::Jab);
    let you = player.pos + Vec3::Y * crate::player::EYE;
    let at = cam.translation + cam.forward().as_vec3() * FACE;
    sound.write(PlaySound::new("hit").at(at).speed(1.3).gain(0.5));
    if !f.b.shake(k) {
        return;
    }
    // `face.on` clears next frame (above), so this click doesn't also swing or mine.
    let dead = f.b.torn(k, you, cam.forward().as_vec3());
    impact.write(Impact { strength: if dead { 1.0 } else { 0.7 } });
    sound.write(PlaySound::new("bat_torn").at(at));
    bursts.write(Burst::new(at, if k.ghost { BurstKind::Wisp } else { BurstKind::Bits }, 12));
    if dead {
        gain.write(crate::progress::GainXp { xp: k.xp, why: "kill".into() });
        if f.visit.is_some() {
            slain.write(crate::combat::FoeSlain { tag: SLAIN_TAG, at });
        }
        commands.entity(e).despawn();
    }
}

/// Blows throw a bat; enough put it down.
#[allow(clippy::too_many_arguments)]
fn take_hits(
    mut commands: Commands,
    mut strikes: MessageReader<Strike>,
    mut swung: MessageReader<Swung>,
    aimed: Res<Aimed>,
    book: Res<BatBook>,
    player: Res<Player>,
    mut bats: Query<(Entity, &mut Flyer)>,
    (mut sound, mut bursts, mut impact): (MessageWriter<PlaySound>, MessageWriter<Burst>, MessageWriter<Impact>),
    (mut slain, mut gain): (MessageWriter<crate::combat::FoeSlain>, MessageWriter<crate::progress::GainXp>),
) {
    let mut blows: Vec<(Entity, f32)> = strikes.read().filter(|s| bats.contains(s.entity)).map(|s| (s.entity, s.damage)).collect();
    for s in swung.read() {
        let mut hit_aimed = false;
        for (e, f) in &bats {
            let r = book.0.kinds[f.b.kind].size;
            let to = f.b.pos - s.origin;
            if f.b.mode != Mode::Latched && Vec3::new(to.x, 0.0, to.z).length() <= s.reach + r && to.y.abs() <= 2.2 + r && ahead_of(s.dir, to, s.arc) {
                hit_aimed |= aimed.entity == Some(e);
                blows.push((e, s.damage));
            }
        }
        if !hit_aimed
            && let Some(e) = aimed.entity
            && bats.contains(e)
            && aimed.dist <= s.reach
        {
            blows.push((e, s.damage));
        }
    }
    let you = player.pos + Vec3::Y * crate::player::EYE;
    for (e, damage) in blows {
        let Ok((_, mut f)) = bats.get_mut(e) else { continue };
        if f.b.health <= 0.0 || f.b.mode == Mode::Latched {
            continue;
        }
        let k = &book.0.kinds[f.b.kind];
        let at = f.b.pos;
        let dead = f.b.hit(k, damage, you);
        f.flash = HURT_FLASH;
        impact.write(Impact { strength: if dead { 1.0 } else { 0.5 } });
        bursts.write(Burst::new(at, if k.ghost { BurstKind::Wisp } else { BurstKind::Bits }, if dead { 14 } else { 5 }));
        sound.write(PlaySound::new(if dead { "bat_torn" } else { "bat_squeak" }).at(at).speed(if dead { 0.8 } else { 1.2 }));
        if dead {
            gain.write(crate::progress::GainXp { xp: k.xp, why: "kill".into() });
            if f.visit.is_some() {
                slain.write(crate::combat::FoeSlain { tag: SLAIN_TAG, at });
            }
            commands.entity(e).despawn();
        }
    }
}

/// Fly, keep apart, bite, grab faces and drink.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn think(
    mut commands: Commands,
    time: Res<Time>,
    book: Res<BatBook>,
    (world, blocks): (Res<World>, Res<Blocks>),
    player: Res<Player>,
    mode: Res<MoveMode>,
    astral: Res<crate::astral::Astral>,
    cam: Single<&Transform, With<FlyCamera>>,
    (mut guard, items, mut survival, mut face): (ResMut<Guard>, Res<Items>, ResMut<Survival>, ResMut<FaceBat>),
    mut dice: ResMut<BatDice>,
    mut bats: Query<(Entity, &mut Flyer), Without<Emerging>>,
    (mut sound, mut bursts, mut hits, mut slow, mut notice): (MessageWriter<PlaySound>, MessageWriter<Burst>, MessageWriter<Damage>, MessageWriter<SlowMo>, MessageWriter<Notice>),
    posed: Option<Res<Posed>>,
) {
    if posed.is_some() {
        return;
    }
    let dt = time.delta_secs().min(STEP_MAX);
    let solid = |p: Vec3| world.block(BlockPos::from_world(p.to_array())).is_some_and(|b| blocks.registry.get(b).solid);
    let you = player.pos + Vec3::Y * crate::player::EYE;
    let senses = Senses { you: (*mode != MoveMode::Fly && survival.dead_for.is_none()).then_some(you) };
    let dice = &mut dice.0;
    let mut roll = || dice.unit();
    let at: Vec<(Entity, Vec3)> = bats.iter().map(|(e, f)| (e, f.b.pos)).collect();
    let ahead = cam.forward().as_vec3();
    for (e, mut f) in &mut bats {
        if f.visit.is_some_and(|n| astral.visit.is_none() || astral.visits != n) || (f.visit.is_some() && f.b.pos.distance(you) > LOST_AT) {
            if face.on == Some(e) {
                face.on = None;
            }
            commands.entity(e).despawn();
            continue;
        }
        let k = &book.0.kinds[f.b.kind];
        if f.b.mode != Mode::Latched {
            for (o, p) in &at {
                let d = f.b.pos - *p;
                if *o != e && d.length() < ROOM {
                    f.b.vel += d.normalize_or(Vec3::X) * (ROOM - d.length()) * 8.0 * dt;
                }
            }
        }
        let event = f.b.step(k, dt, &senses, solid, &mut roll);
        f.sfx -= dt;
        match event {
            Some(Event::Noticed) => _ = sound.write(PlaySound::new("bat_squeak").at(f.b.pos).gain(0.6)),
            Some(Event::Swoop) => _ = sound.write(PlaySound::new("bat_squeak").at(f.b.pos).speed(0.85)),
            Some(Event::LetGo) => {
                if face.on == Some(e) {
                    face.on = None;
                }
                sound.write(PlaySound::new("bat_flap").at(f.b.pos));
            }
            None => {}
        }
        // Drinking: straight from the Blood bar.
        let drunk = f.b.drink(k, dt);
        if drunk > 0.0 {
            survival.vitals.health.hit(Layer::Blood, drunk);
            if f.sfx <= 0.0 {
                f.sfx = SUCK_EVERY;
                sound.write(PlaySound::new("bat_suck").gain(0.9));
            }
            continue;
        }
        if f.sfx <= 0.0 && f.b.mode != Mode::Roam {
            f.sfx = 0.25 + roll() * 0.3;
            sound.write(PlaySound::new("bat_flap").at(f.b.pos).gain(0.35).speed(0.9 + roll() * 0.3));
        }
        if !f.b.biting() || senses.you.is_none() || f.b.pos.distance(you) > HEAD + k.size * 0.5 {
            continue;
        }
        // The dive meets you.
        let pos = f.b.pos;
        let parried = guard.up && guard.held < crate::combat::ai::PARRY_WINDOW;
        if guard.up && ahead_of(ahead, pos - player.pos, guard.arc(&items)) && (parried || stamina::block(&mut survival.vitals.health, guard.cost(&items) * 0.5)) {
            f.b.thrown(k, you, if parried { 1.2 } else { 0.8 });
            sound.write(PlaySound::new("clash").at(pos).speed(1.3).gain(0.6));
            bursts.write(Burst::new(pos, BurstKind::Sparks, if parried { 12 } else { 6 }));
            if parried {
                slow.write(SlowMo);
                guard.since_parry = 0.0;
            }
        } else if k.latch.is_some() && face.on.is_none() {
            f.b.latch();
            face.on = Some(e);
            sound.write(PlaySound::new("bat_bite").speed(0.8));
            sound.write(PlaySound::new("bat_squeak").speed(0.7).gain(1.2));
            hits.write(Damage { amount: f.b.damage(k), cause: DamageCause::Piercing });
            notice.write(Notice::warn(format!("A {} is on your face!", k.title)).detail("Click fast to tear it off").keyed("bat_face").hold(3.0));
        } else {
            hits.write(Damage { amount: f.b.damage(k), cause: DamageCause::Piercing });
            sound.write(PlaySound::new("bat_bite").at(pos));
            f.b.landed(you);
        }
    }
}

/// Turn each bat along its flight (or onto your face), beat its wings, and fade hurt flashes.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn draw(
    time: Res<Time>,
    book: Res<BatBook>,
    cam: Single<&Transform, (With<FlyCamera>, Without<Flyer>, Without<Wing>)>,
    mut bats: Query<(&mut Flyer, &mut Transform), (Without<Wing>, Without<Emerging>)>,
    mut wings: Query<(&Wing, &mut Transform), Without<Flyer>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut dice: ResMut<BatDice>,
    posed: Option<Res<Posed>>,
) {
    let dt = time.delta_secs();
    let fwd = cam.forward().as_vec3();
    for (mut f, mut tf) in &mut bats {
        let b = f.b.clone();
        if b.mode == Mode::Latched {
            // On your face: just in front of your eyes, facing you, shaking as it worries at you
            // (harder the more you've shaken it).
            let shake = (0.012 + b.shaken * 0.004) * Vec3::new(dice.0.range(-1.0, 1.0), dice.0.range(-1.0, 1.0), 0.0);
            let up = cam.up().as_vec3();
            tf.translation = cam.translation + fwd * FACE - up * 0.1 + cam.rotation * shake;
            f.rot = Transform::IDENTITY.looking_to(-fwd, up).rotation;
            tf.rotation = f.rot * Quat::from_rotation_z((b.age * 13.0).sin() * 0.05);
        } else {
            // It faces where it flies, banking into turns; it looks at you while circling.
            let to = if b.vel.length_squared() > 0.5 { b.vel.normalize() } else { (cam.translation - b.pos).normalize_or(Vec3::NEG_Z) };
            let want = Transform::IDENTITY.looking_to(to, if to.y.abs() > 0.98 { Vec3::X } else { Vec3::Y }).rotation;
            if posed.is_none() {
                f.rot = f.rot.slerp(want, 1.0 - (-10.0 * dt).exp()).normalize();
            } else {
                f.rot = tf.rotation;
            }
            if b.mode == Mode::Hurt {
                f.tumble = (Quat::from_rotation_x(-11.0 * dt) * Quat::from_rotation_z(6.0 * dt) * f.tumble).normalize();
            } else {
                f.tumble = f.tumble.slerp(Quat::IDENTITY, 1.0 - (-8.0 * dt).exp());
            }
            tf.translation = b.pos;
            tf.rotation = f.rot * f.tumble;
        }
        if f.flash > 0.0 {
            f.flash = (f.flash - dt).max(0.0);
            let t = f.flash / HURT_FLASH;
            if let Some(mut m) = materials.get_mut(&f.mat) {
                m.base_color = f.base.mix(&Color::srgb(0.9, 0.12, 0.1), t);
            }
        }
    }
    for (wing, mut tf) in &mut wings {
        let Ok((f, _)) = bats.get(wing.bat) else { continue };
        let b = &f.b;
        let ghost = book.0.kinds[b.kind].ghost;
        let s = wing.side;
        tf.rotation = match b.mode {
            // Wrapped forward round your head, twitching.
            Mode::Latched => {
                let twitch = (b.age * 9.0 + s).sin() * 0.08;
                if wing.outer { Quat::from_rotation_y(s * (1.1 + twitch)) } else { Quat::from_rotation_y(s * (0.9 + twitch)) * Quat::from_rotation_z(s * -0.2) }
            }
            // Folded back into a dart for a dive.
            Mode::Swoop => {
                if wing.outer { Quat::from_rotation_y(-s * 1.6) } else { Quat::from_rotation_y(-s * 0.7) * Quat::from_rotation_z(s * 0.25) }
            }
            m => {
                let rate = match m {
                    Mode::Hurt => 8.0,
                    Mode::Roam => 11.0,
                    _ => 16.0,
                } * if ghost { 0.85 } else { 1.0 };
                let beat = (b.age * rate).sin();
                // The outer half lags the stroke and folds on the upstroke.
                if wing.outer {
                    Quat::from_rotation_z(s * (b.age * rate - 0.9).sin() * 0.5) * Quat::from_rotation_y(-s * (0.15 + 0.35 * beat.max(0.0)))
                } else {
                    Quat::from_rotation_z(s * beat * 0.85)
                }
            }
        };
    }
}

//! The giant burrowing worm (kind in `assets/data/worm.ron`, pure rules in
//! `rules`). A chain of box segments led by a fanged head: it wanders
//! underground round where it started, tunnels after you once you're near,
//! and leaps out of the ground at you, falling back in. Every segment has
//! its own health; destroying one in the middle splits the worm in two, the
//! back half's front segment becoming a new head. Pieces shorter than
//! `min_segments` crumble. Worms pass through the ground without digging it
//! and are not saved.
//!
//! Kinds (worm.ron, a list): the first is the plain giant worm. The ice worm
//! (`ice`) is armoured: each segment's ice must be cracked off before blows
//! hurt it (`rules::Blow`); its body is freezing (Chill); it swims faster
//! through snow and ice (`pace`); at middle range it rears its head out of the
//! ground and spits icicle volleys (`Mode::Rear`, `combat::Shoot`); it turns up
//! by itself in its `wild` biomes (Snowy Mountains), one at a time, and goes
//! once you're far off.
//!
//! Spawn one with `SpawnWorm` (the creature spawn menu) or Ctrl+Shift+U
//! (Cmd on a Mac, the plain worm), a few blocks ahead.

pub mod rules;

use bevy::prelude::*;
use voxel::BlockPos;

use crate::blocks::Blocks;
use crate::camera::FlyCamera;
use crate::combat::feel::Impact;
use crate::creatures::brain::Rng;
use crate::interact::{Aimed, InteractSet, Strike, Swung};
use crate::player::{Damage, DamageCause, MoveMode, Player};
use crate::sound::PlaySound;
use crate::station::particles::{Burst, BurstKind};
use crate::world::{Generator, World};
use rules::{Blow, Event, Mode, WormKind};

/// Seconds a hurt segment flashes red.
const HURT_FLASH: f32 = 0.25;
/// Your body's half width and height, for the worm touching you.
const YOU_HALF: f32 = 0.3;
const YOU_HEIGHT: f32 = 1.8;
/// Worms this far below the world's floor are gone.
const LOST_BELOW: f32 = worldgen::WORLD_FLOOR as f32 - 32.0;
/// Longest step the worm takes in one frame (a hitch won't fling it).
const STEP_MAX: f32 = 1.0 / 20.0;

pub struct WormPlugin;

impl Plugin for WormPlugin {
    fn build(&self, app: &mut App) {
        let kinds = rules::load(include_str!("../../../../assets/data/worm.ron")).unwrap_or_else(|e| panic!("worm.ron: {e}"));
        app.insert_resource(WormBook { kinds })
            .insert_resource(WormDice(Rng(0xB0_12E5_77A1)))
            .add_message::<SpawnWorm>()
            .add_systems(crate::menu::GameStartup, setup)
            .add_systems(crate::menu::GameUpdate, aim.after(crate::creatures::aim).after(crate::player::PlayerSet).before(InteractSet))
            .add_systems(crate::menu::GameUpdate, (spawn_key, wild, pose, spawn, take_hits, crawl, bite, draw).chain().after(InteractSet));
    }
}

/// Put a worm of kind `kind` (index into worm.ron) in the ground under `at`
/// (a point on or near the surface).
#[derive(Message, Debug, Clone, Copy)]
pub struct SpawnWorm {
    pub at: Vec3,
    pub kind: usize,
    /// It turned up by itself (goes once you're far off).
    pub wild: bool,
}

#[derive(Resource)]
pub struct WormBook {
    pub kinds: Vec<WormKind>,
}

impl WormBook {
    /// The kind with this id (worm.ron `id`).
    pub fn index(&self, id: &str) -> Option<usize> {
        self.kinds.iter().position(|k| k.id == id)
    }
}

/// A worm that turned up by itself: it goes once you're far off.
#[derive(Component)]
struct WildWorm;

#[derive(Resource)]
struct WormDice(Rng);

/// Meshes and the materials worms share.
#[derive(Resource)]
struct Kit {
    cube: Handle<Mesh>,
    maw: Handle<StandardMaterial>,
    /// Per kind, in worm.ron order.
    kinds: Vec<KindKit>,
}

struct KindKit {
    /// Segment length as a share of its size.
    length: f32,
    ring: Handle<StandardMaterial>,
    fang: Handle<StandardMaterial>,
    /// See-through ice plates, if it has a shell.
    shell: Option<Handle<StandardMaterial>>,
}

/// One worm: its rules state, segments hung with their entities.
#[derive(Component)]
pub struct WormBody(pub rules::Worm<Entity>);

/// A segment's entity: which worm it belongs to.
#[derive(Component)]
pub struct Segment {
    pub worm: Entity,
}

/// A segment's own colour (it flashes red when hurt).
#[derive(Component)]
struct Look {
    mat: Handle<StandardMaterial>,
    base: Color,
    flash: f32,
    /// How the segment is turned; eased towards the body's line each frame.
    rot: Option<Quat>,
}

/// The segment is dressed as a head (fangs and maw).
#[derive(Component)]
struct Head;

/// The segment's ice plates and spikes, taken off when its shell cracks.
#[derive(Component)]
struct Iced(Vec<Entity>);

fn rgb(c: (f32, f32, f32)) -> Color {
    Color::srgb(c.0, c.1, c.2)
}

fn flat(v: Vec3) -> Vec3 {
    Vec3::new(v.x, 0.0, v.z)
}

fn setup(mut commands: Commands, book: Res<WormBook>, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<StandardMaterial>>) {
    let mat = |c: Color| StandardMaterial { base_color: c, perceptual_roughness: 0.85, ..default() };
    let kinds = book
        .kinds
        .iter()
        .map(|k| KindKit {
            length: k.length,
            ring: materials.add(mat(rgb(k.ring_color))),
            fang: materials.add(mat(rgb(k.fang_color))),
            shell: (k.shell > 0.0).then(|| {
                let c = k.shell_color;
                materials.add(StandardMaterial { base_color: Color::srgba(c.0, c.1, c.2, 0.55), alpha_mode: AlphaMode::Blend, perceptual_roughness: 0.15, reflectance: 0.6, ..default() })
            }),
        })
        .collect();
    commands.insert_resource(Kit { cube: meshes.add(Cuboid::new(1.0, 1.0, 1.0)), maw: materials.add(mat(Color::srgb(0.08, 0.03, 0.03))), kinds });
}

/// Spawn a worm's segment entities and the worm itself.
fn spawn_body(commands: &mut Commands, kit: &Kit, materials: &mut Assets<StandardMaterial>, k: &WormKind, mut body: rules::Worm<Entity>, wild: bool) {
    let worm = commands.spawn_empty().id();
    let breed = body.breed;
    for (i, s) in body.segs.iter_mut().enumerate() {
        let base = rgb(if i == 0 { k.head_color } else { k.body_color });
        s.part = spawn_segment(commands, kit, materials, worm, breed, s.pos, s.size, base, i == 0);
    }
    let mut e = commands.entity(worm);
    e.insert((WormBody(body), Name::new(k.name.clone())));
    if wild {
        e.insert(WildWorm);
    }
}

/// A worm held still in a pose for screenshots (`BLOCKGAME_WORM`).
#[derive(Resource)]
struct Posed;

/// `BLOCKGAME_WORM=20[:0.6]` (screenshots): once the ground is in, a worm
/// starts buried off to the side of a spot that many blocks ahead of the
/// camera and hunts it with the real rules (run ahead of time, up to 40 s)
/// until it is that many seconds into a leap at it (default 0.6), then holds still.
#[allow(clippy::too_many_arguments)]
fn pose(
    mut commands: Commands,
    mut done: Local<bool>,
    book: Res<WormBook>,
    kit: Option<Res<Kit>>,
    world: Res<World>,
    blocks: Res<Blocks>,
    cam: Single<&Transform, With<FlyCamera>>,
    mut dice: ResMut<WormDice>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    if *done {
        return;
    }
    let Some(arg) = std::env::var("BLOCKGAME_WORM").ok() else {
        *done = true;
        return;
    };
    let mut parts = arg.split(':');
    let ahead = parts.next().and_then(|a| a.parse::<f32>().ok()).unwrap_or(20.0);
    let into = parts.next().and_then(|a| a.parse::<f32>().ok()).unwrap_or(0.6);
    let Some(kit) = kit else { return };
    let breed = std::env::var("BLOCKGAME_WORM_KIND").ok().and_then(|id| book.index(&id)).unwrap_or(0);
    let fwd = flat(cam.forward().as_vec3()).normalize_or(Vec3::NEG_Z);
    let side = Vec3::new(-fwd.z, 0.0, fwd.x);
    let at = cam.translation + fwd * ahead;
    let (x, z) = (at.x.floor() as i32, at.z.floor() as i32);
    let Some(top) = crate::creatures::ground_near(&world, &blocks, x, z, at.y as i32 + 12, at.y as i32 - 24, false) else { return };
    *done = true;
    let k = &book.kinds[breed];
    let solid = |p: Vec3| world.block(BlockPos::from_world(p.to_array())).is_none_or(|id| blocks.registry.get(id).solid);
    let target = Vec3::new(x as f32 + 0.5, top as f32, z as f32 + 0.5);
    let start = target + side * k.sense * 0.8 - Vec3::Y * k.size * 3.0;
    let mut body = rules::Worm::new(k, start, side, |_| Entity::PLACEHOLDER);
    body.breed = breed;
    let dice = &mut dice.0;
    let mut roll = || dice.unit();
    let mut steps = 0;
    // An ice worm can be held reared up instead: `BLOCKGAME_WORM=20:rear`.
    let rear = parts_rear(&arg);
    while steps < 60 * 40 && !(body.mode == Mode::Leap && body.timer >= into) && !(rear && body.mode == Mode::Rear && body.aim.is_some()) {
        body.step(k, 1.0 / 60.0, Some(target), solid, &mut roll);
        steps += 1;
    }
    info!("worm posed at {:?} ({:?}, {:.1} s into it, after {:.1} s)", body.head(), body.mode, body.timer, steps as f32 / 60.0);
    spawn_body(&mut commands, &kit, &mut materials, k, body, false);
    commands.insert_resource(Posed);
}

fn parts_rear(arg: &str) -> bool {
    arg.split(':').nth(1) == Some("rear")
}

/// Ctrl+Shift+U (Cmd+Shift+U): a worm under the ground a few blocks ahead.
fn spawn_key(keys: Res<ButtonInput<KeyCode>>, player: Res<Player>, cam: Single<&Transform, With<FlyCamera>>, mut spawn: MessageWriter<SpawnWorm>) {
    let held = |a, b| keys.pressed(a) || keys.pressed(b);
    let combo = (held(KeyCode::ControlLeft, KeyCode::ControlRight) || held(KeyCode::SuperLeft, KeyCode::SuperRight)) && held(KeyCode::ShiftLeft, KeyCode::ShiftRight);
    if combo && keys.just_pressed(KeyCode::KeyU) {
        let fwd = flat(cam.forward().as_vec3()).normalize_or(Vec3::NEG_Z);
        spawn.write(SpawnWorm { at: player.pos + fwd * 12.0, kind: 0, wild: false });
    }
}

/// Ice worms (any kind with `wild`) turn up by themselves in their biomes:
/// every `every` seconds, if you stand in one on the ground and none of that
/// kind is about, a roll of `chance` puts one `near..far` off.
#[allow(clippy::too_many_arguments)]
fn wild(
    time: Res<Time>,
    mut clocks: Local<Vec<f32>>,
    book: Res<WormBook>,
    generator: Option<Res<Generator>>,
    player: Res<Player>,
    mode: Res<MoveMode>,
    worms: Query<&WormBody>,
    mut dice: ResMut<WormDice>,
    mut spawn: MessageWriter<SpawnWorm>,
    posed: Option<Res<Posed>>,
) {
    let Some(g) = generator else { return };
    if posed.is_some() || crate::save::screenshot_run() {
        return;
    }
    clocks.resize(book.kinds.len(), 0.0);
    let p = BlockPos::from_world(player.pos.to_array());
    for (i, k) in book.kinds.iter().enumerate() {
        let Some(w) = &k.wild else { continue };
        clocks[i] += time.delta_secs();
        if clocks[i] < w.every {
            continue;
        }
        clocks[i] = 0.0;
        if *mode == MoveMode::Fly || worldgen::in_astral(p.x, p.z) || worms.iter().any(|b| b.0.breed == i) {
            continue;
        }
        if !w.biomes.iter().any(|b| *b == g.0.biome_at(p.x, p.y, p.z).name) || dice.0.unit() > w.chance {
            continue;
        }
        let a = dice.0.unit() * std::f32::consts::TAU;
        let r = w.near + (w.far - w.near) * dice.0.unit();
        spawn.write(SpawnWorm { at: player.pos + Vec3::new(a.cos() * r, 0.0, a.sin() * r), kind: i, wild: true });
    }
}

fn spawn(mut commands: Commands, mut msgs: MessageReader<SpawnWorm>, book: Res<WormBook>, kit: Option<Res<Kit>>, world: Res<World>, blocks: Res<Blocks>, mut materials: ResMut<Assets<StandardMaterial>>) {
    let Some(kit) = kit else { return };
    for m in msgs.read() {
        let breed = m.kind.min(book.kinds.len() - 1);
        let k = &book.kinds[breed];
        // Bury it: the head a few blocks under the ground, the body trailing deeper.
        let (x, z) = (m.at.x.floor() as i32, m.at.z.floor() as i32);
        let top = crate::creatures::ground_near(&world, &blocks, x, z, m.at.y as i32 + 8, m.at.y as i32 - 24, false).map_or(m.at.y, |y| y as f32);
        let head = Vec3::new(x as f32 + 0.5, top - k.size * 2.0, z as f32 + 0.5);
        let mut body = rules::Worm::new(k, head, Vec3::new(0.3, -1.0, 0.2), |_| Entity::PLACEHOLDER);
        body.breed = breed;
        spawn_body(&mut commands, &kit, &mut materials, k, body, m.wild);
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn_segment(commands: &mut Commands, kit: &Kit, materials: &mut Assets<StandardMaterial>, worm: Entity, breed: usize, at: Vec3, size: f32, base: Color, head: bool) -> Entity {
    let kk = &kit.kinds[breed];
    let mat = materials.add(StandardMaterial { base_color: base, perceptual_roughness: 0.85, ..default() });
    let len = size * kk.length;
    let e = commands
        .spawn((Segment { worm }, Look { mat: mat.clone(), base, flash: 0.0, rot: None }, Transform::from_translation(at), Visibility::default()))
        .with_children(|c| {
            c.spawn((Mesh3d(kit.cube.clone()), MeshMaterial3d(mat), Transform::from_scale(Vec3::new(size, size, len))));
            // A darker band round the middle of each segment.
            c.spawn((Mesh3d(kit.cube.clone()), MeshMaterial3d(kk.ring.clone()), Transform::from_scale(Vec3::new(size * 1.06, size * 1.06, len * 0.15))));
        })
        .id();
    if let Some(ice) = &kk.shell {
        // Clear ice plates on the back and sides, with a ridge of icicle spikes along the top.
        let mut parts = Vec::new();
        let mut put = |commands: &mut Commands, tf: Transform| {
            let p = commands.spawn((Mesh3d(kit.cube.clone()), MeshMaterial3d(ice.clone()), tf)).id();
            commands.entity(e).add_child(p);
            parts.push(p);
        };
        let h = size / 2.0;
        put(commands, Transform::from_xyz(0.0, h + size * 0.06, 0.0).with_scale(Vec3::new(size * 0.9, size * 0.14, len * 0.85)));
        for x in [-1.0, 1.0] {
            put(commands, Transform::from_xyz(x * (h + size * 0.05), size * 0.08, 0.0).with_scale(Vec3::new(size * 0.12, size * 0.7, len * 0.8)));
        }
        let spike = Vec3::new(size * 0.18, size * 0.5, size * 0.18);
        for (z, tilt) in [(-0.22, -0.35), (0.22, -0.2)] {
            let tf = Transform::from_xyz(0.0, h + size * 0.3, z * len).with_rotation(Quat::from_rotation_x(tilt) * Quat::from_rotation_y(0.785)).with_scale(spike);
            put(commands, tf);
        }
        commands.entity(e).insert(Iced(parts));
    }
    if head {
        dress_head(commands, kit, breed, e, size);
    }
    e
}

/// Fangs round a dark maw on the front (-Z) face.
fn dress_head(commands: &mut Commands, kit: &Kit, breed: usize, e: Entity, size: f32) {
    let kk = &kit.kinds[breed];
    let h = size / 2.0;
    // Front face of the segment.
    let f = size * kk.length / 2.0;
    commands.entity(e).insert(Head).with_children(|c| {
        c.spawn((Mesh3d(kit.cube.clone()), MeshMaterial3d(kit.maw.clone()), Transform::from_xyz(0.0, 0.0, -f - 0.01).with_scale(Vec3::new(size * 0.6, size * 0.6, 0.04))));
        let fang = Vec3::new(size * 0.16, size * 0.16, size * 0.55);
        for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
            // Each fang leans in towards the maw.
            let tilt = Quat::from_rotation_y(-x * 0.35) * Quat::from_rotation_x(y * 0.35);
            c.spawn((Mesh3d(kit.cube.clone()), MeshMaterial3d(kk.fang.clone()), Transform::from_xyz(x * h * 0.62, y * h * 0.62, -f - fang.z * 0.4).with_rotation(tilt).with_scale(fang)));
        }
    });
}

/// Point at a segment to hit it with a fist, tool or axe (`Strike`).
fn aim(book: Res<WormBook>, cam: Single<&Transform, With<FlyCamera>>, mode: Res<MoveMode>, worms: Query<&WormBody>, mut aimed: ResMut<Aimed>) {
    let origin = cam.translation;
    let dir = cam.forward().as_vec3();
    let reach = if *mode == MoveMode::Fly { crate::interact::FLY_REACH } else { crate::interact::REACH };
    for w in &worms {
        for s in &w.0.segs {
            // Segments are longer than wide; this box splits the difference.
            let half = Vec3::splat(s.size * (1.0 + book.kinds[w.0.breed].length) / 4.0);
            if let Some(t) = crate::interact::ray_box(origin, dir, s.pos - half, s.pos + half)
                && t <= reach
                && t < aimed.dist
            {
                *aimed = Aimed { entity: Some(s.part), dist: t };
            }
        }
    }
}

/// Blows land on single segments; destroyed ones split the worm.
#[allow(clippy::too_many_arguments)]
fn take_hits(
    mut commands: Commands,
    mut strikes: MessageReader<Strike>,
    mut swung: MessageReader<Swung>,
    aimed: Res<Aimed>,
    book: Res<WormBook>,
    kit: Option<Res<Kit>>,
    segments: Query<&Segment>,
    mut looks: Query<&mut Look>,
    heads: Query<(), With<Head>>,
    iced: Query<&Iced>,
    wilds: Query<(), With<WildWorm>>,
    mut worms: Query<&mut WormBody>,
    (mut sound, mut bursts, mut impact): (MessageWriter<PlaySound>, MessageWriter<Burst>, MessageWriter<Impact>),
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let Some(kit) = kit else { return };
    // (segment, damage)
    let mut blows: Vec<(Entity, f32)> = strikes.read().filter(|s| segments.contains(s.entity)).map(|s| (s.entity, s.damage)).collect();
    for s in swung.read() {
        let mut hit_aimed = false;
        for w in &worms {
            // The nearest segment in the sweep takes the cut.
            let best = w.0.segs.iter().filter_map(|g| {
                let to = g.pos - s.origin;
                let inside = flat(to).length() <= s.reach + g.size / 2.0 && to.y.abs() <= 2.2 + g.size / 2.0 && crate::combat::ahead_of(s.dir, to, s.arc);
                inside.then_some((g.part, to.length()))
            });
            if let Some((e, _)) = best.min_by(|a, b| a.1.total_cmp(&b.1)) {
                hit_aimed |= aimed.entity == Some(e);
                blows.push((e, s.damage));
            }
        }
        if !hit_aimed
            && let Some(e) = aimed.entity
            && segments.contains(e)
            && aimed.dist <= s.reach
        {
            blows.push((e, s.damage));
        }
    }

    let mut struck: Vec<Entity> = Vec::new();
    for (e, damage) in blows {
        let Ok(seg) = segments.get(e) else { continue };
        let Ok(mut w) = worms.get_mut(seg.worm) else { continue };
        let Some(i) = w.0.segs.iter().position(|s| s.part == e) else { continue };
        let at = w.0.segs[i].pos;
        let blow = w.0.hit(i, damage);
        let dead = blow == Blow::Dead;
        match blow {
            // Ice rings off: no red flash, pale shards.
            Blow::Shell => {
                sound.write(PlaySound::new("hit").at(at).speed(1.5).gain(0.8));
                bursts.write(Burst::new(at, BurstKind::Sparkle, 5));
                impact.write(Impact { strength: 0.3 });
            }
            Blow::Cracked => {
                sound.write(PlaySound::new("break").at(at).speed(1.3).gain(1.3));
                bursts.write(Burst::new(at, BurstKind::Sparkle, 16));
                bursts.write(Burst::new(at, BurstKind::Wisp, 6));
                impact.write(Impact { strength: 0.6 });
                if let Ok(ice) = iced.get(e) {
                    for p in &ice.0 {
                        commands.entity(*p).despawn();
                    }
                    commands.entity(e).remove::<Iced>();
                }
            }
            Blow::Flesh | Blow::Dead => {
                if let Ok(mut l) = looks.get_mut(e) {
                    l.flash = HURT_FLASH;
                }
                sound.write(PlaySound::new("hit").at(at).speed(if dead { 0.6 } else { 0.85 }));
                bursts.write(Burst::new(at, BurstKind::Bits, if dead { 18 } else { 6 }));
                impact.write(Impact { strength: if dead { 0.8 } else { 0.5 } });
            }
        }
        // A worm the blow turned on comes for you.
        if w.0.mode == Mode::Wander {
            w.0.mode = Mode::Burrow;
        }
        if !struck.contains(&seg.worm) {
            struck.push(seg.worm);
        }
    }

    for we in struck {
        let Ok(mut w) = worms.get_mut(we) else { continue };
        if w.0.segs.iter().all(|s| s.health > 0.0) {
            continue;
        }
        let k = &book.kinds[w.0.breed];
        let wild = wilds.contains(we);
        let stub = w.0.with_segs(Vec::new());
        let old = std::mem::replace(&mut w.0, stub);
        let split = old.split(k);
        for g in &split.gone {
            bursts.write(Burst::new(g.pos, BurstKind::Chips, 10));
            commands.entity(g.part).despawn();
        }
        if split.gone.len() >= 2 {
            sound.write(PlaySound::new("growl_1").at(split.gone[0].pos).speed(1.3));
        }
        let mut pieces = split.worms.into_iter();
        // The first piece keeps this worm's entity; the rest get new ones.
        match pieces.next() {
            Some(first) => {
                dress(&mut commands, &kit, &heads, &mut materials, &mut looks, k, &first);
                w.0 = first;
            }
            None => {
                commands.entity(we).despawn();
            }
        }
        for piece in pieces {
            let ne = commands.spawn(Name::new(k.name.clone())).id();
            for s in &piece.segs {
                commands.entity(s.part).insert(Segment { worm: ne });
            }
            dress(&mut commands, &kit, &heads, &mut materials, &mut looks, k, &piece);
            commands.entity(ne).insert(WormBody(piece));
            if wild {
                commands.entity(ne).insert(WildWorm);
            }
        }
    }
}

/// A piece's front segment becomes a head if it wasn't one.
fn dress(commands: &mut Commands, kit: &Kit, heads: &Query<(), With<Head>>, materials: &mut Assets<StandardMaterial>, looks: &mut Query<&mut Look>, k: &WormKind, w: &rules::Worm<Entity>) {
    let s = &w.segs[0];
    if heads.contains(s.part) {
        return;
    }
    dress_head(commands, kit, w.breed, s.part, s.size);
    if let Ok(mut l) = looks.get_mut(s.part) {
        l.base = rgb(k.head_color);
        if let Some(mut m) = materials.get_mut(&l.mat) {
            m.base_color = l.base;
        }
    }
}

/// Steer, move, and throw dirt where the head breaks through.
#[allow(clippy::too_many_arguments)]
fn crawl(
    mut commands: Commands,
    time: Res<Time>,
    book: Res<WormBook>,
    world: Res<World>,
    blocks: Res<Blocks>,
    player: Res<Player>,
    mode: Res<MoveMode>,
    mut dice: ResMut<WormDice>,
    mut worms: Query<(Entity, &mut WormBody, Has<WildWorm>)>,
    (mut sound, mut bursts, mut shoot): (MessageWriter<PlaySound>, MessageWriter<Burst>, MessageWriter<crate::combat::Shoot>),
    mut fast: Local<Vec<Vec<voxel::BlockId>>>,
    posed: Option<Res<Posed>>,
) {
    if posed.is_some() {
        return;
    }
    if fast.is_empty() {
        *fast = book.kinds.iter().map(|k| k.fast_in.iter().filter_map(|n| blocks.registry.id(n)).collect()).collect();
    }
    let solid = |p: Vec3| {
        let b = BlockPos::from_world(p.to_array());
        // Ground not loaded yet counts as solid, so it never drops through.
        world.block(b).is_none_or(|id| blocks.registry.get(id).solid)
    };
    // Like the creatures, it leaves a flying player be.
    let target = (*mode != MoveMode::Fly).then_some(player.pos);
    let dt = time.delta_secs().min(STEP_MAX);
    let dice = &mut dice.0;
    let mut roll = || dice.unit();
    for (e, mut w, wild) in &mut worms {
        let k = &book.kinds[w.0.breed];
        let gone = wild && k.wild.as_ref().is_some_and(|wl| flat(w.0.head() - player.pos).length() > wl.gone);
        if w.0.segs.is_empty() || w.0.head().y < LOST_BELOW || gone {
            for s in &w.0.segs {
                commands.entity(s.part).despawn();
            }
            commands.entity(e).despawn();
            continue;
        }
        let here = world.block(BlockPos::from_world(w.0.head().to_array()));
        w.0.pace = if here.is_some_and(|b| fast[w.0.breed].contains(&b)) { k.fast } else { 1.0 };
        match w.0.step(k, dt, target, solid, &mut roll) {
            Some(Event::Breach(at)) => {
                bursts.write(Burst::new(at, BurstKind::Chips, 20));
                bursts.write(Burst::new(at, BurstKind::Smoke, 8));
                sound.write(PlaySound::new("dig_soft").at(at).speed(0.6).gain(1.4));
            }
            Some(Event::Dive(at)) => {
                bursts.write(Burst::new(at, BurstKind::Chips, 14));
                sound.write(PlaySound::new("dig_soft").at(at).speed(0.5).gain(1.2));
            }
            Some(Event::Leap(at)) => {
                sound.write(PlaySound::new("growl_0").at(at).speed(0.7).gain(1.3));
            }
            Some(Event::Rear(at)) => {
                sound.write(PlaySound::new("growl_1").at(at).speed(1.15).gain(1.2));
            }
            Some(Event::Spit(at)) => {
                if let (Some(r), Some(you)) = (&k.rear, target) {
                    // A fan of icicles from its maw at your chest.
                    let mouth = at + w.0.tangent(0) * w.0.segs[0].size * k.length * 0.6;
                    let aim = (you + Vec3::Y * 1.2 - mouth).normalize_or(Vec3::NEG_Z);
                    let side = Vec3::Y.cross(aim).normalize_or(Vec3::X);
                    let n = r.count.max(1);
                    for j in 0..n {
                        let f = if n > 1 { j as f32 / (n - 1) as f32 - 0.5 } else { 0.0 };
                        let dir = Quat::from_axis_angle(aim.cross(side).normalize_or(Vec3::Y), f * r.spread.to_radians() * 2.0) * aim;
                        shoot.write(crate::combat::Shoot { from: mouth, vel: dir * r.bolt_speed, damage: r.damage, cause: r.cause, color: r.color });
                    }
                    bursts.write(Burst::new(mouth, BurstKind::Wisp, 8));
                    sound.write(PlaySound::new("growl_0").at(at).speed(1.6).gain(0.9));
                }
            }
            None => {}
        }
    }
}

/// Touching you hurts: the head bites, the body bruises.
fn bite(book: Res<WormBook>, player: Res<Player>, mode: Res<MoveMode>, mut worms: Query<&mut WormBody>, mut damage: MessageWriter<Damage>, posed: Option<Res<Posed>>) {
    if *mode == MoveMode::Fly || posed.is_some() {
        return;
    }
    let you = player.pos + Vec3::Y * (YOU_HEIGHT / 2.0);
    for mut w in &mut worms {
        let k = &book.kinds[w.0.breed];
        if w.0.hit_cd > 0.0 {
            continue;
        }
        let hit = w.0.segs.iter().position(|s| {
            let d = (s.pos - you).abs();
            let r = s.size / 2.0;
            d.x <= r + YOU_HALF && d.z <= r + YOU_HALF && d.y <= r + YOU_HEIGHT / 2.0
        });
        if let Some(i) = hit {
            // An ice worm's hide is freezing: it chills rather than bruises.
            let body = if k.frost_hide { DamageCause::Chill } else { DamageCause::Blunt };
            let (amount, cause) = if i == 0 { (k.bite, DamageCause::Piercing) } else { (k.body_damage, body) };
            damage.write(Damage { amount, cause });
            w.0.hit_cd = k.hit_every;
        }
    }
}

/// Place each segment along the body's line (each shares the bend with its
/// neighbours), turning it smoothly: the turn is carried over from last frame
/// without rolling (so segments never flip round when the body goes vertical)
/// and eased in at `turn_ease`. Also fades hurt flashes.
fn draw(time: Res<Time>, book: Res<WormBook>, worms: Query<&WormBody>, mut tfs: Query<(&mut Transform, &mut Look)>, mut materials: ResMut<Assets<StandardMaterial>>) {
    let dt = time.delta_secs();
    for w in &worms {
        let ease = 1.0 - (-book.kinds[w.0.breed].turn_ease * dt).exp();
        for (i, s) in w.0.segs.iter().enumerate() {
            let Ok((mut tf, mut look)) = tfs.get_mut(s.part) else { continue };
            let dir = w.0.tangent(i);
            let rot = match look.rot {
                Some(rot) => {
                    let now = rot * Vec3::NEG_Z;
                    let to = Quat::from_rotation_arc(now, dir) * rot;
                    rot.slerp(to, ease).normalize()
                }
                None => Transform::IDENTITY.looking_to(dir, if dir.y.abs() > 0.98 { Vec3::X } else { Vec3::Y }).rotation,
            };
            look.rot = Some(rot);
            *tf = Transform::from_translation(s.pos).with_rotation(rot);
            if look.flash > 0.0 {
                look.flash = (look.flash - dt).max(0.0);
                let f = look.flash / HURT_FLASH;
                let red = Color::srgb(0.9, 0.12, 0.1);
                if let Some(mut m) = materials.get_mut(&look.mat) {
                    m.base_color = look.base.mix(&red, f);
                }
            }
        }
    }
}

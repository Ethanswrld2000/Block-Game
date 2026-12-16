//! The giant burrowing worm (kind in `assets/data/worm.ron`, pure rules in
//! `rules`). A chain of box segments led by a fanged head: it wanders
//! underground round where it started, tunnels after you once you're near,
//! and leaps out of the ground at you, falling back in. Every segment has
//! its own health; destroying one in the middle splits the worm in two, the
//! back half's front segment becoming a new head. Pieces shorter than
//! `min_segments` crumble. Worms pass through the ground without digging it
//! and are not saved.
//!
//! Spawn one with `SpawnWorm` (the creature spawn menu) or Ctrl+Shift+U
//! (Cmd on a Mac), a few blocks ahead.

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
use crate::world::World;
use rules::{Event, Mode, WormKind};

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
        let kind = rules::load(include_str!("../../../../assets/data/worm.ron")).unwrap_or_else(|e| panic!("worm.ron: {e}"));
        app.insert_resource(WormBook { kind })
            .insert_resource(WormDice(Rng(0xB0_12E5_77A1)))
            .add_message::<SpawnWorm>()
            .add_systems(crate::menu::GameStartup, setup)
            .add_systems(crate::menu::GameUpdate, aim.after(crate::creatures::aim).after(crate::player::PlayerSet).before(InteractSet))
            .add_systems(crate::menu::GameUpdate, (spawn_key, pose, spawn, take_hits, crawl, bite, draw).chain().after(InteractSet));
    }
}

/// Put a worm in the ground under `at` (a point on or near the surface).
#[derive(Message, Debug, Clone, Copy)]
pub struct SpawnWorm {
    pub at: Vec3,
}

#[derive(Resource)]
pub struct WormBook {
    pub kind: WormKind,
}

#[derive(Resource)]
struct WormDice(Rng);

/// Meshes and the materials every worm shares.
#[derive(Resource)]
struct Kit {
    cube: Handle<Mesh>,
    /// Segment length as a share of its size.
    length: f32,
    ring: Handle<StandardMaterial>,
    fang: Handle<StandardMaterial>,
    maw: Handle<StandardMaterial>,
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

fn rgb(c: (f32, f32, f32)) -> Color {
    Color::srgb(c.0, c.1, c.2)
}

fn flat(v: Vec3) -> Vec3 {
    Vec3::new(v.x, 0.0, v.z)
}

fn setup(mut commands: Commands, book: Res<WormBook>, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<StandardMaterial>>) {
    let k = &book.kind;
    let mat = |c: Color| StandardMaterial { base_color: c, perceptual_roughness: 0.85, ..default() };
    commands.insert_resource(Kit {
        cube: meshes.add(Cuboid::new(1.0, 1.0, 1.0)),
        length: k.length,
        ring: materials.add(mat(rgb(k.ring_color))),
        fang: materials.add(mat(rgb(k.fang_color))),
        maw: materials.add(mat(Color::srgb(0.08, 0.03, 0.03))),
    });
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
    let fwd = flat(cam.forward().as_vec3()).normalize_or(Vec3::NEG_Z);
    let side = Vec3::new(-fwd.z, 0.0, fwd.x);
    let at = cam.translation + fwd * ahead;
    let (x, z) = (at.x.floor() as i32, at.z.floor() as i32);
    let Some(top) = crate::creatures::ground_near(&world, &blocks, x, z, at.y as i32 + 12, at.y as i32 - 24, false) else { return };
    *done = true;
    let k = &book.kind;
    let solid = |p: Vec3| world.block(BlockPos::from_world(p.to_array())).is_none_or(|id| blocks.registry.get(id).solid);
    let target = Vec3::new(x as f32 + 0.5, top as f32, z as f32 + 0.5);
    let start = target + side * k.sense * 0.8 - Vec3::Y * k.size * 3.0;
    let mut body = rules::Worm::new(k, start, side, |_| Entity::PLACEHOLDER);
    let dice = &mut dice.0;
    let mut roll = || dice.unit();
    let mut steps = 0;
    while steps < 60 * 40 && !(body.mode == Mode::Leap && body.timer >= into) {
        body.step(k, 1.0 / 60.0, Some(target), solid, &mut roll);
        steps += 1;
    }
    info!("worm posed at {:?} ({:?}, {:.1} s into it, after {:.1} s)", body.head(), body.mode, body.timer, steps as f32 / 60.0);
    let worm = commands.spawn_empty().id();
    for (i, s) in body.segs.iter_mut().enumerate() {
        let base = rgb(if i == 0 { k.head_color } else { k.body_color });
        s.part = spawn_segment(&mut commands, &kit, &mut materials, worm, s.pos, s.size, base, i == 0);
    }
    commands.entity(worm).insert((WormBody(body), Name::new(k.name.clone())));
    commands.insert_resource(Posed);
}

/// Ctrl+Shift+U (Cmd+Shift+U): a worm under the ground a few blocks ahead.
fn spawn_key(keys: Res<ButtonInput<KeyCode>>, player: Res<Player>, cam: Single<&Transform, With<FlyCamera>>, mut spawn: MessageWriter<SpawnWorm>) {
    let held = |a, b| keys.pressed(a) || keys.pressed(b);
    let combo = (held(KeyCode::ControlLeft, KeyCode::ControlRight) || held(KeyCode::SuperLeft, KeyCode::SuperRight)) && held(KeyCode::ShiftLeft, KeyCode::ShiftRight);
    if combo && keys.just_pressed(KeyCode::KeyU) {
        let fwd = flat(cam.forward().as_vec3()).normalize_or(Vec3::NEG_Z);
        spawn.write(SpawnWorm { at: player.pos + fwd * 12.0 });
    }
}

fn spawn(mut commands: Commands, mut msgs: MessageReader<SpawnWorm>, book: Res<WormBook>, kit: Option<Res<Kit>>, world: Res<World>, blocks: Res<Blocks>, mut materials: ResMut<Assets<StandardMaterial>>) {
    let Some(kit) = kit else { return };
    let k = &book.kind;
    for m in msgs.read() {
        // Bury it: the head a few blocks under the ground, the body trailing deeper.
        let (x, z) = (m.at.x.floor() as i32, m.at.z.floor() as i32);
        let top = crate::creatures::ground_near(&world, &blocks, x, z, m.at.y as i32 + 8, m.at.y as i32 - 24, false).map_or(m.at.y, |y| y as f32);
        let head = Vec3::new(x as f32 + 0.5, top - k.size * 2.0, z as f32 + 0.5);
        let worm = commands.spawn_empty().id();
        let mut body = rules::Worm::new(k, head, Vec3::new(0.3, -1.0, 0.2), |_| Entity::PLACEHOLDER);
        for (i, s) in body.segs.iter_mut().enumerate() {
            let base = rgb(if i == 0 { k.head_color } else { k.body_color });
            s.part = spawn_segment(&mut commands, &kit, &mut materials, worm, s.pos, s.size, base, i == 0);
        }
        commands.entity(worm).insert((WormBody(body), Name::new(k.name.clone())));
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn_segment(commands: &mut Commands, kit: &Kit, materials: &mut Assets<StandardMaterial>, worm: Entity, at: Vec3, size: f32, base: Color, head: bool) -> Entity {
    let mat = materials.add(StandardMaterial { base_color: base, perceptual_roughness: 0.85, ..default() });
    let e = commands
        .spawn((Segment { worm }, Look { mat: mat.clone(), base, flash: 0.0, rot: None }, Transform::from_translation(at), Visibility::default()))
        .with_children(|c| {
            c.spawn((Mesh3d(kit.cube.clone()), MeshMaterial3d(mat), Transform::from_scale(Vec3::new(size, size, size * kit.length))));
            // A darker band round the middle of each segment.
            c.spawn((Mesh3d(kit.cube.clone()), MeshMaterial3d(kit.ring.clone()), Transform::from_scale(Vec3::new(size * 1.06, size * 1.06, size * kit.length * 0.15))));
        })
        .id();
    if head {
        dress_head(commands, kit, e, size);
    }
    e
}

/// Fangs round a dark maw on the front (-Z) face.
fn dress_head(commands: &mut Commands, kit: &Kit, e: Entity, size: f32) {
    let h = size / 2.0;
    // Front face of the segment.
    let f = size * kit.length / 2.0;
    commands.entity(e).insert(Head).with_children(|c| {
        c.spawn((Mesh3d(kit.cube.clone()), MeshMaterial3d(kit.maw.clone()), Transform::from_xyz(0.0, 0.0, -f - 0.01).with_scale(Vec3::new(size * 0.6, size * 0.6, 0.04))));
        let fang = Vec3::new(size * 0.16, size * 0.16, size * 0.55);
        for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
            // Each fang leans in towards the maw.
            let tilt = Quat::from_rotation_y(-x * 0.35) * Quat::from_rotation_x(y * 0.35);
            c.spawn((Mesh3d(kit.cube.clone()), MeshMaterial3d(kit.fang.clone()), Transform::from_xyz(x * h * 0.62, y * h * 0.62, -f - fang.z * 0.4).with_rotation(tilt).with_scale(fang)));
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
            let half = Vec3::splat(s.size * (1.0 + book.kind.length) / 4.0);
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
    mut worms: Query<&mut WormBody>,
    (mut sound, mut bursts, mut impact): (MessageWriter<PlaySound>, MessageWriter<Burst>, MessageWriter<Impact>),
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let Some(kit) = kit else { return };
    let k = &book.kind;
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
        let dead = w.0.hit(i, damage);
        if let Ok(mut l) = looks.get_mut(e) {
            l.flash = HURT_FLASH;
        }
        sound.write(PlaySound::new("hit").at(at).speed(if dead { 0.6 } else { 0.85 }));
        bursts.write(Burst::new(at, BurstKind::Bits, if dead { 18 } else { 6 }));
        impact.write(Impact { strength: if dead { 0.8 } else { 0.5 } });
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
        let stub = w.0.clone_state();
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
        }
    }
}

/// A piece's front segment becomes a head if it wasn't one.
fn dress(commands: &mut Commands, kit: &Kit, heads: &Query<(), With<Head>>, materials: &mut Assets<StandardMaterial>, looks: &mut Query<&mut Look>, k: &WormKind, w: &rules::Worm<Entity>) {
    let s = &w.segs[0];
    if heads.contains(s.part) {
        return;
    }
    dress_head(commands, kit, s.part, s.size);
    if let Ok(mut l) = looks.get_mut(s.part) {
        l.base = rgb(k.head_color);
        if let Some(mut m) = materials.get_mut(&l.mat) {
            m.base_color = l.base;
        }
    }
}

impl rules::Worm<Entity> {
    /// Everything but the segments (a stand-in while the worm is split).
    fn clone_state(&self) -> Self {
        Self { segs: Vec::new(), vel: self.vel, mode: self.mode, home: self.home, goal: self.goal, timer: self.timer, cooldown: self.cooldown, hit_cd: self.hit_cd, buried: self.buried, age: self.age }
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
    mut worms: Query<(Entity, &mut WormBody)>,
    mut sound: MessageWriter<PlaySound>,
    mut bursts: MessageWriter<Burst>,
    posed: Option<Res<Posed>>,
) {
    if posed.is_some() {
        return;
    }
    let k = &book.kind;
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
    for (e, mut w) in &mut worms {
        if w.0.segs.is_empty() || w.0.head().y < LOST_BELOW {
            for s in &w.0.segs {
                commands.entity(s.part).despawn();
            }
            commands.entity(e).despawn();
            continue;
        }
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
            None => {}
        }
    }
}

/// Touching you hurts: the head bites, the body bruises.
fn bite(book: Res<WormBook>, player: Res<Player>, mode: Res<MoveMode>, mut worms: Query<&mut WormBody>, mut damage: MessageWriter<Damage>, posed: Option<Res<Posed>>) {
    if *mode == MoveMode::Fly || posed.is_some() {
        return;
    }
    let k = &book.kind;
    let you = player.pos + Vec3::Y * (YOU_HEIGHT / 2.0);
    for mut w in &mut worms {
        if w.0.hit_cd > 0.0 {
            continue;
        }
        let hit = w.0.segs.iter().position(|s| {
            let d = (s.pos - you).abs();
            let r = s.size / 2.0;
            d.x <= r + YOU_HALF && d.z <= r + YOU_HALF && d.y <= r + YOU_HEIGHT / 2.0
        });
        if let Some(i) = hit {
            let (amount, cause) = if i == 0 { (k.bite, DamageCause::Piercing) } else { (k.body_damage, DamageCause::Blunt) };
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
    let ease = 1.0 - (-book.kind.turn_ease * dt).exp();
    for w in &worms {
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

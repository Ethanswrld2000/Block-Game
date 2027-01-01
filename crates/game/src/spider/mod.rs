//! Spiders (kinds in `assets/data/spiders.ron`, pure rules in `rules`): block
//! and pixel bodies on eight jointed legs that climb walls and walk on
//! ceilings to get at you (`crawler`). Every leg finds its own footing on the
//! nearest block (`crawler::legs`), lifting in a rippling wave as the body
//! moves. They rear up and bite, drop on you from ceilings and leap at you
//! from the floor; a blow knocks them off whatever they cling to.
//!
//! `cave_spider` is the plain one; `spirit_spider` glows blue, purple and
//! green for the spirit jungle. Anything can put spiders in the world with a
//! `SpawnSpiders` message (through a portal on the astral plane, `astral: true`
//! makes them go with the visit and roll its loot when they fall). The dev
//! On the astral plane packs of spirit spiders come up on the islands round you
//! in the places spiders.ron `astral.areas` lists (chain 1, the spirit jungle),
//! sooner and more of them the longer you stay (`packs`). The dev
//! menu's Creatures tab and Ctrl+Shift+B (Cmd on a Mac, a cave spider) put one
//! ahead of you. Not saved.

pub mod rules;

use bevy::prelude::*;

use crate::blocks::Blocks;
use crate::camera::FlyCamera;
use crate::combat::feel::{Impact, SlowMo};
use crate::combat::{Guard, ahead_of, stamina};
use crate::crawler::{self, legs::{self, Gait, Leg, LegSpec}};
use crate::creatures::brain::Rng;
use crate::interact::{Aimed, InteractSet, Strike, Swung};
use crate::items::Items;
use crate::player::{Damage, DamageCause, MoveMode, Player};
use crate::portal::{Emerging, OpenPortal};
use crate::sound::PlaySound;
use crate::station::particles::{Burst, BurstKind};
use crate::survival::Survival;
use crate::world::World;
use rules::{Bite, Book, Event, Kind, Mode, Senses, Spider};
use voxel::BlockPos;

/// Seconds a hurt spider flashes red.
const HURT_FLASH: f32 = 0.25;
/// Longest step in one frame.
const STEP_MAX: f32 = 1.0 / 20.0;
/// Astral spiders this far from you go.
const LOST_AT: f32 = 160.0;
/// Your body's half width and height, for a pounce meeting you.
const YOU_HALF: f32 = 0.3;
const YOU_HEIGHT: f32 = 1.8;
/// Tags its fall on the astral plane (`astral::slain` rolls the loot).
const SLAIN_TAG: u32 = crate::astral::TAG | 0x60;
/// Spiders keep this far apart.
const ROOM: f32 = 0.9;
/// Points on the body's outside (size 1, its own frame) kept out of blocks:
/// face, front body's underside, abdomen's belly, back end and top.
const SHELL: [Vec3; 8] = [
    Vec3::new(0.0, 0.0, -0.36),
    Vec3::new(-0.14, -0.07, -0.12),
    Vec3::new(0.14, -0.07, -0.12),
    Vec3::new(-0.2, -0.06, 0.32),
    Vec3::new(0.2, -0.06, 0.32),
    Vec3::new(0.0, 0.12, 0.58),
    Vec3::new(0.0, 0.26, 0.36),
    Vec3::new(0.0, -0.08, 0.5),
];

pub struct SpiderPlugin;

impl Plugin for SpiderPlugin {
    fn build(&self, app: &mut App) {
        let book = rules::load(include_str!("../../../../assets/data/spiders.ron")).unwrap_or_else(|e| panic!("spiders.ron: {e}"));
        app.insert_resource(SpiderBook(book))
            .insert_resource(SpiderDice(Rng(0x0005_D1DE_20BB)))
            .add_message::<SpawnSpiders>()
            .add_systems(crate::menu::GameStartup, setup)
            .add_systems(crate::menu::GameUpdate, aim.after(crate::creatures::aim).after(crate::player::PlayerSet).before(InteractSet))
            .add_systems(crate::menu::GameUpdate, (spawn_key, packs, spawn, take_hits, think, draw, crate::lost::cull::<Body>).chain().after(InteractSet));
    }
}

/// Put `count` spiders of kind `kind` (spiders.ron name) round `at`.
#[derive(Message, Debug, Clone)]
pub struct SpawnSpiders {
    pub kind: String,
    pub at: Vec3,
    pub count: u32,
    /// Health and damage scale.
    pub boost: f32,
    /// Part of an astral visit (they go when it ends, and their fall rolls its loot).
    pub astral: bool,
}

impl SpawnSpiders {
    /// One spider of `kind` at `at`.
    pub fn one(kind: &str, at: Vec3) -> Self {
        Self { kind: kind.into(), at, count: 1, boost: 1.0, astral: false }
    }
}

#[derive(Resource)]
pub struct SpiderBook(pub Book);

#[derive(Resource)]
struct SpiderDice(Rng);

#[derive(Resource)]
struct Kit {
    cube: Handle<Mesh>,
    /// Per kind: legs, bands, eyes, fangs.
    mats: Vec<[Handle<StandardMaterial>; 4]>,
}

/// One spider.
#[derive(Component)]
pub struct Body {
    pub s: Spider,
    kind: usize,
    visit: Option<u32>,
    legs: Vec<Leg>,
    specs: Vec<LegSpec>,
    mat: Handle<StandardMaterial>,
    base: Color,
    flash: f32,
    /// 0..1: front legs raised to strike.
    rear: f32,
    wisp: f32,
    /// Drawn shift that keeps the body's shell out of blocks (eased).
    lift: Vec3,
}

/// One leg segment (0 femur, 1 tibia, 2 tarsus) or joint knob (3 knee, 4 ankle).
#[derive(Component)]
struct Bone {
    spider: Entity,
    leg: usize,
    part: u8,
}

/// A fang (chelicera), `side` -1 left, 1 right.
#[derive(Component)]
struct Fang {
    spider: Entity,
    side: f32,
}

fn rgb(c: (f32, f32, f32)) -> Color {
    Color::srgb(c.0, c.1, c.2)
}

/// A flat colour, or for a spirit a solid glowing one (see-through ones flicker).
fn paint(c: Color, ghost: bool, glow: f32) -> StandardMaterial {
    StandardMaterial { base_color: c, emissive: c.to_linear() * if ghost { glow } else { 0.0 }, perceptual_roughness: 0.85, ..default() }
}

fn setup(mut commands: Commands, book: Res<SpiderBook>, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<StandardMaterial>>) {
    let mats = book
        .0
        .kinds
        .iter()
        .map(|k| {
            let eye = rgb(k.eye_color);
            [
                materials.add(paint(rgb(k.leg_color), k.ghost, 1.2)),
                materials.add(paint(rgb(k.band_color), k.ghost, 2.0)),
                materials.add(StandardMaterial { base_color: eye, emissive: eye.to_linear() * if k.ghost { 4.0 } else { 1.5 }, perceptual_roughness: 0.2, ..default() }),
                materials.add(paint(rgb(k.fang_color), k.ghost, 1.5)),
            ]
        })
        .collect();
    commands.insert_resource(Kit { cube: meshes.add(Cuboid::new(1.0, 1.0, 1.0)), mats });
}

/// Eight legs, left front to back then right: hips round the front body,
/// feet spread in a wide oval, front and back pairs longest.
pub fn leg_specs(k: &Kind) -> Vec<LegSpec> {
    let s = k.size;
    // Angle of each rest foot from straight ahead, and each leg's length.
    const ANGLES: [f32; 4] = [32.0, 72.0, 112.0, 150.0];
    const LONG: [f32; 4] = [1.12, 0.96, 0.9, 1.04];
    (0..8)
        .map(|i| {
            let side = if i < 4 { -1.0 } else { 1.0 };
            let n = i % 4;
            let a = ANGLES[n].to_radians();
            let hip = Vec3::new(side * 0.12, 0.0, -0.2 + n as f32 * 0.075) * s;
            let spread = 0.78 * LONG[n] * s;
            let rest = hip + Vec3::new(side * a.sin() * spread, -rules::RIDE * s, -a.cos() * spread);
            let l = LONG[n] * s;
            LegSpec { hip, rest, femur: 0.42 * l, tibia: 0.46 * l, tarsus: 0.3 * l }
        })
        .collect()
}

fn gait(k: &Kind) -> Gait {
    Gait { stride: 0.32 * k.size, time: 0.11, lift: 0.18 * k.size }
}

fn build(commands: &mut Commands, kit: &Kit, materials: &mut Assets<StandardMaterial>, k: &Kind, kind: usize, s: Spider, visit: Option<u32>) -> Entity {
    let base = rgb(k.body_color);
    let mat = materials.add(paint(base, k.ghost, 0.9));
    let [_, band, eye, fang] = kit.mats[kind].clone();
    let specs = leg_specs(k);
    let frame = s.c.frame();
    let legs_now = specs.iter().map(|sp| Leg::new(frame.at(sp.rest), Vec3::Y)).collect();
    let at = s.c.pos;
    let z = k.size;
    let e = commands
        .spawn((
            Body { s, kind, visit, legs: legs_now, specs, mat: mat.clone(), base, flash: 0.0, rear: 0.0, wisp: 0.0, lift: Vec3::ZERO },
            Transform::from_translation(at),
            Visibility::default(),
            Name::new(k.title.clone()),
        ))
        .id();
    let cube = kit.cube.clone();
    let part = |c: &mut ChildSpawnerCommands, m: &Handle<StandardMaterial>, at: Vec3, size: Vec3| {
        c.spawn((Mesh3d(cube.clone()), MeshMaterial3d(m.clone()), Transform::from_translation(at * z).with_scale(size * z)));
    };
    commands.entity(e).with_children(|c| {
        // Front body (cephalothorax), low and flat, with a raised head end.
        part(c, &mat, Vec3::new(0.0, 0.0, -0.12), Vec3::new(0.3, 0.14, 0.34));
        part(c, &mat, Vec3::new(0.0, 0.05, -0.24), Vec3::new(0.22, 0.08, 0.14));
        // Waist, then the big abdomen, tipped up a little, with a spinneret at its end.
        part(c, &mat, Vec3::new(0.0, 0.02, 0.07), Vec3::new(0.1, 0.08, 0.08));
        c.spawn((Transform::from_translation(Vec3::new(0.0, 0.08, 0.32) * z).with_rotation(Quat::from_rotation_x(0.18)), Visibility::default())).with_children(|a| {
            a.spawn((Mesh3d(cube.clone()), MeshMaterial3d(mat.clone()), Transform::from_scale(Vec3::new(0.44, 0.32, 0.5) * z)));
            a.spawn((Mesh3d(cube.clone()), MeshMaterial3d(mat.clone()), Transform::from_xyz(0.0, 0.02 * z, 0.27 * z).with_scale(Vec3::new(0.3, 0.22, 0.08) * z)));
            a.spawn((Mesh3d(cube.clone()), MeshMaterial3d(band.clone()), Transform::from_xyz(0.0, -0.05 * z, 0.32 * z).with_scale(Vec3::new(0.08, 0.06, 0.04) * z)));
            // Chevrons down its back.
            for (n, w) in [0.22f32, 0.17, 0.12].into_iter().enumerate() {
                let zz = (-0.12 + n as f32 * 0.12) * z;
                for side in [-1.0f32, 1.0] {
                    a.spawn((
                        Mesh3d(cube.clone()),
                        MeshMaterial3d(band.clone()),
                        Transform::from_xyz(side * w * 0.3 * z, 0.161 * z, zz).with_rotation(Quat::from_rotation_y(side * 0.5)).with_scale(Vec3::new(w * 0.6, 0.01, 0.04) * z),
                    ));
                }
            }
        });
        // Eight eyes: two big ones in front, a row of four over them, two on the sides.
        for (x, y, zz, r) in [(-0.035, 0.09, -0.312, 0.045), (0.035, 0.09, -0.312, 0.045), (-0.09, 0.105, -0.29, 0.03), (-0.03, 0.12, -0.29, 0.028), (0.03, 0.12, -0.29, 0.028), (0.09, 0.105, -0.29, 0.03), (-0.11, 0.08, -0.25, 0.025), (0.11, 0.08, -0.25, 0.025)] {
            part(c, &eye, Vec3::new(x, y, zz), Vec3::splat(r));
        }
        // Fangs under the face, and short feelers (pedipalps) beside them.
        for side in [-1.0f32, 1.0] {
            c.spawn((Fang { spider: e, side }, Transform::from_translation(Vec3::new(side * 0.045, -0.02, -0.3) * z), Visibility::default())).with_children(|f| {
                f.spawn((Mesh3d(cube.clone()), MeshMaterial3d(mat.clone()), Transform::from_xyz(0.0, -0.03 * z, 0.0).with_scale(Vec3::new(0.06, 0.08, 0.06) * z)));
                f.spawn((Mesh3d(cube.clone()), MeshMaterial3d(fang.clone()), Transform::from_xyz(-side * 0.01 * z, -0.09 * z, -0.01 * z).with_rotation(Quat::from_rotation_z(side * 0.4)).with_scale(Vec3::new(0.025, 0.06, 0.025) * z)));
            });
            c.spawn((
                Mesh3d(cube.clone()),
                MeshMaterial3d(mat.clone()),
                Transform::from_translation(Vec3::new(side * 0.1, -0.02, -0.34) * z).with_rotation(Quat::from_rotation_y(side * 0.35) * Quat::from_rotation_x(-0.5)).with_scale(Vec3::new(0.035, 0.035, 0.14) * z),
            ));
        }
        // Leg bones: drawn each frame from the joints.
        for leg in 0..8 {
            for part in 0..5u8 {
                let m = match part {
                    1 | 3 | 4 => band.clone(),
                    _ => kit.mats[kind][0].clone(),
                };
                c.spawn((Bone { spider: e, leg, part }, Mesh3d(cube.clone()), MeshMaterial3d(m), Transform::default()));
            }
        }
    });
    e
}

/// Solid for climbing: unloaded counts as solid, like `combat::path`.
fn solid_fn<'a>(world: &'a World, blocks: &'a Blocks) -> impl Fn(i32, i32, i32) -> bool + 'a {
    move |x, y, z| world.block(BlockPos::new(x, y, z)).is_none_or(|b| blocks.registry.get(b).solid)
}

#[allow(clippy::too_many_arguments)]
fn spawn(
    mut commands: Commands,
    mut msgs: MessageReader<SpawnSpiders>,
    book: Res<SpiderBook>,
    kit: Option<Res<Kit>>,
    astral: Res<crate::astral::Astral>,
    (world, blocks): (Res<World>, Res<Blocks>),
    mut dice: ResMut<SpiderDice>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut open: MessageWriter<OpenPortal>,
) {
    let Some(kit) = kit else { return };
    for m in msgs.read() {
        let Some(kind) = book.0.find(&m.kind) else {
            warn!("spiders.ron has no kind {:?}", m.kind);
            continue;
        };
        let k = &book.0.kinds[kind];
        for n in 0..m.count {
            let a = dice.0.unit() * std::f32::consts::TAU;
            let r = if m.count > 1 { 0.8 + n as f32 * 0.6 } else { 0.0 };
            let at = m.at + Vec3::new(a.cos() * r, 0.0, a.sin() * r);
            let (feet, emerging) = crate::portal::arrive(&world, &blocks, at, 0.5 * k.size, 1.4 * k.size, a, &mut open);
            let s = Spider::new(k, feet + Vec3::Y * rules::RIDE * k.size, m.boost, dice.0.unit());
            let e = build(&mut commands, &kit, &mut materials, k, kind, s, m.astral.then_some(astral.visits));
            commands.entity(e).insert(emerging);
        }
    }
}

/// Packs on the astral plane, in the places spiders.ron lists: on your island
/// or one bridged to it, sooner and more of them the longer you stay.
#[allow(clippy::too_many_arguments)]
fn packs(
    astral: Res<crate::astral::Astral>,
    data: Res<crate::astral::Data>,
    book: Res<SpiderBook>,
    player: Res<Player>,
    (world, blocks): (Res<World>, Res<Blocks>),
    q: Query<&Body>,
    mut dice: ResMut<SpiderDice>,
    mut spawn: MessageWriter<SpawnSpiders>,
    // (visit number, seconds into it the next pack comes)
    mut next: Local<Option<(u32, f32)>>,
) {
    let Some(v) = &astral.visit else {
        *next = None;
        return;
    };
    let p = &book.0.astral;
    if !p.areas.contains(&v.chain) || !player.ready || !crate::astral::in_astral(player.pos) {
        return;
    }
    let due = match *next {
        Some((n, at)) if n == astral.visits => at,
        _ => {
            *next = Some((astral.visits, p.first));
            p.first
        }
    };
    // Nothing comes before the calm start of a visit is over (threat 4); times count from then.
    let secs = crate::astral::rules::clock(v.seconds);
    if secs < due {
        return;
    }
    let pressure = crate::astral::rules::late(secs);
    let push = crate::astral::rules::late(0.0).every / pressure.every.max(0.1);
    *next = Some((astral.visits, secs + p.gap(push)));
    let live = q.iter().filter(|b| b.visit == Some(astral.visits)).count() as u32;
    let count = p.pack(dice.0.unit()).min(p.most(secs).saturating_sub(live));
    if count == 0 {
        return;
    }
    let area = &v.area;
    let here = worldgen::astral::Area::cell_at(player.pos.x, player.pos.z);
    let mut isles = area.neighbours(here);
    isles.extend(area.isle(here.0, here.1));
    isles.retain(|i| i.kind != worldgen::astral::IsleKind::Boss);
    if isles.is_empty() {
        return;
    }
    let solid = solid_fn(&world, &blocks);
    for _ in 0..8 {
        let isle = isles[((dice.0.unit() * isles.len() as f32) as usize).min(isles.len() - 1)];
        let at = Vec3::from_array(isle.spot(dice.0.unit() * std::f32::consts::TAU, dice.0.range(0.3, 0.8)));
        // Not on top of you, and out of any trunk or rock: up to the first open cell.
        if at.distance(player.pos) < 8.0 {
            continue;
        }
        let Some(y) = (0..12).map(|d| at.y as i32 + d).find(|y| !solid(at.x.floor() as i32, *y, at.z.floor() as i32)) else { continue };
        spawn.write(SpawnSpiders { kind: p.kind.clone(), at: Vec3::new(at.x, y as f32, at.z), count, boost: data.0.strength(v.chain) * pressure.boost, astral: true });
        return;
    }
}

/// Ctrl+Shift+B (Cmd+Shift+B): a cave spider 6 blocks ahead.
fn spawn_key(keys: Res<ButtonInput<KeyCode>>, player: Res<Player>, cam: Single<&Transform, With<FlyCamera>>, mut spawn: MessageWriter<SpawnSpiders>) {
    let held = |a, b| keys.pressed(a) || keys.pressed(b);
    let combo = (held(KeyCode::ControlLeft, KeyCode::ControlRight) || held(KeyCode::SuperLeft, KeyCode::SuperRight)) && held(KeyCode::ShiftLeft, KeyCode::ShiftRight);
    if combo && keys.just_pressed(KeyCode::KeyB) {
        spawn.write(SpawnSpiders::one("cave_spider", ahead(&player, &cam, 6.0)));
    }
}

/// A spot `dist` blocks ahead of you on the level, a little up (it drops to whatever is under it).
pub fn ahead(player: &Player, cam: &Transform, dist: f32) -> Vec3 {
    let fwd = cam.forward().as_vec3();
    player.pos + Vec3::new(fwd.x, 0.0, fwd.z).normalize_or(Vec3::NEG_Z) * dist + Vec3::Y * 0.6
}

/// Point at a spider to hit it with a fist or tool (`Strike`).
fn aim(book: Res<SpiderBook>, cam: Single<&Transform, With<FlyCamera>>, mode: Res<MoveMode>, q: Query<(Entity, &Body)>, mut aimed: ResMut<Aimed>) {
    let origin = cam.translation;
    let dir = cam.forward().as_vec3();
    let reach = if *mode == MoveMode::Fly { crate::interact::FLY_REACH } else { crate::interact::REACH };
    for (e, b) in &q {
        let half = Vec3::splat(0.4 * book.0.kinds[b.kind].size);
        if let Some(t) = crate::interact::ray_box(origin, dir, b.s.c.pos - half, b.s.c.pos + half)
            && t <= reach
            && t < aimed.dist
        {
            *aimed = Aimed { entity: Some(e), dist: t };
        }
    }
}

/// Blows knock it off what it holds; enough of them kill it.
#[allow(clippy::too_many_arguments)]
fn take_hits(
    mut commands: Commands,
    mut strikes: MessageReader<Strike>,
    mut swung: MessageReader<Swung>,
    aimed: Res<Aimed>,
    book: Res<SpiderBook>,
    player: Res<Player>,
    mut q: Query<(Entity, &mut Body)>,
    (mut sound, mut bursts, mut impact): (MessageWriter<PlaySound>, MessageWriter<Burst>, MessageWriter<Impact>),
    (mut slain, mut gain): (MessageWriter<crate::combat::FoeSlain>, MessageWriter<crate::progress::GainXp>),
) {
    let mut blows: Vec<(Entity, f32)> = strikes.read().filter(|s| q.contains(s.entity)).map(|s| (s.entity, s.damage)).collect();
    for s in swung.read() {
        let mut hit_aimed = false;
        for (e, b) in &q {
            let r = 0.5 * book.0.kinds[b.kind].size;
            let to = b.s.c.pos - s.origin;
            if Vec3::new(to.x, 0.0, to.z).length() <= s.reach + r && to.y.abs() <= 2.2 + r && ahead_of(s.dir, to, s.arc) {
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
    let you = player.pos + Vec3::Y * crate::player::EYE;
    for (e, damage) in blows {
        let Ok((_, mut b)) = q.get_mut(e) else { continue };
        if b.s.health <= 0.0 {
            continue;
        }
        let k = &book.0.kinds[b.kind];
        let at = b.s.c.pos;
        let dead = b.s.hit(k, damage, you);
        b.flash = HURT_FLASH;
        impact.write(Impact { strength: if dead { 1.0 } else { 0.55 } });
        bursts.write(Burst::new(at, if k.ghost { BurstKind::Wisp } else { BurstKind::Bits }, if dead { 20 } else { 6 }));
        sound.write(PlaySound::new("creature_hurt").at(at).speed(if dead { 1.1 } else { 1.5 }));
        if dead {
            gain.write(crate::progress::GainXp { xp: k.xp, why: "kill".into() });
            if b.visit.is_some() {
                slain.write(crate::combat::FoeSlain { tag: SLAIN_TAG, at });
            }
            commands.entity(e).despawn();
        }
    }
}

/// Climb after you, bite, drop and leap.
#[allow(clippy::too_many_arguments)]
fn think(
    mut commands: Commands,
    time: Res<Time>,
    book: Res<SpiderBook>,
    (world, blocks): (Res<World>, Res<Blocks>),
    player: Res<Player>,
    mode: Res<MoveMode>,
    astral: Res<crate::astral::Astral>,
    cam: Single<&Transform, With<FlyCamera>>,
    (mut guard, items, mut survival): (ResMut<Guard>, Res<Items>, ResMut<Survival>),
    mut dice: ResMut<SpiderDice>,
    mut q: Query<(Entity, &mut Body), Without<Emerging>>,
    (mut sound, mut bursts, mut hits, mut slow): (MessageWriter<PlaySound>, MessageWriter<Burst>, MessageWriter<Damage>, MessageWriter<SlowMo>),
) {
    let dt = time.delta_secs().min(STEP_MAX);
    if dt <= 0.0 {
        return;
    }
    let solid = solid_fn(&world, &blocks);
    let body_mid = player.pos + Vec3::Y * (YOU_HEIGHT / 2.0);
    let alive = *mode != MoveMode::Fly && survival.dead_for.is_none() && player.ready;
    let senses = Senses { you: alive.then_some((player.pos, body_mid)) };
    let ahead = cam.forward().as_vec3();
    let at: Vec<(Entity, Vec3)> = q.iter().map(|(e, b)| (e, b.s.c.pos)).collect();
    let dice = &mut dice.0;
    let mut roll = || dice.unit();
    for (e, mut b) in &mut q {
        if b.visit.is_some_and(|n| astral.visit.is_none() || astral.visits != n) || (b.visit.is_some() && b.s.c.pos.distance(body_mid) > LOST_AT) {
            commands.entity(e).despawn();
            continue;
        }
        let k = &book.0.kinds[b.kind];
        // Nudge apart so a pack doesn't stack in one cell.
        if !b.s.c.falling {
            for (o, p) in &at {
                let d = b.s.c.pos - *p;
                if *o != e && d.length() < ROOM * k.size && d.length() > 1e-3 {
                    b.s.c.nudge(&solid, d.normalize() * (ROOM * k.size - d.length()) * 2.0 * dt);
                }
            }
        }
        let pos = b.s.c.pos;
        match b.s.step(k, dt, &senses, &solid, &mut roll) {
            Some(Event::Noticed) => {
                sound.write(PlaySound::new(if k.ghost { "spirit" } else { "growl" }).at(pos).speed(2.2).gain(0.5));
            }
            Some(Event::Pounce) => {
                sound.write(PlaySound::new("swing").at(pos).speed(1.4).gain(0.7));
            }
            Some(Event::Bite) => {
                let near = b.s.head(k).distance(body_mid) <= k.reach + 0.9 * k.size;
                if near && alive {
                    bite(&mut b, k, &player, ahead, (&mut guard, &items, &mut survival), (&mut sound, &mut bursts, &mut hits, &mut slow));
                } else {
                    sound.write(PlaySound::new("knife").at(pos).speed(1.6).gain(0.5));
                }
            }
            Some(Event::Landed) | None => {}
        }
        // A drop or leap meeting your body.
        if b.s.pouncing() && alive {
            let d = (b.s.c.pos - body_mid).abs();
            let r = 0.35 * k.size;
            if d.x <= r + YOU_HALF && d.z <= r + YOU_HALF && d.y <= r + YOU_HEIGHT / 2.0 {
                bite(&mut b, k, &player, ahead, (&mut guard, &items, &mut survival), (&mut sound, &mut bursts, &mut hits, &mut slow));
                if b.s.mode != Mode::Hurt {
                    b.s.struck_you();
                }
            }
        }
        if k.ghost {
            b.wisp -= dt;
            if b.wisp <= 0.0 {
                b.wisp = 0.35;
                bursts.write(Burst::new(b.s.c.pos, BurstKind::Wisp, 1));
            }
        }
    }
}

/// Fangs meet you, or your guard.
#[allow(clippy::type_complexity)]
fn bite(
    b: &mut Body,
    k: &Kind,
    player: &Player,
    ahead: Vec3,
    (guard, items, survival): (&mut Guard, &Items, &mut Survival),
    (sound, bursts, hits, slow): (&mut MessageWriter<PlaySound>, &mut MessageWriter<Burst>, &mut MessageWriter<Damage>, &mut MessageWriter<SlowMo>),
) {
    let pos = b.s.c.pos;
    let parried = guard.up && guard.held < crate::combat::ai::PARRY_WINDOW;
    if guard.up && ahead_of(ahead, pos - player.pos, guard.arc(items)) && (parried || stamina::block(&mut survival.vitals.health, guard.cost(items))) {
        b.s.bounced(k, player.pos);
        sound.write(PlaySound::new("clash").at(pos).speed(if parried { 1.3 } else { 1.1 }));
        bursts.write(Burst::new(pos, BurstKind::Sparks, if parried { 16 } else { 8 }));
        if parried {
            slow.write(SlowMo);
            guard.since_parry = 0.0;
        }
        return;
    }
    let cause = match k.bite {
        Bite::Piercing => DamageCause::Piercing,
        Bite::Chill => DamageCause::Chill,
    };
    hits.write(Damage { amount: b.s.damage(k), cause });
    sound.write(PlaySound::new("hit").at(pos).speed(1.4));
}

/// Place the body, step the legs, and pose bones, fangs and hurt flashes.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn draw(
    time: Res<Time>,
    book: Res<SpiderBook>,
    (world, blocks): (Res<World>, Res<Blocks>),
    mut q: Query<(&mut Body, &mut Transform, Has<Emerging>), (Without<Bone>, Without<Fang>)>,
    mut bones: Query<(&Bone, &mut Transform), Without<Fang>>,
    mut fangs: Query<(&Fang, &mut Transform), Without<Bone>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let dt = time.delta_secs().min(STEP_MAX);
    let solid = solid_fn(&world, &blocks);
    for (mut b, mut tf, emerging) in &mut q {
        let k = &book.0.kinds[b.kind];
        if emerging {
            // Rising out of a portal: the portal moves it; the crawler follows.
            b.s.c.pos = tf.translation;
        }
        // Keep the body's shell out of blocks (in corners and on the way round edges).
        let shell: Vec<Vec3> = SHELL.iter().map(|p| *p * k.size).collect();
        let want = crawler::clearance(&solid, legs::Frame { pos: b.s.c.pos, rot: b.s.c.rot }, &shell, 0.6 * k.size);
        b.lift = b.lift.lerp(want, 1.0 - (-20.0 * dt).exp());
        let frame = legs::Frame { pos: b.s.c.pos + b.lift, rot: b.s.c.rot };
        tf.translation = frame.pos;
        tf.rotation = b.s.c.rot;
        let falling = b.s.c.falling;
        let vel = b.s.c.vel;
        let Body { legs: ls, specs, .. } = &mut *b;
        if falling {
            legs::dangle(ls, specs, frame, dt);
        } else {
            legs::step(ls, specs, frame, vel, gait(k), dt, &solid);
        }
        let want = if matches!(b.s.mode, Mode::Windup | Mode::Drop | Mode::Leap) { 1.0 } else { 0.0 };
        b.rear += (want - b.rear) * (1.0 - (-14.0 * dt).exp());
        if b.flash > 0.0 {
            b.flash = (b.flash - dt).max(0.0);
            let f = b.flash / HURT_FLASH;
            if let Some(mut m) = materials.get_mut(&b.mat) {
                m.base_color = b.base.mix(&Color::srgb(0.9, 0.12, 0.1), f);
            }
        }
    }
    for (bone, mut tf) in &mut bones {
        let Ok((b, root, _)) = q.get(bone.spider) else { continue };
        let k = &book.0.kinds[b.kind];
        let spec = &b.specs[bone.leg];
        let leg = &b.legs[bone.leg];
        let frame = legs::Frame { pos: root.translation, rot: root.rotation };
        let up = frame.up();
        let hip = frame.at(spec.hip);
        let mut foot = leg.foot;
        // Rearing up: the front pair lift high and forward.
        if bone.leg % 4 == 0 {
            let side = if bone.leg < 4 { -1.0 } else { 1.0 };
            let raised = frame.at(Vec3::new(side * 0.32, 0.55, -0.62) * k.size);
            foot = foot.lerp(raised, b.rear);
        }
        let j = legs::joints(spec, hip, foot, up);
        let inv = root.compute_affine().inverse();
        let local = |p: Vec3| inv.transform_point3(p);
        let thick = [0.075, 0.065, 0.045][usize::from(bone.part.min(2))] * k.size;
        *tf = match bone.part {
            0..=2 => {
                let (a, c) = (local(j[usize::from(bone.part)]), local(j[usize::from(bone.part) + 1]));
                let d = c - a;
                let len = d.length().max(1e-3);
                Transform::from_translation((a + c) / 2.0).with_rotation(Quat::from_rotation_arc(Vec3::Z, d / len)).with_scale(Vec3::new(thick, thick, len))
            }
            3 => Transform::from_translation(local(j[1])).with_scale(Vec3::splat(0.095 * k.size)),
            _ => Transform::from_translation(local(j[2])).with_scale(Vec3::splat(0.07 * k.size)),
        };
    }
    for (fang, mut tf) in &mut fangs {
        let Ok((b, ..)) = q.get(fang.spider) else { continue };
        let k = &book.0.kinds[b.kind];
        // Spread wide while rearing, snapping shut after the bite; a slow chew otherwise.
        let open = b.rear * 0.7 + (b.s.age * 3.0).sin().abs() * 0.08;
        tf.translation = Vec3::new(fang.side * 0.045, -0.02, -0.3) * k.size;
        tf.rotation = Quat::from_rotation_z(-fang.side * open) * Quat::from_rotation_x(-open * 0.6);
    }
}

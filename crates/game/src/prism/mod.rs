//! The void prism (kind in `assets/data/prism.ron`, pure rules in `rules`): a
//! floating double pyramid of the astral plane. It hovers off from you,
//! charges (glowing brighter, aim locked on you), fires a huge laser that
//! swings slowly after you and stops at the first solid block, then sinks to
//! your eye height to cool, the time to hit it.
//!
//! On the astral plane it comes once the threat level reaches the kind's
//! `threat` (7, "Dire"), one at a time, another `again` seconds after one falls.
//! It goes when the visit ends. Ctrl+Shift+L (Cmd on a Mac) or the dev menu's
//! Creatures tab puts one ahead of you. Not saved.
//!
//! Screenshots: `BLOCKGAME_PRISM=drift|charge|fire|cool` holds one still ahead
//! of the camera in that state (firing past you).

pub mod rules;

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use voxel::BlockPos;

use crate::portal::{Emerging, Lie, OpenPortal};
use crate::blocks::Blocks;
use crate::camera::FlyCamera;
use crate::combat::ahead_of;
use crate::combat::feel::Impact;
use crate::creatures::brain::Rng;
use crate::interact::{Aimed, InteractSet, Strike, Swung};
use crate::player::{Damage, DamageCause, MoveMode, Player};
use crate::sound::PlaySound;
use crate::station::particles::{Burst, BurstKind};
use crate::survival::Survival;
use crate::world::World;
use rules::{Event, Mode, Prism, PrismKind};

/// Seconds a hurt prism flashes.
const HURT_FLASH: f32 = 0.25;
/// Your body for the beam: height and half width.
const YOU_HEIGHT: f32 = 1.8;
const YOU_HALF: f32 = 0.3;
/// The beam's damage lands this often (seconds).
const BEAM_TICK: f32 = 0.25;
/// Astral prisms this far from you go.
const LOST_AT: f32 = 160.0;
/// Longest step in one frame.
const STEP_MAX: f32 = 1.0 / 20.0;
/// Tags its fall on the astral plane (`astral::slain` rolls the loot).
const SLAIN_TAG: u32 = crate::astral::TAG | 0x50;

pub struct PrismPlugin;

impl Plugin for PrismPlugin {
    fn build(&self, app: &mut App) {
        let kind = rules::load(include_str!("../../../../assets/data/prism.ron")).unwrap_or_else(|e| panic!("prism.ron: {e}"));
        app.insert_resource(PrismBook { kind })
            .insert_resource(PrismDice(Rng(0x0907_A1D5_5EED)))
            .add_message::<SpawnPrism>()
            .add_systems(crate::menu::GameStartup, setup)
            .add_systems(crate::menu::GameUpdate, aim.after(crate::creatures::aim).after(crate::player::PlayerSet).before(InteractSet))
            .add_systems(crate::menu::GameUpdate, (spawn_key, pose, arrive, spawn, take_hits, think, draw).chain().after(InteractSet));
    }
}

/// Put a prism at `at` (a point in the air).
#[derive(Message, Debug, Clone, Copy)]
pub struct SpawnPrism {
    pub at: Vec3,
    /// Health and damage scale.
    pub boost: f32,
    /// Part of an astral visit (it goes when the visit ends, and its fall rolls the visit's loot).
    pub astral: bool,
}

#[derive(Resource)]
pub struct PrismBook {
    pub kind: PrismKind,
}

#[derive(Resource)]
struct PrismDice(Rng);

/// Meshes and the materials every prism shares.
#[derive(Resource)]
struct Kit {
    body: Handle<Mesh>,
    cube: Handle<Mesh>,
    ball: Handle<Mesh>,
    tube: Handle<Mesh>,
    seam: Handle<StandardMaterial>,
    core: Handle<StandardMaterial>,
    glow: Handle<StandardMaterial>,
    sight: Handle<StandardMaterial>,
}

/// One prism: its rules state and how it's drawn.
#[derive(Component)]
pub struct Pyramid {
    pub p: Prism,
    /// The visit it belongs to (`Astral::visits`), if it came with one.
    visit: Option<u32>,
    mat: Handle<StandardMaterial>,
    base: Color,
    flash: f32,
    /// Its spin about the upright axis (radians).
    spin: f32,
    /// Seconds until the beam's next damage.
    tick: f32,
    /// The beam's length this frame (to the first solid block).
    reach: f32,
    /// The beam's parts (world space, not children, so the spin doesn't turn them).
    core: Entity,
    glow: Entity,
    sight: Entity,
}

/// The glowing orb at its middle that swells while it charges.
#[derive(Component)]
struct Orb {
    owner: Entity,
}

/// Its light.
#[derive(Component)]
struct Shine {
    owner: Entity,
}

/// The prisms are held still for screenshots (`BLOCKGAME_PRISM`).
#[derive(Resource)]
struct Posed;

fn rgb(c: (f32, f32, f32)) -> Color {
    Color::srgb(c.0, c.1, c.2)
}

fn glowing(c: (f32, f32, f32), strength: f32, alpha: f32) -> StandardMaterial {
    let l = rgb(c).to_linear();
    StandardMaterial {
        base_color: rgb(c).with_alpha(alpha),
        emissive: LinearRgba::rgb(l.red * strength, l.green * strength, l.blue * strength),
        unlit: true,
        alpha_mode: if alpha < 1.0 { AlphaMode::Add } else { AlphaMode::Opaque },
        ..default()
    }
}

/// Two square pyramids base to base, `w` wide at the middle and `h` from tip to
/// tip, with flat faces.
fn double_pyramid(w: f32, h: f32) -> Mesh {
    let (r, t) = (w / 2.0, h / 2.0);
    let ring = [Vec3::new(r, 0.0, r), Vec3::new(r, 0.0, -r), Vec3::new(-r, 0.0, -r), Vec3::new(-r, 0.0, r)];
    let mut pos: Vec<[f32; 3]> = Vec::new();
    let mut nor: Vec<[f32; 3]> = Vec::new();
    for tip in [Vec3::Y * t, Vec3::NEG_Y * t] {
        for i in 0..4 {
            let (a, b) = (ring[i], ring[(i + 1) % 4]);
            // Wound counter-clockwise seen from outside.
            let out = a + b + tip;
            let (a, b) = if (b - a).cross(tip - a).dot(out) > 0.0 { (a, b) } else { (b, a) };
            let n = (b - a).cross(tip - a).normalize();
            for v in [a, b, tip] {
                pos.push(v.to_array());
                nor.push(n.to_array());
            }
        }
    }
    let n = pos.len();
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, nor)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, vec![[0.0f32, 0.0]; n])
        .with_inserted_indices(Indices::U32((0..n as u32).collect()))
}

fn setup(mut commands: Commands, book: Res<PrismBook>, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<StandardMaterial>>) {
    let k = &book.kind;
    commands.insert_resource(Kit {
        body: meshes.add(double_pyramid(k.width, k.height)),
        cube: meshes.add(Cuboid::new(1.0, 1.0, 1.0)),
        ball: meshes.add(Sphere::new(0.5).mesh().ico(2).expect("ico sphere")),
        tube: meshes.add(Cylinder::new(1.0, 1.0)),
        seam: materials.add(glowing(k.seam_color, 4.0, 1.0)),
        core: materials.add(glowing(k.beam_core, 12.0, 1.0)),
        glow: materials.add(glowing(k.beam_glow, 3.0, 0.35)),
        sight: materials.add(glowing(k.seam_color, 3.0, 0.5)),
    });
}

/// Build one prism.
fn build(commands: &mut Commands, kit: &Kit, materials: &mut Assets<StandardMaterial>, k: &PrismKind, p: Prism, visit: Option<u32>) -> Entity {
    let base = rgb(k.body_color);
    let mat = materials.add(StandardMaterial { base_color: base, emissive: base.to_linear() * 0.6, perceptual_roughness: 0.25, metallic: 0.2, ..default() });
    let hidden = |c: &mut Commands, m: &Handle<StandardMaterial>| c.spawn((Mesh3d(kit.tube.clone()), MeshMaterial3d(m.clone()), Transform::default(), Visibility::Hidden)).id();
    let core = hidden(commands, &kit.core);
    let glow = hidden(commands, &kit.glow);
    let sight = hidden(commands, &kit.sight);
    let at = p.pos;
    let e = commands
        .spawn((
            Pyramid { p, visit, mat: mat.clone(), base, flash: 0.0, spin: 0.0, tick: 0.0, reach: 0.0, core, glow, sight },
            Transform::from_translation(at),
            Visibility::default(),
            Name::new(k.name.clone()),
        ))
        .id();
    let (r, w) = (k.width / 2.0, k.width);
    commands.entity(e).with_children(|c| {
        c.spawn((Mesh3d(kit.body.clone()), MeshMaterial3d(mat)));
        // The glowing seam round its middle: four bars along the square's edges.
        for (x, z, sx, sz) in [(0.0, r, w, 0.12), (0.0, -r, w, 0.12), (r, 0.0, 0.12, w), (-r, 0.0, 0.12, w)] {
            c.spawn((Mesh3d(kit.cube.clone()), MeshMaterial3d(kit.seam.clone()), Transform::from_xyz(x, 0.0, z).with_scale(Vec3::new(sx + 0.12, 0.16, sz + 0.12))));
        }
        // Thin glowing edges from the seam's corners to both tips.
        let t = k.height / 2.0;
        for (cx, cz) in [(r, r), (r, -r), (-r, -r), (-r, r)] {
            for tip in [t, -t] {
                let from = Vec3::new(cx, 0.0, cz);
                let to = Vec3::Y * tip;
                let mid = (from + to) / 2.0;
                let rot = Quat::from_rotation_arc(Vec3::Y, (to - from).normalize());
                c.spawn((Mesh3d(kit.cube.clone()), MeshMaterial3d(kit.seam.clone()), Transform::from_translation(mid).with_rotation(rot).with_scale(Vec3::new(0.07, (to - from).length(), 0.07))));
            }
        }
    });
    // The orb and light don't spin with the body; they sit at its middle.
    commands.spawn((Orb { owner: e }, Mesh3d(kit.ball.clone()), MeshMaterial3d(kit.core.clone()), Transform::from_translation(at).with_scale(Vec3::ZERO)));
    commands.spawn((Shine { owner: e }, PointLight { color: rgb(k.seam_color), intensity: 0.0, range: 30.0, ..default() }, Transform::from_translation(at)));
    e
}

#[allow(clippy::too_many_arguments)]
fn spawn(mut commands: Commands, mut msgs: MessageReader<SpawnPrism>, book: Res<PrismBook>, kit: Option<Res<Kit>>, astral: Res<crate::astral::Astral>, mut dice: ResMut<PrismDice>, mut materials: ResMut<Assets<StandardMaterial>>, mut open: MessageWriter<OpenPortal>) {
    let Some(kit) = kit else { return };
    let k = &book.kind;
    for m in msgs.read() {
        let p = Prism::new(k, m.at, m.boost, dice.0.unit() * std::f32::consts::TAU);
        let at = p.pos;
        let e = build(&mut commands, &kit, &mut materials, k, p, m.astral.then_some(astral.visits));
        // In the air: it comes up through a flat portal.
        open.write(OpenPortal { centre: at, lie: Lie::Flat, size: Vec2::splat(k.width.max(k.height) * 1.3), hold: crate::portal::rules::spawn_hold() });
        commands.entity(e).insert(Emerging::new(at, k.height * 1.05));
    }
}

/// Ctrl+Shift+L (Cmd+Shift+L): one 14 blocks ahead.
fn spawn_key(keys: Res<ButtonInput<KeyCode>>, book: Res<PrismBook>, cam: Single<&Transform, With<FlyCamera>>, mut spawn: MessageWriter<SpawnPrism>) {
    let held = |a, b| keys.pressed(a) || keys.pressed(b);
    let combo = (held(KeyCode::ControlLeft, KeyCode::ControlRight) || held(KeyCode::SuperLeft, KeyCode::SuperRight)) && held(KeyCode::ShiftLeft, KeyCode::ShiftRight);
    if book.kind.enabled && combo && keys.just_pressed(KeyCode::KeyL) {
        spawn.write(ahead(&cam, 14.0));
    }
}

/// A prism `dist` blocks ahead of the camera, a little above eye height.
pub fn ahead(cam: &Transform, dist: f32) -> SpawnPrism {
    let fwd = cam.forward().as_vec3();
    let flat = Vec3::new(fwd.x, 0.0, fwd.z).normalize_or(Vec3::NEG_Z);
    SpawnPrism { at: cam.translation + flat * dist + Vec3::Y * 2.5, boost: 1.0, astral: false }
}

/// `BLOCKGAME_PRISM=drift|charge|fire|cool`: one held still ahead of the camera.
fn pose(mut commands: Commands, mut done: Local<bool>, book: Res<PrismBook>, kit: Option<Res<Kit>>, player: Res<Player>, cam: Single<&Transform, With<FlyCamera>>, mut materials: ResMut<Assets<StandardMaterial>>) {
    if *done {
        return;
    }
    let Some(arg) = std::env::var("BLOCKGAME_PRISM").ok() else {
        *done = true;
        return;
    };
    let Some(kit) = kit else { return };
    if !player.ready {
        return;
    }
    *done = true;
    let k = &book.kind;
    let mode = match arg.as_str() {
        "charge" => Mode::Charge,
        "fire" => Mode::Fire,
        "cool" => Mode::Cool,
        _ => Mode::Drift,
    };
    let m = ahead(&cam, 16.0);
    let mut p = Prism::new(k, m.at + cam.right().as_vec3() * 3.0, 1.0, 0.0);
    p.mode = mode;
    p.timer = if mode == Mode::Charge { k.charge * 0.2 } else { 1.0 };
    // Firing past you, off to your left and down into the ground.
    let past = cam.translation - cam.right().as_vec3() * 5.0 - Vec3::Y * 3.0 + cam.forward().as_vec3() * 2.0;
    p.aim = (past - p.pos).normalize();
    build(&mut commands, &kit, &mut materials, k, p, None);
    commands.insert_resource(Posed);
}

/// On the astral plane: one comes in from the open air once the threat is high enough.
#[allow(clippy::too_many_arguments)]
fn arrive(
    astral: Res<crate::astral::Astral>,
    data: Res<crate::astral::Data>,
    book: Res<PrismBook>,
    player: Res<Player>,
    (world, blocks): (Res<World>, Res<Blocks>),
    prisms: Query<&Pyramid>,
    mut dice: ResMut<PrismDice>,
    mut spawn: MessageWriter<SpawnPrism>,
    // (visit, how many were about last frame, seconds into the visit the last one fell)
    mut seen: Local<(u32, u32, Option<f32>)>,
) {
    let Some(v) = &astral.visit else {
        *seen = (astral.visits, 0, None);
        return;
    };
    if seen.0 != astral.visits {
        *seen = (astral.visits, 0, None);
    }
    let live = prisms.iter().filter(|p| p.visit == Some(astral.visits)).count() as u32;
    if live < seen.1 {
        seen.2 = Some(v.seconds);
    }
    seen.1 = live;
    if !player.ready || !crate::astral::in_astral(player.pos) {
        return;
    }
    let k = &book.kind;
    let (threat, _) = crate::astral::rules::threat(v.seconds);
    if !rules::due(k, threat, live, seen.2.map(|t| v.seconds - t)) {
        return;
    }
    let clear = |c: Vec3| {
        (-1..=1).all(|dx| (-2..=2).all(|dy| (-1..=1).all(|dz| world.block(BlockPos::from_world((c + Vec3::new(dx as f32, dy as f32, dz as f32) * 1.5).to_array())).is_some_and(|b| !blocks.registry.get(b).solid))))
    };
    for _ in 0..12 {
        let a = dice.0.unit() * std::f32::consts::TAU;
        let r = dice.0.range(k.near, k.far);
        let at = player.pos + Vec3::new(a.cos() * r, k.hover + dice.0.range(0.0, 3.0), a.sin() * r);
        if clear(at) {
            let p = crate::astral::rules::pressure(v.seconds);
            spawn.write(SpawnPrism { at, boost: data.0.strength(v.chain) * p.boost, astral: true });
            // Counted as live from now, so only one comes per frame.
            seen.1 += 1;
            return;
        }
    }
}

/// Point at a prism to hit it with a fist or tool (`Strike`).
fn aim(book: Res<PrismBook>, cam: Single<&Transform, With<FlyCamera>>, mode: Res<MoveMode>, prisms: Query<(Entity, &Pyramid)>, mut aimed: ResMut<Aimed>) {
    let origin = cam.translation;
    let dir = cam.forward().as_vec3();
    let reach = if *mode == MoveMode::Fly { crate::interact::FLY_REACH } else { crate::interact::REACH };
    let k = &book.kind;
    let half = Vec3::new(k.width * 0.5, k.height * 0.5, k.width * 0.5);
    for (e, py) in &prisms {
        if let Some(t) = crate::interact::ray_box(origin, dir, py.p.pos - half, py.p.pos + half)
            && t <= reach
            && t < aimed.dist
        {
            *aimed = Aimed { entity: Some(e), dist: t };
        }
    }
}

/// Blows chip it; enough of them shatter it.
#[allow(clippy::too_many_arguments)]
fn take_hits(
    mut commands: Commands,
    mut strikes: MessageReader<Strike>,
    mut swung: MessageReader<Swung>,
    aimed: Res<Aimed>,
    book: Res<PrismBook>,
    mut prisms: Query<(Entity, &mut Pyramid)>,
    orbs: Query<(Entity, &Orb)>,
    shines: Query<(Entity, &Shine)>,
    (mut sound, mut bursts, mut impact): (MessageWriter<PlaySound>, MessageWriter<Burst>, MessageWriter<Impact>),
    (mut slain, mut gain): (MessageWriter<crate::combat::FoeSlain>, MessageWriter<crate::progress::GainXp>),
) {
    let k = &book.kind;
    let mut blows: Vec<(Entity, f32)> = strikes.read().filter(|s| prisms.contains(s.entity)).map(|s| (s.entity, s.damage)).collect();
    for s in swung.read() {
        let mut hit_aimed = false;
        for (e, py) in &prisms {
            let to = py.p.pos - s.origin;
            if Vec3::new(to.x, 0.0, to.z).length() <= s.reach + k.width / 2.0 && to.y.abs() <= 2.2 + k.height / 2.0 && ahead_of(s.dir, to, s.arc) {
                hit_aimed |= aimed.entity == Some(e);
                blows.push((e, s.damage));
            }
        }
        if !hit_aimed
            && let Some(e) = aimed.entity
            && prisms.contains(e)
            && aimed.dist <= s.reach
        {
            blows.push((e, s.damage));
        }
    }
    for (e, damage) in blows {
        let Ok((_, mut py)) = prisms.get_mut(e) else { continue };
        if py.p.health <= 0.0 {
            continue;
        }
        let at = py.p.pos;
        let dead = py.p.hit(damage);
        py.flash = HURT_FLASH;
        impact.write(Impact { strength: if dead { 1.0 } else { 0.55 } });
        bursts.write(Burst::new(at, BurstKind::AstralMote, if dead { 40 } else { 10 }));
        sound.write(PlaySound::new("prism_hurt").at(at).speed(if dead { 0.6 } else { 1.0 }).gain(if dead { 1.4 } else { 1.0 }));
        if dead {
            gain.write(crate::progress::GainXp { xp: k.xp, why: "kill".into() });
            if py.visit.is_some() {
                slain.write(crate::combat::FoeSlain { tag: SLAIN_TAG, at });
            }
            remove(&mut commands, e, &py, &orbs, &shines);
        }
    }
}

fn remove(commands: &mut Commands, e: Entity, py: &Pyramid, orbs: &Query<(Entity, &Orb)>, shines: &Query<(Entity, &Shine)>) {
    for part in [py.core, py.glow, py.sight] {
        commands.entity(part).despawn();
    }
    for (o, orb) in orbs {
        if orb.owner == e {
            commands.entity(o).despawn();
        }
    }
    for (s, shine) in shines {
        if shine.owner == e {
            commands.entity(s).despawn();
        }
    }
    commands.entity(e).despawn();
}

/// Hover, charge, fire and cool; the beam stops at blocks and burns you.
#[allow(clippy::too_many_arguments)]
fn think(
    mut commands: Commands,
    time: Res<Time>,
    book: Res<PrismBook>,
    (world, blocks): (Res<World>, Res<Blocks>),
    player: Res<Player>,
    mode: Res<MoveMode>,
    astral: Res<crate::astral::Astral>,
    survival: Res<Survival>,
    mut prisms: Query<(Entity, &mut Pyramid), Without<Emerging>>,
    orbs: Query<(Entity, &Orb)>,
    shines: Query<(Entity, &Shine)>,
    (mut sound, mut bursts, mut hits): (MessageWriter<PlaySound>, MessageWriter<Burst>, MessageWriter<Damage>),
    posed: Option<Res<Posed>>,
) {
    let k = &book.kind;
    let dt = time.delta_secs().min(STEP_MAX);
    let solid = |p: Vec3| world.block(BlockPos::from_world(p.to_array())).is_some_and(|b| blocks.registry.get(b).solid);
    let you = (*mode != MoveMode::Fly && survival.dead_for.is_none()).then_some(player.pos);
    for (e, mut py) in &mut prisms {
        // An astral prism goes with its visit, or when left far behind.
        if py.visit.is_some_and(|n| astral.visit.is_none() || astral.visits != n) || (py.visit.is_some() && py.p.pos.distance(player.pos) > LOST_AT) {
            remove(&mut commands, e, &py, &orbs, &shines);
            continue;
        }
        if posed.is_none() {
            let sfx = match py.p.step(k, dt, you, solid) {
                Some(Event::Charge) => Some(PlaySound::new("prism_charge").gain(1.2)),
                Some(Event::Fire) => Some(PlaySound::new("prism_beam").gain(1.6)),
                Some(Event::Cool) => Some(PlaySound::new("prism_hurt").speed(0.5).gain(0.6)),
                None => None,
            };
            if let Some(s) = sfx {
                sound.write(s.at(py.p.pos));
            }
        }
        // How far the beam (or the charging sight line) reaches: to the first solid block.
        let from = py.p.pos + py.p.aim * (k.width * 0.5);
        py.reach = voxel::raycast::raycast(from.to_array(), py.p.aim.to_array(), k.beam_range, |b: BlockPos| world.block(b).is_some_and(|id| blocks.registry.get(id).solid))
            .map(|h| {
                let min = Vec3::new(h.block.x as f32, h.block.y as f32, h.block.z as f32);
                crate::interact::ray_box(from, py.p.aim, min, min + Vec3::ONE).unwrap_or(k.beam_range)
            })
            .unwrap_or(k.beam_range);
        if !py.p.firing() || posed.is_some() {
            py.tick = 0.0;
            continue;
        }
        let end = from + py.p.aim * py.reach;
        if py.reach < k.beam_range && dice_roll(py.p.age) {
            bursts.write(Burst::new(end, BurstKind::Sparks, 4));
        }
        py.tick -= dt;
        if let Some(feet) = you
            && rules::beam_touches(from, py.p.aim, py.reach, k.beam_radius, feet, YOU_HEIGHT, YOU_HALF)
            && py.tick <= 0.0
        {
            py.tick = BEAM_TICK;
            hits.write(Damage { amount: py.p.dps(k) * BEAM_TICK, cause: DamageCause::Blunt });
        }
    }
}

/// Sparks where the beam strikes, about every other frame.
fn dice_roll(age: f32) -> bool {
    (age * 37.0).fract() < 0.5
}

/// Spin each prism, bob it, swell its orb while it charges, and lay out its beam.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn draw(
    time: Res<Time>,
    book: Res<PrismBook>,
    mut prisms: Query<(&mut Pyramid, &mut Transform), (Without<Orb>, Without<Shine>, Without<Emerging>)>,
    mut orbs: Query<(&Orb, &mut Transform), (Without<Pyramid>, Without<Shine>)>,
    mut shines: Query<(&Shine, &mut Transform, &mut PointLight), (Without<Pyramid>, Without<Orb>)>,
    mut parts: Query<(&mut Transform, &mut Visibility), (Without<Pyramid>, Without<Orb>, Without<Shine>)>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let k = &book.kind;
    let dt = time.delta_secs();
    for (mut py, mut tf) in &mut prisms {
        let spin = match py.p.mode {
            Mode::Drift => 0.6,
            Mode::Charge => 0.6 + 5.0 * (1.0 - py.p.timer / k.charge).clamp(0.0, 1.0),
            Mode::Fire => 6.0,
            Mode::Cool => 0.2,
        };
        py.spin += spin * dt;
        let bob = (py.p.age * 1.3).sin() * 0.15;
        tf.translation = py.p.pos + Vec3::Y * bob;
        tf.rotation = Quat::from_rotation_y(py.spin);
        if py.flash > 0.0 {
            py.flash = (py.flash - dt).max(0.0);
            let f = py.flash / HURT_FLASH;
            if let Some(mut m) = materials.get_mut(&py.mat) {
                m.base_color = py.base.mix(&Color::srgb(0.85, 0.95, 1.0), f);
            }
        }
        let from = py.p.pos + py.p.aim * (k.width * 0.5);
        let rot = Quat::from_rotation_arc(Vec3::Y, py.p.aim);
        let mid = from + py.p.aim * (py.reach / 2.0);
        // The beam: a bright core in a wide blue glow, pulsing a little.
        let pulse = 1.0 + (py.p.age * 30.0).sin() * 0.06;
        let firing = py.p.firing();
        let charge = if py.p.mode == Mode::Charge { (1.0 - py.p.timer / k.charge).clamp(0.0, 1.0) } else { 0.0 };
        for (part, radius, show) in [
            (py.core, k.beam_radius * 0.55 * pulse, firing),
            (py.glow, k.beam_radius * pulse, firing),
            // While charging, a thin sight line shows where it will fire.
            (py.sight, 0.04 + 0.06 * charge, py.p.mode == Mode::Charge),
        ] {
            if let Ok((mut ptf, mut vis)) = parts.get_mut(part) {
                *vis = if show { Visibility::Visible } else { Visibility::Hidden };
                *ptf = Transform::from_translation(mid).with_rotation(rot).with_scale(Vec3::new(radius, py.reach, radius));
            }
        }
    }
    for (orb, mut tf) in &mut orbs {
        let Ok((py, _)) = prisms.get(orb.owner) else { continue };
        let size = match py.p.mode {
            Mode::Charge => 0.3 + 1.2 * (1.0 - py.p.timer / k.charge).clamp(0.0, 1.0),
            Mode::Fire => 1.5,
            _ => 0.0,
        };
        tf.translation = py.p.pos + py.p.aim * (k.width * 0.5);
        tf.scale = Vec3::splat(size);
    }
    for (shine, mut tf, mut light) in &mut shines {
        let Ok((py, _)) = prisms.get(shine.owner) else { continue };
        tf.translation = py.p.pos;
        light.intensity = match py.p.mode {
            Mode::Drift | Mode::Cool => 40_000.0,
            Mode::Charge => 40_000.0 + 400_000.0 * (1.0 - py.p.timer / k.charge).clamp(0.0, 1.0),
            Mode::Fire => 900_000.0,
        };
    }
}

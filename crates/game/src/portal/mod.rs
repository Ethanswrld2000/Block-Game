//! Blue flame portals: whatever spawns comes out of one, and whatever dies
//! goes back into one.
//!
//! Portals open only in the astral plane (`worldgen::in_astral`). There a
//! fresh spawn (foes, wild creatures; not ones loaded from a save) gets an
//! `Emerging` and an `OpenPortal`: on the ground a ring of blue fire lies flat
//! where it will stand and it rises up out of it; in the air the ring stands
//! upright, facing you, and it comes out through it towards you. Foes keep
//! their eyes shut and don't move or fight until they are out
//! (`rules::awake`). In the regular world spawns just appear.
//!
//! A body that falls becomes a `Ragdoll` (`ragdoll::Fall`): it topples and
//! tumbles with the blow, its joints flop loose, and once it lies still it
//! goes: in the astral plane a flat portal opens under it and it sinks in
//! (shrinking and turning), then the portal shuts; in the regular world it
//! sinks into the ground. Bodies that fall into the void are just removed.
//!
//! The ring is a quad drawn by `assets/shaders/portal.wesl` (`PortalMaterial`).
//!
//! Screenshots: `BLOCKGAME_PORTAL=rise:0.9` puts a Hollow Warden 7 blocks
//! along your look rising out of its portal and holds it that many seconds in;
//! `=fall:0.6` fells one and holds its portal that far into drawing it in.

pub mod ragdoll;
pub mod rules;

use bevy::light::NotShadowCaster;
use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, Face};
use bevy::shader::ShaderRef;
use voxel::BlockPos;

use crate::blocks::Blocks;
use crate::camera::FlyCamera;
use crate::npc::body::{self, Parts, Rig};
use crate::station::particles::{Burst, BurstKind};
use crate::world::World;
use ragdoll::Fall;

pub struct PortalPlugin;

impl Plugin for PortalPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(MaterialPlugin::<PortalMaterial>::default())
            .add_message::<OpenPortal>()
            .add_systems(
                crate::menu::GameUpdate,
                (held_shot.run_if(|| std::env::var_os("BLOCKGAME_PORTAL").is_some()), emerge, tumble, limp_rigs, limp_boxes, open_portals, burn)
                    .chain()
                    .after(crate::combat::FallSet)
                    .after(crate::creatures::CreatureSet),
            );
    }
}

/// The ring's material (see the module notes).
pub type PortalMaterial = ExtendedMaterial<StandardMaterial, PortalExtension>;

#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
pub struct PortalExtension {
    /// x = how far open, y = clock, z = pixels across, w = seed.
    #[uniform(100)]
    pub look: Vec4,
}

impl MaterialExtension for PortalExtension {
    fn fragment_shader() -> ShaderRef {
        "shaders/portal.wesl".into()
    }
}

/// Which way a portal stands.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Lie {
    /// Standing on the ground, its face turned to `yaw` (as a body's yaw).
    Upright { yaw: f32 },
    /// Lying flat in the air.
    Flat,
}

/// Open a portal: `centre` of the ring, `size` across (width, height; a flat
/// one uses the width), held open `hold` seconds once open.
#[derive(Message, Debug, Clone, Copy)]
pub struct OpenPortal {
    pub centre: Vec3,
    pub lie: Lie,
    pub size: Vec2,
    pub hold: f32,
}

/// An open portal.
#[derive(Component)]
pub struct Portal {
    t: f32,
    hold: f32,
    size: Vec2,
    lie: Lie,
    mat: Handle<PortalMaterial>,
    light: Entity,
    flames: f32,
}

/// Coming out of a portal: from `at + from` to `at` (feet).
/// While it has this, foes and creatures don't think or move.
#[derive(Component, Debug)]
pub struct Emerging {
    t: f32,
    at: Vec3,
    from: Vec3,
}

impl Emerging {
    /// Rise to `at` from `depth` below it (pair it with an `OpenPortal`).
    pub fn new(at: Vec3, depth: f32) -> Self {
        Self { t: 0.0, at, from: Vec3::NEG_Y * depth }
    }

    /// Come to `at` from `from` away (pair it with an `OpenPortal`).
    pub fn out_of(at: Vec3, from: Vec3) -> Self {
        Self { t: 0.0, at, from }
    }

    /// Already there, eyes open (no portal: the regular world).
    pub fn there(at: Vec3) -> Self {
        Self { t: rules::RISE_FROM + rules::RISE + rules::WAKE, at, from: Vec3::ZERO }
    }
}

/// A fallen body: tumbling, lying, then drawn into a portal.
#[derive(Component)]
pub struct Ragdoll {
    pub fall: Fall,
    /// A box creature's legs, flopping (none for jointed bodies).
    pub boxes: Vec<LooseBox>,
    scale: Vec3,
    swallow: Option<Swallow>,
}

impl Ragdoll {
    pub fn new(fall: Fall, scale: Vec3, boxes: Vec<LooseBox>) -> Self {
        Self { fall, boxes, scale, swallow: None }
    }
}

/// One loose box of a creature's model: where it sits, its own turn, the
/// point it swings about and which of the fall's joints moves it.
#[derive(Debug, Clone, Copy)]
pub struct LooseBox {
    pub part: Entity,
    pub offset: Vec3,
    pub rot: Quat,
    pub pivot: Vec3,
    pub limb: usize,
    pub sign: f32,
}

struct Swallow {
    t: f32,
    from: Vec3,
    centre: Vec3,
    /// Into a portal (the astral plane), or just down into the ground.
    portal: bool,
}

/// How far a body sinks into the ground where there's no portal.
const SINK: f32 = 0.9;

/// How big a portal is for a body `height` tall and `width` wide.
pub fn size_for(height: f32, width: f32) -> Vec2 {
    Vec2::new((width * 2.6).max(1.6), height * 1.6)
}

/// Where an upright portal's centre goes so its hole's bottom is at the feet.
fn upright_centre(feet: Vec3, size: Vec2) -> Vec3 {
    feet + Vec3::Y * size.y * 0.31
}

/// Bring something in through a portal: it will stand at `at` (feet),
/// facing `yaw`. Ground within 4 blocks below: a flat portal on the ground
/// and it rises out of it (feet put on the ground); else an upright one in
/// the air and it comes out through it. Returns where its feet end up and
/// the `Emerging` to insert. Outside the astral plane there's no portal: it
/// is just there.
pub fn arrive(world: &World, blocks: &Blocks, at: Vec3, height: f32, width: f32, yaw: f32, open: &mut MessageWriter<OpenPortal>) -> (Vec3, Emerging) {
    arrive_scaled(world, blocks, at, height, width, yaw, 1.0, open)
}

/// `arrive` with the portal made `scale` times bigger (a big foe, such as a
/// long flier, that needs a wider ring than its body's box).
#[allow(clippy::too_many_arguments)]
pub fn arrive_scaled(world: &World, blocks: &Blocks, at: Vec3, height: f32, width: f32, yaw: f32, scale: f32, open: &mut MessageWriter<OpenPortal>) -> (Vec3, Emerging) {
    if !worldgen::in_astral(at.x.floor() as i32, at.z.floor() as i32) {
        return (at, Emerging::there(at));
    }
    let solid = |y: i32| world.block(BlockPos::new(at.x.floor() as i32, y, at.z.floor() as i32)).is_some_and(|b| blocks.registry.get(b).solid);
    let top = (at.y - 0.01).floor() as i32;
    let ground = (0..=4).map(|d| top - d).find(|y| solid(*y));
    let size = size_for(height, width) * scale;
    let hold = rules::spawn_hold();
    match ground {
        Some(y) => {
            let feet = Vec3::new(at.x, y as f32 + 1.0, at.z);
            open.write(OpenPortal { centre: feet + Vec3::Y * 0.04, lie: Lie::Flat, size: Vec2::splat(size.x.max(height * 1.1)), hold });
            (feet, Emerging::new(feet, height * 1.05))
        }
        None => {
            // Standing in the air facing you; it steps out from behind it.
            open.write(OpenPortal { centre: upright_centre(at, size), lie: Lie::Upright { yaw }, size, hold });
            let behind = Quat::from_rotation_y(yaw) * Vec3::Z;
            (at, Emerging::out_of(at, behind * (width + 1.2)))
        }
    }
}

/// `BLOCKGAME_PORTAL=rise:<s>|fall:<s>`: what to hold, and how far in.
fn hold() -> Option<(bool, f32)> {
    let v = std::env::var("BLOCKGAME_PORTAL").ok()?;
    let (what, t) = v.split_once(':').unwrap_or((&v, "0.8"));
    Some((what == "fall", t.parse().unwrap_or(0.8)))
}

/// For screenshots (`BLOCKGAME_PORTAL`): a foe ahead, rising or felled.
fn held_shot(
    player: Res<crate::player::Player>,
    mode: Res<crate::player::MoveMode>,
    book: Res<crate::combat::FoeBook>,
    cam: Single<&Transform, (With<FlyCamera>, Without<Ragdoll>)>,
    mut spawn: MessageWriter<crate::combat::SpawnFoe>,
    mut foes: Query<&mut crate::combat::Foe>,
    mut done: Local<u8>,
) {
    let Some((fall, _)) = hold() else { return };
    if !player.ready && *mode != crate::player::MoveMode::Fly {
        return;
    }
    match *done {
        0 => {
            let Some(kind) = book.kinds.iter().position(|k| k.name == "hollow") else { return };
            // Where you look, 7 blocks out (it lands on the ground below if any).
            let at = cam.translation + cam.forward().as_vec3() * 7.0;
            spawn.write(crate::combat::SpawnFoe { portal: !fall, ..crate::combat::SpawnFoe::new(kind, at) });
            *done = 1;
        }
        1..=20 => *done += 1,
        21 if fall => {
            for mut f in &mut foes {
                f.health = 0.0;
            }
            *done = 22;
        }
        _ => {}
    }
}

/// Spawns rise; a foe's eyes open once it's out.
fn emerge(mut commands: Commands, time: Res<Time>, mut q: Query<(Entity, &mut Transform, &mut Emerging, Option<&mut Rig>)>) {
    let dt = time.delta_secs().min(0.05);
    let held = hold().filter(|h| !h.0).map(|h| h.1);
    for (e, mut tf, mut em, rig) in &mut q {
        em.t += dt;
        if let Some(h) = held {
            em.t = em.t.min(h);
        }
        tf.translation = em.at + em.from * (1.0 - rules::rise(em.t));
        let awake = rules::awake(em.t);
        if let Some(mut rig) = rig {
            rig.shut = !awake;
        }
        if awake {
            commands.entity(e).remove::<Emerging>();
        }
    }
}

/// Is this cell solid (unloaded counts as solid, so nothing falls out of the world's edge)?
fn solid(world: &World, blocks: &Blocks, c: IVec3) -> bool {
    world.block(BlockPos::new(c.x, c.y, c.z)).is_none_or(|b| blocks.registry.get(b).solid)
}

/// Fallen bodies tumble and settle; settled ones open a portal and are drawn in.
#[allow(clippy::too_many_arguments)]
fn tumble(
    mut commands: Commands,
    time: Res<Time>,
    (world, blocks): (Res<World>, Res<Blocks>),
    mut q: Query<(Entity, &mut Transform, &mut Ragdoll)>,
    mut open: MessageWriter<OpenPortal>,
    mut bursts: MessageWriter<Burst>,
) {
    let dt = time.delta_secs().min(0.05);
    if dt <= 0.0 {
        return;
    }
    for (e, mut tf, mut r) in &mut q {
        let r = &mut *r;
        if r.swallow.is_none() {
            // Over the void it just falls away.
            if r.fall.feet.y < (worldgen::WORLD_FLOOR - 40) as f32 {
                commands.entity(e).despawn();
                continue;
            }
            let fell_far = !r.fall.grounded && r.fall.age >= ragdoll::GIVE_UP;
            if fell_far {
                // Still falling (off an island): keep tumbling down until it's gone.
                r.fall.step(dt, |_| false);
            } else {
                r.fall.step(dt, |c| solid(&world, &blocks, c));
            }
            tf.translation = r.fall.root();
            tf.rotation = r.fall.rotation();
            if r.fall.settled() && r.fall.grounded {
                // In the astral plane a portal opens flat under the body;
                // elsewhere it sinks into the ground.
                let mid = r.fall.middle();
                let ground = Vec3::new(mid.x, r.fall.feet.y, mid.z);
                let portal = worldgen::in_astral(ground.x.floor() as i32, ground.z.floor() as i32);
                if portal {
                    let across = (r.fall.height * 1.35).max((r.fall.depth * 4.0 * 2.6).max(1.6));
                    open.write(OpenPortal { centre: ground + Vec3::Y * 0.04, lie: Lie::Flat, size: Vec2::splat(across), hold: rules::swallow_hold() });
                }
                r.swallow = Some(Swallow { t: 0.0, from: mid, centre: ground - Vec3::Y * 0.6, portal });
            }
            continue;
        }
        let Some(s) = r.swallow.as_mut() else { continue };
        s.t += dt;
        if let Some((true, h)) = hold() {
            s.t = s.t.min(h);
        }
        let k = rules::suck(s.t);
        if !s.portal {
            // No portal: down into the ground, slowly, then gone.
            tf.translation = r.fall.root() - Vec3::Y * SINK * k.cbrt();
            if k >= 1.0 {
                commands.entity(e).despawn();
            }
            continue;
        }
        let mid = s.from.lerp(s.centre, (k * 1.6).min(1.0));
        let shrink = 1.0 - k;
        let rot = Quat::from_rotation_y(k * k * 9.0) * r.fall.rotation();
        tf.rotation = rot;
        tf.scale = r.scale * shrink.max(0.001);
        tf.translation = mid - rot * (Vec3::Y * r.fall.height * 0.5 * shrink);
        if k > 0.0 && (s.t * 20.0) as u32 != ((s.t - dt) * 20.0) as u32 {
            bursts.write(Burst::new(mid, BurstKind::Wisp, 2));
        }
        if k >= 1.0 {
            commands.entity(e).despawn();
        }
    }
}

/// Jointed bodies (foes) hang limp from the fall's joints.
fn limp_rigs(time: Res<Time>, mut q: Query<(&Ragdoll, &mut Rig)>, mut parts: Parts) {
    let dt = time.delta_secs();
    for (r, mut rig) in &mut q {
        rig.flash = (rig.flash - dt / crate::combat::HURT_FLASH).max(0.0);
        body::go_limp(&mut rig, &mut parts, &r.fall.limp());
    }
}

/// Box creatures' legs flop about where they hang from.
fn limp_boxes(q: Query<&Ragdoll>, mut tfs: Query<&mut Transform, Without<Ragdoll>>) {
    for r in &q {
        for b in &r.boxes {
            let Ok(mut tf) = tfs.get_mut(b.part) else { continue };
            let rot = Quat::from_rotation_x(r.fall.limbs[b.limb].a * b.sign);
            tf.translation = b.pivot + rot * (b.offset - b.pivot);
            tf.rotation = rot * b.rot;
        }
    }
}

/// How the ring's quad is turned.
fn turn_of(lie: Lie) -> Quat {
    match lie {
        Lie::Upright { yaw } => Quat::from_rotation_y(yaw),
        Lie::Flat => Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2),
    }
}

fn open_portals(
    mut commands: Commands,
    mut asked: MessageReader<OpenPortal>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<PortalMaterial>>,
    mut quad: Local<Option<Handle<Mesh>>>,
    mut seed: Local<f32>,
) {
    for p in asked.read() {
        let mesh = quad.get_or_insert_with(|| meshes.add(Rectangle::new(1.0, 1.0))).clone();
        *seed = (*seed + 17.31) % 97.0;
        let size = match p.lie {
            Lie::Upright { .. } => p.size,
            Lie::Flat => Vec2::splat(p.size.x),
        };
        let mat = mats.add(PortalMaterial {
            base: StandardMaterial { unlit: true, alpha_mode: AlphaMode::Blend, double_sided: true, cull_mode: None::<Face>, ..default() },
            extension: PortalExtension { look: Vec4::new(0.0, 0.0, (size.x.max(size.y) * 16.0).round(), *seed) },
        });
        let light = commands
            .spawn((
                PointLight { intensity: 0.0, range: 9.0, color: Color::srgb(0.35, 0.6, 1.0), shadow_maps_enabled: false, ..default() },
                Transform::from_translation(p.centre),
            ))
            .id();
        commands.spawn((
                Mesh3d(mesh),
                MeshMaterial3d(mat.clone()),
                Transform::from_translation(p.centre).with_rotation(turn_of(p.lie)).with_scale(Vec3::new(size.x, size.y, 1.0)),
                NotShadowCaster,
                Portal { t: 0.0, hold: p.hold, size, lie: p.lie, mat, light, flames: 0.0 },
            ));
    }
}

/// Portals open, hold and shut; blue flames lick up off their rims.
fn burn(
    mut commands: Commands,
    time: Res<Time>,
    mut q: Query<(Entity, &Transform, &mut Portal)>,
    mut mats: ResMut<Assets<PortalMaterial>>,
    mut lights: Query<&mut PointLight>,
    mut bursts: MessageWriter<Burst>,
) {
    let dt = time.delta_secs();
    let clock = time.elapsed_secs_wrapped();
    let held = hold().map(|h| h.1);
    for (e, tf, mut p) in &mut q {
        p.t += dt;
        if let Some(h) = held {
            p.t = p.t.min(h);
        }
        let Some(open) = rules::openness(p.t, p.hold) else {
            commands.entity(e).despawn();
            commands.entity(p.light).despawn();
            continue;
        };
        if let Some(mut m) = mats.get_mut(&p.mat) {
            m.extension.look.x = open;
            m.extension.look.y = clock;
        }
        if let Ok(mut l) = lights.get_mut(p.light) {
            l.intensity = 90_000.0 * open.clamp(0.0, 1.0);
        }
        // Wisps of blue flame off the rim, more while it's wide open.
        p.flames -= dt * 26.0 * open.clamp(0.0, 1.0);
        while p.flames <= 0.0 {
            p.flames += 1.0;
            let a = (p.t * 7.3 + p.flames * 2.1).sin() * std::f32::consts::PI + p.t * 3.0;
            let rim = Vec3::new(a.cos() * 0.31 * p.size.x, a.sin() * 0.31 * p.size.y, 0.0) * open;
            let at = tf.translation + turn_of(p.lie) * rim;
            bursts.write(Burst::new(at, BurstKind::Wisp, 1));
        }
    }
}

//! Creatures: swamp animals, night hunters, barrow wights, ancestral spirits
//! and critters. Kinds come from `assets/data/creatures.ron`; the rules that
//! need no Bevy live in `data` and `brain`.
//!
//! Creatures spawn in a ring around you (animals by day, hunters and spirits
//! at night, wights when you come near a barrow) and despawn when you leave.
//! Left click hits the creature under the crosshair with what you hold
//! (items have a `damage`); its drops fall to the ground.
//!
//! Spirits drift through walls at night and touch you with cold (Fatigue).
//! They will not come within a few blocks of a torch, placed or held, and
//! fade away at dawn.
//!
//! Critters (birds, frogs, insects) are creatures too, with `temper: Critter`;
//! they have their own spawner and movement in `critters`.

pub mod brain;
pub mod critters;
pub mod data;
pub mod saved;
pub mod skin;

use std::collections::HashMap;

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use voxel::BlockPos;

use crate::blocks::Blocks;
use crate::camera::FlyCamera;
use crate::clock::WorldClock;
use crate::interact::{Aimed, InteractSet, Strike, Wielded};
use crate::inventory::grid::Stack;
use crate::items::Items;
use crate::player::{Damage, MoveMode, Player};
use crate::survival::Survival;
use crate::torches::Torches;
use crate::world::{Generator, World};
use brain::Rng;
use data::{Kinds, Temper};


pub struct CreaturesPlugin;

impl Plugin for CreaturesPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(Dice(Rng(0x5EED_C0FF_EE15_u64)))
            .init_resource::<Barrows>()
            .add_message::<SpawnCreature>()
            .add_systems(crate::menu::GamePostStartup, (setup, saved::load).chain())
            .add_systems(crate::menu::GameUpdate, (saved::save_now_and_then, crate::lost::cull::<Creature>))
            .add_systems(Last, saved::save_on_exit.run_if(crate::menu::in_game))
            .add_systems(crate::menu::GameUpdate, aim.before(InteractSet).after(crate::player::PlayerSet))
            .add_systems(
                crate::menu::GameUpdate,
                (take_strikes, spawn_asked, spawn_around, spawn_wights, think, spirits, walk, animate, tint, shut_eyes, despawn_far)
                    .chain()
                    .in_set(CreatureSet)
                    .after(InteractSet),
            )
            .add_systems(crate::menu::GameUpdate, look_at_creature.run_if(|| std::env::var_os("BLOCKGAME_LOOK").is_some()))
            .add_systems(crate::menu::GameUpdate, lineup.run_if(|| std::env::var_os("BLOCKGAME_LINEUP").is_some()))
            .add_plugins(critters::CrittersPlugin);
    }
}

#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct CreatureSet;

/// Gravity on creatures, blocks/s².
const GRAVITY: f32 = 25.0;
/// Light from a glowing box (`glow: true` in creatures.ron, a firefly's lantern):
/// a small pool on the ground and leaves close by.
const GLOW_BOX_LUMENS: f32 = 6_000.0;
const GLOW_BOX_RANGE: f32 = 4.0;
/// Upward speed of a hop over a one-block step.
const HOP: f32 = 7.6;
/// Creatures further than this from you are removed.
const DESPAWN: f32 = 112.0;
/// How many of each sort may be around you at once.
const MAX_ANIMALS: usize = 8;
const MAX_HUNTERS: usize = 4;
const MAX_SPIRITS: usize = 4;

#[derive(Resource)]
pub struct Dice(pub Rng);

#[derive(Component, Debug)]
#[require(crate::velocity::Velocity)]
pub struct Creature {
    pub kind: usize,
    pub health: f32,
    pub vel: Vec3,
    pub yaw: f32,
    pub on_ground: bool,
    /// Wanted horizontal velocity this frame (set by `think`).
    pub want: Vec3,
    /// Where it is wandering to.
    pub goal: Option<Vec3>,
    /// Seconds until it picks a new goal.
    pub think: f32,
    /// Seconds of red tint after a hit.
    pub hurt: f32,
    /// Seconds left fighting back (neutral creatures).
    pub angry: f32,
    /// Seconds left running away.
    pub scared: f32,
    /// Seconds until it can strike again.
    pub cooldown: f32,
    /// 0..1, how present it is (spirits fade in and out).
    pub fade: f32,
    /// Fading away (spirits at dawn).
    pub leaving: bool,
    /// Stay within this distance of a point (wights in their barrow).
    pub leash: Option<(Vec3, f32)>,
    /// The way found to where it's going (cells to stand in, next first).
    pub way: Vec<IVec3>,
    way_to: Option<IVec3>,
    repath: f32,
    /// Distance walked, in blocks: drives the legs.
    pub stride: f32,
    /// A shy grazer's mood (`brain::shy_step`); unused by other tempers.
    pub shy: brain::Shy,
    /// 0..1 how far the head is lowered to graze (below 0: held high, alert).
    pub graze: f32,
    /// The head's turn from the body (radians), to keep an eye on you.
    pub look: f32,
}

impl Creature {
    pub fn new(kind: usize, health: f32, yaw: f32) -> Self {
        Self {
            kind,
            health,
            vel: Vec3::ZERO,
            yaw,
            on_ground: false,
            want: Vec3::ZERO,
            goal: None,
            think: 0.0,
            hurt: 0.0,
            angry: 0.0,
            scared: 0.0,
            cooldown: 1.0,
            fade: 0.0,
            leaving: false,
            leash: None,
            way: Vec::new(),
            way_to: None,
            repath: 0.0,
            stride: 0.0,
            shy: brain::Shy::default(),
            graze: 0.0,
            look: 0.0,
        }
    }
}

/// One box of a creature's model, with its usual and its hurt material.
#[derive(Component)]
pub(crate) struct Part {
    normal: Handle<StandardMaterial>,
    hurt: Handle<StandardMaterial>,
    /// Which box of the kind's model this is.
    pub index: usize,
}

/// A box's own turn (`tilt` in creatures.ron).
pub fn tilt_of(b: &skin::CreatureBox) -> Quat {
    let r = |d: f32| d.to_radians();
    Quat::from_euler(EulerRot::XYZ, r(b.tilt.0), r(b.tilt.1), r(b.tilt.2))
}

/// One box ready to spawn: mesh, materials, offset from the creature's feet.
#[derive(Clone)]
struct ModelPart {
    mesh: Handle<Mesh>,
    normal: Handle<StandardMaterial>,
    hurt: Handle<StandardMaterial>,
    offset: Vec3,
    rot: Quat,
}

/// Meshes and materials for each kind's model: one look per skin (or one in flat colours).
#[derive(Resource)]
pub struct CreatureAssets {
    looks: Vec<Vec<Vec<ModelPart>>>,
}

/// When each barrow last woke its wights, in days.
#[derive(Resource, Default)]
struct Barrows {
    woke: HashMap<u64, f64>,
}

fn setup(
    mut commands: Commands,
    items: Res<Items>,
    server: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let kinds = Kinds::from_ron(include_str!("../../../../assets/data/creatures.ron"), &items).unwrap_or_else(|e| panic!("{e}"));
    let flat_hurt = materials.add(StandardMaterial { base_color: Color::srgb(0.85, 0.15, 0.1), emissive: LinearRgba::rgb(0.4, 0.0, 0.0), ..default() });
    let assets_dir = bevy::asset::io::file::FileAssetReader::get_base_path().join("assets");
    let looks = kinds
        .list
        .iter()
        .map(|k| {
            let ghost = |base: Color, texture: Option<Handle<Image>>, g: (f32, f32, f32)| StandardMaterial {
                base_color: base.with_alpha(0.55),
                base_color_texture: texture,
                emissive: LinearRgba::from(Color::srgb(g.0, g.1, g.2)) * 2.0,
                alpha_mode: AlphaMode::Blend,
                unlit: true,
                ..default()
            };
            let offset = |b: &skin::CreatureBox| Vec3::new(b.offset.0, b.offset.1, b.offset.2);
            // Skins whose PNG exists; a missing one is skipped (with a warning) so the
            // creature still shows up, in flat colours if it has no skins left.
            let skins: Vec<&String> = k
                .skins
                .iter()
                .filter(|s| {
                    let found = assets_dir.join(skin_path(s)).exists();
                    if !found {
                        warn!("creature '{}': skin {} not found, run `cargo run --bin creature_skins`", k.name, skin_path(s));
                    }
                    found
                })
                .collect();
            if skins.is_empty() {
                let parts = k
                    .model
                    .iter()
                    .map(|b| {
                        let color = Color::srgb(b.color.0, b.color.1, b.color.2);
                        let mat = match k.glow {
                            Some(g) => ghost(color, None, g),
                            None if b.glow => StandardMaterial { base_color: color, emissive: LinearRgba::from(color) * 6.0, unlit: true, ..default() },
                            None => StandardMaterial { base_color: color, perceptual_roughness: 0.95, ..default() },
                        };
                        ModelPart { mesh: meshes.add(Cuboid::new(b.size.0, b.size.1, b.size.2)), normal: materials.add(mat), hurt: flat_hurt.clone(), offset: offset(b), rot: tilt_of(b) }
                    })
                    .collect();
                return vec![parts];
            }
            let box_meshes: Vec<Handle<Mesh>> = (0..k.model.len()).map(|i| meshes.add(skinned_box(&k.model[i], &k.layout, i))).collect();
            skins
                .iter()
                .map(|name| {
                    let texture: Handle<Image> = server.load(skin_path(name));
                    let normal = materials.add(match k.glow {
                        Some(g) => ghost(Color::WHITE, Some(texture.clone()), g),
                        None => StandardMaterial { base_color_texture: Some(texture.clone()), perceptual_roughness: 0.95, alpha_mode: AlphaMode::Mask(0.5), ..default() },
                    });
                    // Boxes that glow by themselves: the skin, unlit and bright.
                    let glow = k.model.iter().any(|b| b.glow).then(|| {
                        materials.add(StandardMaterial {
                            base_color_texture: Some(texture.clone()),
                            emissive_texture: Some(texture.clone()),
                            emissive: LinearRgba::WHITE * 6.0,
                            unlit: true,
                            alpha_mode: AlphaMode::Mask(0.5),
                            ..default()
                        })
                    });
                    // Hit: the same skin, washed red.
                    let hurt = materials.add(StandardMaterial {
                        base_color: Color::srgb(1.0, 0.35, 0.3),
                        base_color_texture: Some(texture),
                        emissive: LinearRgba::rgb(0.4, 0.0, 0.0),
                        alpha_mode: AlphaMode::Mask(0.5),
                        ..default()
                    });
                    k.model
                        .iter()
                        .zip(&box_meshes)
                        .map(|(b, mesh)| {
                            let normal = match &glow {
                                Some(g) if b.glow => g.clone(),
                                _ => normal.clone(),
                            };
                            ModelPart { mesh: mesh.clone(), normal, hurt: hurt.clone(), offset: offset(b), rot: tilt_of(b) }
                        })
                        .collect()
                })
                .collect()
        })
        .collect();
    commands.insert_resource(CreatureAssets { looks });
    commands.insert_resource(kinds);
}

/// A skin's path under `assets/`.
fn skin_path(name: &str) -> String {
    format!("textures/creatures/{name}.png")
}

/// A box mesh whose faces sample their patches of the skin.
fn skinned_box(b: &skin::CreatureBox, layout: &skin::Layout, part: usize) -> Mesh {
    use bevy::asset::RenderAssetUsages;
    use bevy::mesh::{Indices, PrimitiveTopology};
    let e = [b.size.0 * 0.5, b.size.1 * 0.5, b.size.2 * 0.5];
    let (mut pos, mut nor, mut uv, mut idx) = (Vec::with_capacity(24), Vec::with_capacity(24), Vec::with_capacity(24), Vec::with_capacity(36));
    for face in skin::Face::ALL {
        let base = pos.len() as u32;
        pos.extend(skin::face_corners(face, e));
        nor.extend([face.normal(); 4]);
        uv.extend(layout.uvs(part, face));
        // Corners run TL, TR, BR, BL seen from outside: counter-clockwise is 0-3-2, 0-2-1.
        idx.extend([base, base + 3, base + 2, base, base + 2, base + 1]);
    }
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, nor)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uv)
        .with_inserted_indices(Indices::U32(idx))
}

/// Asks for one creature of a kind (creatures.ron index) at `at` (feet),
/// facing `yaw`. Critters come with their critter state, so they fly, hop or
/// drift as usual. Used by the dev menu.
#[derive(Message, Debug, Clone, Copy)]
pub struct SpawnCreature {
    pub kind: usize,
    pub at: Vec3,
    pub yaw: f32,
}

fn spawn_asked(
    mut commands: Commands,
    mut asked: MessageReader<SpawnCreature>,
    (kinds, assets): (Option<Res<Kinds>>, Option<Res<CreatureAssets>>),
    mut dice: ResMut<Dice>,
    (world, blocks, mut portals): (Res<World>, Res<Blocks>, MessageWriter<crate::portal::OpenPortal>),
) {
    let (Some(kinds), Some(assets)) = (kinds, assets) else { return };
    for m in asked.read() {
        if m.kind >= kinds.list.len() {
            continue;
        }
        let k = kinds.get(m.kind);
        let lift = if k.temper == Temper::Spirit { 0.6 } else { 0.0 };
        let Some(spec) = &k.critter else {
            let m = &SpawnCreature { at: fit_creature(&world, &blocks, k, m.at), ..*m };
            let e = spawn_creature(&mut commands, &kinds, &assets, m.kind, m.at + Vec3::Y * lift, m.yaw);
            come_in(&mut commands, k, e, &world, &blocks, m.at, m.yaw, &mut portals);
            continue;
        };
        let (pos, critter) = critters::critter_at(spec, m.at, &mut dice.0);
        let e = spawn_creature(&mut commands, &kinds, &assets, m.kind, pos, m.yaw);
        commands.entity(e).insert(critter);
    }
}

/// A fresh creature (not a critter or spirit) comes in through a blue flame
/// portal (`portal::arrive`) and rises out of it.
#[allow(clippy::too_many_arguments)]
fn come_in(commands: &mut Commands, k: &data::Kind, e: Entity, world: &World, blocks: &Blocks, at: Vec3, yaw: f32, portals: &mut MessageWriter<crate::portal::OpenPortal>) {
    if matches!(k.temper, Temper::Critter | Temper::Spirit) {
        return;
    }
    let (_, em) = crate::portal::arrive(world, blocks, at, k.height, k.half * 2.0, yaw, portals);
    commands.entity(e).insert(em);
}

/// Where a walking creature of kind `k` can stand at `at` without being inside a
/// block by its real shape (spirits pass through walls, critters fly: as given).
fn fit_creature(world: &World, blocks: &Blocks, k: &data::Kind, at: Vec3) -> Vec3 {
    if matches!(k.temper, Temper::Critter | Temper::Spirit) {
        return at;
    }
    crate::collide::fit_in(world, blocks, at, k.half, k.height)
}

/// Spawn a creature standing at `pos` (feet), facing `yaw`.
pub fn spawn_creature(commands: &mut Commands, kinds: &Kinds, assets: &CreatureAssets, kind: usize, pos: Vec3, yaw: f32) -> Entity {
    let k = kinds.get(kind);
    let mut c = Creature::new(kind, k.health, yaw);
    if k.temper != Temper::Spirit {
        c.fade = 1.0;
    }
    let scale = if k.temper == Temper::Spirit { 0.01 } else { 1.0 };
    let mut e = commands.spawn((
        c,
        Transform::from_translation(pos).with_rotation(Quat::from_rotation_y(yaw)).with_scale(Vec3::splat(scale)),
        Visibility::default(),
    ));
    e.with_children(|p| {
        // Pick a skin from where it stands, so a group gets a mix.
        let looks = &assets.looks[kind];
        let h = (pos.x.to_bits() ^ pos.z.to_bits().rotate_left(16) ^ yaw.to_bits().rotate_left(8)).wrapping_mul(0x9E37_79B9);
        for (index, part) in looks[(h >> 16) as usize % looks.len()].iter().enumerate() {
            let mut e = p.spawn((
                Mesh3d(part.mesh.clone()),
                MeshMaterial3d(part.normal.clone()),
                Transform::from_translation(part.offset).with_rotation(part.rot),
                Part { normal: part.normal.clone(), hurt: part.hurt.clone(), index },
                NotShadowCaster,
            ));
            // A glowing box (a firefly's lantern) lights what's round it, and
            // goes dark with it when it blinks (the light is its child).
            if let Some(b) = k.model.get(index).filter(|b| b.glow) {
                e.with_child(PointLight {
                    color: Color::srgb(b.color.0, b.color.1, b.color.2),
                    intensity: GLOW_BOX_LUMENS,
                    range: GLOW_BOX_RANGE,
                    shadow_maps_enabled: false,
                    ..default()
                });
            }
        }
        if let Some(g) = k.glow {
            p.spawn((
                PointLight { color: Color::srgb(g.0, g.1, g.2), intensity: 40_000.0, range: 8.0, shadow_maps_enabled: false, ..default() },
                Transform::from_xyz(0.0, k.height * 0.6, 0.0),
            ));
        }
    });
    e.id()
}

/// Which creature is under the crosshair, within reach.
pub(crate) fn aim(cam: Single<&Transform, With<FlyCamera>>, kinds: Option<Res<Kinds>>, mode: Res<MoveMode>, q: Query<(Entity, &Transform, &Creature)>, mut aimed: ResMut<Aimed>) {
    let Some(kinds) = kinds else { return };
    let origin = cam.translation;
    let dir = cam.forward().as_vec3();
    let reach = if *mode == MoveMode::Fly { crate::interact::FLY_REACH } else { crate::interact::REACH };
    let mut best: Option<(Entity, f32)> = None;
    for (e, tf, c) in &q {
        let k = kinds.get(c.kind);
        if c.fade < 0.5 || k.temper == Temper::Critter {
            continue;
        }
        let half = Vec3::new(k.half, 0.0, k.half);
        let min = tf.translation - half;
        let max = tf.translation + half + Vec3::Y * k.height;
        if let Some(t) = crate::interact::ray_box(origin, dir, min, max)
            && t <= reach
            && best.is_none_or(|(_, b)| t < b)
        {
            best = Some((e, t));
        }
    }
    *aimed = Aimed { entity: best.map(|b| b.0), dist: best.map_or(f32::MAX, |b| b.1) };
}

/// Blows land: knockback, anger or fear, and death with drops.
#[allow(clippy::too_many_arguments)]
fn take_strikes(
    mut commands: Commands,
    mut strikes: MessageReader<Strike>,
    kinds: Option<Res<Kinds>>,
    mut q: Query<(&Transform, &mut Creature)>,
    mut spill: MessageWriter<crate::inventory::Spill>,
    mut toast: MessageWriter<crate::notice::Notice>,
    mut dice: ResMut<Dice>,
    (mut gain, prog, mut slain): (MessageWriter<crate::progress::GainXp>, Res<crate::progress::xp::Progression>, MessageWriter<crate::journey::CreatureSlain>),
    mut impact: MessageWriter<crate::combat::feel::Impact>,
    (children, parts): (Query<&Children>, Query<&Part>),
) {
    let Some(kinds) = kinds else { return };
    for s in strikes.read() {
        let Ok((tf, mut c)) = q.get_mut(s.entity) else { continue };
        if c.health <= 0.0 {
            continue;
        }
        let k = kinds.get(c.kind);
        c.health -= s.damage;
        c.hurt = 0.3;
        if s.yours {
            impact.write(crate::combat::feel::Impact { strength: if c.health <= 0.0 { 0.9 } else { 0.45 } });
        }
        c.vel += s.dir * 6.0 + Vec3::Y * if k.temper == Temper::Spirit { 0.0 } else { 4.5 };
        c.on_ground = false;
        match k.temper {
            Temper::Neutral | Temper::Hostile | Temper::Spirit => c.angry = 20.0,
            Temper::Skittish | Temper::Critter => c.scared = 8.0,
        }
        if c.health <= 0.0 {
            let at = tf.translation + Vec3::Y * (k.height * 0.5);
            for (item, n, p) in &k.drops {
                if *p >= 1.0 || dice.0.unit() < *p {
                    spill.write(crate::inventory::Spill { stack: Stack::new(*item, *n), at });
                }
            }
            toast.write(crate::notice::Notice::info(format!("{} slain", k.title)));
            slain.write(crate::journey::CreatureSlain(k.name.clone()));
            gain.write(crate::progress::GainXp { xp: k.health * prog.xp.kill, why: String::new() });
            if matches!(k.temper, Temper::Critter | Temper::Spirit) {
                commands.entity(s.entity).despawn();
                continue;
            }
            // A ragdoll: it rolls over onto its side, legs flopping, then a
            // portal takes it (`portal`). Hurt red comes off.
            let mut boxes = Vec::new();
            let v = |b: &skin::CreatureBox| Vec3::new(b.offset.0, b.offset.1, b.offset.2);
            for part in children.get(s.entity).into_iter().flatten() {
                let Ok(p) = parts.get(*part) else { continue };
                commands.entity(*part).insert(MeshMaterial3d(p.normal.clone()));
                let b = &k.model[p.index];
                if !b.name.starts_with("leg") {
                    continue;
                }
                let main = k.model.iter().find(|m| m.name == leg_of(&b.name)).unwrap_or(b);
                let n = boxes.len();
                let limb = [0, 4, 1, 5][(main.name.len() + n) % 4];
                let sign = if main.offset.2 < 0.0 { 1.0 } else { -1.0 };
                boxes.push(crate::portal::LooseBox { part: *part, offset: v(b), rot: tilt_of(b), pivot: v(main) + Vec3::Y * (main.size.1 * 0.5), limb, sign });
            }
            let side = Quat::from_rotation_y(c.yaw) * Vec3::X * if s.dir.dot(Quat::from_rotation_y(c.yaw) * Vec3::X) < 0.0 { -1.0 } else { 1.0 };
            let seed = s.entity.to_bits() ^ tf.translation.z.to_bits() as u64;
            let fall = crate::portal::ragdoll::Fall::new(tf.translation, c.vel, side, c.yaw, k.height, k.half, seed);
            commands.entity(s.entity).remove::<(Creature, crate::portal::Emerging)>().insert(crate::portal::Ragdoll::new(fall, tf.scale, boxes));
        }
    }
}

/// Feet height of open ground in a column near `y`: a solid block with two
/// open, dry blocks above it. `None` if there is none or it isn't loaded.
pub fn ground_near(world: &World, blocks: &Blocks, x: i32, z: i32, from: i32, to: i32, dry: bool) -> Option<i32> {
    let water = blocks.registry.id("water");
    let open = |y: i32| world.block(BlockPos::new(x, y, z)).is_some_and(|b| !blocks.registry.get(b).solid && (!dry || Some(b) != water));
    (to..=from).rev().find(|&y| {
        world.block(BlockPos::new(x, y, z)).is_some_and(|b| blocks.registry.get(b).solid) && open(y + 1) && open(y + 2)
    }).map(|y| y + 1)
}

/// Light sources a spirit keeps away from (and moths flutter round): placed torches,
/// a torch in your hand, the Light spell.
pub(crate) fn lights(torches: &Torches, player: &Player, (wielded, off): (&Wielded, &crate::interact::OffHand), items: &Items, spell: bool) -> Vec<Vec3> {
    let mut l: Vec<Vec3> = torches.positions().map(|p| Vec3::new(p.x as f32 + 0.5, p.y as f32 + 0.5, p.z as f32 + 0.5)).collect();
    if spell || crate::interact::holding_torch(items, wielded, off) {
        l.push(player.pos + Vec3::Y);
    }
    l
}

/// Keep the numbers of creatures around you topped up.
#[allow(clippy::too_many_arguments)]
fn spawn_around(
    mut commands: Commands,
    time: Res<Time>,
    kinds: Option<Res<Kinds>>,
    assets: Option<Res<CreatureAssets>>,
    generator: Option<Res<Generator>>,
    world: Res<World>,
    blocks: Res<Blocks>,
    clock: Res<WorldClock>,
    (player, mode): (Res<Player>, Res<MoveMode>),
    torches: Res<Torches>,
    (wielded, spells, off): (Res<Wielded>, Res<crate::progress::Spells>, Res<crate::interact::OffHand>),
    items: Res<Items>,
    q: Query<&Creature>,
    mut dice: ResMut<Dice>,
    mut timer: Local<f32>,
    mut portals: MessageWriter<crate::portal::OpenPortal>,
) {
    let (Some(kinds), Some(assets), Some(generator)) = (kinds, assets, generator) else { return };
    *timer -= time.delta_secs();
    // Nothing wanders into the Rotting Gate's floors.
    if *timer > 0.0 || !(player.ready || *mode == MoveMode::Fly) || worldgen::in_pocket(player.pos.x as i32, player.pos.z as i32) || worldgen::in_astral(player.pos.x as i32, player.pos.z as i32) {
        return;
    }
    *timer = 1.5;
    let hour = clock.hour();
    let night = brain::spirit_hours(hour);
    let mut counts = [0usize; 3];
    for c in &q {
        match kinds.get(c.kind).temper {
            Temper::Skittish | Temper::Neutral => counts[0] += 1,
            Temper::Hostile => counts[1] += 1,
            Temper::Spirit => counts[2] += 1,
            Temper::Critter => {}
        }
    }
    let lights = lights(&torches, &player, (&wielded, &off), &items, spells.light);
    let rng = &mut dice.0;
    // A few tries per tick; many land on water or unloaded ground.
    for _ in 0..4 {
        let angle = rng.range(0.0, std::f32::consts::TAU);
        let dist = rng.range(22.0, 60.0);
        let x = (player.pos.x + angle.cos() * dist).floor() as i32;
        let z = (player.pos.z + angle.sin() * dist).floor() as i32;
        let py = player.pos.y.floor() as i32;
        let Some(y) = ground_near(&world, &blocks, x, z, py + 24, py - 32, true) else { continue };
        // Not in the middle of a village.
        if !generator.0.villages_in(x, z, x, z).is_empty() {
            continue;
        }
        let biome = &generator.0.biome_at(x, y, z).name;
        let full = |t: Temper| match t {
            Temper::Skittish | Temper::Neutral => counts[0] >= MAX_ANIMALS,
            Temper::Hostile => counts[1] >= MAX_HUNTERS,
            Temper::Spirit => counts[2] >= MAX_SPIRITS,
            Temper::Critter => true,
        };
        let list: Vec<(usize, f32)> = kinds.candidates(biome, night).into_iter().filter(|(i, _)| !full(kinds.get(*i).temper)).collect();
        let Some(kind) = data::pick(&list, rng.unit()) else { continue };
        let k = kinds.get(kind);
        let at = Vec3::new(x as f32 + 0.5, y as f32, z as f32 + 0.5);
        if k.temper == Temper::Spirit && brain::flee_light(at, lights.iter().copied()).is_some() {
            continue;
        }
        let (lo, hi) = k.spawn.as_ref().map_or((1, 1), |s| s.group);
        let n = lo + (rng.next() % (hi.saturating_sub(lo) as u64 + 1)) as u8;
        for i in 0..n {
            let (dx, dz) = (rng.range(-3.0, 3.0) * (i > 0) as u8 as f32, rng.range(-3.0, 3.0) * (i > 0) as u8 as f32);
            let (gx, gz) = ((at.x + dx).floor() as i32, (at.z + dz).floor() as i32);
            let Some(gy) = ground_near(&world, &blocks, gx, gz, y + 3, y - 3, true) else { continue };
            let pos = fit_creature(&world, &blocks, k, Vec3::new(gx as f32 + 0.5, gy as f32 + if k.temper == Temper::Spirit { 0.6 } else { 0.0 }, gz as f32 + 0.5));
            let yaw = rng.range(0.0, std::f32::consts::TAU);
            let e = spawn_creature(&mut commands, &kinds, &assets, kind, pos, yaw);
            come_in(&mut commands, k, e, &world, &blocks, pos, yaw, &mut portals);
        }
        match k.temper {
            Temper::Skittish | Temper::Neutral => counts[0] += n as usize,
            Temper::Hostile => counts[1] += n as usize,
            Temper::Spirit => counts[2] += n as usize,
            Temper::Critter => {}
        }
    }
}

/// Wights rise in a barrow's hall when you come near, at most once a day.
#[allow(clippy::too_many_arguments)]
fn spawn_wights(
    mut commands: Commands,
    kinds: Option<Res<Kinds>>,
    assets: Option<Res<CreatureAssets>>,
    generator: Option<Res<Generator>>,
    world: Res<World>,
    blocks: Res<Blocks>,
    clock: Res<WorldClock>,
    player: Res<Player>,
    mut barrows: ResMut<Barrows>,
    mut dice: ResMut<Dice>,
    mut portals: MessageWriter<crate::portal::OpenPortal>,
) {
    let (Some(kinds), Some(assets), Some(generator)) = (kinds, assets, generator) else { return };
    let Some(wight) = kinds.id("barrow_wight") else { return };
    let (px, pz) = (player.pos.x as i32, player.pos.z as i32);
    for b in generator.0.barrows_in(px - 40, pz - 40, px + 40, pz + 40) {
        let hall = Vec3::new(b.hall[0] as f32 + 0.5, b.hall[1] as f32, b.hall[2] as f32 + 0.5);
        if hall.distance(player.pos) > 40.0 || barrows.woke.get(&b.id).is_some_and(|t| clock.total_days() - t < 1.0) {
            continue;
        }
        let (lo, hi) = kinds.get(wight).spawn.as_ref().map_or((3, 3), |s| s.group);
        let mut spawned = 0;
        for _ in 0..hi.max(lo) {
            let (x, z) = (b.hall[0] + dice.0.range(-4.0, 4.0) as i32, b.hall[2] + dice.0.range(-4.0, 4.0) as i32);
            if let Some(y) = ground_near(&world, &blocks, x, z, b.hall[1] + 3, b.hall[1] - 3, true) {
                let at = fit_creature(&world, &blocks, kinds.get(wight), Vec3::new(x as f32 + 0.5, y as f32, z as f32 + 0.5));
                let yaw = dice.0.range(0.0, std::f32::consts::TAU);
                let e = spawn_creature(&mut commands, &kinds, &assets, wight, at, yaw);
                come_in(&mut commands, kinds.get(wight), e, &world, &blocks, at, yaw, &mut portals);
                let mut c = Creature::new(wight, kinds.get(wight).health, yaw);
                c.fade = 1.0;
                c.leash = Some((hall, 10.0));
                commands.entity(e).insert(c);
                spawned += 1;
            }
        }
        // Wait for the hall to load before marking it.
        if spawned > 0 {
            barrows.woke.insert(b.id, clock.total_days());
        }
    }
}

pub(crate) fn flat(v: Vec3) -> Vec3 {
    Vec3::new(v.x, 0.0, v.z)
}

/// Wander, flee, chase and strike (everything but spirits, which have their
/// own system).
#[allow(clippy::too_many_arguments)]
fn think(
    time: Res<Time>,
    kinds: Option<Res<Kinds>>,
    player: Res<Player>,
    mode: Res<MoveMode>,
    s: Res<Survival>,
    mut hits: MessageWriter<Damage>,
    mut q: Query<(&Transform, &mut Creature), Without<crate::portal::Emerging>>,
    mut dice: ResMut<Dice>,
    (world, blocks): (Res<World>, Res<Blocks>),
) {
    let Some(kinds) = kinds else { return };
    let dt = time.delta_secs();
    // Nobody hunts a flying or dead player.
    let target = (*mode == MoveMode::Walk && s.dead_for.is_none() && player.ready).then_some(player.pos);
    // Where the shy grazers are, and which are running (they keep together and spook together).
    let herd: Vec<(usize, Vec3, bool)> = q
        .iter()
        .filter(|(_, c)| kinds.get(c.kind).temper == Temper::Skittish)
        .map(|(tf, c)| (c.kind, tf.translation, c.shy.mood == brain::Mood::Flee))
        .collect();
    for (tf, mut c) in &mut q {
        let k = kinds.get(c.kind);
        c.hurt = (c.hurt - dt).max(0.0);
        c.angry = (c.angry - dt).max(0.0);
        c.scared = (c.scared - dt).max(0.0);
        c.cooldown = (c.cooldown - dt).max(0.0);
        c.think -= dt;
        if matches!(k.temper, Temper::Spirit | Temper::Critter) {
            continue;
        }
        let pos = tf.translation;
        let to = target.map(|t| t - pos);
        let dist = to.map_or(f32::MAX, |v| flat(v).length());
        let leashed = |p: Vec3, c: &Creature| c.leash.is_none_or(|(at, r)| flat(p - at).length() < r);
        let hunting = match k.temper {
            Temper::Hostile => dist < 18.0,
            Temper::Neutral => c.angry > 0.0 && dist < 30.0,
            _ => false,
        } && to.is_some_and(|v| v.y.abs() < 6.0);
        if k.temper == Temper::Skittish {
            let see = brain::Senses {
                dist: if to.is_some_and(|v| v.y.abs() < 12.0) { dist } else { f32::MAX },
                crouching: player.crouching,
                sprinting: player.sprinting,
                herd_fleeing: herd.iter().any(|&(kind, p, f)| f && kind == c.kind && (0.01..HERD_ALARM).contains(&flat(p - pos).length())),
                scared: c.scared > 0.0,
            };
            graze(&mut c, k, pos, to, see, &herd, dt, &mut dice.0, &world, &blocks);
            continue;
        }
        let fleeing = c.scared > 0.0;
        if fleeing && let Some(to) = to {
            c.want = -flat(to).normalize_or_zero() * k.run;
            c.goal = None;
        } else if hunting && let Some(to) = to {
            let reach = k.attack.map_or(1.5, |a| a.reach);
            c.want = if dist > reach * 0.7 && leashed(pos + flat(to).normalize_or_zero(), &c) {
                steer(&mut c, &world, &blocks, pos, pos + to, k.run, dt)
            } else {
                Vec3::ZERO
            };
            c.yaw = (-to.x).atan2(-to.z);
            if let Some(a) = k.attack
                && dist < a.reach + k.half
                && c.cooldown <= 0.0
            {
                hits.write(Damage { amount: a.damage, cause: a.cause.into() });
                c.cooldown = a.every;
            }
        } else {
            wander(&mut c, pos, k.speed, &mut dice.0);
            // Find a way round walls and up steps to where it ambles.
            if let Some(g) = c.goal {
                c.want = steer(&mut c, &world, &blocks, pos, g, k.speed, dt);
            }
        }
    }
}

/// A herd mate running this close (blocks) spooks the rest.
const HERD_ALARM: f32 = 16.0;
/// Grazers amble to spots this near the herd's middle.
const HERD_SPREAD: f32 = 7.0;
/// How far the head goes down to graze, and up when alert (radians).
const GRAZE_DIP: f32 = 1.45;
const ALERT_LIFT: f32 = 0.3;
/// Upward speed of each bound while fleeing.
const BOUND: f32 = 5.2;

/// A shy grazer (`Temper::Skittish`): grazes head down, ambles to new patches near
/// its herd, looks up and stares when you come near, and bounds away (round
/// walls and cliffs) when you come too close, sprint at it, hit it or a herd
/// mate bolts. Its mood is the pure `brain::shy_step`.
#[allow(clippy::too_many_arguments)]
fn graze(c: &mut Creature, k: &data::Kind, pos: Vec3, to: Option<Vec3>, see: brain::Senses, herd: &[(usize, Vec3, bool)], dt: f32, rng: &mut Rng, world: &World, blocks: &Blocks) {
    use brain::Mood;
    let before = c.shy.mood;
    c.shy = brain::shy_step(c.shy, see, dt, rng.unit());
    if c.shy.mood != before {
        c.goal = None;
        c.way.clear();
        c.think = 0.0;
    }
    // Where you are relative to where it faces.
    let rel = to.map(|v| wrap_angle((-v.x).atan2(-v.z) - c.yaw));
    let (head, look) = match c.shy.mood {
        Mood::Graze => {
            c.want = Vec3::ZERO;
            (1.0, 0.0)
        }
        Mood::Amble => {
            if c.goal.is_none() && c.think <= 0.0 {
                // A new patch near the middle of the herd.
                let mates: Vec<Vec3> = herd.iter().filter(|&&(kind, p, _)| kind == c.kind && flat(p - pos).length() < 32.0).map(|h| h.1).collect();
                let middle = mates.iter().sum::<Vec3>() / mates.len().max(1) as f32;
                let a = rng.range(0.0, std::f32::consts::TAU);
                let goal = middle + Vec3::new(a.cos(), 0.0, a.sin()) * rng.range(2.0, HERD_SPREAD);
                c.goal = ground_near(world, blocks, goal.x.floor() as i32, goal.z.floor() as i32, pos.y as i32 + 4, pos.y as i32 - 6, true)
                    .map(|y| Vec3::new(goal.x.floor() + 0.5, y as f32, goal.z.floor() + 0.5));
                c.think = 1.0;
            }
            let had = c.goal.is_some();
            match c.goal {
                Some(g) => c.want = steer(c, world, blocks, pos, g, k.speed * 0.7, dt),
                None => c.want = Vec3::ZERO,
            }
            if had && c.goal.is_none() {
                // Got there (or nowhere to go): graze.
                c.shy = brain::Shy { mood: Mood::Graze, timer: rng.range(4.0, 12.0) };
            }
            (0.0, 0.0)
        }
        Mood::Alert => {
            c.want = Vec3::ZERO;
            // Watch you: the head turns first, the body follows if you're far round.
            if let Some(r) = rel
                && r.abs() > 1.1
            {
                c.yaw = wrap_angle(c.yaw + (r.abs() - 1.1).min(2.0 * dt) * r.signum());
            }
            (-ALERT_LIFT / GRAZE_DIP, rel.unwrap_or(0.0).clamp(-1.1, 1.1))
        }
        Mood::Flee => {
            if c.think <= 0.0 {
                c.think = 0.35;
                let away = to.map_or(-c.want, |v| -flat(v)).normalize_or(Vec3::NEG_Z);
                let dir = flee_dir(world, blocks, pos, k, away, flat(c.want).normalize_or(away));
                c.want = dir * k.run;
            }
            (0.0, 0.0)
        }
    };
    // Ease the head down and up, and round.
    c.graze += (head - c.graze) * (3.0 * dt).min(1.0);
    c.look += (look - c.look) * (5.0 * dt).min(1.0);
}

/// An angle wrapped to -π..π.
fn wrap_angle(a: f32) -> f32 {
    let t = std::f32::consts::TAU;
    (a + std::f32::consts::PI).rem_euclid(t) - std::f32::consts::PI
}

/// Which way to run: the most open way within a wide fan round straight away from
/// you, preferring the way it's already going (so it doesn't jitter).
fn flee_dir(world: &World, blocks: &Blocks, pos: Vec3, k: &data::Kind, away: Vec3, going: Vec3) -> Vec3 {
    let mut best = (f32::MIN, away);
    for turn in [0.0f32, 0.35, -0.35, 0.7, -0.7, 1.05, -1.05, 1.4, -1.4] {
        let dir = Quat::from_rotation_y(turn) * away;
        // How far it can bound that way: over one-block steps, not off cliffs or into deep water.
        let mut open = 0.0;
        for step in 1..=7 {
            let p = pos + dir * step as f32;
            let (x, z) = (p.x.floor() as i32, p.z.floor() as i32);
            let Some(y) = ground_near(world, blocks, x, z, pos.y as i32 + 2, pos.y as i32 - 3, true) else { break };
            if crate::collide::hits_body(&crate::collide::world_boxes(world, blocks), Vec3::new(p.x, y as f32, p.z), k.half, k.height) {
                break;
            }
            open = step as f32;
        }
        let score = open * 1.0 - turn.abs() * 1.6 + dir.dot(going) * 1.2;
        if score > best.0 {
            best = (score, dir);
        }
    }
    best.1
}

/// Seconds between new searches while chasing a moving target.
const REPATH: f32 = 1.0;
/// How far (blocks) a search may stray from where it starts.
const PATH_RADIUS: i32 = 24;

/// The wanted velocity to walk towards `goal` along a found way (A* from
/// `combat::path`); straight at it while there's no way.
fn steer(c: &mut Creature, world: &World, blocks: &Blocks, pos: Vec3, goal: Vec3, speed: f32, dt: f32) -> Vec3 {
    let cell = |p: Vec3| IVec3::new(p.x.floor() as i32, (p.y + 0.01).floor() as i32, p.z.floor() as i32);
    let (here, there) = (cell(pos), cell(goal));
    c.repath -= dt;
    let moved = c.way_to.is_none_or(|w| (w - there).abs().max_element() > 1);
    if moved || (c.repath <= 0.0 && c.way.is_empty()) {
        let solid = |x, y, z| world.block(BlockPos::new(x, y, z)).is_none_or(|b| blocks.registry.get(b).solid);
        c.way = crate::combat::path::find(solid, here, there, PATH_RADIUS);
        c.way_to = Some(there);
        c.repath = REPATH;
    }
    while let Some(next) = c.way.first() {
        let at = Vec3::new(next.x as f32 + 0.5, next.y as f32, next.z as f32 + 0.5);
        if flat(at - pos).length() < 0.45 && (at.y - pos.y).abs() < 1.2 {
            c.way.remove(0);
        } else {
            break;
        }
    }
    let aim = c.way.first().map_or(goal, |n| Vec3::new(n.x as f32 + 0.5, n.y as f32, n.z as f32 + 0.5));
    let d = flat(aim - pos);
    if flat(goal - pos).length() < 0.8 {
        c.goal = None;
        c.way.clear();
        return Vec3::ZERO;
    }
    if d.length() < 0.15 { Vec3::ZERO } else { d.normalize() * speed }
}

/// How far a leg or tail swings, and at which beat, from its box's name:
/// legs swing in diagonal pairs (front right with back left), or front pair and
/// back pair together when `bound` (a running grazer); tails sway.
/// `None` = the box doesn't move.
pub fn limb_swing(name: &str, stride: f32, pace: f32, leg_len: f32, bound: bool) -> Option<Quat> {
    let cycle = std::f32::consts::TAU * stride / (1.0 + leg_len * 2.0);
    if name.starts_with("leg") {
        let off = if bound { name.contains("back") } else { name.contains("left") != name.contains("back") };
        let reach = if bound { 0.85 } else { 0.6 };
        Some(Quat::from_rotation_x((cycle + off as u8 as f32 * std::f32::consts::PI).sin() * reach * pace))
    } else if name.starts_with("tail") {
        Some(Quat::from_rotation_y((cycle * 0.5).sin() * 0.35 * pace))
    } else {
        None
    }
}

/// The leg a box belongs to: `leg_front_right_hoof` swings with `leg_front_right`.
fn leg_of(name: &str) -> &str {
    name.match_indices('_').nth(2).map_or(name, |(i, _)| &name[..i])
}

/// Boxes that move with the head when a grazer lowers or turns it.
fn in_head(name: &str) -> bool {
    ["neck", "head", "snout", "nose", "ear", "eye", "antler", "jaw"].iter().any(|p| name.starts_with(p))
}

/// Walking creatures move their legs (from the hip, with whatever hangs off them),
/// tails (from the body end) and, grazers, the head (from the neck's root).
fn animate(kinds: Option<Res<Kinds>>, creatures: Query<&Creature>, mut parts: Query<(&ChildOf, &Part, &mut Transform)>) {
    let Some(kinds) = kinds else { return };
    for (parent, part, mut tf) in &mut parts {
        let Ok(c) = creatures.get(parent.parent()) else { continue };
        let k = kinds.get(c.kind);
        if matches!(k.temper, Temper::Critter | Temper::Spirit) {
            continue;
        }
        let b = &k.model[part.index];
        let v = |b: &skin::CreatureBox| Vec3::new(b.offset.0, b.offset.1, b.offset.2);
        let offset = v(b);
        let base = tilt_of(b);
        if in_head(&b.name) && k.temper == Temper::Skittish {
            // Pivot where the neck meets the body (its lower end, as tilted).
            let Some(neck) = k.model.iter().find(|n| n.name == "neck") else { continue };
            let pivot = v(neck) + tilt_of(neck) * (Vec3::NEG_Y * neck.size.1 * 0.45);
            let rot = Quat::from_rotation_y(c.look) * Quat::from_rotation_x(-c.graze * GRAZE_DIP);
            tf.translation = pivot + rot * (offset - pivot);
            tf.rotation = rot * base;
            continue;
        }
        let speed = flat(c.vel).length();
        let pace = (speed / 1.5).min(1.0);
        let bound = k.temper == Temper::Skittish && speed > k.speed * 1.6;
        // Legs hang from the top of their main box, tails from the end nearest the body.
        let (rot, pivot) = if b.name.starts_with("leg") {
            let main = k.model.iter().find(|m| m.name == leg_of(&b.name)).unwrap_or(b);
            let Some(rot) = limb_swing(&b.name, c.stride, pace, main.size.1, bound) else { continue };
            (rot, v(main) + Vec3::Y * (main.size.1 * 0.5))
        } else {
            let Some(rot) = limb_swing(&b.name, c.stride, pace, b.size.1, bound) else { continue };
            (rot, offset - Vec3::Z * (b.size.2 * 0.5 * offset.z.signum()))
        };
        tf.translation = pivot + rot * (offset - pivot);
        tf.rotation = rot * base;
    }
}

/// Amble to random nearby spots, with pauses.
pub fn wander(c: &mut Creature, pos: Vec3, speed: f32, rng: &mut Rng) {
    if c.think <= 0.0 {
        c.think = rng.range(3.0, 8.0);
        c.goal = (rng.unit() < 0.6).then(|| {
            let (center, r) = c.leash.unwrap_or((pos, 9.0));
            let a = rng.range(0.0, std::f32::consts::TAU);
            center + Vec3::new(a.cos(), 0.0, a.sin()) * rng.range(2.0, r)
        });
    }
    walk_to(c, pos, speed);
}

/// Head for the goal, if any.
pub fn walk_to(c: &mut Creature, pos: Vec3, speed: f32) {
    c.want = match c.goal {
        Some(g) if flat(g - pos).length() > 0.8 => flat(g - pos).normalize() * speed,
        _ => {
            c.goal = None;
            Vec3::ZERO
        }
    };
}

/// Spirits: drift through everything towards you at night, shy from torches, fade at dawn.
#[allow(clippy::too_many_arguments)]
fn spirits(
    mut commands: Commands,
    time: Res<Time>,
    kinds: Option<Res<Kinds>>,
    clock: Res<WorldClock>,
    player: Res<Player>,
    mode: Res<MoveMode>,
    s: Res<Survival>,
    torches: Res<Torches>,
    (wielded, spells, off): (Res<Wielded>, Res<crate::progress::Spells>, Res<crate::interact::OffHand>),
    items: Res<Items>,
    mut hits: MessageWriter<Damage>,
    mut q: Query<(Entity, &mut Transform, &mut Creature)>,
    mut dice: ResMut<Dice>,
) {
    let Some(kinds) = kinds else { return };
    let dt = time.delta_secs();
    let night = brain::spirit_hours(clock.hour());
    let lights = lights(&torches, &player, (&wielded, &off), &items, spells.light);
    let target = (*mode == MoveMode::Walk && s.dead_for.is_none() && player.ready).then_some(player.pos + Vec3::Y * 0.3);
    let t = time.elapsed_secs();
    for (e, mut tf, mut c) in &mut q {
        let k = kinds.get(c.kind);
        if k.temper != Temper::Spirit {
            continue;
        }
        if !night {
            c.leaving = true;
        }
        c.fade = if c.leaving { c.fade - dt / 3.0 } else { (c.fade + dt / 2.0).min(1.0) };
        if c.fade <= 0.0 {
            commands.entity(e).despawn();
            continue;
        }
        let pos = tf.translation;
        let mut want = if let Some(away) = brain::flee_light(pos, lights.iter().copied()) {
            away * k.run
        } else if let Some(goal) = target.filter(|g| g.distance(pos) < 48.0 && !c.leaving) {
            let to = goal - pos;
            let dist = to.length();
            if let Some(a) = k.attack
                && dist < a.reach + k.half
                && c.cooldown <= 0.0
            {
                hits.write(Damage { amount: a.damage, cause: a.cause.into() });
                c.cooldown = a.every;
            }
            // Close in, but stay an arm's length off rather than inside you.
            let pace = if dist < 10.0 { k.run } else { k.speed };
            let mut v = if flat(to).length() > 1.4 { flat(to).normalize() * pace } else { Vec3::ZERO };
            v.y = to.y.clamp(-1.0, 1.0) * k.speed;
            v
        } else {
            wander(&mut c, pos, k.speed, &mut dice.0);
            c.want
        };
        if c.leaving {
            want = Vec3::Y * 0.8;
        }
        // Knockback fades out; no gravity, no walls.
        c.vel *= (1.0 - 4.0 * dt).max(0.0);
        let bob = (t * 1.7 + e.index().index() as f32).sin() * 0.25;
        tf.translation += (want + c.vel) * dt + Vec3::Y * bob * dt;
        let face = flat(want);
        if face.length_squared() > 0.01 {
            c.yaw = (-face.x).atan2(-face.z);
        }
        tf.rotation = tf.rotation.slerp(Quat::from_rotation_y(c.yaw), (dt * 4.0).min(1.0));
        tf.scale = Vec3::splat(c.fade.max(0.01));
    }
}

/// Highest ledge (in blocks) walkers go up without a hop: a dug-down layer's edge.
pub(crate) const STEP_UP: f32 = 0.5;

/// Walking physics for everything but spirits and flying critters: gravity, hops up steps,
/// floating in water.
fn walk(time: Res<Time>, kinds: Option<Res<Kinds>>, world: Res<World>, blocks: Res<Blocks>, mut q: Query<(&mut Transform, &mut Creature, &Visibility), Without<crate::portal::Emerging>>) {
    let Some(kinds) = kinds else { return };
    let dt = time.delta_secs().min(0.05);
    let water = blocks.registry.id("water");
    for (mut tf, mut c, vis) in &mut q {
        let k = kinds.get(c.kind);
        // Of the critters, only hoppers walk (and swim); fliers move themselves.
        let flies = k.critter.as_ref().is_some_and(|c| c.motion != data::Motion::Hopper);
        if k.temper == Temper::Spirit || flies || *vis == Visibility::Hidden {
            continue;
        }
        // Not loaded under it yet: wait.
        if world.block(BlockPos::from_world(tf.translation.to_array())).is_none() {
            continue;
        }
        let mid = tf.translation + Vec3::Y * (k.height * 0.4);
        let swimming = water.is_some() && world.block(BlockPos::from_world(mid.to_array())) == water;
        let speed = if swimming { 0.6 } else { 1.0 };
        // Steer towards the wanted velocity; knockback dies down.
        let blend = if c.on_ground || swimming { (10.0 * dt).min(1.0) } else { (1.5 * dt).min(1.0) };
        let target = c.want * speed;
        c.vel.x += (target.x - c.vel.x) * blend;
        c.vel.z += (target.z - c.vel.z) * blend;
        if swimming {
            c.vel.y += (1.6 - c.vel.y) * (3.0 * dt).min(1.0);
        } else {
            c.vel.y = (c.vel.y - GRAVITY * dt).max(-40.0);
        }
        let mut pos = tf.translation;
        let mut bumped = false;
        // Blocks stop it by their real shape (`collide`).
        let cells = crate::collide::world_boxes(&world, &blocks);
        for axis in [0usize, 2] {
            if crate::collide::slide(&cells, &mut pos, k.half, k.height, axis, c.vel[axis] * dt) {
                // A low ledge (a dug layer's edge) is walked up; anything higher is hopped.
                let mut ahead = pos;
                ahead[axis] += c.vel[axis] * dt;
                match crate::collide::step_up(&cells, ahead, k.half, k.height, STEP_UP).filter(|_| c.on_ground) {
                    Some(y) => pos = Vec3::new(ahead.x, y, ahead.z),
                    None => {
                        bumped = true;
                        c.vel[axis] = 0.0;
                    }
                }
            }
        }
        c.on_ground = false;
        if crate::collide::slide(&cells, &mut pos, k.half, k.height, 1, c.vel.y * dt) {
            if c.vel.y < 0.0 {
                c.on_ground = true;
            }
            c.vel.y = 0.0;
        }
        // Ran into a step: hop up it.
        if bumped && (c.on_ground || swimming) && c.want.length_squared() > 0.01 {
            c.vel.y = HOP;
        } else if c.on_ground && c.shy.mood == brain::Mood::Flee && k.temper == Temper::Skittish && flat(c.vel).length() > k.run * 0.5 {
            // A grazer runs in bounds.
            c.vel.y = BOUND;
        }
        c.stride += flat(pos - tf.translation).length();
        tf.translation = pos;
        let face = flat(c.want);
        if face.length_squared() > 0.01 && c.angry <= 0.0 {
            c.yaw = (-face.x).atan2(-face.z);
        }
        // Nose up going up a bound or a step, down coming down.
        let pitch = if c.on_ground || swimming || k.critter.is_some() { 0.0 } else { (c.vel.y * 0.045).clamp(-0.22, 0.22) };
        tf.rotation = tf.rotation.slerp(Quat::from_rotation_y(c.yaw) * Quat::from_rotation_x(pitch), (dt * 8.0).min(1.0));
    }
}

/// Hit creatures flash red.
fn tint(creatures: Query<&Creature>, mut parts: Query<(&ChildOf, &Part, &mut MeshMaterial3d<StandardMaterial>)>) {
    for (parent, part, mut mat) in &mut parts {
        let Ok(c) = creatures.get(parent.parent()) else { continue };
        let want = if c.hurt > 0.0 { &part.hurt } else { &part.normal };
        if mat.0 != *want {
            mat.0 = want.clone();
        }
    }
}

type Wild = With<Creature>;

/// `BLOCKGAME_LOOK=<creature>`: keep the camera turned to the nearest one (for screenshots).
fn look_at_creature(
    kinds: Option<Res<Kinds>>,
    q: Query<(&Transform, &Creature), Without<FlyCamera>>,
    mut cam: Single<(&mut Transform, &mut FlyCamera)>,
    mut name: Local<Option<String>>,
) {
    let Some(kinds) = kinds else { return };
    let name = name.get_or_insert_with(|| std::env::var("BLOCKGAME_LOOK").unwrap_or_default());
    let Some(kind) = kinds.id(name) else { return };
    let eye = cam.0.translation;
    let nearest = q.iter().filter(|(_, c)| c.kind == kind).map(|(tf, _)| tf.translation + Vec3::Y * kinds.get(kind).height * 0.5).min_by(|a, b| a.distance(eye).total_cmp(&b.distance(eye)));
    if let Some(p) = nearest {
        let d = (p - eye).normalize_or(Vec3::NEG_Z);
        cam.1.yaw = (-d.x).atan2(-d.z);
        cam.1.pitch = d.y.asin();
        cam.0.rotation = Quat::from_euler(EulerRot::YXZ, cam.1.yaw, cam.1.pitch, 0.0);
    }
}

/// `BLOCKGAME_LINEUP=1`: a row of still models, one per creature skin, in front of the
/// camera, for checking skins (and screenshots). They are statues: no AI, no hits.
fn lineup(
    mut commands: Commands,
    kinds: Option<Res<Kinds>>,
    assets: Option<Res<CreatureAssets>>,
    world: Res<World>,
    blocks: Res<Blocks>,
    cam: Single<&Transform, With<FlyCamera>>,
    mut done: Local<bool>,
) {
    let (Some(kinds), Some(assets)) = (kinds, assets) else { return };
    if *done {
        return;
    }
    let fwd = flat(cam.forward().as_vec3()).normalize_or(Vec3::NEG_Z);
    let side = Vec3::new(-fwd.z, 0.0, fwd.x);
    let models: Vec<&Vec<ModelPart>> = assets.looks.iter().flatten().collect();
    let spacing = 1.8;
    let mut spots = Vec::new();
    for i in 0..models.len() {
        let p = cam.translation + fwd * (3.0 + models.len() as f32 * 0.9) + side * (i as f32 - (models.len() - 1) as f32 * 0.5) * spacing;
        let (x, z) = (p.x.floor() as i32, p.z.floor() as i32);
        // Wait until the ground there has loaded.
        let Some(y) = ground_near(&world, &blocks, x, z, cam.translation.y as i32 + 8, cam.translation.y as i32 - 40, false) else { return };
        spots.push(Vec3::new(x as f32 + 0.5, y as f32, z as f32 + 0.5));
    }
    let face = Quat::from_rotation_y((fwd.x).atan2(fwd.z));
    for (parts, pos) in models.into_iter().zip(spots) {
        commands.spawn((Transform::from_translation(pos).with_rotation(face), Visibility::default())).with_children(|p| {
            for part in parts {
                p.spawn((Mesh3d(part.mesh.clone()), MeshMaterial3d(part.normal.clone()), Transform::from_translation(part.offset).with_rotation(part.rot), NotShadowCaster));
            }
        });
    }
    info!("lineup of {} creature skins ({} kinds)", assets.looks.iter().map(Vec::len).sum::<usize>(), kinds.list.len());
    *done = true;
}

/// Hostile creatures keep their eyes shut while they rise out of their portal.
fn shut_eyes(
    kinds: Option<Res<Kinds>>,
    rising: Query<(&Creature, &Children), Added<crate::portal::Emerging>>,
    mut risen: RemovedComponents<crate::portal::Emerging>,
    creatures: Query<(&Creature, &Children)>,
    mut parts: Query<(&Part, &mut Visibility)>,
) {
    let Some(kinds) = kinds else { return };
    let mut set = |c: &Creature, kids: &Children, show: Visibility| {
        let k = kinds.get(c.kind);
        if k.temper != Temper::Hostile {
            return;
        }
        for kid in kids {
            if let Ok((p, mut vis)) = parts.get_mut(*kid)
                && k.model[p.index].name.starts_with("eye")
            {
                *vis = show;
            }
        }
    };
    for (c, kids) in &rising {
        set(c, kids, Visibility::Hidden);
    }
    for e in risen.read() {
        if let Ok((c, kids)) = creatures.get(e) {
            set(c, kids, Visibility::Inherited);
        }
    }
}

fn despawn_far(mut commands: Commands, player: Res<Player>, q: Query<(Entity, &Transform), Wild>) {
    for (e, tf) in &q {
        if flat(tf.translation - player.pos).length() > DESPAWN {
            commands.entity(e).despawn();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legs_swing_in_diagonal_pairs_and_rest_when_still() {
        let a = |n: &str| limb_swing(n, 0.4, 1.0, 0.3, false).unwrap().to_euler(EulerRot::XYZ).0;
        assert!((a("leg_front_right") - a("leg_back_left")).abs() < 1e-5);
        assert!((a("leg_front_right") + a("leg_front_left")).abs() < 1e-5);
        assert!((a("leg_right") + a("leg_left")).abs() < 1e-5);
        assert!(limb_swing("leg_right", 0.4, 0.0, 0.3, false).unwrap().angle_between(Quat::IDENTITY) < 1e-5);
        assert!(limb_swing("head", 0.4, 1.0, 0.3, false).is_none());
    }

    #[test]
    fn running_grazers_bound_front_pair_then_back_pair() {
        let a = |n: &str| limb_swing(n, 0.4, 1.0, 0.7, true).unwrap().to_euler(EulerRot::XYZ).0;
        assert!((a("leg_front_right") - a("leg_front_left")).abs() < 1e-5);
        assert!((a("leg_back_right") - a("leg_back_left")).abs() < 1e-5);
        assert!((a("leg_front_right") + a("leg_back_right")).abs() < 1e-5);
        // Hooves and thighs swing with their leg.
        assert_eq!(leg_of("leg_back_left_hoof"), "leg_back_left");
        assert_eq!(leg_of("leg_back_left"), "leg_back_left");
        assert!(in_head("antler_right_tine") && in_head("neck") && !in_head("body"));
    }
}

//! Ghost ships (kinds in `assets/data/ghost_ships.ron`, pure rules in
//! `rules`): drowned ships of the Flooded Crypt. They come up out of the
//! water through a flat portal, sail only on water (finding their way round
//! anything else), and make passes at you, broadside a few blocks out,
//! firing a cannonball from whichever side faces you. Each carries a ghostly
//! crew of npc rigs: a captain at the helm, two rowers pulling the oars and
//! two at the cannons (they're part of the ship and go down with it). You
//! can't take the helm of one. Blows (fists, tools, swords as it passes, guns
//! from anywhere) come off one health pool shown on a bar at the top.
//!
//! The legendary ship, much tougher, can also lift off the water, fly its
//! passes over your head and come back down to its water.
//!
//! On the astral plane they come only to the places in `spawn.areas` (the
//! Flooded Crypt), after the calm start; they go when the visit ends. The dev
//! menu's Creatures tab puts either on water near you. Not saved.

pub mod rules;

use bevy::prelude::*;
use voxel::BlockPos;

use crate::blocks::Blocks;
use crate::boat::Water;
use crate::camera::FlyCamera;
use crate::combat::feel::Impact;
use crate::creatures::brain::Rng;
use crate::interact::{Aimed, InteractSet, Strike, Swung};
use crate::notice::Notice;
use crate::npc::body::{self, Drive, Parts, Rig};
use crate::npc::dialogue::Mood;
use crate::player::{Damage, DamageCause, MoveMode, Player};
use crate::sound::PlaySound;
use crate::station::particles::{Burst, BurstKind};
use crate::swing::Limbs;
use crate::world::World;
use rules::{Book, Mode, DECK};

/// How fast cannonballs fall.
const GRAVITY: f32 = 20.0;
/// Seconds a struck ship flashes.
const HURT_FLASH: f32 = 0.25;
/// The health bar shows while a ship that's seen you is within this.
const BAR_RANGE: f32 = 90.0;
/// Its fall rolls the astral loot with this tag.
const SLAIN_TAG: u32 = crate::astral::TAG | 0x70;
/// How hard a cannonball hits a body near it, and how near counts as a direct hit.
const DIRECT: f32 = 0.7;
/// Ships this far below the world's floor are gone.
const LOST_BELOW: f32 = worldgen::WORLD_FLOOR as f32 - 32.0;

pub struct GhostShipPlugin;

impl Plugin for GhostShipPlugin {
    fn build(&self, app: &mut App) {
        let book = rules::load(include_str!("../../../../assets/data/ghost_ships.ron")).unwrap_or_else(|e| panic!("ghost_ships.ron: {e}"));
        app.insert_resource(GhostBook(book))
            .insert_resource(Dice(Rng(0x6405_7511_9E0F)))
            .add_message::<SpawnGhostShip>()
            .add_systems(crate::menu::GameStartup, spawn_bar)
            .add_systems(crate::menu::GameUpdate, aim.after(crate::creatures::aim).after(crate::player::PlayerSet).before(InteractSet))
            .add_systems(crate::menu::GameUpdate, (astral_arrival, spawn, take_hits, sail, fly_balls, draw, crew, bar).chain().after(InteractSet));
    }
}

#[derive(Resource)]
pub struct GhostBook(pub Book);

#[derive(Resource)]
struct Dice(Rng);

/// Put a ghost ship on the water at `at` (a point on the surface).
#[derive(Message, Debug, Clone)]
pub struct SpawnGhostShip {
    /// ghost_ships.ron `id`.
    pub kind: String,
    pub at: Vec3,
    pub yaw: f32,
    /// Health scale (the astral place's strength).
    pub boost: f32,
    /// Came with an astral visit (goes when it ends).
    pub astral: bool,
}

/// One ghost ship (on its model's root).
#[derive(Component)]
pub struct GhostShip {
    pub ship: rules::Ship,
    astral: bool,
    crew: Vec<Entity>,
    flash: f32,
    /// The oars' stroke (radians).
    stroke: f32,
    /// Its materials, for the hurt flash.
    mats: Vec<(Handle<StandardMaterial>, LinearRgba)>,
}

/// An oar of a ghost ship (-1 port, +1 starboard).
#[derive(Component)]
struct Oar(f32);

/// Where a crew member stands and what it does.
#[derive(Clone, Copy, PartialEq)]
enum Role {
    Captain,
    /// Rows on this side (-1 port, +1 starboard).
    Rower(f32),
    /// Works the cannon on this side.
    Gunner(f32),
}

impl Role {
    /// Feet (ship frame at scale 1) and which way it faces (yaw, ship frame).
    fn post(self) -> (Vec3, f32) {
        use std::f32::consts::{FRAC_PI_2, PI};
        match self {
            Role::Captain => (Vec3::new(0.0, DECK, 3.6), 0.0),
            Role::Rower(s) => (Vec3::new(0.7 * s, DECK, 0.9), PI),
            Role::Gunner(s) => (Vec3::new(rules::CANNON.x * s - 0.75 * s, DECK, rules::CANNON.z + 0.1), -FRAC_PI_2 * s),
        }
    }
}

/// A crew member's body.
#[derive(Component)]
struct CrewMember {
    ship: Entity,
    role: Role,
}

/// A cannonball in flight.
#[derive(Component)]
struct Ball {
    vel: Vec3,
    damage: f32,
    splash: f32,
    life: f32,
    trail: f32,
}

fn rgb(c: (f32, f32, f32)) -> Color {
    Color::srgb(c.0, c.1, c.2)
}

/// The water's top in a column, searching down from `from` at most `depth` blocks.
fn find_surface(world: &World, blocks: &Blocks, water: &Water, x: i32, z: i32, from: f32, depth: i32) -> Option<f32> {
    let top = from.floor() as i32;
    for y in (top - depth..=top).rev() {
        let b = world.block(BlockPos::new(x, y, z))?;
        if water.is(b) {
            return crate::boat::surface(world, blocks, water)(x, z, y as f32);
        }
        if blocks.registry.get(b).solid {
            return None;
        }
    }
    None
}

/// A spot on open water `near..far` (flat) from `around` where a hull fits,
/// and a bow heading that fits there.
#[allow(clippy::too_many_arguments)]
fn water_spot(world: &World, blocks: &Blocks, water: &Water, hull: crate::boat::sail::Hull, around: Vec3, near: f32, far: f32, roll: &mut dyn FnMut() -> f32) -> Option<(Vec3, f32)> {
    let surface = crate::boat::surface(world, blocks, water);
    for _ in 0..24 {
        let a = roll() * std::f32::consts::TAU;
        let r = near + (far - near) * roll();
        let (x, z) = (around.x + a.cos() * r, around.z + a.sin() * r);
        let Some(s) = find_surface(world, blocks, water, x.floor() as i32, z.floor() as i32, around.y + 12.0, 72) else { continue };
        let at = Vec3::new(x.floor() + 0.5, s, z.floor() + 0.5);
        for t in 0..4 {
            let yaw = a + t as f32 * std::f32::consts::FRAC_PI_4;
            if crate::boat::sail::afloat(at, yaw, hull, &surface) {
                return Some((at, yaw));
            }
        }
    }
    None
}

/// During a visit to a place with water, a ship now and then, after the calm
/// start; sometimes, late on, the legendary one. When the visit ends they go.
#[allow(clippy::too_many_arguments)]
fn astral_arrival(
    mut commands: Commands,
    book: Res<GhostBook>,
    astral: Res<crate::astral::Astral>,
    data: Res<crate::astral::Data>,
    player: Res<Player>,
    (world, blocks, water): (Res<World>, Res<Blocks>, Option<Res<Water>>),
    mut dice: ResMut<Dice>,
    ships: Query<(Entity, &GhostShip)>,
    mut spawn: MessageWriter<SpawnGhostShip>,
    mut toast: MessageWriter<Notice>,
    // (visit, next due, legend came this visit)
    mut next: Local<Option<(u32, f32, bool)>>,
) {
    let Some(v) = astral.visit.as_ref() else {
        for (e, s) in &ships {
            if s.astral {
                despawn(&mut commands, e, s);
            }
        }
        *next = None;
        return;
    };
    let s = &book.0.spawn;
    let Some(water) = water else { return };
    if !s.areas.contains(&v.chain) || !player.ready || !crate::astral::in_astral(player.pos) {
        return;
    }
    let (due, legend_came) = match *next {
        Some((n, at, l)) if n == astral.visits => (at, l),
        _ => {
            *next = Some((astral.visits, s.first, false));
            (s.first, false)
        }
    };
    let secs = crate::astral::rules::clock(v.seconds);
    if secs < due {
        return;
    }
    let up = ships.iter().filter(|(_, g)| g.astral && g.ship.alive()).count() as u32;
    let cap = (s.cap + (secs / 60.0 * s.cap_per_minute) as u32).min(s.cap_max);
    let every = (s.every * (1.0 - secs / 900.0)).max(s.every_min);
    if up >= cap {
        *next = Some((astral.visits, secs + 10.0, legend_came));
        return;
    }
    let dice = &mut dice.0;
    let threat = crate::astral::rules::threat(v.seconds).0;
    let legend = !legend_came && threat >= s.legendary_threat && dice.unit() < s.legendary_chance;
    let id = if legend { "legendary_ghost_ship" } else { "ghost_ship" };
    let Some(kind) = book.0.kind(id) else { return };
    let mut roll = || dice.unit();
    let Some((at, yaw)) = water_spot(&world, &blocks, &water, book.0.ships[kind].hull, player.pos, s.near, s.far, &mut roll) else {
        // No open water round you: look again soon.
        *next = Some((astral.visits, secs + 5.0, legend_came));
        return;
    };
    *next = Some((astral.visits, secs + every, legend_came || legend));
    let boost = data.0.strength(v.chain) * crate::astral::rules::pressure(v.seconds).boost;
    spawn.write(SpawnGhostShip { kind: id.into(), at, yaw, boost, astral: true });
    let k = &book.0.ships[kind];
    toast.write(if legend { Notice::warn(k.name.clone()).detail("A legend rises from the deep") } else { Notice::warn(k.name.clone()).detail("Something rises from the water") });
}

fn despawn(commands: &mut Commands, e: Entity, s: &GhostShip) {
    for c in &s.crew {
        commands.entity(*c).despawn();
    }
    commands.entity(e).despawn();
}

/// Each ship comes up out of the water through a flat portal, crew aboard.
#[allow(clippy::too_many_arguments)]
fn spawn(
    mut commands: Commands,
    mut msgs: MessageReader<SpawnGhostShip>,
    book: Res<GhostBook>,
    mut open: MessageWriter<crate::portal::OpenPortal>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut sound: MessageWriter<PlaySound>,
) {
    for m in msgs.read() {
        let Some(kind) = book.0.kind(&m.kind) else {
            warn!("ghost_ships.ron has no ship {}", m.kind);
            continue;
        };
        let k = &book.0.ships[kind];
        open.write(crate::portal::OpenPortal {
            centre: m.at + Vec3::Y * 0.05,
            lie: crate::portal::Lie::Flat,
            size: Vec2::splat(k.hull.half.y * 2.6 * k.scale),
            hold: book.0.rise + 0.5,
        });
        sound.write(PlaySound::new("growl_0").at(m.at).speed(0.55).gain(1.2));
        let mut ship = rules::Ship::rising(kind, k, m.at, m.yaw);
        ship.max *= m.boost.max(0.1);
        ship.health = ship.max;
        let (root, mats) = build_model(&mut commands, &mut meshes, &mut materials, k);
        let crew_looks = &book.0.crew;
        let mut crew = Vec::new();
        for role in [Role::Captain, Role::Rower(-1.0), Role::Rower(1.0), Role::Gunner(-1.0), Role::Gunner(1.0)] {
            let looks = match role {
                Role::Captain => &crew_looks.captain,
                Role::Rower(_) => &crew_looks.rower,
                Role::Gunner(_) => &crew_looks.gunner,
            };
            let (post, yaw) = role.post();
            let at = ship.v.to_world(post * k.scale) - Vec3::Y * 20.0;
            let (body_root, rig) = body::build(&mut commands, &mut meshes, &mut materials, looks, at, m.yaw + yaw);
            commands.entity(body_root).insert((rig, crate::combat::Ghost::default(), CrewMember { ship: root, role }, Name::new("Ghost crew")));
            crew.push(body_root);
        }
        commands.entity(root).insert((
            GhostShip { ship, astral: m.astral, crew, flash: 0.0, stroke: 0.0, mats },
            crate::combat::ShotBox { min: hull_min(k), max: hull_max(k) },
            Name::new(k.name.clone()),
        ));
    }
}

/// The ship's box in its own frame, before scaling (for aim and blows).
fn hull_min(k: &rules::ShipKind) -> Vec3 {
    Vec3::new(-k.hull.half.x, -0.6, -k.hull.half.y) / k.scale
}
fn hull_max(k: &rules::ShipKind) -> Vec3 {
    Vec3::new(k.hull.half.x, DECK + 1.9, k.hull.half.y) / k.scale
}

/// The ship's boxes: a dark hull with a raised stern, rails, a mast with a
/// torn sail, oars, two cannons, a helm and green-glowing lanterns.
fn build_model(commands: &mut Commands, meshes: &mut Assets<Mesh>, materials: &mut Assets<StandardMaterial>, k: &rules::ShipKind) -> (Entity, Vec<(Handle<StandardMaterial>, LinearRgba)>) {
    let (gr, gg, gb) = k.glow_color;
    let glow_lin = LinearRgba::rgb(gr * 4.0, gg * 4.0, gb * 4.0);
    let mut mats = Vec::new();
    let mut mat = |c: (f32, f32, f32), glow: f32, materials: &mut Assets<StandardMaterial>| {
        let emissive = LinearRgba::rgb(gr, gg, gb) * glow;
        let h = materials.add(StandardMaterial { base_color: rgb(c), emissive, perceptual_roughness: 0.9, ..default() });
        mats.push((h.clone(), emissive));
        h
    };
    let hull = mat(k.hull_color, 0.04, materials);
    let trim = mat(k.trim_color, 0.08, materials);
    let deck = mat((k.hull_color.0 * 1.3, k.hull_color.1 * 1.3, k.hull_color.2 * 1.3), 0.03, materials);
    let iron = mat((0.12, 0.13, 0.14), 0.02, materials);
    let sail = materials.add(StandardMaterial {
        base_color: Color::srgba(k.sail_color.0, k.sail_color.1, k.sail_color.2, 0.55),
        emissive: LinearRgba::rgb(gr, gg, gb) * 0.35,
        alpha_mode: AlphaMode::Blend,
        cull_mode: None,
        ..default()
    });
    let lamp = materials.add(StandardMaterial { base_color: rgb(k.glow_color), emissive: glow_lin, unlit: true, ..default() });
    let (x, z) = (k.hull.half.x / k.scale, k.hull.half.y / k.scale);
    #[rustfmt::skip]
    let parts: Vec<(Vec3, Vec3, Handle<StandardMaterial>)> = vec![
        // Keel and hull, narrowing to the bow.
        (Vec3::new(0.8, 0.4, z * 2.0 - 0.4), Vec3::new(0.0, -0.45, 0.0), iron.clone()),
        (Vec3::new(x * 2.0, 1.2, z * 1.4), Vec3::new(0.0, 0.3, 0.3 * z), hull.clone()),
        (Vec3::new(x * 1.4, 1.1, z * 0.45), Vec3::new(0.0, 0.35, -z * 0.62), hull.clone()),
        (Vec3::new(x * 0.7, 1.0, z * 0.2), Vec3::new(0.0, 0.45, -z * 0.92), hull.clone()),
        (Vec3::new(0.18, 0.18, 1.6), Vec3::new(0.0, 1.0, -z - 0.5), trim.clone()),
        // Deck.
        (Vec3::new(x * 2.0 - 0.2, 0.08, z * 1.9), Vec3::new(0.0, DECK, 0.0), deck.clone()),
        // Raised stern and its rail.
        (Vec3::new(x * 2.0, 0.9, 1.6), Vec3::new(0.0, DECK + 0.35, z - 0.8), hull.clone()),
        (Vec3::new(x * 2.0, 0.12, 0.12), Vec3::new(0.0, DECK + 1.3, z - 0.06), trim.clone()),
        // Rails either side.
        (Vec3::new(0.12, 0.45, z * 1.5), Vec3::new(x - 0.06, DECK + 0.25, 0.1), trim.clone()),
        (Vec3::new(0.12, 0.45, z * 1.5), Vec3::new(-x + 0.06, DECK + 0.25, 0.1), trim.clone()),
        // The mast, its yard and a torn sail.
        (Vec3::new(0.22, 6.6, 0.22), Vec3::new(0.0, DECK + 3.3, -0.5), trim.clone()),
        (Vec3::new(x * 2.6, 0.14, 0.14), Vec3::new(0.0, DECK + 5.9, -0.5), trim.clone()),
        (Vec3::new(x * 2.3, 3.6, 0.05), Vec3::new(0.0, DECK + 3.9, -0.42), sail.clone()),
        (Vec3::new(x * 1.2, 1.0, 0.05), Vec3::new(-x * 0.4, DECK + 1.7, -0.42), sail.clone()),
        // The helm: post and wheel, ahead of the captain.
        (Vec3::new(0.12, 0.9, 0.12), Vec3::new(0.0, DECK + 0.45, 3.0), trim.clone()),
        (Vec3::new(0.8, 0.8, 0.07), Vec3::new(0.0, DECK + 1.1, 3.0), trim.clone()),
        // Stern lanterns and one at the bow.
        (Vec3::new(0.25, 0.32, 0.25), Vec3::new(x - 0.2, DECK + 1.6, z - 0.1), lamp.clone()),
        (Vec3::new(0.25, 0.32, 0.25), Vec3::new(-x + 0.2, DECK + 1.6, z - 0.1), lamp.clone()),
        (Vec3::new(0.25, 0.32, 0.25), Vec3::new(0.0, DECK + 0.9, -z - 0.1), lamp.clone()),
    ];
    let cube = meshes.add(Cuboid::new(1.0, 1.0, 1.0));
    let root = commands
        .spawn((Transform::default().with_scale(Vec3::splat(k.scale)), Visibility::default()))
        .with_children(|c| {
            for (size, at, m) in parts {
                c.spawn((Mesh3d(cube.clone()), MeshMaterial3d(m), Transform::from_translation(at).with_scale(size)));
            }
            // Cannons: a barrel on a carriage, pointing out over each rail.
            for side in [-1.0f32, 1.0] {
                let at = rules::cannon(side);
                c.spawn((Mesh3d(cube.clone()), MeshMaterial3d(hull.clone()), Transform::from_translation(at - Vec3::new(0.25 * side, 0.25, 0.0)).with_scale(Vec3::new(0.7, 0.25, 0.6))));
                c.spawn((Mesh3d(cube.clone()), MeshMaterial3d(iron.clone()), Transform::from_translation(at).with_scale(Vec3::new(1.1, 0.3, 0.3))));
            }
            // Oars out over the water by the rowers.
            for side in [-1.0f32, 1.0] {
                c.spawn((Oar(side), oar_pose(x, side, 0.0), Visibility::default())).with_children(|o| {
                    o.spawn((Mesh3d(cube.clone()), MeshMaterial3d(trim.clone()), Transform::from_xyz(1.2 * side, 0.0, 0.0).with_scale(Vec3::new(3.0, 0.08, 0.08))));
                    o.spawn((Mesh3d(cube.clone()), MeshMaterial3d(trim.clone()), Transform::from_xyz(2.5 * side, 0.0, 0.0).with_scale(Vec3::new(0.7, 0.04, 0.3))));
                });
            }
            let light = Color::srgb(gr, gg, gb);
            c.spawn((PointLight { color: light, intensity: 60_000.0, range: 14.0, shadow_maps_enabled: false, ..default() }, Transform::from_xyz(0.0, DECK + 2.0, z - 0.5)));
            c.spawn((PointLight { color: light, intensity: 30_000.0, range: 10.0, shadow_maps_enabled: false, ..default() }, Transform::from_xyz(0.0, DECK + 1.2, -z)));
        })
        .id();
    (root, mats)
}

/// An oar at a point of its stroke, from its lock on the rail by the rowers.
fn oar_pose(half_x: f32, side: f32, stroke: f32) -> Transform {
    let sweep = 0.4 * stroke.sin();
    let dip = 0.35 + 0.15 * stroke.cos();
    Transform::from_translation(Vec3::new(half_x * side, DECK + 0.4, 0.9)).with_rotation(Quat::from_rotation_y(sweep * side) * Quat::from_rotation_z(-dip * side))
}

/// Point at a ship to hit it with a fist, tool or axe (`Strike`).
#[allow(clippy::type_complexity)]
fn aim(cam: Single<&Transform, With<FlyCamera>>, mode: Res<MoveMode>, ships: Query<(Entity, &Transform, &crate::combat::ShotBox), (With<GhostShip>, Without<FlyCamera>)>, mut aimed: ResMut<Aimed>) {
    let reach = if *mode == MoveMode::Fly { crate::interact::FLY_REACH } else { crate::interact::REACH };
    let (o, d) = (cam.translation, cam.forward().as_vec3());
    for (e, tf, b) in &ships {
        if let Some(t) = b.ray(tf, o, d)
            && t <= reach
            && t < aimed.dist
        {
            *aimed = Aimed { entity: Some(e), dist: t };
        }
    }
}

/// Blows on a ship: fists and tools you aim, sword cuts that reach its side,
/// gunshots. At none it sinks, crew and all.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn take_hits(
    mut strikes: MessageReader<Strike>,
    mut swung: MessageReader<Swung>,
    aimed: Res<Aimed>,
    book: Res<GhostBook>,
    mut ships: Query<(Entity, &Transform, &crate::combat::ShotBox, &mut GhostShip)>,
    (mut sound, mut bursts, mut impact, mut gain, mut slain, mut toast): (
        MessageWriter<PlaySound>,
        MessageWriter<Burst>,
        MessageWriter<Impact>,
        MessageWriter<crate::progress::GainXp>,
        MessageWriter<crate::combat::FoeSlain>,
        MessageWriter<Notice>,
    ),
) {
    let mut blows: Vec<(Entity, f32, Vec3)> = strikes.read().filter_map(|s| ships.get(s.entity).ok().map(|(e, tf, ..)| (e, s.damage, tf.translation))).collect();
    for s in swung.read() {
        for (e, tf, b, _) in &ships {
            let near = b.nearest(tf, s.origin);
            let to = near - s.origin;
            if to.length() <= s.reach + 0.4 && crate::combat::ahead_of(s.dir, to, s.arc) || (aimed.entity == Some(e) && aimed.dist <= s.reach) {
                blows.push((e, s.damage, near));
            }
        }
    }
    for (e, damage, at) in blows {
        let Ok((_, _, _, mut g)) = ships.get_mut(e) else { continue };
        let k = &book.0.ships[g.ship.kind];
        if !g.ship.alive() || g.ship.mode == Mode::Rise {
            continue;
        }
        let sunk = g.ship.hit(damage);
        g.flash = HURT_FLASH;
        sound.write(PlaySound::new("hit").at(at).speed(0.8));
        bursts.write(Burst::new(at, BurstKind::Chips, 8));
        impact.write(Impact { strength: if sunk { 1.0 } else { 0.5 } });
        if sunk {
            sound.write(PlaySound::new("growl_1").at(at).speed(0.6).gain(1.4));
            gain.write(crate::progress::GainXp { xp: k.xp, why: "kill".into() });
            toast.write(Notice::good(format!("{} sinks", k.name)));
            if g.astral {
                slain.write(crate::combat::FoeSlain { tag: SLAIN_TAG, at: g.ship.v.pos });
            }
        }
    }
}

/// Sail, fire, sink. Sunk ships and their crews go.
#[allow(clippy::too_many_arguments)]
fn sail(
    mut commands: Commands,
    time: Res<Time>,
    book: Res<GhostBook>,
    (world, blocks, water): (Res<World>, Res<Blocks>, Option<Res<Water>>),
    player: Res<Player>,
    mode: Res<MoveMode>,
    mut dice: ResMut<Dice>,
    mut ships: Query<(Entity, &mut GhostShip)>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    (mut sound, mut bursts): (MessageWriter<PlaySound>, MessageWriter<Burst>),
) {
    let Some(water) = water else { return };
    let dt = time.delta_secs().min(0.05);
    let surface = crate::boat::surface(&world, &blocks, &water);
    let solid = |p: IVec3| world.block(BlockPos::new(p.x, p.y, p.z)).is_none_or(|b| blocks.registry.get(b).solid);
    let clear = |from: Vec3, to: Vec3| {
        let d = to - from;
        let len = d.length();
        // Only the last stretch: a ball arcs over low things in between.
        voxel::raycast::raycast(from.to_array(), (d / len.max(1e-3)).to_array(), (len - 0.8).max(0.0), |p: BlockPos| world.block(p).is_some_and(|b| blocks.registry.get(b).solid)).is_none()
    };
    // Like the creatures, they leave a flying player be.
    let you = (*mode != MoveMode::Fly && player.ready).then_some(player.pos);
    let chest = you.map(|p| p + Vec3::Y * 0.9);
    let dice = &mut dice.0;
    let mut roll = || dice.unit();
    for (e, mut g) in &mut ships {
        let k = &book.0.ships[g.ship.kind];
        if g.ship.step(&book.0, dt, you, &surface, &solid, &mut roll) || g.ship.v.pos.y < LOST_BELOW {
            despawn(&mut commands, e, &g);
            continue;
        }
        let speed = g.ship.v.vel.length();
        g.stroke = (g.stroke + (1.5 + speed * 0.5) * dt) % std::f32::consts::TAU;
        for shot in g.ship.fire(k, chest, GRAVITY, &clear, &mut roll) {
            let r = 0.22 * k.scale;
            let (gr, gg, gb) = k.glow_color;
            commands.spawn((
                Ball { vel: shot.vel, damage: k.ball_damage, splash: k.splash, life: 6.0, trail: 0.0 },
                Mesh3d(meshes.add(Sphere::new(r))),
                MeshMaterial3d(materials.add(StandardMaterial { base_color: Color::srgb(0.08, 0.09, 0.1), emissive: LinearRgba::rgb(gr, gg, gb) * 0.6, ..default() })),
                Transform::from_translation(shot.from),
                bevy::light::NotShadowCaster,
            ));
            sound.write(PlaySound::new("gunshot").at(shot.from).speed(0.45).gain(1.5));
            bursts.write(Burst::new(shot.from + shot.vel.normalize_or_zero() * 0.6, BurstKind::Smoke, 14));
        }
    }
}

/// Cannonballs arc down; they burst on the first solid block, on water, or
/// by you, hurting you fully close by and less out to their splash.
#[allow(clippy::too_many_arguments)]
fn fly_balls(
    mut commands: Commands,
    time: Res<Time>,
    (world, blocks, water): (Res<World>, Res<Blocks>, Option<Res<Water>>),
    player: Res<Player>,
    mode: Res<MoveMode>,
    mut balls: Query<(Entity, &mut Transform, &mut Ball)>,
    mut hurt: MessageWriter<Damage>,
    (mut sound, mut bursts): (MessageWriter<PlaySound>, MessageWriter<Burst>),
) {
    let dt = time.delta_secs().min(0.05);
    let body = player.pos + Vec3::Y * 0.9;
    for (e, mut tf, mut b) in &mut balls {
        b.life -= dt;
        b.vel.y -= GRAVITY * dt;
        let next = tf.translation + b.vel * dt;
        b.trail -= dt;
        if b.trail <= 0.0 {
            b.trail = 0.05;
            bursts.write(Burst::new(tf.translation, BurstKind::Wisp, 1));
        }
        let cell = world.block(BlockPos::from_world(next.to_array()));
        let wet = cell.is_some_and(|c| water.as_ref().is_some_and(|w| w.is(c)));
        let wall = cell.is_some_and(|c| blocks.registry.get(c).solid);
        let by_you = next.distance(body) <= DIRECT;
        if !(by_you || wall || wet || b.life <= 0.0) {
            tf.translation = next;
            continue;
        }
        commands.entity(e).despawn();
        if b.life <= 0.0 {
            continue;
        }
        // Burst: it hurts by how near you are.
        let d = next.distance(body);
        if *mode != MoveMode::Fly && (by_you || d <= b.splash) {
            let share = if by_you { 1.0 } else { 1.0 - 0.6 * (d / b.splash.max(0.01)) };
            hurt.write(Damage { amount: b.damage * share, cause: DamageCause::Blunt });
        }
        if wet {
            bursts.write(Burst::new(next, BurstKind::Wisp, 18));
            sound.write(PlaySound::new("step_splash_0").at(next).speed(0.5).gain(1.6));
        } else {
            bursts.write(Burst::new(next, BurstKind::Chips, 14));
            bursts.write(Burst::new(next, BurstKind::Smoke, 10));
            sound.write(PlaySound::new("hit").at(next).speed(0.55).gain(1.4));
        }
    }
}

/// Keep each model where its ship is, oars pulling, the hurt flash fading.
fn draw(
    time: Res<Time>,
    book: Res<GhostBook>,
    mut ships: Query<(Entity, &mut Transform, &mut GhostShip), Without<Oar>>,
    mut oars: Query<(&ChildOf, &Oar, &mut Transform), Without<GhostShip>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let dt = time.delta_secs();
    for (e, mut tf, mut g) in &mut ships {
        let k = &book.0.ships[g.ship.kind];
        let sunk = g.ship.sunk(&book.0);
        let mut rot = g.ship.v.rotation();
        // Sinking: down by the bow, rolling over a little.
        if g.ship.mode == Mode::Sink {
            let t = (g.ship.timer / book.0.sink.max(0.01)).min(1.0);
            rot *= Quat::from_rotation_x(-0.35 * t) * Quat::from_rotation_z(0.25 * t);
        }
        // Flying: tipped into its turns.
        if matches!(g.ship.mode, Mode::Lift | Mode::Fly | Mode::Land) {
            rot *= Quat::from_rotation_z(0.08 * (time.elapsed_secs() * 0.9).sin());
        }
        *tf = Transform::from_translation(g.ship.v.pos + Vec3::Y * sunk).with_rotation(rot).with_scale(Vec3::splat(k.scale));
        let half_x = k.hull.half.x / k.scale;
        for (parent, oar, mut otf) in &mut oars {
            if parent.parent() == e {
                *otf = oar_pose(half_x, oar.0, g.stroke);
            }
        }
        if g.flash > 0.0 {
            g.flash = (g.flash - dt).max(0.0);
            let f = g.flash / HURT_FLASH;
            for (h, base) in &g.mats {
                if let Some(mut m) = materials.get_mut(h) {
                    m.emissive = base.mix(&LinearRgba::rgb(1.6, 0.1, 0.05), f);
                }
            }
        }
    }
}

/// The crew at their posts: the captain at the helm, rowers pulling with the
/// stroke, gunners by their cannons, rocked back when one fires.
fn crew(
    real: Res<Time<Real>>,
    game: Res<Time>,
    player: Res<Player>,
    ships: Query<(&GlobalTransform, &GhostShip)>,
    mut bodies: Query<(&mut Transform, &mut Rig, &CrewMember)>,
    mut parts: Parts,
) {
    let dt = real.delta_secs().min(0.05);
    let gdt = game.delta_secs().min(0.05);
    let eye = player.pos + Vec3::Y * player.eye;
    for (mut tf, mut rig, c) in &mut bodies {
        let Ok((ship_tf, g)) = ships.get(c.ship) else { continue };
        let (post, yaw) = c.role.post();
        tf.translation = ship_tf.transform_point(post);
        let facing = g.ship.v.yaw + yaw;
        let d = eye - (tf.translation + Vec3::Y * crate::npc::EYES);
        let focus = Some([crate::npc::motion::wrap(crate::npc::yaw_of(d) - rig.facing()), d.y.atan2(Vec2::new(d.x, d.z).length())]);
        let hold = Limbs::hold();
        let (arms, act, sway) = match c.role {
            Role::Captain => (Limbs { shoulder: 1.15, left_shoulder: 1.15, elbow: 0.5, left_elbow: 0.5, ..hold }, None, [0.0, 0.0]),
            Role::Rower(_) => {
                let pull = g.stroke.sin();
                (Limbs { shoulder: 1.0 + 0.45 * pull, left_shoulder: 1.0 + 0.45 * pull, elbow: 0.7 - 0.55 * pull, left_elbow: 0.7 - 0.55 * pull, ..hold }, Some((crate::npc::dialogue::Anim::Sit, 1)), [0.25 * pull, 0.0])
            }
            Role::Gunner(s) => {
                let since = g.ship.fired[if s < 0.0 { 0 } else { 1 }];
                let kick = (1.0 - since / 0.6).clamp(0.0, 1.0);
                (Limbs { shoulder: 0.6, left_shoulder: 0.6, elbow: 1.2, left_elbow: 1.2, ..hold }, None, [0.15 - 0.4 * kick, 0.0])
            }
        };
        let drive = Drive {
            yaw: facing,
            turn: 0.05,
            speed: 0.0,
            walk: 2.4,
            game_dt: gdt,
            focus,
            gesture: 0.0,
            mood: Mood::Angry,
            mouth: (0.0, 0.85),
            speaking: 0.0,
            arms: Some(arms),
            sway,
            act,
            kick: None,
            swipe: None,
            brace: (if matches!(c.role, Role::Gunner(_)) { 0.6 } else { 0.0 }, 0),
        };
        body::drive(&mut tf, &mut rig, &mut parts, dt, &drive);
    }
}

/// The nearest ship's health bar (under the serpent's).
#[derive(Component)]
struct Bar;
#[derive(Component)]
struct BarFill;
#[derive(Component)]
struct BarName;

fn spawn_bar(mut commands: Commands) {
    commands
        .spawn((
            Bar,
            Visibility::Hidden,
            Node { position_type: PositionType::Absolute, top: Val::Px(232.0), width: Val::Percent(100.0), flex_direction: FlexDirection::Column, align_items: AlignItems::Center, row_gap: Val::Px(4.0), ..default() },
        ))
        .with_children(|c| {
            c.spawn((BarName, Text::new(""), TextFont { font_size: FontSize::Px(crate::theme::sizes::HEADING), ..default() }, TextColor(Color::srgb(0.7, 1.0, 0.9))));
            c.spawn((Node { width: Val::Px(420.0), height: Val::Px(14.0), border: UiRect::all(Val::Px(2.0)), ..default() }, BackgroundColor(Color::srgba(0.03, 0.08, 0.07, 0.85)), BorderColor::all(Color::srgb(0.25, 0.45, 0.4))))
                .with_child((BarFill, Node { width: Val::Percent(100.0), height: Val::Percent(100.0), ..default() }, BackgroundColor(Color::srgb(0.3, 0.9, 0.7))));
        });
}

fn bar(
    book: Res<GhostBook>,
    player: Res<Player>,
    ships: Query<&GhostShip>,
    mut ui: Query<&mut Visibility, With<Bar>>,
    mut fill: Query<&mut Node, With<BarFill>>,
    mut name: Query<&mut Text, With<BarName>>,
) {
    let near = ships
        .iter()
        .filter(|g| g.ship.alive() && !matches!(g.ship.mode, Mode::Rise | Mode::Wander) && g.ship.v.pos.distance(player.pos) < BAR_RANGE)
        .min_by(|a, b| a.ship.v.pos.distance(player.pos).total_cmp(&b.ship.v.pos.distance(player.pos)));
    for mut v in &mut ui {
        v.set_if_neq(if near.is_some() { Visibility::Inherited } else { Visibility::Hidden });
    }
    let Some(g) = near else { return };
    let w = Val::Percent(g.ship.share() * 100.0);
    for mut n in &mut fill {
        if n.width != w {
            n.width = w;
        }
    }
    let title = &book.0.ships[g.ship.kind].name;
    for mut t in &mut name {
        if t.0 != *title {
            t.0 = title.clone();
        }
    }
}

/// Dev menu: a ship of this kind on open water near you (the legendary one
/// comes up flying if there's no water near). False if nowhere would do.
#[allow(clippy::too_many_arguments)]
pub fn spawn_near(kind: &str, book: &GhostBook, world: &World, blocks: &Blocks, water: Option<&Water>, player: Vec3, seed: u64, spawn: &mut MessageWriter<SpawnGhostShip>) -> bool {
    let Some(k) = book.0.kind(kind).map(|i| &book.0.ships[i]) else { return false };
    let mut rng = Rng(seed | 1);
    let mut roll = || rng.unit();
    if let Some(water) = water
        && let Some((at, yaw)) = water_spot(world, blocks, water, k.hull, player, 12.0, 48.0, &mut roll)
    {
        spawn.write(SpawnGhostShip { kind: kind.into(), at, yaw, boost: 1.0, astral: false });
        return true;
    }
    if k.fly.is_some() {
        spawn.write(SpawnGhostShip { kind: kind.into(), at: player + Vec3::new(20.0, 10.0, 0.0), yaw: 0.0, boost: 1.0, astral: false });
        return true;
    }
    false
}

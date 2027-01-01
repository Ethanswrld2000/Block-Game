//! The eyeball wizard (kind in `assets/data/wizard.ron`, pure rules in
//! `rules`): a robed caster with one big eye for a head, floating a little
//! over the ground with a staff in its right hand. It keeps its distance and
//! every few seconds raises the staff: a mark burns on the ground at your
//! feet and follows you, then stops, and a falling star (the same streak as
//! the astral plane's Starfall, `astral::weather::star_streak`) comes down on
//! it. Step out of the mark. Hitting it knocks it back and breaks the cast.
//!
//! On the astral plane it comes to the places listed in wizard.ron
//! `spawn.areas` (astral.ron `chain`), up through a portal on an island near
//! you, more often the longer you stay; they go when the visit ends and their
//! fall rolls the astral loot. The dev menu's Creatures tab puts one ahead of
//! you. Not saved.
//!
//! Screenshots: `BLOCKGAME_WIZARD=stalk|channel|meteor` puts one 8 blocks
//! ahead of the camera, held still (`meteor` also holds a falling star).

pub mod rules;

use bevy::prelude::*;
use voxel::BlockPos;

use crate::blocks::Blocks;
use crate::camera::FlyCamera;
use crate::combat::ahead_of;
use crate::combat::feel::Impact;
use crate::creatures::brain::Rng;
use crate::interact::{Aimed, InteractSet, Strike, Swung};
use crate::player::{Damage, DamageCause, MoveMode, Player};
use crate::portal::{Emerging, OpenPortal};
use crate::sound::PlaySound;
use crate::station::particles::{Burst, BurstKind};
use crate::survival::Survival;
use crate::world::World;
use rules::{Event, Meteor, Mode, Wizard, WizardKind};

/// Seconds a hurt wizard flashes red.
const HURT_FLASH: f32 = 0.25;
/// Its body: half width and height (from the robe's hem), for being hit.
const HALF: f32 = 0.42;
const HEIGHT: f32 = 1.95;
/// The eyeball's width.
const EYE: f32 = 0.58;
/// Where the head and shoulders sit over the hem.
const HEAD_Y: f32 = 1.64;
const SHOULDER_Y: f32 = 1.12;
const SHOULDER_X: f32 = 0.39;
const ARM: f32 = 0.62;
/// Astral wizards this far from you go.
const LOST_AT: f32 = 140.0;
const STEP_MAX: f32 = 1.0 / 20.0;
/// Tags its fall on the astral plane (`astral::slain` rolls the loot).
const SLAIN_TAG: u32 = crate::astral::TAG | 0x60;

pub struct WizardPlugin;

impl Plugin for WizardPlugin {
    fn build(&self, app: &mut App) {
        let kind = rules::load(include_str!("../../../../assets/data/wizard.ron")).unwrap_or_else(|e| panic!("wizard.ron: {e}"));
        app.insert_resource(WizardBook { kind })
            .insert_resource(WizardDice(Rng(0x0E7E_BA11_5EE5)))
            .add_message::<SpawnWizard>()
            .init_gizmo_group::<MeteorGizmos>()
            .add_systems(crate::menu::GameStartup, setup)
            .add_systems(crate::menu::GameUpdate, aim.after(crate::creatures::aim).after(crate::player::PlayerSet).before(InteractSet))
            .add_systems(crate::menu::GameUpdate, (pose, arrivals, spawn, take_hits, think, fall, draw, marks).chain().after(InteractSet));
    }
}

/// Put a wizard at `at` (on the ground; it rises out of a portal on the astral plane).
#[derive(Message, Debug, Clone, Copy)]
pub struct SpawnWizard {
    pub at: Vec3,
    /// Health and damage scale.
    pub boost: f32,
    /// Part of an astral visit (it goes when the visit ends, and its fall rolls the loot).
    pub astral: bool,
}

#[derive(Resource)]
pub struct WizardBook {
    pub kind: WizardKind,
}

#[derive(Resource)]
struct WizardDice(Rng);

#[derive(Default, Reflect, GizmoConfigGroup)]
struct MeteorGizmos;

/// Meshes and the materials every wizard shares.
#[derive(Resource)]
struct Kit {
    cube: Handle<Mesh>,
    trim: Handle<StandardMaterial>,
    skin: Handle<StandardMaterial>,
    vein: Handle<StandardMaterial>,
    iris: Handle<StandardMaterial>,
    pupil: Handle<StandardMaterial>,
    lid: Handle<StandardMaterial>,
    staff: Handle<StandardMaterial>,
    star: Handle<StandardMaterial>,
}

/// One wizard: its rules state and how it's drawn.
#[derive(Component)]
pub struct Caster {
    pub w: Wizard,
    visit: Option<u32>,
    robe: Handle<StandardMaterial>,
    eye: Handle<StandardMaterial>,
    orb: Handle<StandardMaterial>,
    flash: f32,
    open: f32,
    blink: f32,
    yaw: f32,
    /// Seconds since it loosed its last meteor (for the staff's thrust).
    loosed: f32,
}

#[derive(Component)]
struct Head {
    owner: Entity,
}

#[derive(Component)]
struct Iris {
    owner: Entity,
}

#[derive(Component)]
struct Lid {
    owner: Entity,
    upper: bool,
}

#[derive(Component)]
struct Arm {
    owner: Entity,
    right: bool,
}

/// The staff's grip in the right hand (kept upright whatever the arm does).
#[derive(Component)]
struct Grip {
    owner: Entity,
}

#[derive(Component)]
struct OrbLight {
    owner: Entity,
}

/// A falling star on its way down.
#[derive(Component)]
struct Falling {
    m: Meteor,
    /// Held still for screenshots.
    held: bool,
}

/// Held still for screenshots (`BLOCKGAME_WIZARD`).
#[derive(Resource)]
struct Posed;

fn rgb(c: (f32, f32, f32)) -> Color {
    Color::srgb(c.0, c.1, c.2)
}

fn setup(mut commands: Commands, book: Res<WizardBook>, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<StandardMaterial>>, mut gizmos: ResMut<GizmoConfigStore>) {
    let k = &book.kind;
    let mat = |c: Color, rough: f32| StandardMaterial { base_color: c, perceptual_roughness: rough, ..default() };
    let lid = {
        let s = rgb(k.skin_color).to_srgba();
        Color::srgb(s.red * 0.8, s.green * 0.8, s.blue * 0.85)
    };
    let star = crate::astral::weather::star_color(1.0).to_linear();
    commands.insert_resource(Kit {
        cube: meshes.add(Cuboid::new(1.0, 1.0, 1.0)),
        trim: materials.add(StandardMaterial { base_color: rgb(k.trim_color), metallic: 0.6, perceptual_roughness: 0.4, ..default() }),
        skin: materials.add(mat(rgb(k.skin_color), 0.8)),
        vein: materials.add(mat(rgb(k.vein_color), 0.7)),
        iris: materials.add(StandardMaterial { base_color: rgb(k.iris_color), emissive: rgb(k.iris_color).to_linear() * 0.8, perceptual_roughness: 0.3, ..default() }),
        pupil: materials.add(mat(Color::srgb(0.03, 0.02, 0.05), 0.2)),
        lid: materials.add(mat(lid, 0.8)),
        staff: materials.add(mat(rgb(k.staff_color), 0.9)),
        star: materials.add(StandardMaterial { base_color: Color::WHITE, emissive: LinearRgba::rgb(star.red, star.green, star.blue) * 2.0, unlit: true, ..default() }),
    });
    let (c, _) = gizmos.config_mut::<MeteorGizmos>();
    c.line.width = 5.0;
}

fn part(c: &mut ChildSpawnerCommands, kit: &Kit, mat: &Handle<StandardMaterial>, at: Vec3, size: Vec3) {
    c.spawn((Mesh3d(kit.cube.clone()), MeshMaterial3d(mat.clone()), Transform::from_translation(at).with_scale(size)));
}

/// Build one wizard (its transform is the robe's hem, facing -Z).
fn build(commands: &mut Commands, kit: &Kit, materials: &mut Assets<StandardMaterial>, k: &WizardKind, w: Wizard, visit: Option<u32>) -> Entity {
    // Faint glows of their own, so it reads against the plane's dark sky.
    let robe = materials.add(StandardMaterial { base_color: rgb(k.robe_color), emissive: rgb(k.robe_color).to_linear() * 0.25, perceptual_roughness: 0.9, ..default() });
    let eye = materials.add(StandardMaterial { base_color: rgb(k.eye_color), emissive: rgb(k.eye_color).to_linear() * 0.3, perceptual_roughness: 0.45, ..default() });
    let orb = materials.add(StandardMaterial { base_color: rgb(k.orb_color), emissive: rgb(k.orb_color).to_linear() * 2.0, ..default() });
    let at = w.pos;
    let e = commands
        .spawn((
            Caster { w, visit, robe: robe.clone(), eye: eye.clone(), orb: orb.clone(), flash: 0.0, open: 0.85, blink: 2.0, yaw: 0.0, loosed: 9.0 },
            Transform::from_translation(at),
            Visibility::default(),
            Name::new(k.name.clone()),
        ))
        .id();
    let h = EYE / 2.0;
    commands.entity(e).with_children(|c| {
        // The robe: wide skirt over the hem, narrower chest, gold hem, belt and collar. No legs: it floats.
        part(c, kit, &robe, Vec3::new(0.0, 0.33, 0.0), Vec3::new(0.78, 0.66, 0.66));
        part(c, kit, &kit.trim, Vec3::new(0.0, 0.04, 0.0), Vec3::new(0.82, 0.08, 0.7));
        part(c, kit, &robe, Vec3::new(0.0, 0.93, 0.0), Vec3::new(0.62, 0.56, 0.5));
        part(c, kit, &kit.trim, Vec3::new(0.0, 0.68, 0.0), Vec3::new(0.66, 0.07, 0.54));
        part(c, kit, &kit.trim, Vec3::new(0.0, 0.36, -0.335), Vec3::new(0.08, 0.6, 0.02));
        part(c, kit, &kit.trim, Vec3::new(0.0, 1.24, 0.0), Vec3::new(0.5, 0.1, 0.42));
        part(c, kit, &kit.skin, Vec3::new(0.0, 1.33, 0.0), Vec3::new(0.14, 0.12, 0.14));
        // The head: one eyeball, veins running back over its sides, a knot of nerve behind.
        c.spawn((Head { owner: e }, Transform::from_xyz(0.0, HEAD_Y, 0.0), Visibility::default())).with_children(|hd| {
            part(hd, kit, &eye, Vec3::ZERO, Vec3::splat(EYE));
            for (x, y, len) in [(1.0, 0.3, 0.7), (1.0, -0.3, 0.45), (-1.0, 0.2, 0.6), (-1.0, -0.35, 0.5), (0.3, 1.0, 0.55), (-0.3, 1.0, 0.4)] {
                let side = Vec3::new(x * (h + 0.005) * f32::from(x.abs() == 1.0), y * (h + 0.005) * f32::from(y.abs() == 1.0), 0.0);
                let along = Vec3::new(if x.abs() == 1.0 { 0.0 } else { x * h }, if y.abs() == 1.0 { 0.0 } else { y * h }, -h + len * EYE * 0.5);
                let thin = if x.abs() == 1.0 { Vec3::new(0.015, 0.035, len * EYE) } else { Vec3::new(0.035, 0.015, len * EYE) };
                part(hd, kit, &kit.vein, side + along, thin);
            }
            part(hd, kit, &kit.vein, Vec3::new(0.0, -0.05, h + 0.05), Vec3::new(0.16, 0.16, 0.1));
            hd.spawn((Iris { owner: e }, Mesh3d(kit.cube.clone()), MeshMaterial3d(kit.iris.clone()), Transform::from_xyz(0.0, 0.0, -h - 0.01).with_scale(Vec3::new(EYE * 0.48, EYE * 0.48, 0.02))))
                .with_children(|i| {
                    i.spawn((Mesh3d(kit.cube.clone()), MeshMaterial3d(kit.pupil.clone()), Transform::from_xyz(0.0, 0.0, -0.6).with_scale(Vec3::new(0.45, 0.45, 1.0))));
                });
            for upper in [true, false] {
                hd.spawn((Lid { owner: e, upper }, Mesh3d(kit.cube.clone()), MeshMaterial3d(kit.lid.clone()), Transform::from_xyz(0.0, 0.0, -h - 0.04)));
            }
        });
        // Arms: sleeves hanging from the shoulders, gold cuffs, pale hands.
        for right in [false, true] {
            let x = if right { SHOULDER_X } else { -SHOULDER_X };
            c.spawn((Arm { owner: e, right }, Transform::from_xyz(x, SHOULDER_Y, 0.0), Visibility::default())).with_children(|a| {
                part(a, kit, &robe, Vec3::new(0.0, -ARM * 0.42, 0.0), Vec3::new(0.2, ARM * 0.84, 0.22));
                part(a, kit, &kit.trim, Vec3::new(0.0, -ARM * 0.86, 0.0), Vec3::new(0.22, 0.06, 0.24));
                part(a, kit, &kit.skin, Vec3::new(0.0, -ARM, 0.0), Vec3::new(0.13, 0.13, 0.13));
                if right {
                    // The staff: a long pole through the fist, a gold cage holding a glowing orb at the top.
                    a.spawn((Grip { owner: e }, Transform::from_xyz(0.0, -ARM, 0.0), Visibility::default())).with_children(|g| {
                        part(g, kit, &kit.staff, Vec3::new(0.0, 0.25, 0.0), Vec3::new(0.07, 2.0, 0.07));
                        part(g, kit, &kit.trim, Vec3::new(0.0, 1.22, 0.0), Vec3::new(0.26, 0.04, 0.04));
                        part(g, kit, &kit.trim, Vec3::new(0.0, 1.22, 0.0), Vec3::new(0.04, 0.04, 0.26));
                        for (x, z) in [(0.11, 0.0), (-0.11, 0.0), (0.0, 0.11), (0.0, -0.11)] {
                            part(g, kit, &kit.trim, Vec3::new(x, 1.33, z), Vec3::new(0.035, 0.2, 0.035));
                        }
                        part(g, kit, &orb, Vec3::new(0.0, 1.36, 0.0), Vec3::splat(0.18));
                        g.spawn((OrbLight { owner: e }, PointLight { color: rgb(k.orb_color), intensity: 4_000.0, range: 6.0, shadow_maps_enabled: false, ..default() }, Transform::from_xyz(0.0, 1.36, 0.0)));
                    });
                }
            });
        }
    });
    e
}

#[allow(clippy::too_many_arguments)]
fn spawn(
    mut commands: Commands,
    mut msgs: MessageReader<SpawnWizard>,
    book: Res<WizardBook>,
    kit: Option<Res<Kit>>,
    astral: Res<crate::astral::Astral>,
    (world, blocks): (Res<World>, Res<Blocks>),
    cam: Single<&Transform, With<FlyCamera>>,
    mut dice: ResMut<WizardDice>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut open: MessageWriter<OpenPortal>,
) {
    let Some(kit) = kit else { return };
    let k = &book.kind;
    for m in msgs.read() {
        let to = cam.translation - m.at;
        let yaw = to.x.atan2(to.z) + std::f32::consts::PI;
        let (at, emerging) = crate::portal::arrive(&world, &blocks, m.at, HEIGHT, HALF * 2.0, yaw, &mut open);
        let w = Wizard::new(k, at, m.boost, dice.0.unit());
        let e = build(&mut commands, &kit, &mut materials, k, w, m.astral.then_some(astral.visits));
        commands.entity(e).insert(emerging);
    }
}

/// The top of the ground under `p` (searching from a little above it down
/// `depth` blocks), if there's room over it for a wizard.
fn ground_under(world: &World, blocks: &Blocks, p: Vec3, depth: f32) -> Option<f32> {
    let solid = |y: i32| world.block(BlockPos::new(p.x.floor() as i32, y, p.z.floor() as i32)).map(|b| blocks.registry.get(b).solid);
    let top = (p.y + 1.2).floor() as i32;
    let low = (p.y - depth).floor() as i32;
    let y = (low..=top).rev().find(|y| solid(*y) != Some(false))?;
    // Unloaded ground isn't ground; nor is a wall with no room over it.
    if solid(y) != Some(true) || (1..=2).any(|d| solid(y + d) != Some(false)) {
        return None;
    }
    Some(y as f32 + 1.0)
}

/// On the astral plane: wizards come to the places wizard.ron lists, up out of
/// a portal on an island near you, sooner and more of them the longer you stay.
#[allow(clippy::too_many_arguments)]
fn arrivals(
    astral: Res<crate::astral::Astral>,
    data: Res<crate::astral::Data>,
    book: Res<WizardBook>,
    player: Res<Player>,
    (world, blocks): (Res<World>, Res<Blocks>),
    casters: Query<&Caster>,
    mut dice: ResMut<WizardDice>,
    mut spawn: MessageWriter<SpawnWizard>,
    mut next: Local<Option<(u32, f32)>>,
) {
    let Some(v) = &astral.visit else {
        *next = None;
        return;
    };
    let s = &book.kind.spawn;
    if !player.ready || !crate::astral::in_astral(player.pos) || !s.areas.contains(&v.chain) {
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
    let secs = crate::astral::rules::clock(v.seconds);
    if secs < due {
        return;
    }
    let p = crate::astral::rules::late(secs);
    *next = Some((astral.visits, secs + rules::next_in(s, p.every, crate::astral::rules::late(0.0).every)));
    let live = casters.iter().filter(|c| c.visit == Some(astral.visits)).count() as u32;
    if live >= rules::cap(s, secs) {
        return;
    }
    for _ in 0..16 {
        let a = dice.0.unit() * std::f32::consts::TAU;
        let r = dice.0.range(s.near, s.far);
        let probe = player.pos + Vec3::new(a.cos() * r, 4.0, a.sin() * r);
        if let Some(g) = ground_under(&world, &blocks, probe, 14.0) {
            spawn.write(SpawnWizard { at: Vec3::new(probe.x, g, probe.z), boost: data.0.strength(v.chain) * p.boost, astral: true });
            return;
        }
    }
}

/// `BLOCKGAME_WIZARD=stalk|channel|meteor`: one held still ahead of the camera.
#[allow(clippy::too_many_arguments)]
fn pose(
    mut commands: Commands,
    mut done: Local<bool>,
    book: Res<WizardBook>,
    kit: Option<Res<Kit>>,
    player: Res<Player>,
    (world, blocks): (Res<World>, Res<Blocks>),
    cam: Single<&Transform, With<FlyCamera>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    if *done {
        return;
    }
    let Some(arg) = std::env::var("BLOCKGAME_WIZARD").ok() else {
        *done = true;
        return;
    };
    let Some(kit) = kit else { return };
    let k = &book.kind;
    let fwd = cam.forward().as_vec3();
    let flat = Vec3::new(fwd.x, 0.0, fwd.z).normalize_or(Vec3::NEG_Z);
    let side = Vec3::new(-flat.z, 0.0, flat.x);
    let probe = cam.translation + flat * 8.0 + side * if arg == "meteor" { 2.5 } else { 0.0 };
    // Wait till the ground there has loaded.
    let Some(g) = ground_under(&world, &blocks, probe + Vec3::Y * 4.0, 20.0) else { return };
    *done = true;
    let mut w = Wizard::new(k, Vec3::new(probe.x, g + k.hover, probe.z), 1.0, 0.0);
    w.ground = g;
    w.look = cam.translation;
    match arg.as_str() {
        "channel" => {
            w.mode = Mode::Channel;
            w.timer = k.channel * 0.85;
            // The mark burning on the ground in front of you.
            let spot = cam.translation + flat * 3.0;
            w.mark = Vec3::new(spot.x, ground_under(&world, &blocks, spot + Vec3::Y * 4.0, 20.0).unwrap_or(g), spot.z);
        }
        "meteor" => {
            w.mode = Mode::Recover;
        }
        _ => w.mode = Mode::Stalk,
    }
    let e = build(&mut commands, &kit, &mut materials, k, w, None);
    if arg == "meteor" {
        commands.entity(e).insert(Loosed(0.15));
        let spot = cam.translation + flat * 9.0 - side * 3.0;
        let to = Vec3::new(spot.x, ground_under(&world, &blocks, spot + Vec3::Y * 4.0, 20.0).unwrap_or(player.pos.y), spot.z);
        let mut m = Meteor::new(&k.meteor, to, (-side + flat * 0.3).z.atan2((-side + flat * 0.3).x) + std::f32::consts::PI, 1.0);
        m.age = k.meteor.fall * 0.88;
        spawn_meteor(&mut commands, &kit, m, true);
    }
    commands.insert_resource(Posed);
}

/// Sets how long ago a posed wizard loosed (so the staff is mid-thrust).
#[derive(Component)]
struct Loosed(f32);

fn spawn_meteor(commands: &mut Commands, kit: &Kit, m: Meteor, held: bool) {
    let star = crate::astral::weather::star_color(1.0).to_linear();
    commands
        .spawn((Falling { m, held }, Mesh3d(kit.cube.clone()), MeshMaterial3d(kit.star.clone()), Transform::from_scale(Vec3::splat(0.0)), Visibility::default()))
        .with_children(|c| {
            c.spawn(PointLight { color: Color::linear_rgb(star.red / 6.0, star.green / 6.0, star.blue / 6.0), intensity: 60_000.0, range: 18.0, shadow_maps_enabled: false, ..default() });
        });
}

/// Point at a wizard to hit it with a fist or tool (`Strike`).
fn aim(cam: Single<&Transform, With<FlyCamera>>, mode: Res<MoveMode>, casters: Query<(Entity, &Caster)>, mut aimed: ResMut<Aimed>) {
    let origin = cam.translation;
    let dir = cam.forward().as_vec3();
    let reach = if *mode == MoveMode::Fly { crate::interact::FLY_REACH } else { crate::interact::REACH };
    for (e, c) in &casters {
        let p = c.w.pos;
        if let Some(t) = crate::interact::ray_box(origin, dir, p - Vec3::new(HALF, 0.0, HALF), p + Vec3::new(HALF, HEIGHT, HALF))
            && t <= reach
            && t < aimed.dist
        {
            *aimed = Aimed { entity: Some(e), dist: t };
        }
    }
}

/// Blows knock it back and break its cast; enough of them put it down.
#[allow(clippy::too_many_arguments)]
fn take_hits(
    mut commands: Commands,
    mut strikes: MessageReader<Strike>,
    mut swung: MessageReader<Swung>,
    aimed: Res<Aimed>,
    book: Res<WizardBook>,
    player: Res<Player>,
    mut casters: Query<(Entity, &mut Caster)>,
    (mut sound, mut bursts, mut impact): (MessageWriter<PlaySound>, MessageWriter<Burst>, MessageWriter<Impact>),
    (mut slain, mut gain): (MessageWriter<crate::combat::FoeSlain>, MessageWriter<crate::progress::GainXp>),
) {
    let k = &book.kind;
    let mut blows: Vec<(Entity, f32)> = strikes.read().filter(|s| casters.contains(s.entity)).map(|s| (s.entity, s.damage)).collect();
    for s in swung.read() {
        let mut hit_aimed = false;
        for (e, c) in &casters {
            let to = c.w.pos + Vec3::Y * (HEIGHT / 2.0) - s.origin;
            if Vec3::new(to.x, 0.0, to.z).length() <= s.reach + HALF && to.y.abs() <= 2.2 && ahead_of(s.dir, to, s.arc) {
                hit_aimed |= aimed.entity == Some(e);
                blows.push((e, s.damage));
            }
        }
        if !hit_aimed
            && let Some(e) = aimed.entity
            && casters.contains(e)
            && aimed.dist <= s.reach
        {
            blows.push((e, s.damage));
        }
    }
    for (e, damage) in blows {
        let Ok((_, mut c)) = casters.get_mut(e) else { continue };
        if c.w.health <= 0.0 {
            continue;
        }
        let at = c.w.pos + Vec3::Y * (HEIGHT / 2.0);
        let dead = c.w.hit(k, damage, player.pos);
        c.flash = HURT_FLASH;
        impact.write(Impact { strength: if dead { 1.0 } else { 0.55 } });
        bursts.write(Burst::new(at, BurstKind::Sparkle, if dead { 26 } else { 8 }));
        if dead {
            bursts.write(Burst::new(at, BurstKind::AstralMote, 20));
            sound.write(PlaySound::new("watcher_hurt").at(at).speed(0.55).gain(1.2));
            gain.write(crate::progress::GainXp { xp: k.xp, why: "kill".into() });
            if c.visit.is_some() {
                slain.write(crate::combat::FoeSlain { tag: SLAIN_TAG, at });
            }
            commands.entity(e).despawn();
        } else {
            sound.write(PlaySound::new("watcher_hurt").at(at).speed(0.8));
        }
    }
}

/// Float, keep away, and cast.
#[allow(clippy::too_many_arguments)]
fn think(
    mut commands: Commands,
    time: Res<Time>,
    book: Res<WizardBook>,
    kit: Option<Res<Kit>>,
    (world, blocks): (Res<World>, Res<Blocks>),
    player: Res<Player>,
    mode: Res<MoveMode>,
    astral: Res<crate::astral::Astral>,
    survival: Res<Survival>,
    mut dice: ResMut<WizardDice>,
    mut casters: Query<(Entity, &mut Caster), Without<Emerging>>,
    mut sound: MessageWriter<PlaySound>,
    posed: Option<Res<Posed>>,
) {
    let Some(kit) = kit else { return };
    if posed.is_some() {
        return;
    }
    let k = &book.kind;
    let dt = time.delta_secs().min(STEP_MAX);
    let you = (*mode != MoveMode::Fly && survival.dead_for.is_none() && player.ready).then_some(player.pos);
    let dice = &mut dice.0;
    for (e, mut c) in &mut casters {
        if c.visit.is_some_and(|n| astral.visit.is_none() || astral.visits != n) || (c.visit.is_some() && c.w.pos.distance(player.pos) > LOST_AT) {
            commands.entity(e).despawn();
            continue;
        }
        c.loosed += dt;
        let ground = |p: Vec3| ground_under(&world, &blocks, p, k.hover + k.ledge + 1.0);
        let mut roll = || dice.unit();
        let ev = c.w.step(k, dt, you, ground, &mut roll);
        let at = c.w.pos + Vec3::Y * HEAD_Y;
        match ev {
            Some(Event::Noticed) => {
                sound.write(PlaySound::new("watcher_scream").at(at).speed(1.5).gain(0.5));
            }
            Some(Event::Channel) => {
                sound.write(PlaySound::new("spell_on").at(at).speed(0.7));
            }
            Some(Event::Loose(feet)) => {
                // Down onto the ground under where you stood.
                let g = ground_under(&world, &blocks, feet + Vec3::Y * 0.5, 12.0).unwrap_or(feet.y);
                let to = Vec3::new(feet.x, g, feet.z);
                let away = c.w.pos - to;
                let angle = away.z.atan2(away.x) + dice.range(-0.6, 0.6);
                spawn_meteor(&mut commands, &kit, Meteor::new(&k.meteor, to, angle, c.w.boost), false);
                sound.write(PlaySound::new("spell_off").at(at).speed(0.6).gain(1.2));
                c.loosed = 0.0;
            }
            None => {}
        }
    }
}

/// Meteors come down; landing, they burst and hurt you if you're in the mark.
#[allow(clippy::too_many_arguments)]
fn fall(
    mut commands: Commands,
    time: Res<Time>,
    book: Res<WizardBook>,
    player: Res<Player>,
    survival: Res<Survival>,
    mut meteors: Query<(Entity, &mut Falling, &mut Transform)>,
    mut gizmos: Gizmos<MeteorGizmos>,
    (mut sound, mut bursts, mut hits): (MessageWriter<PlaySound>, MessageWriter<Burst>, MessageWriter<Damage>),
) {
    let k = &book.kind.meteor;
    let dt = time.delta_secs().min(STEP_MAX);
    for (e, mut f, mut tf) in &mut meteors {
        if !f.held {
            f.m.age += dt;
        }
        let m = &f.m;
        let head = m.pos(k);
        let spin = Quat::from_rotation_x(m.age * 9.0) * Quat::from_rotation_z(m.age * 6.0);
        *tf = Transform::from_translation(head).with_rotation(spin).with_scale(Vec3::splat(k.size));
        // The falling star's streak, thickened with a few side by side.
        let back = (m.from - m.to).normalize_or(Vec3::Y);
        let tail = head + back * k.trail * (0.4 + 0.6 * m.t(k).sqrt()).min(1.0);
        let a = back.any_orthonormal_vector();
        let b = back.cross(a);
        for off in [Vec3::ZERO, a * 0.12, -a * 0.12, b * 0.12, -b * 0.12] {
            crate::astral::weather::star_streak(&mut gizmos, tail + off * 3.0, head + off, 1.0);
        }
        // Its mark on the ground, tightening as it comes.
        let ring = Isometry3d::new(m.to + Vec3::Y * 0.06, Quat::from_rotation_x(std::f32::consts::FRAC_PI_2));
        gizmos.circle(ring, k.radius, crate::astral::weather::star_color(0.5 + 0.5 * m.t(k)));
        gizmos.circle(ring, k.radius * (1.0 - m.t(k)).max(0.05), crate::astral::weather::star_color(0.8));
        if !m.landed(k) {
            continue;
        }
        let to = m.to;
        bursts.write(Burst::new(to + Vec3::Y * 0.3, BurstKind::Sparkle, 34));
        bursts.write(Burst::new(to + Vec3::Y * 0.2, BurstKind::Sparks, 24));
        bursts.write(Burst::new(to + Vec3::Y * 0.5, BurstKind::AstralMote, 18));
        bursts.write(Burst::new(to, BurstKind::Smoke, 10));
        sound.write(PlaySound::new("thunder").at(to).speed(1.7).gain(0.9));
        let d = player.pos - to;
        if survival.dead_for.is_none() && d.y.abs() < 2.5 {
            let hurt = m.damage(k, Vec3::new(d.x, 0.0, d.z).length());
            if hurt > 0.0 {
                hits.write(Damage { amount: hurt, cause: DamageCause::Blunt });
            }
        }
        commands.entity(e).despawn();
    }
}

/// The mark under you while a wizard channels.
fn marks(book: Res<WizardBook>, casters: Query<&Caster>, mut gizmos: Gizmos<MeteorGizmos>) {
    let k = &book.kind;
    for c in &casters {
        let Some(t) = c.w.charge(k) else { continue };
        let ring = Isometry3d::new(c.w.mark + Vec3::Y * 0.06, Quat::from_rotation_x(std::f32::consts::FRAC_PI_2));
        gizmos.circle(ring, k.meteor.radius, crate::astral::weather::star_color(0.25 + 0.45 * t));
        gizmos.circle(ring, k.meteor.radius * t.max(0.05), crate::astral::weather::star_color(0.6));
    }
}

/// Turn it to you, move the eye, lids, arms and staff, glow the orb, fade hurt flashes.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn draw(
    mut commands: Commands,
    time: Res<Time>,
    book: Res<WizardBook>,
    mut casters: Query<(Entity, &mut Caster, &mut Transform, Option<&Loosed>), (Without<Head>, Without<Iris>, Without<Lid>, Without<Arm>, Without<Grip>, Without<Emerging>)>,
    mut heads: Query<(&Head, &mut Transform), (Without<Iris>, Without<Lid>, Without<Arm>, Without<Grip>)>,
    mut irises: Query<(&Iris, &mut Transform), (Without<Lid>, Without<Arm>, Without<Grip>)>,
    mut lids: Query<(&Lid, &mut Transform, &mut Visibility), (Without<Arm>, Without<Grip>)>,
    mut arms: Query<(&Arm, &mut Transform), Without<Grip>>,
    mut grips: Query<(&Grip, &mut Transform)>,
    mut lights: Query<(&OrbLight, &mut PointLight)>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut dice: ResMut<WizardDice>,
    posed: Option<Res<Posed>>,
) {
    let k = &book.kind;
    let dt = time.delta_secs();
    let ease = |rate: f32| 1.0 - (-rate * dt).exp();
    // Each wizard's arm angles (right raise, right out, left raise, left out), staff tilt, glow.
    let mut pose = std::collections::HashMap::new();
    for (e, mut c, mut tf, loosed) in &mut casters {
        if let Some(l) = loosed {
            c.loosed = l.0;
            commands.entity(e).remove::<Loosed>();
        }
        let w = c.w.clone();
        let to = w.look - w.pos;
        let want = to.x.atan2(to.z) + std::f32::consts::PI;
        let mut d = (want - c.yaw).rem_euclid(std::f32::consts::TAU);
        if d > std::f32::consts::PI {
            d -= std::f32::consts::TAU;
        }
        c.yaw += if posed.is_some() { d } else { d * ease(if w.mode.hunting() { 6.0 } else { 2.5 }) };
        // Leans a little into its drift, back when knocked.
        let local = Quat::from_rotation_y(-c.yaw) * w.vel;
        let lean = Quat::from_rotation_x((-local.z * 0.04).clamp(-0.3, 0.3)) * Quat::from_rotation_z((local.x * 0.04).clamp(-0.2, 0.2));
        tf.translation = w.pos;
        tf.rotation = Quat::from_rotation_y(c.yaw) * lean;
        let charge = w.charge(k);
        let thrust = (1.0 - c.loosed / 0.5).clamp(0.0, 1.0);
        let (r_up, r_out, l_up, l_out, tilt) = match (w.mode, charge) {
            (Mode::Channel, Some(t)) => {
                let s = (t * 3.0).min(1.0);
                (2.85 * s, 0.1, 1.1 * s, 0.7 * s, 0.0)
            }
            (Mode::Hurt, _) => (-0.4, 0.4, -0.4, 0.4, 0.3),
            _ if thrust > 0.0 => (1.5 * thrust, 0.0, 0.3, 0.2, -1.3 * thrust),
            _ => (0.35 + (w.age * 1.3).sin() * 0.05, 0.05, 0.15 + (w.age * 1.1).sin() * 0.06, 0.08, -0.05),
        };
        let glow = match charge {
            Some(t) => 1.0 + t * 5.0 + (w.age * 18.0).sin() * t,
            None => 1.0 + thrust * 3.0,
        };
        pose.insert(e, (r_up, r_out, l_up, l_out, tilt, glow));
        // Lids: wide while it casts, squeezed when hit; blinks now and then.
        let mut want_open: f32 = match w.mode {
            Mode::Channel => 1.0,
            Mode::Hurt => 0.1,
            Mode::Wander => 0.75,
            _ => 0.85,
        };
        c.blink -= dt;
        if c.blink < 0.0 {
            want_open = 0.0;
            if c.blink < -0.12 {
                c.blink = dice.0.range(2.5, 5.5);
            }
        }
        if posed.is_some() {
            want_open = want_open.max(0.85);
        }
        c.open += (want_open - c.open) * ease(18.0);
        if posed.is_some() {
            c.open = want_open;
        }
        if let Some(mut m) = materials.get_mut(&c.orb) {
            m.emissive = rgb(k.orb_color).to_linear() * (2.0 * glow);
        }
        if c.flash > 0.0 {
            c.flash = (c.flash - dt).max(0.0);
            let f = c.flash / HURT_FLASH;
            let red = Color::srgb(0.9, 0.12, 0.1);
            if let Some(mut m) = materials.get_mut(&c.robe) {
                m.base_color = rgb(k.robe_color).mix(&red, f);
            }
            if let Some(mut m) = materials.get_mut(&c.eye) {
                m.base_color = rgb(k.eye_color).mix(&red, f);
            }
        }
    }
    for (head, mut tf) in &mut heads {
        let Ok((_, c, btf, _)) = casters.get(head.owner) else { continue };
        // Pitch towards what it looks at (the body already turned to it).
        let from = btf.translation + Vec3::Y * HEAD_Y;
        let to = c.w.look - from;
        let pitch = (to.y / Vec2::new(to.x, to.z).length().max(0.1)).atan().clamp(-0.6, 0.6);
        tf.rotation = Quat::from_rotation_x(pitch);
    }
    let h = EYE / 2.0;
    for (iris, mut tf) in &mut irises {
        let Ok((_, c, btf, _)) = casters.get(iris.owner) else { continue };
        let local = btf.rotation.inverse() * (c.w.look - (btf.translation + Vec3::Y * HEAD_Y)).normalize_or(Vec3::NEG_Z);
        let lead = if local.z < 0.0 { Vec2::new(local.x, local.y) / (-local.z).max(0.5) } else { Vec2::ZERO };
        let lead = lead.clamp_length_max(1.0) * h * 0.38;
        tf.translation = Vec3::new(lead.x, lead.y.max(-h * 0.3), -h - 0.01);
        let wide = if c.w.mode == Mode::Channel { 0.8 } else { 1.0 };
        tf.scale = Vec3::new(EYE * 0.48 * wide, EYE * 0.48 * wide, 0.02);
    }
    for (lid, mut tf, mut vis) in &mut lids {
        let Ok((_, c, _, _)) = casters.get(lid.owner) else { continue };
        let shut = (1.0 - c.open).clamp(0.0, 1.0) * h;
        *vis = if shut < 0.01 { Visibility::Hidden } else { Visibility::Inherited };
        let y = if lid.upper { h - shut / 2.0 } else { -h + shut / 2.0 };
        *tf = Transform::from_xyz(0.0, y, -h - 0.04).with_scale(Vec3::new(EYE * 1.02, shut.max(0.01), 0.04));
    }
    let mut arm_rot = std::collections::HashMap::new();
    for (arm, mut tf) in &mut arms {
        let Some(&(r_up, r_out, l_up, l_out, _, _)) = pose.get(&arm.owner) else { continue };
        let (up, out) = if arm.right { (r_up, -r_out) } else { (l_up, l_out) };
        let want = Quat::from_rotation_z(-out) * Quat::from_rotation_x(up);
        tf.rotation = if posed.is_some() { want } else { tf.rotation.slerp(want, ease(12.0)) };
        if arm.right {
            arm_rot.insert(arm.owner, tf.rotation);
        }
    }
    for (grip, mut tf) in &mut grips {
        let (Some(&(_, _, _, _, tilt, _)), Some(rot)) = (pose.get(&grip.owner), arm_rot.get(&grip.owner)) else { continue };
        // The staff stays near upright in the body's frame, tipped forward to point.
        tf.rotation = rot.inverse() * Quat::from_rotation_x(tilt);
    }
    for (l, mut light) in &mut lights {
        let Some(&(_, _, _, _, _, glow)) = pose.get(&l.owner) else { continue };
        light.intensity = 4_000.0 * glow;
    }
}

//! Flying fish (kinds in `assets/data/fish.ron`, pure rules in `rules`): box
//! fish that swim in water (any non-solid block with "water" in its name, so
//! the Flooded Crypt's poisoned water too), leap out at your head gliding on
//! wide fins, and bite once per leap. One that comes down on dry ground flops
//! about, hopping towards the nearest water; left dry too long it dies.
//!
//! On the astral places in fish.ron `places` (2, the Flooded Crypt) schools
//! come up in the water round you during a visit and go with it: one at a
//! time while the plane is calm (threat 1-3), small schools after. The dev
//! menu's Creatures tab puts one in the water ahead of you (on the ground if
//! there's none). Not saved. Sounds `fish_*`
//! (`gen_placeholder_sounds.py --only fish_`).

pub mod rules;

use bevy::prelude::*;
use voxel::BlockPos;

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
use rules::{Book, Event, Fish, FishKind, Mode, Senses};

const HURT_FLASH: f32 = 0.2;
/// Astral fish this far from you go.
const LOST_AT: f32 = 140.0;
const STEP_MAX: f32 = 1.0 / 20.0;
/// How near your eyes a leap has to come to meet you.
const HEAD: f32 = 0.5;
/// How far round a spot the dev menu looks for water to put a fish in.
const DEV_WATER: i32 = 10;
/// Tags a fall on the astral plane (`astral::slain` rolls the loot).
const SLAIN_TAG: u32 = crate::astral::TAG | 0x60;

pub struct FishPlugin;

impl Plugin for FishPlugin {
    fn build(&self, app: &mut App) {
        let book = rules::load(include_str!("../../../../assets/data/fish.ron")).unwrap_or_else(|e| panic!("{e}"));
        app.insert_resource(FishBook(book))
            .insert_resource(FishDice(Rng(0xF15A_0F1E_D0CE)))
            .add_message::<SpawnFish>()
            .add_systems(crate::menu::GameStartup, setup)
            .add_systems(crate::menu::GameUpdate, aim.after(crate::creatures::aim).after(crate::player::PlayerSet).before(InteractSet))
            .add_systems(crate::menu::GameUpdate, (schools, spawn, take_hits, think, draw).chain().after(InteractSet));
    }
}

/// Put `count` fish of `kind` (fish.ron name) at `at`: in the nearest water
/// there if `find_water` (dry ground if there's none), else right there.
#[derive(Message, Debug, Clone)]
pub struct SpawnFish {
    pub at: Vec3,
    pub kind: String,
    pub count: u32,
    pub boost: f32,
    /// Part of an astral visit (they go when it ends, and their fall rolls its loot).
    pub astral: bool,
    pub find_water: bool,
}

#[derive(Resource)]
pub struct FishBook(pub Book);

impl FishBook {
    fn find(&self, name: &str) -> Option<usize> {
        self.0.kinds.iter().position(|k| k.name == name)
    }
}

#[derive(Resource)]
struct FishDice(Rng);

/// Materials per kind (belly, fin, eye) and the teeth, sharing one cube.
#[derive(Resource)]
struct Kit {
    cube: Handle<Mesh>,
    belly: Vec<Handle<StandardMaterial>>,
    fin: Vec<Handle<StandardMaterial>>,
    eye: Vec<Handle<StandardMaterial>>,
    tooth: Handle<StandardMaterial>,
    mouth: Handle<StandardMaterial>,
}

#[derive(Component)]
pub struct Swimmer {
    pub f: Fish,
    visit: Option<u32>,
    mat: Handle<StandardMaterial>,
    base: Color,
    flash: f32,
    rot: Quat,
    /// Which way it lies on its side when stranded (+1 / -1).
    side: f32,
}

/// A moving part: the tail, or a side fin.
#[derive(Component)]
struct Part {
    fish: Entity,
    kind: PartKind,
}

#[derive(Clone, Copy, PartialEq)]
enum PartKind {
    Tail,
    Fin(f32),
}

fn rgb(c: (f32, f32, f32)) -> Color {
    Color::srgb(c.0, c.1, c.2)
}

/// Whether a block is water a fish swims in.
pub fn is_water(def: &voxel::BlockDef) -> bool {
    !def.solid && def.name.contains("water")
}

fn setup(mut commands: Commands, book: Res<FishBook>, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<StandardMaterial>>) {
    let (mut belly, mut fin, mut eye) = (vec![], vec![], vec![]);
    for k in &book.0.kinds {
        belly.push(materials.add(StandardMaterial { base_color: rgb(k.belly), perceptual_roughness: 0.5, ..default() }));
        fin.push(materials.add(StandardMaterial { base_color: rgb(k.fin), perceptual_roughness: 0.4, double_sided: true, cull_mode: None, ..default() }));
        let e = rgb(k.eye).to_linear();
        eye.push(materials.add(StandardMaterial { base_color: rgb(k.eye), emissive: LinearRgba::rgb(e.red * 3.0, e.green * 3.0, e.blue * 3.0), unlit: true, ..default() }));
    }
    commands.insert_resource(Kit {
        cube: meshes.add(Cuboid::new(1.0, 1.0, 1.0)),
        belly,
        fin,
        eye,
        tooth: materials.add(StandardMaterial { base_color: Color::srgb(0.93, 0.92, 0.85), perceptual_roughness: 0.4, ..default() }),
        mouth: materials.add(StandardMaterial { base_color: Color::srgb(0.3, 0.05, 0.07), perceptual_roughness: 0.6, ..default() }),
    });
}

/// Build one fish. Its head faces -Z.
fn build(commands: &mut Commands, kit: &Kit, materials: &mut Assets<StandardMaterial>, k: &FishKind, f: Fish, visit: Option<u32>, side: f32) -> Entity {
    let base = rgb(k.body);
    let mat = materials.add(StandardMaterial { base_color: base, perceptual_roughness: 0.45, metallic: 0.1, ..default() });
    let (s, kind, at) = (k.size, f.kind, f.pos);
    let e = commands.spawn((Swimmer { f, visit, mat: mat.clone(), base, flash: 0.0, rot: Quat::IDENTITY, side }, Transform::from_translation(at), Visibility::default(), Name::new(k.name.clone()))).id();
    let cube = kit.cube.clone();
    let part = |c: &mut ChildSpawnerCommands, m: &Handle<StandardMaterial>, at: Vec3, size: Vec3| {
        c.spawn((Mesh3d(cube.clone()), MeshMaterial3d(m.clone()), Transform::from_translation(at * s).with_scale(size * s)));
    };
    commands.entity(e).with_children(|c| {
        // A slim, deep body tapering to the tail, a pale belly under it.
        part(c, &mat, Vec3::ZERO, Vec3::new(0.34, 0.44, 1.0));
        part(c, &kit.belly[kind], Vec3::new(0.0, -0.17, -0.05), Vec3::new(0.3, 0.14, 0.9));
        part(c, &mat, Vec3::new(0.0, 0.02, 0.58), Vec3::new(0.24, 0.3, 0.3));
        // A blunt head with an underbite full of teeth.
        part(c, &mat, Vec3::new(0.0, 0.03, -0.6), Vec3::new(0.3, 0.36, 0.26));
        part(c, &kit.mouth, Vec3::new(0.0, -0.1, -0.74), Vec3::new(0.22, 0.08, 0.04));
        part(c, &kit.belly[kind], Vec3::new(0.0, -0.17, -0.72), Vec3::new(0.26, 0.07, 0.12));
        for x in [-1.0f32, 1.0] {
            part(c, &kit.eye[kind], Vec3::new(x * 0.155, 0.1, -0.62), Vec3::new(0.03, 0.11, 0.11));
            for z in [0.0f32, 1.0] {
                part(c, &kit.tooth, Vec3::new(x * (0.04 + z * 0.05), -0.08, -0.77 + z * 0.03), Vec3::new(0.03, 0.07, 0.03));
            }
        }
        // A ragged dorsal fin.
        part(c, &kit.fin[kind], Vec3::new(0.0, 0.3, 0.05), Vec3::new(0.03, 0.18, 0.45));
        // The tail on its own hinge: a forked fin.
        c.spawn((Part { fish: e, kind: PartKind::Tail }, Transform::from_xyz(0.0, 0.0, 0.72 * s), Visibility::default())).with_children(|t| {
            t.spawn((Mesh3d(kit.cube.clone()), MeshMaterial3d(kit.fin[kind].clone()), Transform::from_xyz(0.0, 0.14 * s, 0.18 * s).with_rotation(Quat::from_rotation_x(0.5)).with_scale(Vec3::new(0.03, 0.34, 0.2) * s)));
            t.spawn((Mesh3d(kit.cube.clone()), MeshMaterial3d(kit.fin[kind].clone()), Transform::from_xyz(0.0, -0.14 * s, 0.18 * s).with_rotation(Quat::from_rotation_x(-0.5)).with_scale(Vec3::new(0.03, 0.34, 0.2) * s)));
        });
        // The long wing fins it glides on, hinged at the shoulder.
        for side in [-1.0f32, 1.0] {
            c.spawn((Part { fish: e, kind: PartKind::Fin(side) }, Transform::from_xyz(side * 0.17 * s, -0.02 * s, -0.3 * s), Visibility::default())).with_children(|w| {
                w.spawn((Mesh3d(kit.cube.clone()), MeshMaterial3d(kit.fin[kind].clone()), Transform::from_xyz(side * 0.42 * s, 0.0, 0.2 * s).with_scale(Vec3::new(0.84, 0.02, 0.42) * s)));
                w.spawn((Mesh3d(kit.cube.clone()), MeshMaterial3d(mat.clone()), Transform::from_xyz(side * 0.42 * s, 0.01 * s, 0.0).with_scale(Vec3::new(0.84, 0.04, 0.04) * s)));
            });
        }
    });
    e
}

#[allow(clippy::too_many_arguments)]
fn spawn(mut commands: Commands, mut msgs: MessageReader<SpawnFish>, book: Res<FishBook>, kit: Option<Res<Kit>>, astral: Res<crate::astral::Astral>, (world, blocks, tide): (Res<World>, Res<Blocks>, Res<crate::astral::sea::Tide>), mut dice: ResMut<FishDice>, mut materials: ResMut<Assets<StandardMaterial>>) {
    let Some(kit) = kit else { return };
    let wet = |p: Vec3| world.block(BlockPos::from_world(p.to_array())).is_some_and(|b| { let d = blocks.registry.get(b); is_water(d) || (!d.solid && tide.water_at(p)) });
    for m in msgs.read() {
        let Some(kind) = book.find(&m.kind) else {
            warn!("fish.ron has no kind {}", m.kind);
            continue;
        };
        let k = &book.0.kinds[kind];
        let water = if m.find_water { rules::nearest_water(m.at, DEV_WATER, &wet) } else { Some(m.at) };
        for i in 0..m.count {
            let a = dice.0.unit() * std::f32::consts::TAU;
            let at = match water {
                Some(w) => {
                    let p = w + Vec3::new(a.cos(), 0.0, a.sin()) * 0.8 * (m.count > 1) as u8 as f32;
                    if wet(p) { p } else { w }
                }
                None => m.at + Vec3::new(a.cos() * 0.6, 0.6, a.sin() * 0.6),
            };
            let mut f = Fish::new(k, kind, at, m.boost, i as f32 * 1.3 + a);
            f.rest = k.rest.0 * (0.5 + dice.0.unit());
            if water.is_none() {
                f.mode = Mode::Flop;
            }
            let side = if dice.0.unit() < 0.5 { 1.0 } else { -1.0 };
            build(&mut commands, &kit, &mut materials, k, f, m.astral.then_some(astral.visits), side);
        }
    }
}

/// Schools on the listed astral places: up in the water round you, one at a time while the plane is calm.
#[allow(clippy::too_many_arguments)]
fn schools(
    astral: Res<crate::astral::Astral>,
    data: Res<crate::astral::Data>,
    book: Res<FishBook>,
    player: Res<Player>,
    (world, blocks, tide): (Res<World>, Res<Blocks>, Res<crate::astral::sea::Tide>),
    fish: Query<&Swimmer>,
    mut dice: ResMut<FishDice>,
    mut spawn: MessageWriter<SpawnFish>,
    // (visit number, seconds into it each kind's next school comes)
    mut next: Local<Option<(u32, Vec<f32>)>>,
) {
    let Some(v) = &astral.visit else {
        *next = None;
        return;
    };
    if !player.ready || !crate::astral::in_astral(player.pos) {
        return;
    }
    if !book.0.places.contains(&v.chain) {
        return;
    }
    if next.as_ref().is_none_or(|(n, _)| *n != astral.visits) {
        *next = Some((astral.visits, book.0.kinds.iter().map(|k| k.school.first).collect()));
    }
    let Some((_, due)) = next.as_mut() else { return };
    let secs = v.seconds;
    let calm = secs < crate::astral::rules::CALM;
    let (threat, _) = crate::astral::rules::threat(secs);
    let p = crate::astral::rules::pressure(secs);
    let first = crate::astral::rules::late(0.0).every.max(1.0);
    let wet = |p: Vec3| world.block(BlockPos::from_world(p.to_array())).is_some_and(|b| { let d = blocks.registry.get(b); is_water(d) || (!d.solid && tide.water_at(p)) });
    for (kind, k) in book.0.kinds.iter().enumerate() {
        if secs < due[kind] {
            continue;
        }
        // Sooner the longer you stay (after the calm), like the plane's waves.
        let every = if calm { k.school.every } else { (k.school.every * p.every / first).max(k.school.every * 0.3) };
        due[kind] = secs + every;
        let live = fish.iter().filter(|f| f.f.kind == kind && f.visit == Some(astral.visits)).count() as u32;
        let count = rules::school_size(&k.school, calm, threat, live, dice.0.unit());
        if count == 0 {
            continue;
        }
        // Somewhere round you with water at least two deep.
        'find: for _ in 0..16 {
            let a = dice.0.unit() * std::f32::consts::TAU;
            let r = dice.0.range(k.school.near, k.school.far);
            let top = player.pos + Vec3::new(a.cos() * r, 6.0, a.sin() * r);
            for dy in 0..40 {
                let c = top - Vec3::Y * dy as f32;
                if wet(c) && wet(c - Vec3::Y) {
                    spawn.write(SpawnFish { at: c - Vec3::Y * 0.5, kind: k.name.clone(), count, boost: data.0.strength(v.chain) * p.boost.min(1.0 + 0.1 * threat as f32), astral: true, find_water: false });
                    break 'find;
                }
            }
        }
    }
}

/// Point at a fish to hit it with a fist or tool (`Strike`).
fn aim(book: Res<FishBook>, cam: Single<&Transform, With<FlyCamera>>, mode: Res<MoveMode>, fish: Query<(Entity, &Swimmer)>, mut aimed: ResMut<Aimed>) {
    let origin = cam.translation;
    let dir = cam.forward().as_vec3();
    let reach = if *mode == MoveMode::Fly { crate::interact::FLY_REACH } else { crate::interact::REACH };
    for (e, s) in &fish {
        let half = Vec3::splat(book.0.kinds[s.f.kind].size * 0.7);
        if let Some(t) = crate::interact::ray_box(origin, dir, s.f.pos - half, s.f.pos + half)
            && t <= reach
            && t < aimed.dist
        {
            *aimed = Aimed { entity: Some(e), dist: t };
        }
    }
}

/// Blows knock a fish away (often onto dry ground); enough put it down.
#[allow(clippy::too_many_arguments)]
fn take_hits(
    mut commands: Commands,
    mut strikes: MessageReader<Strike>,
    mut swung: MessageReader<Swung>,
    aimed: Res<Aimed>,
    book: Res<FishBook>,
    player: Res<Player>,
    mut fish: Query<(Entity, &mut Swimmer)>,
    (mut sound, mut bursts, mut impact): (MessageWriter<PlaySound>, MessageWriter<Burst>, MessageWriter<Impact>),
    (mut slain, mut gain): (MessageWriter<crate::combat::FoeSlain>, MessageWriter<crate::progress::GainXp>),
) {
    let mut blows: Vec<(Entity, f32)> = strikes.read().filter(|s| fish.contains(s.entity)).map(|s| (s.entity, s.damage)).collect();
    for s in swung.read() {
        let mut hit_aimed = false;
        for (e, f) in &fish {
            let r = book.0.kinds[f.f.kind].size;
            let to = f.f.pos - s.origin;
            if Vec3::new(to.x, 0.0, to.z).length() <= s.reach + r && to.y.abs() <= 2.2 + r && ahead_of(s.dir, to, s.arc) {
                hit_aimed |= aimed.entity == Some(e);
                blows.push((e, s.damage));
            }
        }
        if !hit_aimed
            && let Some(e) = aimed.entity
            && fish.contains(e)
            && aimed.dist <= s.reach
        {
            blows.push((e, s.damage));
        }
    }
    let you = player.pos + Vec3::Y * crate::player::EYE;
    for (e, damage) in blows {
        let Ok((_, mut f)) = fish.get_mut(e) else { continue };
        if f.f.health <= 0.0 {
            continue;
        }
        let k = &book.0.kinds[f.f.kind];
        let at = f.f.pos;
        let dead = f.f.hit(k, damage, you);
        f.flash = HURT_FLASH;
        impact.write(Impact { strength: if dead { 1.0 } else { 0.5 } });
        bursts.write(Burst::new(at, BurstKind::Bits, if dead { 12 } else { 4 }));
        sound.write(PlaySound::new("fish_flop").at(at).speed(if dead { 0.7 } else { 1.1 }));
        if dead {
            gain.write(crate::progress::GainXp { xp: k.xp, why: "kill".into() });
            if f.visit.is_some() {
                slain.write(crate::combat::FoeSlain { tag: SLAIN_TAG, at });
            }
            commands.entity(e).despawn();
        }
    }
}

/// Swim, leap, bite, flop and dry out.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn think(
    mut commands: Commands,
    time: Res<Time>,
    book: Res<FishBook>,
    (world, blocks, tide): (Res<World>, Res<Blocks>, Res<crate::astral::sea::Tide>),
    player: Res<Player>,
    mode: Res<MoveMode>,
    astral: Res<crate::astral::Astral>,
    cam: Single<&Transform, With<FlyCamera>>,
    (mut guard, items, mut survival): (ResMut<Guard>, Res<Items>, ResMut<Survival>),
    mut dice: ResMut<FishDice>,
    mut fish: Query<(Entity, &mut Swimmer)>,
    (mut sound, mut bursts, mut hits, mut slow): (MessageWriter<PlaySound>, MessageWriter<Burst>, MessageWriter<Damage>, MessageWriter<SlowMo>),
) {
    let dt = time.delta_secs().min(STEP_MAX);
    let solid = |p: Vec3| world.block(BlockPos::from_world(p.to_array())).is_none_or(|b| blocks.registry.get(b).solid);
    let wet = |p: Vec3| world.block(BlockPos::from_world(p.to_array())).is_some_and(|b| { let d = blocks.registry.get(b); is_water(d) || (!d.solid && tide.water_at(p)) });
    let you = player.pos + Vec3::Y * crate::player::EYE;
    let senses = Senses { you: (*mode != MoveMode::Fly && survival.dead_for.is_none()).then_some(you) };
    let dice = &mut dice.0;
    let mut roll = || dice.unit();
    let ahead = cam.forward().as_vec3();
    for (e, mut f) in &mut fish {
        if f.visit.is_some_and(|n| astral.visit.is_none() || astral.visits != n) || (f.visit.is_some() && f.f.pos.distance(you) > LOST_AT) || f.f.pos.y < crate::lost::lost_below(f.f.pos.x, f.f.pos.z) {
            commands.entity(e).despawn();
            continue;
        }
        let k = &book.0.kinds[f.f.kind];
        let event = f.f.step(k, dt, &senses, solid, wet, &mut roll);
        let pos = f.f.pos;
        match event {
            Some(Event::Leap) => {
                sound.write(PlaySound::new("fish_splash").at(pos).speed(1.2));
                bursts.write(Burst::new(pos, BurstKind::Splash, 8));
            }
            Some(Event::Splash) => {
                sound.write(PlaySound::new("fish_splash").at(pos));
                bursts.write(Burst::new(pos, BurstKind::Splash, 6));
            }
            Some(Event::Flop) => _ = sound.write(PlaySound::new("fish_flop").at(pos).gain(0.7).speed(0.9 + roll() * 0.3)),
            Some(Event::Dried) => {
                bursts.write(Burst::new(pos, BurstKind::Bits, 6));
                commands.entity(e).despawn();
                continue;
            }
            Some(Event::Noticed) | None => {}
        }
        if !f.f.biting() || senses.you.is_none() || pos.distance(you) > HEAD + k.size * 0.5 {
            continue;
        }
        // The leap meets you.
        let parried = guard.up && guard.held < crate::combat::ai::PARRY_WINDOW;
        if guard.up && ahead_of(ahead, pos - player.pos, guard.arc(&items)) && (parried || stamina::block(&mut survival.vitals.health, guard.cost(&items) * 0.5)) {
            f.f.thrown(k, you, if parried { 1.2 } else { 0.8 });
            sound.write(PlaySound::new("clash").at(pos).speed(1.3).gain(0.6));
            bursts.write(Burst::new(pos, BurstKind::Sparks, if parried { 12 } else { 6 }));
            if parried {
                slow.write(SlowMo);
                guard.since_parry = 0.0;
            }
        } else {
            hits.write(Damage { amount: f.f.damage(k), cause: DamageCause::Piercing });
            sound.write(PlaySound::new("fish_bite").at(pos));
            f.f.landed();
        }
    }
}

/// Turn each fish along its way (on its side when stranded), wag tails, spread fins to glide.
#[allow(clippy::type_complexity)]
fn draw(time: Res<Time>, mut fish: Query<(&mut Swimmer, &mut Transform), Without<Part>>, mut parts: Query<(&Part, &mut Transform), Without<Swimmer>>, mut materials: ResMut<Assets<StandardMaterial>>) {
    let dt = time.delta_secs();
    for (mut s, mut tf) in &mut fish {
        let f = s.f.clone();
        let flat = Vec3::new(f.vel.x, 0.0, f.vel.z);
        let want = if f.mode == Mode::Flop {
            // Lying on its side, nose roughly the way it last went, jerking as it flops.
            if flat.length_squared() > 0.01 {
                let yaw = Transform::IDENTITY.looking_to(flat.normalize(), Vec3::Y).rotation;
                let jerk = (f.age * 17.0).sin() * 0.25;
                yaw * Quat::from_rotation_z(s.side * std::f32::consts::FRAC_PI_2) * Quat::from_rotation_x(jerk)
            } else {
                s.rot
            }
        } else if f.vel.length_squared() > 0.2 {
            let to = f.vel.normalize();
            Transform::IDENTITY.looking_to(to, if to.y.abs() > 0.98 { Vec3::X } else { Vec3::Y }).rotation
        } else {
            s.rot
        };
        let ease = if f.mode == Mode::Flop { 14.0 } else { 8.0 };
        s.rot = s.rot.slerp(want, 1.0 - (-ease * dt).exp()).normalize();
        tf.translation = f.pos;
        tf.rotation = s.rot;
        if s.flash > 0.0 {
            s.flash = (s.flash - dt).max(0.0);
            let t = s.flash / HURT_FLASH;
            if let Some(mut m) = materials.get_mut(&s.mat) {
                m.base_color = s.base.mix(&Color::srgb(0.9, 0.12, 0.1), t);
            }
        }
    }
    for (p, mut tf) in &mut parts {
        let Ok((s, _)) = fish.get(p.fish) else { continue };
        let f = &s.f;
        tf.rotation = match p.kind {
            PartKind::Tail => {
                let (rate, swing) = match f.mode {
                    Mode::Flop => (22.0, 0.7),
                    Mode::Swim => (9.0, 0.35),
                    _ => (14.0, 0.2),
                };
                Quat::from_rotation_y((f.age * rate).sin() * swing)
            }
            // Spread wide to glide in the air, tucked back along the body in water, twitching on land.
            PartKind::Fin(side) => match f.mode {
                Mode::Leap | Mode::Fall => Quat::from_rotation_z(side * (0.08 + (f.age * 30.0).sin() * 0.04)),
                Mode::Swim => Quat::from_rotation_y(-side * 1.2) * Quat::from_rotation_z(side * (f.age * 6.0).sin() * 0.15),
                Mode::Flop => Quat::from_rotation_y(-side * 0.6) * Quat::from_rotation_z(side * (f.age * 19.0).sin() * 0.5),
            },
        };
    }
}

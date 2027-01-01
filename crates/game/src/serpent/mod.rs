//! The bone serpent (kind in `assets/data/serpent.ron`, pure rules in
//! `rules`): a floating skeleton snake of the astral plane. A chain of
//! vertebrae led by a skull, slithering up and down as it flies. Once it has
//! seen you it circles `radius` out and `low..high` above you, its flame
//! vertebrae loosing blue spirit flames (bolts a raised guard blocks), and
//! every few seconds it swoops down to bite, which is when a blade can reach
//! it. It never splits: every vertebra shares one health pool, shown on a bar
//! at the top while it's near.
//!
//! It comes up skull first through a big flat portal (`portal`), eyes shut
//! until its tail is through. It turns up in the astral plane now and then, rarely at first and more
//! often as the threat level rises, and goes when the visit ends. The dev menu's Creatures tab spawns one ahead.

pub mod rules;

use bevy::prelude::*;
use voxel::BlockPos;

use crate::blocks::Blocks;
use crate::camera::FlyCamera;
use crate::combat::feel::Impact;
use crate::creatures::brain::Rng;
use crate::interact::{Aimed, InteractSet, Strike, Swung};
use crate::notice::Notice;
use crate::player::{Damage, DamageCause, MoveMode, Player};
use crate::sound::PlaySound;
use crate::station::particles::{Burst, BurstKind};
use crate::world::World;
use rules::{Mode, SerpentKind};

/// Seconds a struck vertebra flashes.
const HURT_FLASH: f32 = 0.25;
/// Your body's half width and height, for it touching you.
const YOU_HALF: f32 = 0.3;
const YOU_HEIGHT: f32 = 1.8;
/// Serpents this far below the world's floor are gone.
const LOST_BELOW: f32 = worldgen::WORLD_FLOOR as f32 - 32.0;
/// Longest step it takes in one frame.
const STEP_MAX: f32 = 1.0 / 20.0;
/// The health bar shows while it's within this of you.
const BAR_RANGE: f32 = 80.0;
/// How far off (flat) and above you it turns up.
const ARRIVE_OUT: f32 = 45.0;
const ARRIVE_UP: f32 = 18.0;
/// Its portal is this many skull sizes across (the hole is about 62% of that).
const PORTAL_SCALE: f32 = 4.5;
/// Seconds the portal stays open after the tail is through.
const PORTAL_LINGER: f32 = 0.4;

pub struct SerpentPlugin;

impl Plugin for SerpentPlugin {
    fn build(&self, app: &mut App) {
        let kind = rules::load(include_str!("../../../../assets/data/serpent.ron")).unwrap_or_else(|e| panic!("serpent.ron: {e}"));
        app.insert_resource(SerpentBook { kind })
            .insert_resource(SerpentDice(Rng(0x5E_4FE1_7B0E)))
            .init_resource::<Arrivals>()
            .add_message::<SpawnSerpent>()
            .add_systems(crate::menu::GameStartup, (setup, spawn_bar))
            .add_systems(crate::menu::GameUpdate, aim.after(crate::creatures::aim).after(crate::player::PlayerSet).before(InteractSet))
            .add_systems(crate::menu::GameUpdate, (astral_arrival, spawn, take_hits, fly, touch, draw, eyes, bar).chain().after(InteractSet));
    }
}

/// Put a serpent in the air at `at`.
#[derive(Message, Debug, Clone, Copy)]
pub struct SpawnSerpent {
    pub at: Vec3,
    /// Came with an astral visit (goes when it ends).
    pub astral: bool,
}

#[derive(Resource)]
pub struct SerpentBook {
    pub kind: SerpentKind,
}

#[derive(Resource)]
struct SerpentDice(Rng);

/// The astral visit being rolled for, and when its next roll is.
#[derive(Resource, Default)]
struct Arrivals {
    visit: Option<u32>,
    next_roll: f32,
}

#[derive(Resource)]
struct Kit {
    cube: Handle<Mesh>,
    bone: Handle<StandardMaterial>,
    socket: Handle<StandardMaterial>,
    flame: Handle<StandardMaterial>,
    flame_color: (f32, f32, f32),
}

/// One serpent: its rules state, vertebrae hung with their entities.
#[derive(Component)]
pub struct SerpentBody {
    pub body: rules::Serpent<Entity>,
    astral: bool,
}

/// A vertebra's entity: which serpent it belongs to.
#[derive(Component)]
pub struct Vertebra {
    pub serpent: Entity,
}

/// A vertebra's own material (it flashes when struck) and turn.
#[derive(Component)]
struct Look {
    mat: Handle<StandardMaterial>,
    base: Color,
    flash: f32,
    rot: Option<Quat>,
}

/// A skull's eye (shown once it has risen).
#[derive(Component)]
struct Eye;

/// A flame on a vertebra (flickers).
#[derive(Component)]
struct Flicker {
    seed: f32,
    /// Its size when still.
    scale: Vec3,
}

fn rgb(c: (f32, f32, f32)) -> Color {
    Color::srgb(c.0, c.1, c.2)
}

fn flat(v: Vec3) -> Vec3 {
    Vec3::new(v.x, 0.0, v.z)
}

fn setup(mut commands: Commands, book: Res<SerpentBook>, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<StandardMaterial>>) {
    let k = &book.kind;
    let (r, g, b) = k.flame_color;
    commands.insert_resource(Kit {
        cube: meshes.add(Cuboid::new(1.0, 1.0, 1.0)),
        bone: materials.add(StandardMaterial { base_color: rgb(k.bone_color), perceptual_roughness: 0.75, ..default() }),
        socket: materials.add(StandardMaterial { base_color: Color::srgb(0.03, 0.04, 0.08), perceptual_roughness: 1.0, ..default() }),
        flame: materials.add(StandardMaterial {
            base_color: Color::srgba(r, g, b, 0.85),
            emissive: LinearRgba::rgb(r * 6.0, g * 6.0, b * 6.0),
            alpha_mode: AlphaMode::Add,
            unlit: true,
            ..default()
        }),
        flame_color: k.flame_color,
    });
}

/// During an astral visit, every `spawn_roll` seconds with no serpent about,
/// roll for one: rare at first, likelier the higher the threat level. When
/// the visit ends, the plane's serpents go.
#[allow(clippy::too_many_arguments)]
fn astral_arrival(
    mut commands: Commands,
    book: Res<SerpentBook>,
    astral: Res<crate::astral::Astral>,
    player: Res<Player>,
    mut arrivals: ResMut<Arrivals>,
    mut dice: ResMut<SerpentDice>,
    serpents: Query<(Entity, &SerpentBody)>,
    mut spawn: MessageWriter<SpawnSerpent>,
    mut toast: MessageWriter<Notice>,
) {
    let k = &book.kind;
    let Some(v) = astral.visit.as_ref() else {
        for (e, s) in &serpents {
            if s.astral {
                despawn(&mut commands, e, &s.body);
            }
        }
        arrivals.visit = None;
        return;
    };
    // A new visit: the first roll comes one `spawn_roll` in.
    if arrivals.visit != Some(astral.visits) {
        arrivals.visit = Some(astral.visits);
        arrivals.next_roll = k.spawn_roll;
    }
    // Nothing comes before the calm start of a visit is over (threat 4); times count from then.
    let secs = crate::astral::rules::clock(v.seconds);
    if secs < arrivals.next_roll {
        return;
    }
    arrivals.next_roll = secs + k.spawn_roll;
    if serpents.iter().any(|(_, s)| s.astral) || dice.0.unit() >= rules::spawn_chance(k, rules::threat(secs)) {
        return;
    }
    let a = dice.0.unit() * std::f32::consts::TAU;
    let at = player.pos + Vec3::new(a.cos() * ARRIVE_OUT, ARRIVE_UP, a.sin() * ARRIVE_OUT);
    spawn.write(SpawnSerpent { at, astral: true });
    toast.write(Notice::warn(k.name.clone()).detail("Bones rattle in the sky"));
}

fn despawn(commands: &mut Commands, e: Entity, body: &rules::Serpent<Entity>) {
    for s in &body.segs {
        commands.entity(s.part).despawn();
    }
    commands.entity(e).despawn();
}

/// Each serpent comes up skull first through a big flat portal at `at`, held
/// open until its tail is through.
fn spawn(mut commands: Commands, mut msgs: MessageReader<SpawnSerpent>, book: Res<SerpentBook>, kit: Option<Res<Kit>>, mut open: MessageWriter<crate::portal::OpenPortal>, mut materials: ResMut<Assets<StandardMaterial>>) {
    let Some(kit) = kit else { return };
    let k = &book.kind;
    for m in msgs.read() {
        let wait = crate::portal::rules::OPEN;
        open.write(crate::portal::OpenPortal {
            centre: m.at,
            lie: crate::portal::Lie::Flat,
            size: Vec2::splat(k.size * PORTAL_SCALE),
            hold: rules::rise_seconds(k) + PORTAL_LINGER,
        });
        let serpent = commands.spawn_empty().id();
        let mut body = rules::Serpent::rising(k, m.at, wait, |_| Entity::PLACEHOLDER);
        for (i, s) in body.segs.iter_mut().enumerate() {
            s.part = spawn_vertebra(&mut commands, &kit, &mut materials, k, serpent, s, i == 0);
        }
        commands.entity(serpent).insert((SerpentBody { body, astral: m.astral }, Name::new(k.name.clone())));
    }
}

/// A vertebra: a bone block with a spine on top and a pair of ribs hanging
/// down; the first is the skull (sockets, glowing eyes, jaw); flame vertebrae
/// carry a blue flame above the spine and a small light.
fn spawn_vertebra(commands: &mut Commands, kit: &Kit, materials: &mut Assets<StandardMaterial>, k: &SerpentKind, serpent: Entity, s: &rules::Seg<Entity>, head: bool) -> Entity {
    let base = rgb(if head { k.skull_color } else { k.bone_color });
    let mat = materials.add(StandardMaterial { base_color: base, perceptual_roughness: 0.75, ..default() });
    let z = s.size;
    let (fr, fg, fb) = kit.flame_color;
    let cube = kit.cube.clone();
    let part = |c: &mut ChildSpawnerCommands, m: &Handle<StandardMaterial>, at: Vec3, scale: Vec3| {
        c.spawn((Mesh3d(cube.clone()), MeshMaterial3d(m.clone()), Transform::from_translation(at * z).with_scale(scale * z)));
    };
    commands
        .spawn((Vertebra { serpent }, Look { mat: mat.clone(), base, flash: 0.0, rot: None }, Transform::from_translation(s.pos), Visibility::default()))
        .with_children(|c| {
            if head {
                // Skull, a snout ahead of it, a lower jaw hanging a little open.
                part(c, &mat, Vec3::ZERO, Vec3::new(0.8, 0.55, 0.8));
                part(c, &mat, Vec3::new(0.0, -0.05, -0.6), Vec3::new(0.55, 0.35, 0.5));
                part(c, &kit.bone, Vec3::new(0.0, -0.4, -0.35), Vec3::new(0.6, 0.12, 0.85));
                for x in [-1.0, 1.0] {
                    part(c, &kit.socket, Vec3::new(x * 0.24, 0.1, -0.41), Vec3::new(0.22, 0.18, 0.04));
                    // Eyes: spirit flame points in the sockets, dark until it's out of its portal.
                    c.spawn((
                        Eye,
                        Visibility::Hidden,
                        Mesh3d(kit.cube.clone()),
                        MeshMaterial3d(kit.flame.clone()),
                        Transform::from_translation(Vec3::new(x * 0.24, 0.1, -0.43) * z).with_scale(Vec3::new(0.1, 0.1, 0.04) * z),
                    ));
                    // Fangs down from the snout.
                    part(c, &kit.bone, Vec3::new(x * 0.18, -0.3, -0.75), Vec3::new(0.08, 0.2, 0.08));
                    // Horns swept back.
                    c.spawn((
                        Mesh3d(kit.cube.clone()),
                        MeshMaterial3d(kit.bone.clone()),
                        Transform::from_translation(Vec3::new(x * 0.3, 0.35, 0.35) * z).with_rotation(Quat::from_rotation_x(0.7)).with_scale(Vec3::new(0.1, 0.1, 0.6) * z),
                    ));
                }
                c.spawn((PointLight { color: Color::srgb(fr, fg, fb), intensity: 20_000.0, range: 8.0, shadow_maps_enabled: false, ..default() }, Transform::from_xyz(0.0, 0.0, -0.6 * z)));
            } else {
                // The vertebra, its spine and two ribs curving down and in.
                part(c, &mat, Vec3::ZERO, Vec3::new(0.38, 0.38, 0.7));
                part(c, &mat, Vec3::new(0.0, 0.32, 0.05), Vec3::new(0.08, 0.32, 0.2));
                for x in [-1.0, 1.0] {
                    part(c, &kit.bone, Vec3::new(x * 0.34, -0.02, 0.0), Vec3::new(0.32, 0.08, 0.1));
                    part(c, &kit.bone, Vec3::new(x * 0.48, -0.3, 0.0), Vec3::new(0.08, 0.5, 0.1));
                    part(c, &kit.bone, Vec3::new(x * 0.34, -0.55, 0.0), Vec3::new(0.24, 0.08, 0.1));
                }
                if s.flame {
                    let scale = Vec3::new(0.32, 0.5, 0.32) * z;
                    c.spawn((
                        Flicker { seed: s.pos.x * 0.37 + s.pos.z * 0.71, scale },
                        Mesh3d(kit.cube.clone()),
                        MeshMaterial3d(kit.flame.clone()),
                        bevy::light::NotShadowCaster,
                        Transform::from_translation(Vec3::new(0.0, 0.7, 0.05) * z).with_scale(scale),
                    ));
                    c.spawn((PointLight { color: Color::srgb(fr, fg, fb), intensity: 9_000.0, range: 6.0, shadow_maps_enabled: false, ..default() }, Transform::from_xyz(0.0, 0.8 * z, 0.0)));
                }
            }
        })
        .id()
}

/// Point at a vertebra to hit it with a fist, tool or axe (`Strike`).
fn aim(cam: Single<&Transform, With<FlyCamera>>, mode: Res<MoveMode>, serpents: Query<&SerpentBody>, mut aimed: ResMut<Aimed>) {
    let origin = cam.translation;
    let dir = cam.forward().as_vec3();
    let reach = if *mode == MoveMode::Fly { crate::interact::FLY_REACH } else { crate::interact::REACH };
    for s in &serpents {
        for g in &s.body.segs {
            let half = Vec3::splat(g.size * 0.45);
            if let Some(t) = crate::interact::ray_box(origin, dir, g.pos - half, g.pos + half)
                && t <= reach
                && t < aimed.dist
            {
                *aimed = Aimed { entity: Some(g.part), dist: t };
            }
        }
    }
}

/// Blows on any vertebra come off the shared health; at none it falls apart.
#[allow(clippy::too_many_arguments)]
fn take_hits(
    mut commands: Commands,
    mut strikes: MessageReader<Strike>,
    mut swung: MessageReader<Swung>,
    aimed: Res<Aimed>,
    book: Res<SerpentBook>,
    vertebrae: Query<&Vertebra>,
    mut looks: Query<&mut Look>,
    mut serpents: Query<&mut SerpentBody>,
    (mut sound, mut bursts, mut impact, mut gain): (MessageWriter<PlaySound>, MessageWriter<Burst>, MessageWriter<Impact>, MessageWriter<crate::progress::GainXp>),
) {
    let k = &book.kind;
    let mut blows: Vec<(Entity, f32)> = strikes.read().filter(|s| vertebrae.contains(s.entity)).map(|s| (s.entity, s.damage)).collect();
    for s in swung.read() {
        let mut hit_aimed = false;
        for w in &serpents {
            let best = w.body.segs.iter().filter_map(|g| {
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
            && vertebrae.contains(e)
            && aimed.dist <= s.reach
        {
            blows.push((e, s.damage));
        }
    }
    for (e, damage) in blows {
        let Ok(v) = vertebrae.get(e) else { continue };
        let Ok(mut w) = serpents.get_mut(v.serpent) else { continue };
        if !w.body.alive() {
            continue;
        }
        let at = w.body.segs.iter().find(|g| g.part == e).map_or(w.body.head(), |g| g.pos);
        let dead = w.body.hit(damage);
        if let Ok(mut l) = looks.get_mut(e) {
            l.flash = HURT_FLASH;
        }
        sound.write(PlaySound::new("hit").at(at).speed(1.2));
        bursts.write(Burst::new(at, BurstKind::Chips, 6));
        impact.write(Impact { strength: if dead { 1.0 } else { 0.5 } });
        if dead {
            for g in &w.body.segs {
                bursts.write(Burst::new(g.pos, BurstKind::Wisp, 6));
            }
            sound.write(PlaySound::new("growl_1").at(at).speed(1.4).gain(1.3));
            gain.write(crate::progress::GainXp { xp: k.xp, why: "kill".into() });
            despawn(&mut commands, v.serpent, &w.body);
        }
    }
}

/// Steer and move; flames fly from the flame vertebrae.
#[allow(clippy::too_many_arguments)]
fn fly(
    mut commands: Commands,
    time: Res<Time>,
    book: Res<SerpentBook>,
    (world, blocks): (Res<World>, Res<Blocks>),
    player: Res<Player>,
    mode: Res<MoveMode>,
    mut dice: ResMut<SerpentDice>,
    mut serpents: Query<(Entity, &mut SerpentBody)>,
    mut sound: MessageWriter<PlaySound>,
    mut shoot: MessageWriter<crate::combat::Shoot>,
) {
    let k = &book.kind;
    let solid = |p: Vec3| world.block(BlockPos::from_world(p.to_array())).is_some_and(|id| blocks.registry.get(id).solid);
    let clear = |from: Vec3, to: Vec3| {
        let d = to - from;
        let len = d.length();
        voxel::raycast::raycast(from.to_array(), (d / len.max(1e-3)).to_array(), len, |p: BlockPos| world.block(p).is_some_and(|b| blocks.registry.get(b).solid)).is_none()
    };
    // Like the creatures, it leaves a flying player be.
    let target = (*mode != MoveMode::Fly).then_some(player.pos);
    let chest = target.map(|t| t + Vec3::Y * 0.9);
    let dt = time.delta_secs().min(STEP_MAX);
    let dice = &mut dice.0;
    let mut roll = || dice.unit();
    for (e, mut w) in &mut serpents {
        if w.body.segs.is_empty() || w.body.head().y < LOST_BELOW {
            despawn(&mut commands, e, &w.body);
            continue;
        }
        if w.body.step(k, dt, target, solid, &mut roll) {
            sound.write(PlaySound::new("growl_0").at(w.body.head()).speed(1.5).gain(1.2));
        }
        for f in w.body.fire(k, dt, chest, clear, &mut roll) {
            shoot.write(crate::combat::Shoot { from: f.from, vel: f.vel, damage: k.flame_damage, cause: crate::creatures::data::Cause::Chill, color: k.flame_color });
            sound.write(PlaySound::new("craft_shimmer").at(f.from).speed(0.7));
        }
    }
}

/// Touching you hurts: the skull bites, the bones bruise.
fn touch(book: Res<SerpentBook>, player: Res<Player>, mode: Res<MoveMode>, mut serpents: Query<&mut SerpentBody>, mut damage: MessageWriter<Damage>) {
    if *mode == MoveMode::Fly {
        return;
    }
    let k = &book.kind;
    let you = player.pos + Vec3::Y * (YOU_HEIGHT / 2.0);
    for mut w in &mut serpents {
        if w.body.hit_cd > 0.0 {
            continue;
        }
        let hit = w.body.segs.iter().position(|s| {
            let d = (s.pos - you).abs();
            let r = s.size / 2.0;
            d.x <= r + YOU_HALF && d.z <= r + YOU_HALF && d.y <= r + YOU_HEIGHT / 2.0
        });
        if let Some(i) = hit {
            let (amount, cause) = if i == 0 { (k.bite, DamageCause::Piercing) } else { (k.body_damage, DamageCause::Blunt) };
            damage.write(Damage { amount, cause });
            w.body.hit_cd = k.hit_every;
            if w.body.mode == Mode::Swoop {
                w.body.timer = k.swoop_max;
            }
        }
    }
}

/// Place each vertebra along the body's line, turning it smoothly without
/// rolling; flames flicker; hurt flashes fade.
#[allow(clippy::type_complexity)]
fn draw(
    time: Res<Time>,
    serpents: Query<&SerpentBody>,
    mut tfs: Query<(&mut Transform, &mut Look), Without<Flicker>>,
    mut flames: Query<(&mut Transform, &Flicker), Without<Look>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let dt = time.delta_secs();
    let ease = 1.0 - (-10.0 * dt).exp();
    for w in &serpents {
        for (i, s) in w.body.segs.iter().enumerate() {
            let Ok((mut tf, mut look)) = tfs.get_mut(s.part) else { continue };
            let dir = w.body.tangent(i);
            let rot = match look.rot {
                Some(rot) => {
                    let now = rot * Vec3::NEG_Z;
                    let to = Quat::from_rotation_arc(now, dir) * rot;
                    // Ease the roll back upright so the ribs keep hanging down.
                    let up = Transform::IDENTITY.looking_to(dir, if dir.y.abs() > 0.98 { Vec3::X } else { Vec3::Y }).rotation;
                    rot.slerp(to, ease).slerp(up, ease * 0.3).normalize()
                }
                None => Transform::IDENTITY.looking_to(dir, if dir.y.abs() > 0.98 { Vec3::X } else { Vec3::Y }).rotation,
            };
            look.rot = Some(rot);
            *tf = Transform::from_translation(s.pos).with_rotation(rot);
            if look.flash > 0.0 {
                look.flash = (look.flash - dt).max(0.0);
                let f = look.flash / HURT_FLASH;
                let hurt = Color::srgb(0.5, 0.75, 1.0);
                if let Some(mut m) = materials.get_mut(&look.mat) {
                    m.base_color = look.base.mix(&hurt, f);
                }
            }
        }
    }
    let t = time.elapsed_secs();
    for (mut tf, f) in &mut flames {
        let w = 1.0 + 0.15 * (t * 11.0 + f.seed).sin();
        let h = 1.0 + 0.25 * (t * 7.0 + f.seed * 1.3).sin();
        tf.scale = f.scale * Vec3::new(w, h, w);
    }
}

/// Eyes open once a serpent is out of its portal.
fn eyes(serpents: Query<&SerpentBody>, kids: Query<&Children>, mut eyes: Query<&mut Visibility, With<Eye>>) {
    for s in &serpents {
        let Some(head) = s.body.segs.first() else { continue };
        let want = if s.body.awake() { Visibility::Inherited } else { Visibility::Hidden };
        for c in kids.get(head.part).into_iter().flatten() {
            if let Ok(mut v) = eyes.get_mut(*c) {
                v.set_if_neq(want);
            }
        }
    }
}

/// The serpent's health bar.
#[derive(Component)]
struct Bar;
#[derive(Component)]
struct BarFill;

fn spawn_bar(mut commands: Commands, book: Res<SerpentBook>) {
    commands
        .spawn((
            Bar,
            Visibility::Hidden,
            Node {
                position_type: PositionType::Absolute,
                // Under the bosses' bar.
                top: Val::Px(190.0),
                width: Val::Percent(100.0),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                row_gap: Val::Px(4.0),
                ..default()
            },
        ))
        .with_children(|c| {
            c.spawn((Text::new(book.kind.name.clone()), TextFont { font_size: FontSize::Px(crate::theme::sizes::HEADING), ..default() }, TextColor(Color::srgb(0.75, 0.88, 1.0))));
            c.spawn((Node { width: Val::Px(420.0), height: Val::Px(14.0), border: UiRect::all(Val::Px(2.0)), ..default() }, BackgroundColor(Color::srgba(0.03, 0.05, 0.1, 0.85)), BorderColor::all(Color::srgb(0.25, 0.3, 0.45))))
                .with_child((BarFill, Node { width: Val::Percent(100.0), height: Val::Percent(100.0), ..default() }, BackgroundColor(Color::srgb(0.3, 0.55, 1.0))));
        });
}

fn bar(player: Res<Player>, serpents: Query<&SerpentBody>, mut ui: Query<&mut Visibility, With<Bar>>, mut fill: Query<&mut Node, With<BarFill>>) {
    let near = serpents
        .iter()
        .filter(|s| s.body.alive() && !matches!(s.body.mode, Mode::Wander | Mode::Rise) && s.body.head().distance(player.pos) < BAR_RANGE)
        .min_by(|a, b| a.body.head().distance(player.pos).total_cmp(&b.body.head().distance(player.pos)));
    for mut v in &mut ui {
        v.set_if_neq(if near.is_some() { Visibility::Inherited } else { Visibility::Hidden });
    }
    let Some(s) = near else { return };
    let w = Val::Percent(s.body.share() * 100.0);
    for mut n in &mut fill {
        if n.width != w {
            n.width = w;
        }
    }
}

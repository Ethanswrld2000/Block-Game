//! Cultist groups on the astral plane's islands.
//!
//! Some plain islands (`rules::Cult::holds`, from `astral.ron` `cult`) hold a group
//! of cultists. Once you come near, they're set out round the island, unseen but
//! for their glowing blue eyes, still, turned to watch you (`combat::Lurking`).
//! Step onto the island (or hit one) and they cast: their bodies show, a blue
//! sphere closes round the whole island and keeps you in (`contain`) until every
//! one of them has fallen; then it fades.

use std::collections::HashSet;

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use worldgen::{Area, IsleKind};

use super::{cult_cell, cult_tag, Astral, Data};
use crate::combat::{Foe, FoeBook, Lurking, SpawnFoe};
use crate::hands::Held;
use crate::notice::Notice;
use crate::npc::body::Rig;
use crate::player::{MoveMode, Player};
use crate::sound::PlaySound;
use crate::station::particles::{Burst, BurstKind};

/// Salts for `Area::roll`: which islands hold a group, and how many in it.
const HOLDS: u64 = 0xC017_0001;
const SIZE: u64 = 0xC017_0002;
/// Seconds the sphere takes to close round the island, and to fade once it drops.
const CLOSE: f32 = 1.2;
const FADE: f32 = 1.0;
/// How far inside its shell the sphere stops you (blocks).
const PAD: f32 = 0.8;

pub fn plugin(app: &mut App) {
    app.init_resource::<Cults>().add_systems(
        crate::menu::GameUpdate,
        (tidy, set_out, veil, spring, spheres).chain().after(super::run_visit),
    );
    app.add_systems(crate::menu::GameUpdate, contain.after(crate::camera::fly).before(crate::player::PlayerSet));
}

/// A cultist body hidden but for its eyes: the parts hidden, to show when it casts.
#[derive(Component)]
pub struct Veiled(Vec<Entity>);

/// A sphere round an island.
struct Trap {
    cell: (i32, i32),
    centre: Vec3,
    radius: f32,
    sphere: Entity,
    mat: Handle<StandardMaterial>,
    /// Seconds since it was cast.
    t: f32,
    /// Seconds since it dropped (all the cultists down).
    dropped: Option<f32>,
}

#[derive(Resource, Default)]
pub struct Cults {
    /// The visit these belong to (`Astral::visits`).
    visit: u32,
    /// Islands whose group has been set out / has cast this visit.
    set: HashSet<(i32, i32)>,
    cast: HashSet<(i32, i32)>,
    traps: Vec<Trap>,
    eyes: Option<Handle<StandardMaterial>>,
}

fn holds(area: &Area, cult: &super::rules::Cult, isle: &worldgen::Isle) -> bool {
    isle.kind == IsleKind::Plain && cult.holds(isle.ring(), area.roll(isle.cell, HOLDS))
}

fn centre(isle: &worldgen::Isle) -> Vec3 {
    Vec3::new(isle.x as f32 + 0.5, (isle.top + 1) as f32, isle.z as f32 + 0.5)
}

/// A new visit (or none): the old one's spheres go.
fn tidy(mut commands: Commands, astral: Res<Astral>, mut cults: ResMut<Cults>) {
    let now = if astral.visit.is_some() { astral.visits } else { 0 };
    if cults.visit == now {
        return;
    }
    for t in cults.traps.drain(..) {
        commands.entity(t.sphere).despawn();
    }
    cults.set.clear();
    cults.cast.clear();
    cults.visit = now;
}

/// Groups on islands you come near are set out, lurking.
#[allow(clippy::too_many_arguments)]
fn set_out(astral: Res<Astral>, data: Res<Data>, book: Res<FoeBook>, player: Res<Player>, generator: Res<crate::world::Generator>, mut cults: ResMut<Cults>, mut spawn: MessageWriter<SpawnFoe>) {
    let Some(v) = &astral.visit else { return };
    let flora = generator.0.delves.themes[v.dungeon.theme].def.astral.as_ref();
    let cult = &data.0.cult;
    let Some(kind) = book.kinds.iter().position(|k| k.name == cult.foe) else { return };
    let pos = player.pos;
    let (cx, cz) = Area::cell_at(pos.x, pos.z);
    let reach = (cult.near / worldgen::astral::CELL as f32).ceil() as i32 + 1;
    let boost = data.0.strength(v.chain) * super::rules::pressure(v.seconds).boost;
    for dz in -reach..=reach {
        for dx in -reach..=reach {
            let Some(isle) = v.area.isle(cx + dx, cz + dz) else { continue };
            if cults.set.contains(&isle.cell) || !holds(&v.area, cult, &isle) {
                continue;
            }
            let c = centre(&isle);
            if Vec2::new(c.x - pos.x, c.z - pos.z).length() > cult.near {
                continue;
            }
            cults.set.insert(isle.cell);
            let n = cult.size(v.area.roll(isle.cell, SIZE));
            let turn = v.area.roll(isle.cell, SIZE ^ 0xFF) * std::f32::consts::TAU;
            for i in 0..n {
                let a = turn + i as f32 / n as f32 * std::f32::consts::TAU;
                let at = Vec3::from_array(v.area.open_spot(&isle, flora, a, 0.6)) + Vec3::Y * 0.1;
                // No portal: cultists start hidden.
                spawn.write(SpawnFoe { boost, tag: cult_tag(isle.cell), portal: false, ..SpawnFoe::new(kind, at) });
            }
        }
    }
}

/// New cultist bodies: everything hidden but the eyes, which glow blue; held still.
fn veil(
    mut commands: Commands,
    mut cults: ResMut<Cults>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    foes: Query<(Entity, &Foe, &Rig), Without<Veiled>>,
    kids: Query<&Children>,
    meshes: Query<(), With<Mesh3d>>,
    held: Query<(), With<Held>>,
) {
    let eyes = cults
        .eyes
        .get_or_insert_with(|| {
            materials.add(StandardMaterial {
                base_color: Color::srgb(0.45, 0.75, 1.0),
                emissive: LinearRgba::rgb(1.2, 3.0, 9.0),
                unlit: true,
                fog_enabled: false,
                ..default()
            })
        })
        .clone();
    for (e, foe, rig) in &foes {
        if cult_cell(foe.tag).is_none() || kids.get(e).is_err() {
            continue;
        }
        let glow: HashSet<Entity> = rig.eye_nodes().into_iter().flat_map(|p| kids.iter_descendants(p)).collect();
        let mut hidden = Vec::new();
        for part in kids.iter_descendants(e) {
            if glow.contains(&part) {
                if meshes.contains(part) {
                    commands.entity(part).insert(MeshMaterial3d(eyes.clone()));
                }
            } else if meshes.contains(part) || held.contains(part) {
                commands.entity(part).insert(Visibility::Hidden);
                hidden.push(part);
            }
        }
        commands.entity(e).insert((Veiled(hidden), Lurking));
    }
}

/// Lurkers watch you; step onto their island (or hit one) and the group casts.
#[allow(clippy::too_many_arguments)]
fn spring(
    mut commands: Commands,
    astral: Res<Astral>,
    data: Res<Data>,
    player: Res<Player>,
    mode: Res<MoveMode>,
    mut cults: ResMut<Cults>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut foes: Query<(Entity, &Transform, &mut Foe, &Veiled), With<Lurking>>,
    mut sound: MessageWriter<PlaySound>,
    mut bursts: MessageWriter<Burst>,
    mut toast: MessageWriter<Notice>,
) {
    let Some(v) = &astral.visit else { return };
    let pos = player.pos;
    let mut springs: HashSet<(i32, i32)> = HashSet::new();
    for (_, tf, mut foe, _) in &mut foes {
        let Some(cell) = cult_cell(foe.tag) else { continue };
        foe.yaw = crate::npc::yaw_of(pos - tf.translation);
        if foe.health < foe.max_health {
            springs.insert(cell);
        }
    }
    if *mode == MoveMode::Walk
        && let Some(isle) = v.area.isle_at(pos.x, pos.z)
        && cults.set.contains(&isle.cell)
        && pos.y >= (isle.top - 1) as f32
        && pos.y < (isle.top + 14) as f32
    {
        springs.insert(isle.cell);
    }
    for cell in springs {
        if !cults.cast.insert(cell) {
            continue;
        }
        let Some(isle) = v.area.isle(cell.0, cell.1) else { continue };
        for (e, tf, foe, veiled) in &foes {
            if cult_cell(foe.tag) != Some(cell) {
                continue;
            }
            for &part in &veiled.0 {
                if let Ok(mut c) = commands.get_entity(part) {
                    c.insert(Visibility::Inherited);
                }
            }
            commands.entity(e).remove::<Lurking>();
            bursts.write(Burst::new(tf.translation + Vec3::Y * 1.2, BurstKind::Wisp, 24));
        }
        let c = centre(&isle);
        let radius = data.0.cult.sphere(isle.radius);
        let mat = materials.add(StandardMaterial {
            base_color: Color::srgba(0.35, 0.6, 1.0, 0.0),
            emissive: LinearRgba::rgb(0.25, 0.5, 1.4),
            unlit: true,
            fog_enabled: false,
            alpha_mode: AlphaMode::Add,
            cull_mode: None,
            double_sided: true,
            ..default()
        });
        let sphere = commands
            .spawn((
                Mesh3d(meshes.add(Sphere::new(1.0).mesh().uv(48, 32))),
                MeshMaterial3d(mat.clone()),
                Transform::from_translation(c).with_scale(Vec3::splat(0.01)),
                NotShadowCaster,
                Name::new("Cult sphere"),
            ))
            .id();
        cults.traps.push(Trap { cell, centre: c, radius, sphere, mat, t: 0.0, dropped: None });
        sound.write(PlaySound::new("spell_on").speed(0.55).gain(1.0).at(c));
        toast.write(Notice::warn("Astral Cultists").detail("A sphere closes round the island. Put them all down to break it"));
    }
}

/// The spheres close, shimmer, and drop once their cultists are all down.
#[allow(clippy::too_many_arguments)]
fn spheres(
    mut commands: Commands,
    time: Res<Time>,
    mut cults: ResMut<Cults>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut tfs: Query<&mut Transform, Without<Foe>>,
    foes: Query<(Entity, &Transform, &Foe)>,
    mut sound: MessageWriter<PlaySound>,
    mut toast: MessageWriter<Notice>,
) {
    let dt = time.delta_secs();
    let mut gone = Vec::new();
    for (i, trap) in cults.traps.iter_mut().enumerate() {
        trap.t += dt;
        if trap.dropped.is_none() {
            // Fallen off into the void counts as down.
            let mut left = 0;
            for (e, tf, f) in &foes {
                if cult_cell(f.tag) != Some(trap.cell) || f.health <= 0.0 {
                    continue;
                }
                if tf.translation.y < trap.centre.y - trap.radius - 20.0 {
                    commands.entity(e).despawn();
                    continue;
                }
                left += 1;
            }
            if left == 0 {
                trap.dropped = Some(0.0);
                sound.write(PlaySound::new("spell_off").speed(0.7).gain(1.0).at(trap.centre));
                toast.write(Notice::good("The sphere breaks"));
            }
        }
        let close = (trap.t / CLOSE).min(1.0);
        let ease = 1.0 - (1.0 - close).powi(3);
        let mut scale = trap.radius * ease.max(0.01);
        let mut alpha = 0.10 + 0.05 * close + 0.03 * (trap.t * 2.3).sin();
        if let Some(d) = trap.dropped.as_mut() {
            *d += dt;
            let f = (*d / FADE).min(1.0);
            scale *= 1.0 + 0.15 * f;
            alpha *= 1.0 - f;
            if f >= 1.0 {
                gone.push(i);
            }
        }
        if let Ok(mut tf) = tfs.get_mut(trap.sphere) {
            tf.scale = Vec3::splat(scale);
        }
        if let Some(mut m) = materials.get_mut(&trap.mat) {
            m.base_color = Color::srgba(0.35, 0.6, 1.0, alpha);
            m.emissive = LinearRgba::rgb(0.25, 0.5, 1.4) * (alpha * 4.0);
        }
    }
    for i in gone.into_iter().rev() {
        let t = cults.traps.remove(i);
        commands.entity(t.sphere).despawn();
    }
}

/// Inside a closed sphere you can't get out: you're stopped at its shell.
fn contain(mut player: ResMut<Player>, cults: Res<Cults>, mut bursts: MessageWriter<Burst>, mut tick: Local<f32>, time: Res<Time>) {
    *tick -= time.delta_secs();
    let mid = player.pos + Vec3::Y * 0.9;
    for t in cults.traps.iter().filter(|t| t.dropped.is_none()) {
        let Some(to) = super::rules::keep_inside(mid.to_array(), t.centre.to_array(), t.radius, PAD) else { continue };
        let to = Vec3::from_array(to);
        let out = (mid - t.centre).normalize_or_zero();
        player.pos = to - Vec3::Y * 0.9;
        let v = player.vel;
        player.vel = v - out * v.dot(out).max(0.0);
        if *tick <= 0.0 {
            *tick = 0.25;
            bursts.write(Burst::new(t.centre + out * t.radius, BurstKind::Sparkle, 10));
        }
    }
}

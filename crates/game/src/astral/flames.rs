//! The astral plane's ways out: blue flames (`worldgen::astral`: one in the
//! start island's circle of posts, a few on islands further out).
//!
//! Each burns on a skystone pedestal with a skystone ring in the ground round
//! it at `FLAME_RADIUS`, a glowing ring over that and wisps rising inside, so
//! its reach shows from afar. Stand inside the ring and the flame lifts you
//! slowly (`player::Lift`); stay `HOLD` seconds and the vision lets go: you're
//! back by Brindlespheimer at his stones, facing him. Step out and you sink
//! back down and the count starts over.

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use worldgen::astral::FLAME_RADIUS;

use super::{put_at, Trip};
use crate::camera::FlyCamera;
use crate::delve::Below;
use crate::notice::Notice;
use crate::player::Lift;
use crate::sound::PlaySound;
use crate::station::particles::{Burst, BurstKind};
use crate::torches::{Flicker, TORCH_LUMENS};

/// Seconds in a flame's ring before it takes you back.
pub const HOLD: f32 = 3.0;
/// How fast it lifts you (blocks a second).
const RISE: f32 = 0.9;
/// Flames are drawn this many island cells round the camera.
const DRAW_CELLS: i32 = 3;
/// Wisps rise in rings this near the camera.
const WISPS_NEAR: f32 = 48.0;
const FLAME_COLOR: Color = Color::srgb(0.45, 0.7, 1.0);

/// Standing in a flame's ring: lifted, then taken back to Brindlespheimer.
pub(super) fn rise(
    mut trip: Trip,
    below: Res<Below>,
    warp: Res<crate::delve::warp::Warp>,
    time: Res<Time>,
    mut lift: ResMut<Lift>,
    mut held: Local<f32>,
    (mut toast, mut sounds, mut bursts): (MessageWriter<Notice>, MessageWriter<PlaySound>, MessageWriter<Burst>),
) {
    lift.0 = 0.0;
    let pos = trip.player.pos;
    let inside = !warp.busy() && trip.player.ready && trip.astral.visit.as_ref().is_some_and(|v| v.area.in_flame(pos.to_array()).is_some());
    if !inside {
        *held = 0.0;
        return;
    }
    if *held == 0.0 {
        sounds.write(PlaySound::new("spell_on").gain(0.6).speed(0.7));
        toast.write(Notice::info("The blue flame lifts you").detail("Stay in its ring to go back").keyed("astral_flame"));
    }
    let before = *held;
    *held += time.delta_secs();
    lift.0 = RISE;
    if (before * 8.0).floor() != (*held * 8.0).floor() {
        bursts.write(Burst::new(pos + Vec3::Y * 0.2, BurstKind::Wisp, 2));
        bursts.write(Burst::new(pos + Vec3::Y * 1.0, BurstKind::Sparkle, 2));
    }
    if *held < HOLD {
        return;
    }
    *held = 0.0;
    lift.0 = 0.0;
    let to = super::home(&below, &trip.generator);
    let look = trip.generator.0.brindle_stones().map(|s| Vec3::from_array(s.stand)).filter(|s| s.distance(to) < 40.0);
    trip.end(None);
    put_at(&mut trip.player, &mut trip.cam, to, look);
    sounds.write(PlaySound::new("spell_off").gain(0.8).speed(0.7));
    toast.write(Notice::info("The flame carries you back").detail("You wake by Brindlespheimer").keyed("astral_flame"));
}

/// One drawn flame, at its foot.
#[derive(Component)]
pub(super) struct FlameFx(Vec3);

/// A tongue of the flame that wavers.
#[derive(Component)]
pub(super) struct Tongue {
    seed: f32,
    size: f32,
    rest: Vec3,
}

pub(super) struct FlameLook {
    cube: Handle<Mesh>,
    ring: Handle<Mesh>,
    fire: [Handle<StandardMaterial>; 3],
    glow: Handle<StandardMaterial>,
}

fn look(meshes: &mut Assets<Mesh>, materials: &mut Assets<StandardMaterial>) -> FlameLook {
    let glow = |m: &mut Assets<StandardMaterial>, c: LinearRgba| {
        m.add(StandardMaterial { base_color: Color::LinearRgba(c), unlit: true, alpha_mode: AlphaMode::Add, double_sided: true, cull_mode: None, fog_enabled: false, ..default() })
    };
    FlameLook {
        cube: meshes.add(Cuboid::new(1.0, 1.0, 1.0)),
        ring: meshes.add(Annulus::new(FLAME_RADIUS - 0.18, FLAME_RADIUS)),
        // Pale core, blue body, deep violet tip.
        fire: [
            glow(materials, LinearRgba::new(1.3, 1.7, 2.2, 1.0)),
            glow(materials, LinearRgba::new(0.25, 0.65, 2.0, 0.9)),
            glow(materials, LinearRgba::new(0.25, 0.15, 1.1, 0.7)),
        ],
        glow: glow(materials, LinearRgba::new(0.2, 0.5, 1.4, 0.8)),
    }
}

/// Draws the flames near the camera (spawned and dropped as you go), wavers
/// them and sends wisps up inside their rings.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    mut commands: Commands,
    astral: Res<super::Astral>,
    time: Res<Time>,
    cam: Query<&Transform, (With<FlyCamera>, Without<Tongue>)>,
    fx: Query<(Entity, &FlameFx)>,
    mut tongues: Query<(&Tongue, &mut Transform), Without<FlyCamera>>,
    (mut meshes, mut materials): (ResMut<Assets<Mesh>>, ResMut<Assets<StandardMaterial>>),
    mut bursts: MessageWriter<Burst>,
    (mut kit, mut wait, mut dice): (Local<Option<FlameLook>>, Local<f32>, Local<u32>),
) {
    let Ok(eye) = cam.single().map(|t| t.translation) else { return };
    let want: Vec<Vec3> = astral.visit.as_ref().map_or(Vec::new(), |v| v.area.flames_near(eye.x, eye.z, DRAW_CELLS).into_iter().map(Vec3::from_array).collect());
    for (e, f) in &fx {
        if !want.contains(&f.0) {
            commands.entity(e).despawn();
        }
    }
    let kit = kit.get_or_insert_with(|| look(&mut meshes, &mut materials));
    for &at in &want {
        if fx.iter().any(|(_, f)| f.0 == at) {
            continue;
        }
        let seed = (at.x * 0.37 + at.z * 0.71).sin() * 10.0;
        commands.spawn((FlameFx(at), Transform::from_translation(at), Visibility::default())).with_children(|c| {
            for (i, (k, lift)) in [(0.55, 0.3), (0.8, 0.6), (0.45, 1.25)].into_iter().enumerate() {
                let size = 0.9 * k;
                let rest = Vec3::Y * lift;
                c.spawn((
                    Mesh3d(kit.cube.clone()),
                    MeshMaterial3d(kit.fire[i].clone()),
                    Transform::from_translation(rest).with_scale(Vec3::splat(size)),
                    Tongue { seed: seed + i as f32 * 3.1, size, rest },
                    NotShadowCaster,
                ));
            }
            // The ring of its reach, just over the ground (the pedestal's foot).
            c.spawn((
                Mesh3d(kit.ring.clone()),
                MeshMaterial3d(kit.glow.clone()),
                Transform::from_xyz(0.0, -0.94, 0.0).with_rotation(Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2)),
                NotShadowCaster,
            ));
            c.spawn((
                PointLight { intensity: TORCH_LUMENS * 1.6, range: 20.0, color: FLAME_COLOR, shadow_maps_enabled: false, ..default() },
                Flicker { base: TORCH_LUMENS * 1.6, seed },
                Transform::from_xyz(0.0, 1.0, 0.0),
            ));
        });
    }
    let t = time.elapsed_secs();
    for (f, mut tf) in &mut tongues {
        let a = (t * 9.0 + f.seed).sin() * 0.5 + (t * 23.0 + f.seed * 2.3).sin() * 0.3 + (t * 4.0 + f.seed * 0.7).sin() * 0.2;
        tf.scale = Vec3::new(f.size * (1.0 - 0.12 * a), f.size * (1.2 + 0.25 * a), f.size * (1.0 - 0.12 * a));
        tf.translation = f.rest + Vec3::new((t * 5.0 + f.seed).sin(), 0.0, (t * 6.3 + f.seed * 1.3).cos()) * f.size * 0.06 + Vec3::Y * f.size * 0.08 * a;
        tf.rotation = Quat::from_rotation_y(0.6 + t * 0.4 + f.seed);
    }
    // Wisps rise inside the rings, sparkles off the flame.
    *wait -= time.delta_secs();
    if *wait > 0.0 {
        return;
    }
    *wait = 0.06;
    let mut rand = || {
        *dice = dice.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (*dice >> 8) as f32 / (1u32 << 24) as f32
    };
    for &at in want.iter().filter(|a| a.distance(eye) < WISPS_NEAR) {
        let a = rand() * std::f32::consts::TAU;
        let r = FLAME_RADIUS * (0.5 + 0.5 * rand().sqrt());
        bursts.write(Burst::new(at + Vec3::new(a.cos() * r, -0.8, a.sin() * r), BurstKind::Wisp, 1));
        if rand() < 0.5 {
            bursts.write(Burst::new(at + Vec3::Y * (1.2 + rand()), BurstKind::Sparkle, 1));
        }
    }
}

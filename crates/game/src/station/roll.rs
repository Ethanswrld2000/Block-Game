//! The crafting mat you carry. Bram hands it over on day one (story flag `FLAG`); from then on the
//! mat key (`controls::Action::Mat`, F) rolls it out on the ground in front of you: it unrolls away
//! from you while your hands push it and the view looks down at it, then its board opens. Leaving the
//! board rolls it back up into your pack. While out it is a set-down station (`SetDown.carried`), so
//! it works like any crafting mat; it is never saved out (`load_urns` drops it).

use std::collections::BTreeSet;

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};

use super::{SetDown, Station, StationKind, StationModels, Urns, board, cells, ground_at, supported};
use crate::blocks::Blocks;
use crate::camera::{FlyCamera, Menus};
use crate::notice::Notice;
use crate::world::World;

/// The story flag for having the mat.
pub const FLAG: &str = "crafting_mat";
/// Seconds to roll it out, and to roll it up.
pub const ROLL_SECONDS: f32 = 0.8;
/// How far in front of your feet its middle lies (blocks).
const AHEAD: f32 = 1.0;
/// Half the mat's length away from you (`models::half(CampMat).z`).
const HALF_DEPTH: f32 = 0.45;
/// The mat's area across the roll (length away from you x thickness), for the roll's radius.
const ROLL_AREA: f32 = 0.9 * 0.03;
/// The roll's core.
const CORE: f32 = 0.02;

/// Do you have the mat? Bram hands it over in `G_bed`; older saves past setting up camp have it too.
pub fn has_mat(flags: &BTreeSet<String>) -> bool {
    flags.contains(FLAG) || flags.contains("guide:camp") || flags.contains(crate::guide::rules::DONE)
}

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub enum Phase {
    #[default]
    Idle,
    /// Unrolling, 0..1.
    Unroll(f32),
    /// Lying flat, its board open.
    Open,
    /// Rolling back up, 0..1.
    RollUp(f32),
}

#[derive(Resource, Debug, Default)]
pub struct MatRoll {
    pub phase: Phase,
    pub at: Option<Station>,
}

impl MatRoll {
    /// 0 rolled up .. 1 lying flat.
    pub fn spread(&self) -> f32 {
        match self.phase {
            Phase::Idle => 0.0,
            Phase::Unroll(t) => smooth(t),
            Phase::Open => 1.0,
            Phase::RollUp(t) => 1.0 - smooth(t),
        }
    }

    /// While rolling: how far the hands and view are in (0..1) and how far out the mat is.
    pub fn hands(&self) -> Option<(f32, f32)> {
        match self.phase {
            Phase::Unroll(t) | Phase::RollUp(t) => Some((envelope(t), self.spread())),
            _ => None,
        }
    }
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// In over the first fifth, out over the last.
fn envelope(t: f32) -> f32 {
    smooth((t / 0.2).min((1.0 - t) / 0.2))
}

/// Quarter turns that put the mat's +z edge towards you (so it unrolls away), and the way it unrolls.
pub fn facing(forward: Vec3) -> (u8, Vec3) {
    if forward.x.abs() > forward.z.abs() {
        if forward.x > 0.0 { (3, Vec3::X) } else { (1, -Vec3::X) }
    } else if forward.z > 0.0 {
        (2, Vec3::Z)
    } else {
        (0, -Vec3::Z)
    }
}

/// Where the mat would lie in front of you, or why it can't.
fn spot(world: &World, blocks: &Blocks, others: &Query<&Station>, feet: Vec3, height: f32, forward: Vec3) -> Result<Station, String> {
    let (turns, away) = facing(forward);
    let Some(g) = ground_at(world, blocks, feet + away * AHEAD) else {
        return Err("The crafting mat needs flat ground in front of you".into());
    };
    let st = Station { kind: StationKind::CampMat, pos: g, turns, urn: 0 };
    let (min, max) = st.bounds();
    // Plants may poke through; anything else is in the way.
    let blocked = cells(min, max).any(|p| world.block(p).is_none_or(|b| !b.is_air() && !blocks.registry.get(b).shape.is_detail()));
    if blocked || supported(world, blocks, &st) != Some(true) {
        return Err("The crafting mat needs flat, open ground in front of you".into());
    }
    let over = |a: Vec3, b: Vec3| a.x < max.x && b.x > min.x && a.z < max.z && b.z > min.z && a.y < max.y && b.y > min.y;
    if others.iter().any(|s| {
        let (a, b) = s.bounds();
        over(a, b)
    }) {
        return Err("No room for the crafting mat here".into());
    }
    let half = crate::player::HALF_WIDTH;
    if over(feet - Vec3::new(half, 0.0, half), feet + Vec3::new(half, height, half)) {
        return Err("Step back to roll out the crafting mat".into());
    }
    Ok(st)
}

fn same(a: &Station, s: &SetDown) -> bool {
    s.carried && Vec3::new(s.pos.0, s.pos.1, s.pos.2).distance(a.pos) < 0.01
}

/// F rolls the mat out; once flat its board opens; leaving the board rolls it up.
#[allow(clippy::too_many_arguments)]
pub(super) fn roll_mat(
    time: Res<Time<Real>>,
    keys: Res<ButtonInput<KeyCode>>,
    cursor: Single<&CursorOptions, With<PrimaryWindow>>,
    (mut menus, mut at_bench, mode, player): (ResMut<Menus>, ResMut<board::AtBench>, Res<crate::player::MoveMode>, Res<crate::player::Player>),
    (story, playing, talk): (Res<crate::cutscene::Story>, Res<crate::cutscene::Playing>, Res<crate::npc::talk::Talk>),
    cam: Single<&Transform, With<FlyCamera>>,
    (world, blocks, stations): (Res<World>, Res<Blocks>, Query<&Station>),
    mut urns: ResMut<Urns>,
    mut roll: ResMut<MatRoll>,
    mut toast: MessageWriter<Notice>,
) {
    let dt = time.delta_secs().min(0.1) / ROLL_SECONDS;
    match roll.phase {
        Phase::Idle => {
            let key = crate::controls::key(crate::controls::Action::Mat);
            if !keys.just_pressed(key) || cursor.grab_mode == CursorGrabMode::None || menus.open || playing.active() || talk.active() {
                return;
            }
            if !has_mat(&story.flags) {
                toast.write(Notice::info("You don't have a crafting mat yet"));
                return;
            }
            if *mode == crate::player::MoveMode::Fly {
                toast.write(Notice::info("Land to roll out the crafting mat"));
                return;
            }
            let mut forward = cam.forward().as_vec3();
            forward.y = 0.0;
            match spot(&world, &blocks, &stations, player.pos, player.height(), forward) {
                Err(why) => {
                    toast.write(Notice::info(why));
                }
                Ok(st) => {
                    urns.stations.push(SetDown { kind: "camp_mat".into(), pos: (st.pos.x, st.pos.y, st.pos.z), turns: st.turns, carried: true });
                    roll.at = Some(st);
                    roll.phase = Phase::Unroll(0.0);
                    menus.still = true;
                }
            }
        }
        Phase::Unroll(t) => {
            let t = t + dt;
            if t < 1.0 {
                roll.phase = Phase::Unroll(t);
                return;
            }
            let Some(st) = roll.at else {
                roll.phase = Phase::Idle;
                return;
            };
            at_bench.enter(st, player.pos + Vec3::Y * player.eye);
            menus.open = true;
            menus.still = true;
            roll.phase = Phase::Open;
        }
        Phase::Open => {
            if !at_bench.open() {
                roll.phase = Phase::RollUp(0.0);
                menus.still = true;
            }
        }
        Phase::RollUp(t) => {
            let t = t + dt;
            if t < 1.0 {
                roll.phase = Phase::RollUp(t);
                return;
            }
            if let Some(st) = roll.at.take() {
                urns.stations.retain(|s| !same(&st, s));
            }
            roll.phase = Phase::Idle;
            menus.still = false;
        }
    }
}

/// The roll at the mat's far edge while it unrolls or rolls up.
#[derive(Component)]
pub(super) struct RollTube;

/// Squash the mat's model to how far it's out, keep a roll at its far edge, and look down at it.
#[allow(clippy::type_complexity)]
pub(super) fn roll_model(
    mut commands: Commands,
    roll: Res<MatRoll>,
    mut models: Query<(&Station, &mut Transform), (With<StationModels>, Without<RollTube>, Without<FlyCamera>)>,
    mut tube: Query<(Entity, &mut Transform, &mut Visibility), (With<RollTube>, Without<FlyCamera>)>,
    mut cam: Single<&mut Transform, With<FlyCamera>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let rolling = roll.hands();
    let Some(st) = roll.at else {
        for (e, ..) in &tube {
            commands.entity(e).despawn();
        }
        return;
    };
    let s = roll.spread().max(0.03);
    let rot = st.rotation();
    for (m, mut tf) in &mut models {
        if m.kind == StationKind::CampMat && m.pos.distance(st.pos) < 0.01 {
            tf.translation = st.pos + rot * Vec3::new(0.0, 0.0, HALF_DEPTH * (1.0 - s));
            tf.scale = Vec3::new(1.0, 1.0, s);
        }
    }
    let r = (ROLL_AREA * (1.0 - s) / std::f32::consts::PI + CORE * CORE).sqrt();
    let place = Transform::from_translation(st.pos + rot * Vec3::new(0.0, r, HALF_DEPTH - 2.0 * HALF_DEPTH * s))
        .with_rotation(rot * Quat::from_rotation_z(std::f32::consts::FRAC_PI_2))
        .with_scale(Vec3::new(r, 1.2, r));
    let want = if rolling.is_some() { Visibility::Inherited } else { Visibility::Hidden };
    match tube.single_mut() {
        Ok((_, mut tf, mut vis)) => {
            *tf = place;
            if *vis != want {
                *vis = want;
            }
        }
        Err(_) => {
            let mat = materials.add(StandardMaterial { base_color: Color::srgb(0.62, 0.55, 0.34), perceptual_roughness: 1.0, ..default() });
            commands.spawn((RollTube, Mesh3d(meshes.add(Cylinder::new(1.0, 1.0))), MeshMaterial3d(mat), place, want, NotShadowCaster));
        }
    }
    // Look down at it while it rolls.
    if let Some((k, _)) = rolling {
        let middle = st.pos + Vec3::Y * 0.05;
        let look = Transform::from_translation(cam.translation).looking_at(middle, Vec3::Y);
        cam.rotation = cam.rotation.slerp(look.rotation, k);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mat_unrolls_away_from_you() {
        for f in [Vec3::X, -Vec3::X, Vec3::Z, -Vec3::Z, Vec3::new(0.3, 0.0, -0.9)] {
            let (turns, away) = facing(f);
            let st = Station { kind: StationKind::CampMat, pos: Vec3::ZERO, turns, urn: 0 };
            // Its +z edge (where it starts) is towards you, opposite the way you face.
            assert!((st.rotation() * Vec3::Z).dot(away) < -0.99, "{f}");
            assert!(away.dot(f) > 0.0, "{f}");
        }
    }

    #[test]
    fn you_have_it_once_bram_hands_it_over_or_camp_is_up() {
        let mut flags = BTreeSet::new();
        assert!(!has_mat(&flags));
        flags.insert("guide:camp".to_string());
        assert!(has_mat(&flags), "older saves past setting up camp");
        assert!(has_mat(&BTreeSet::from([FLAG.to_string()])));
    }

    #[test]
    fn it_lies_flat_only_while_open() {
        let mut r = MatRoll::default();
        assert_eq!(r.spread(), 0.0);
        r.phase = Phase::Unroll(0.5);
        assert!(r.hands().is_some_and(|(k, s)| k > 0.9 && (s - 0.5).abs() < 1e-5));
        r.phase = Phase::Open;
        assert_eq!(r.spread(), 1.0);
        assert!(r.hands().is_none());
        r.phase = Phase::RollUp(1.0);
        assert!(r.spread() < 1e-5);
    }
}

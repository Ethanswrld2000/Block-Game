//! Shields. A shield in the left hand is raised with right click (whatever
//! the right hand holds, unless it places or eats something): it covers a
//! wider arc than a blade, a blow caught on it costs less Fatigue (`Shield::
//! cost`), it stops bolts, and raised in time it parries like a blade.
//! Left click with it raised bashes: the shield shoves out and the foe in
//! front reels with its guard broken, and one bashed into a wall slams like a
//! kick. Better shields (quality) take less and bash harder.
//!
//! The shield is strapped to the outside of the left forearm (`body_strap`,
//! `view_strap`), the fist on the grip at its middle: it hangs face out at your side and rolls round the forearm
//! to face the front as the arm comes up to block. The pose of the bash and
//! the straps are pure, tested.

use bevy::prelude::*;

use super::{ahead_of, flat, stamina, traits, Foe, FoeBook, Guard};
use crate::camera::{FlyCamera, Menus};
use crate::items::Items;
use crate::player::Player;
use crate::sound::PlaySound;
use crate::station::particles::{Burst, BurstKind};

/// Seconds a bash takes, and when in it the shield lands (0..1).
pub const BASH_TIME: f32 = 0.38;
pub const CONTACT: f32 = 0.4;
/// Seconds from one bash to the next.
const COOLDOWN: f32 = 0.65;
/// Fatigue a bash costs.
pub const BASH_COST: f32 = 3.0;
/// How far it reaches from your feet, and half its arc (degrees).
const REACH: f32 = 2.4;
const ARC: f32 = 50.0;
/// How hard it sends a foe back (blocks/s).
const SHOVE: f32 = 8.0;

/// How far out the shield is shoved, 0..1, `t` (0..1) through a bash: out
/// fast to the contact, held a moment, drawn back.
pub fn bash_reach(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < CONTACT {
        let x = t / CONTACT;
        x * x
    } else if t < 0.6 {
        1.0
    } else {
        let x = (t - 0.6) / 0.4;
        1.0 - x * x * (3.0 - 2.0 * x)
    }
}

/// A shield's turn in its model's own frame (face +Z, top +Y) taken to the
/// held item's frame (`hands::update_held` lays a sprite model face up +Y,
/// top -Z).
fn model_to_held() -> Quat {
    Quat::from_rotation_x(std::f32::consts::FRAC_PI_2)
}

/// How far out from the fist's middle line a body's shield sits. The fist
/// holds the grip at the shield's middle.
pub const BODY_OUT: f32 = 0.055;

/// A shield on a body's left forearm (NPC rig: the fist's frame, the forearm
/// running up +Y to the elbow, -X the outside of the left arm, -Z the front
/// of the body), `up` (0..1) of the way to raised. Down, its face looks out
/// to the side; raised (the forearm stood up before the chest), the forearm
/// rolls a quarter turn and the face looks to the front. Its top points along
/// the forearm to the elbow. `scale` is the held item's scale.
pub fn body_strap(up: f32, scale: f32) -> Transform {
    let roll = Quat::from_rotation_y(-std::f32::consts::FRAC_PI_2 * (1.0 - up.clamp(0.0, 1.0)));
    let face = roll * Vec3::Z;
    Transform::from_translation(face * BODY_OUT).with_rotation(roll * model_to_held()).with_scale(Vec3::splat(scale))
}

/// How far out from the first-person fist the shield sits (the fist holds
/// the grip at its middle), and its scale. It used to sit `VIEW_ALONG` up the
/// sleeve from the fist; `swing::shield_pose` moves the fist that far instead,
/// so the shield covers the same part of the view.
pub const VIEW_ALONG: f32 = 0.17;
pub const VIEW_OUT: f32 = 0.06;
pub const VIEW_SCALE: f32 = 1.15;

/// A shield on the first-person left forearm (`hands`: the left hand's own
/// frame, the sleeve running back +Z, -X the outside of the arm), `up` (0..1)
/// of the way to raised. `swing::shield_pose` stands the forearm upright, so
/// rolling a quarter turn round it takes the face from out to the side (-X)
/// to the front (-Y here). Its top points along the forearm to the elbow.
pub fn view_strap(up: f32) -> Transform {
    // Down: face -X, top along the sleeve (+Z).
    let down = Quat::from_mat3(&Mat3::from_cols(Vec3::NEG_Y, Vec3::Z, Vec3::NEG_X));
    let rot = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2 * up.clamp(0.0, 1.0)) * down;
    let face = rot * Vec3::Z;
    Transform::from_translation(face * VIEW_OUT).with_rotation(rot * model_to_held()).with_scale(Vec3::splat(VIEW_SCALE))
}

/// Left click behind a raised shield: bash the foe in front.
#[allow(clippy::too_many_arguments)]
pub(super) fn bash(
    time: Res<Time>,
    mouse: Res<ButtonInput<MouseButton>>,
    menus: Res<Menus>,
    items: Res<Items>,
    book: Res<FoeBook>,
    player: Res<Player>,
    cam: Single<&Transform, With<FlyCamera>>,
    mut guard: ResMut<Guard>,
    mut survival: ResMut<crate::survival::Survival>,
    mut foes: Query<(&Transform, &mut Foe)>,
    mut sound: MessageWriter<PlaySound>,
    mut bursts: MessageWriter<Burst>,
    mut impact: MessageWriter<super::feel::Impact>,
    mut cooldown: Local<f32>,
) {
    let dt = time.delta_secs();
    *cooldown -= dt;
    let before = guard.bash;
    if let Some(t) = guard.bash {
        let next = t + dt / BASH_TIME;
        guard.bash = (next < 1.0).then_some(next);
    }
    let Some(shield) = guard.shield.filter(|_| guard.up).and_then(|i| items.get(i).shield.map(|s| (i, s))) else {
        guard.bash = None;
        return;
    };
    if guard.bash.is_none()
        && *cooldown <= 0.0
        && mouse.just_pressed(MouseButton::Left)
        && !menus.open
    {
        stamina::spend(&mut survival.vitals.health, BASH_COST * items.get(shield.0).stamina);
        guard.bash = Some(0.0);
        *cooldown = COOLDOWN;
        sound.write(PlaySound::new("swing").speed(0.7));
        return;
    }
    let landed = matches!((before, guard.bash), (Some(a), b) if a < CONTACT && b.is_none_or(|b| b >= CONTACT));
    if !landed {
        return;
    }
    let ahead = cam.forward().as_vec3();
    let target = foes
        .iter_mut()
        .filter(|(tf, _)| {
            let to = tf.translation - player.pos;
            flat(to).length() <= REACH + super::HALF && to.y.abs() < 1.5 && ahead_of(ahead, to, ARC)
        })
        .min_by(|a, b| flat(a.0.translation - player.pos).length().total_cmp(&flat(b.0.translation - player.pos).length()));
    let Some((tf, mut foe)) = target else { return };
    let k = &book.kinds[foe.kind];
    let backstab = if foe.brain.aware { 1.0 } else { super::ai::BACKSTAB };
    foe.health -= shield.1.bash * backstab;
    foe.brain.kicked(&traits(k));
    let dir = flat(tf.translation - player.pos).normalize_or(flat(ahead).normalize_or(Vec3::NEG_Z));
    foe.vel = dir * SHOVE + Vec3::Y * 2.0;
    foe.on_ground = false;
    foe.flinch = 1.0;
    foe.hurt = 1.0;
    foe.kicked = super::kick::SLAM_WINDOW;
    let at = tf.translation + Vec3::Y * 1.2;
    sound.write(PlaySound::new("clash").speed(0.65).at(at));
    sound.write(PlaySound::new("hit").speed(0.75).at(at));
    bursts.write(Burst::new(at, BurstKind::Chips, 8));
    impact.write(super::feel::Impact { strength: 0.65 });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shield_is_furthest_out_when_it_lands() {
        assert_eq!(bash_reach(0.0), 0.0);
        assert_eq!(bash_reach(CONTACT), 1.0);
        assert!(bash_reach(0.5) == 1.0 && bash_reach(1.0) < 1e-6);
        // Out quicker than it comes back.
        assert!(bash_reach(CONTACT * 0.5) < 0.5);
    }

    /// The held frame's +Y is the shield's face, -Z its top.
    fn face_and_top(t: Transform) -> (Vec3, Vec3) {
        (t.rotation * Vec3::Y, t.rotation * Vec3::NEG_Z)
    }

    #[test]
    fn a_body_shield_faces_out_at_the_side_and_front_when_raised() {
        let (face, top) = face_and_top(body_strap(0.0, 1.0));
        assert!(face.abs_diff_eq(Vec3::NEG_X, 1e-5), "{face}");
        assert!(top.abs_diff_eq(Vec3::Y, 1e-5), "{top}");
        // Raised: the forearm's own +Z is the front once it's stood up.
        let (face, top) = face_and_top(body_strap(1.0, 1.0));
        assert!(face.abs_diff_eq(Vec3::Z, 1e-5), "{face}");
        assert!(top.abs_diff_eq(Vec3::Y, 1e-5), "{top}");
        // Always on the outside of the forearm, never through it.
        for up in [0.0, 0.5, 1.0] {
            let t = body_strap(up, 1.0);
            let (face, _) = face_and_top(t);
            assert!((t.translation.dot(face) - BODY_OUT).abs() < 1e-5);
            // Held at its middle: the fist is on the line through its centre.
            assert!(t.translation.y.abs() < 1e-5);
        }
    }

    #[test]
    fn a_view_shield_rolls_round_the_sleeve() {
        let (face, top) = face_and_top(view_strap(0.0));
        assert!(face.abs_diff_eq(Vec3::NEG_X, 1e-5), "{face}");
        assert!(top.abs_diff_eq(Vec3::Z, 1e-5), "{top}");
        let (face, top) = face_and_top(view_strap(1.0));
        assert!(face.abs_diff_eq(Vec3::NEG_Y, 1e-5), "{face}");
        assert!(top.abs_diff_eq(Vec3::Z, 1e-5), "{top}");
    }
}

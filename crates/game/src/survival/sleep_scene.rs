//! The sleep cinematic: you lie down on the bed, the night passes as a slow
//! timelapse filmed from open sky round your camp, and you get up in the morning.
//!
//! Timeline (real seconds): `LIE` on your body lying down, then one `SHOT` per
//! camera shot while the clock runs from bedtime to morning, then `WAKE` as you
//! get up and the camera comes back to your eyes. Each shot is from a spot with
//! clear air `CLEAR` blocks round it (picked once, from loaded chunks, `pick_shots`),
//! drifting slowly round what it looks at. The HUD and arms are put away and the
//! talk's black bars come in for it (`Talk.scene`).

use bevy::prelude::*;
use voxel::BlockPos;

use super::camp::{Camp, Sleep, SLEPT};
use super::Survival;
use crate::notice::Notice;
use super::health::Layer;
use crate::camera::{FlyCamera, Menus};
use crate::clock::WorldClock;
use crate::npc::talk::{SceneView, Talk};
use crate::player::Player;

/// Seconds on your body lying down.
pub const LIE: f32 = 3.5;
/// Seconds per timelapse shot.
pub const SHOT: f32 = 7.0;
/// Seconds getting up.
pub const WAKE: f32 = 4.0;
/// Fades to and from black between shots.
const FADE: f32 = 0.8;
/// Most timelapse shots.
const SHOTS: usize = 4;
/// Clear air needed round a shot's camera: a cube this many blocks across.
pub const CLEAR: i32 = 50;
/// How far out the other places filmed are from the bed.
const AROUND: f32 = 60.0;
/// How far each shot drifts round what it looks at, degrees.
const DRIFT: f32 = 14.0;

pub struct SleepScenePlugin;

impl Plugin for SleepScenePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(crate::menu::GameUpdate, run.after(crate::player::PlayerSet).after(crate::cutscene::CutsceneSet));
    }
}

/// One timelapse shot: the camera drifts from `from` to `to`, looking at `look`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shot {
    pub from: Vec3,
    pub to: Vec3,
    pub look: Vec3,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Phase {
    Lie(f32),
    Night(usize, f32),
    Wake(f32),
    Done,
}

fn phase(t: f32, shots: usize) -> Phase {
    let night = shots as f32 * SHOT;
    if t < LIE {
        Phase::Lie(t)
    } else if t < LIE + night {
        let n = t - LIE;
        let i = ((n / SHOT) as usize).min(shots.saturating_sub(1));
        Phase::Night(i, n - i as f32 * SHOT)
    } else if t < LIE + night + WAKE {
        Phase::Wake(t - LIE - night)
    } else {
        Phase::Done
    }
}

/// How long the whole cinematic lasts.
pub fn total(shots: usize) -> f32 {
    LIE + shots as f32 * SHOT + WAKE
}

/// How dark the screen is, 0..1: out at the end of lying down, through black between shots, in on waking.
pub fn darkness(t: f32, shots: usize) -> f32 {
    match phase(t, shots) {
        Phase::Lie(t) => ((t - (LIE - FADE)) / FADE).clamp(0.0, 1.0),
        Phase::Night(_, t) => (1.0 - t / FADE).max((t - (SHOT - FADE)) / FADE).clamp(0.0, 1.0),
        Phase::Wake(t) => (1.0 - t / FADE).clamp(0.0, 1.0),
        Phase::Done => 0.0,
    }
}

/// Is your body lying down at `t`: it lies down just after the start and gets up a second into waking.
pub fn lying(t: f32, shots: usize) -> bool {
    match phase(t, shots) {
        Phase::Lie(t) => t > 0.4,
        Phase::Night(..) => true,
        Phase::Wake(t) => t < 1.2,
        Phase::Done => false,
    }
}

/// Where the timelapse films from (pure): first your camp, then up to three
/// places about `AROUND` blocks out, each from a spot with a `CLEAR`-block cube
/// of air round the camera (`filled`: is a block not air; `None` = not loaded).
/// With no such spot, one low shot circling the bed.
pub fn pick_shots(camp: Vec3, filled: impl Fn(BlockPos) -> Option<bool>) -> Vec<Shot> {
    let at = |p: Vec3| BlockPos::new(p.x.floor() as i32, p.y.floor() as i32, p.z.floor() as i32);
    // The top of the ground in a column, near the camp's height.
    let ground = |x: f32, z: f32| -> Option<f32> {
        let base = camp.y.floor() as i32;
        let mut above = None;
        for y in (base - 60..=base + 60).rev() {
            let f = filled(BlockPos::new(x.floor() as i32, y, z.floor() as i32))?;
            if f && above == Some(false) {
                return Some(y as f32 + 1.0);
            }
            above = Some(f);
        }
        None
    };
    let half = CLEAR / 2;
    let clear = |c: Vec3| {
        if c.y + half as f32 >= worldgen::WORLD_CEILING as f32 {
            return false;
        }
        let c = at(c);
        (-half..=half).step_by(5).all(|dx| {
            (-half..=half).step_by(5).all(|dy| (-half..=half).step_by(5).all(|dz| filled(BlockPos::new(c.x + dx, c.y + dy, c.z + dz)) == Some(false)))
        })
    };
    let flat = |deg: f32| {
        let r = deg.to_radians();
        Vec3::new(r.sin(), 0.0, r.cos())
    };
    // A spot looking down on `target`, starting from the side `towards` faces.
    let film = |target: Vec3, towards: f32| -> Option<Shot> {
        for h in [30.0f32, 40.0, 55.0] {
            for k in 0..8 {
                let dir = flat(towards + k as f32 * 45.0);
                let from = target + dir * h * 1.2 + Vec3::Y * h;
                if clear(from) {
                    let to = target + Quat::from_rotation_y(DRIFT.to_radians()) * (from - target);
                    return Some(Shot { from, to, look: target + Vec3::Y });
                }
            }
        }
        None
    };
    let mut shots: Vec<Shot> = film(camp, 0.0).into_iter().collect();
    for deg in [45.0f32, 135.0, 225.0, 315.0] {
        if shots.len() >= SHOTS {
            break;
        }
        let p = camp + flat(deg) * AROUND;
        let Some(y) = ground(p.x, p.z) else { continue };
        // Film it from the camp's side.
        if let Some(s) = film(Vec3::new(p.x, y, p.z), deg + 180.0) {
            shots.push(s);
        }
    }
    if shots.is_empty() {
        let from = camp + Vec3::new(4.0, 3.0, 4.0);
        let to = camp + Quat::from_rotation_y(40f32.to_radians()) * (from - camp);
        shots.push(Shot { from, to, look: camp });
    }
    shots
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Yaw and pitch looking along `d` (the camera's own convention).
fn angles(d: Vec3) -> (f32, f32) {
    (crate::npc::yaw_of(d), d.y.atan2(Vec2::new(d.x, d.z).length()).clamp(-1.5, 1.5))
}

/// Plays the cinematic: the camera, the clock, the bars, and the night's rest once it's dark.
#[allow(clippy::too_many_arguments)]
fn run(
    real: Res<Time<Real>>,
    camp: Res<Camp>,
    mut sleep: ResMut<Sleep>,
    (mut clock, mut s, mut player, mut story): (ResMut<WorldClock>, ResMut<Survival>, ResMut<Player>, ResMut<crate::cutscene::Story>),
    (mut menus, mut talk): (ResMut<Menus>, ResMut<Talk>),
    cam: Single<(&mut Transform, &mut FlyCamera)>,
    mut toast: MessageWriter<Notice>,
) {
    let Some(t) = sleep.t else { return };
    let t = t + real.delta_secs().min(0.05);
    sleep.t = Some(t);
    let n = sleep.shots.len();
    let (feet, yaw) = sleep.spot;
    // Still, on the bed.
    menus.still = true;
    player.pos = feet;
    player.vel = Vec3::ZERO;

    let (mut tf, mut fly) = cam.into_inner();
    let eyes = feet + Vec3::Y * player.eye;
    // The shot of you on the bed: from the side, a little above, looking at your middle.
    let head = Quat::from_rotation_y(yaw) * Vec3::Z;
    let side = head.cross(Vec3::Y).normalize_or_zero();
    let middle = feet + head * 0.9 + Vec3::Y * 0.3;
    let bedside = |k: f32| middle + side * (3.2 - 0.5 * k) + Vec3::Y * (1.8 - 0.3 * k) - head * 0.6;

    let (pos, look_rot) = match phase(t, n) {
        Phase::Lie(t) => {
            // From your eyes round to the bedside, then a slow push in.
            let shot = bedside(smooth(t / LIE));
            let (sy, sp) = angles(middle - shot);
            let k = smooth(t / 0.9);
            let from = Quat::from_euler(EulerRot::YXZ, fly.yaw, fly.pitch, 0.0);
            (eyes.lerp(shot, k), from.slerp(Quat::from_euler(EulerRot::YXZ, sy, sp, 0.0), k))
        }
        Phase::Night(i, st) => {
            let shot = sleep.shots[i];
            let p = shot.from.lerp(shot.to, st / SHOT);
            let (sy, sp) = angles(shot.look - p);
            // The clock runs from bedtime to morning across the shots.
            let k = ((t - LIE) / (n as f32 * SHOT)).clamp(0.0, 1.0);
            let hours = sleep.hours.0 + (sleep.hours.1 - sleep.hours.0) * k;
            clock.day = (hours / 24.0).floor() as u32;
            clock.time = (hours / 24.0).fract();
            (p, Quat::from_euler(EulerRot::YXZ, sy, sp, 0.0))
        }
        Phase::Wake(wt) => {
            // Get up, then the camera comes back to your eyes.
            let shot = bedside(1.0);
            let (sy, sp) = angles(middle - shot);
            let k = smooth((wt - 2.0) / (WAKE - 2.0));
            let at = Quat::from_euler(EulerRot::YXZ, sy, sp, 0.0);
            (shot.lerp(eyes, k), at.slerp(Quat::from_euler(EulerRot::YXZ, yaw, 0.0, 0.0), k))
        }
        Phase::Done => (eyes, Quat::from_euler(EulerRot::YXZ, yaw, 0.0, 0.0)),
    };

    // The night's rest, once the night is over.
    if matches!(phase(t, n), Phase::Wake(_) | Phase::Done) && !sleep.slept {
        sleep.slept = true;
        rest(&mut sleep, &camp, &mut clock, &mut s, &mut story, &mut toast);
    }

    tf.translation = pos;
    tf.rotation = look_rot;
    let (y, p, _) = look_rot.to_euler(EulerRot::YXZ);
    fly.yaw = y;
    fly.pitch = p;
    sleep.cam_away = pos.distance(eyes) > 0.6;

    if matches!(phase(t, n), Phase::Done) {
        fly.yaw = yaw;
        fly.pitch = 0.0;
        menus.still = false;
        talk.scene = None;
        *sleep = Sleep::default();
        return;
    }
    // The black bars, in at the start and out at the end.
    let bars = smooth((t / 0.6).min((total(n) - t) / 0.6));
    talk.scene = Some(SceneView { bars, ..default() });
}

/// What a night's sleep does: the morning comes, you're rested, the bed's extras.
fn rest(sleep: &mut Sleep, camp: &Camp, clock: &mut WorldClock, s: &mut Survival, story: &mut crate::cutscene::Story, toast: &mut MessageWriter<Notice>) {
    let morning = sleep.hours.1;
    clock.day = (morning / 24.0).floor() as u32;
    clock.time = (morning / 24.0).fract();
    let hours = (sleep.hours.1 - sleep.hours.0).max(0.0);
    s.vitals.sleep();
    // Story flag: you have slept once (the guide's first night).
    story.flags.insert(SLEPT.to_string());
    // The home bed's extras stay at home; a tent wakes you warm.
    let tent = sleep.away && camp.away.is_some_and(|a| a.tent);
    let (mend, fed, warm) = if sleep.away { (0.0, 0.0, tent.then_some(super::camp::TENT_WARMTH)) } else { camp.bed.rest() };
    s.vitals.health.heal(Layer::Injuries, mend);
    s.vitals.health.heal(Layer::Blood, mend);
    s.vitals.satiety = (s.vitals.satiety + fed).min(100.0);
    if let Some(w) = warm {
        s.vitals.feels = s.vitals.feels.max(w);
    }
    let note = if s.vitals.health.mortal().is_some() { " Your wounds still need treating." } else { "" };
    let bed = match (camp.bed.frame, camp.bed.double) {
        _ if tent => " The tent kept the weather off.",
        _ if sleep.away => "",
        (_, true) => " Warm under the furs of the double bed.",
        (true, false) => " The bedframe kept you off the wet ground.",
        _ => "",
    };
    toast.write(Notice::info(format!("Slept {hours:.0} hours.{bed}{note}")));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_timeline_fades_between_shots() {
        let n = 3;
        assert_eq!(darkness(0.0, n), 0.0, "clear while lying down");
        assert_eq!(darkness(LIE - 0.01, n), 1.0f32.min(darkness(LIE - 0.01, n)));
        assert!(darkness(LIE + 0.01, n) > 0.95, "a shot starts from black");
        assert!(darkness(LIE + SHOT / 2.0, n) < 0.01, "clear mid shot");
        assert!(darkness(total(n) - 0.5, n) < 0.01, "clear on waking");
        assert!(!lying(0.1, n) && lying(1.0, n) && lying(LIE + SHOT, n));
        assert!(!lying(total(n) - 0.5, n), "up by the end");
        assert_eq!(phase(total(n) + 0.1, n), Phase::Done);
    }

    #[test]
    fn shots_have_clear_air_round_them() {
        // Flat ground: solid up to y 9, a hill (solid to y 40) east of x 100.
        let filled = |p: BlockPos| Some(p.y < 10 || (p.x > 100 && p.y < 40));
        let camp = Vec3::new(0.5, 10.0, 0.5);
        let shots = pick_shots(camp, filled);
        assert!(!shots.is_empty() && shots.len() <= SHOTS);
        assert_eq!(shots[0].look, camp + Vec3::Y, "the camp first");
        for s in &shots {
            for p in [s.from, s.to] {
                assert!(p.y - 25.0 >= 10.0, "air under the camera: {p}");
                assert!(p.x + 25.0 <= 101.0 || p.y - 25.0 >= 40.0, "clear of the hill: {p}");
            }
        }
        // Nothing loaded: one low shot by the bed.
        let none = pick_shots(camp, |_| None);
        assert_eq!(none.len(), 1);
        assert_eq!(none[0].look, camp);
    }
}

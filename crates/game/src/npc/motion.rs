//! Pure motion rules for NPC bodies: springs that ease every joint towards
//! where it should be (so nothing starts or stops dead), the walk cycle, the
//! idle stance and talking gestures, and the gaze (head and pupils).
//! No Bevy here; `body` turns a `Pose` into joint transforms.

use std::f32::consts::{PI, TAU};

use super::dialogue::Anim;
use crate::creatures::brain::Rng;

/// A critically damped spring: `x` follows a moving target on a smooth curve,
/// with no overshoot, about `time` seconds behind.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spring {
    pub x: f32,
    pub v: f32,
}

impl Spring {
    pub fn new(x: f32) -> Self {
        Self { x, v: 0.0 }
    }

    pub fn step(&mut self, target: f32, time: f32, dt: f32) -> f32 {
        let omega = 2.0 / time.max(1e-4);
        let k = omega * dt;
        let decay = 1.0 / (1.0 + k + 0.48 * k * k + 0.235 * k * k * k);
        let change = self.x - target;
        let temp = (self.v + omega * change) * dt;
        self.v = (self.v - omega * temp) * decay;
        self.x = target + (change + temp) * decay;
        self.x
    }

    /// Like `step`, for an angle: goes the short way round.
    pub fn step_angle(&mut self, target: f32, time: f32, dt: f32) -> f32 {
        let near = self.x + wrap(target - self.x);
        self.step(near, time, dt);
        self.x = wrap(self.x);
        self.x
    }
}

/// An angle in -π..π.
pub fn wrap(a: f32) -> f32 {
    (a + PI).rem_euclid(TAU) - PI
}

/// Every joint of a body, in radians (and blocks for `bob` and `shift`). Left is index 0.
///
/// Signs: `hip`/`shoulder` > 0 swings the limb forward, `knee` > 0 bends it
/// back, `elbow` > 0 bends the forearm up, `arm_out` > 0 lifts the arm away
/// from the side, `lean` > 0 bends the chest forward, `twist` > 0 turns the
/// shoulders left, `roll` > 0 drops the left hip, `nod` > 0 tips the head
/// up, `shake` > 0 turns it left.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pose {
    pub bob: f32,
    /// Hips moved sideways (blocks, > 0 to the left): the weight shifting
    /// over the planted foot.
    pub shift: f32,
    pub roll: f32,
    pub lean: f32,
    pub twist: f32,
    pub hip: [f32; 2],
    pub knee: [f32; 2],
    pub shoulder: [f32; 2],
    pub arm_out: [f32; 2],
    pub elbow: [f32; 2],
    pub nod: f32,
    pub shake: f32,
}

impl Pose {
    pub const JOINTS: usize = 17;

    pub fn to_array(self) -> [f32; Self::JOINTS] {
        [
            self.bob,
            self.shift,
            self.roll,
            self.lean,
            self.twist,
            self.hip[0],
            self.hip[1],
            self.knee[0],
            self.knee[1],
            self.shoulder[0],
            self.shoulder[1],
            self.arm_out[0],
            self.arm_out[1],
            self.elbow[0],
            self.elbow[1],
            self.nod,
            self.shake,
        ]
    }

    pub fn from_array(a: [f32; Self::JOINTS]) -> Self {
        Self {
            bob: a[0],
            shift: a[1],
            roll: a[2],
            lean: a[3],
            twist: a[4],
            hip: [a[5], a[6]],
            knee: [a[7], a[8]],
            shoulder: [a[9], a[10]],
            arm_out: [a[11], a[12]],
            elbow: [a[13], a[14]],
            nod: a[15],
            shake: a[16],
        }
    }

    pub fn lerp(self, other: Pose, t: f32) -> Pose {
        let (a, b) = (self.to_array(), other.to_array());
        Pose::from_array(std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t))
    }

    pub fn add(self, other: Pose) -> Pose {
        let (a, b) = (self.to_array(), other.to_array());
        Pose::from_array(std::array::from_fn(|i| a[i] + b[i]))
    }

    pub fn scale(self, k: f32) -> Pose {
        Pose::from_array(self.to_array().map(|x| x * k))
    }
}

/// A body animation (`dialogue::Anim`) `t` seconds in, added on top of the
/// stance. `leg` is the body's hip height (blocks), so sitting puts any body
/// on the ground. One-offs ease in and out within `Anim::length`; held ones
/// ease in and stay (`body` fades them out when they stop).
pub fn act(anim: Anim, t: f32, leg: f32) -> Pose {
    let len = anim.length();
    // 0 -> 1 over the first `rise` seconds, back to 0 over the last `rise`.
    let env = |rise: f32| {
        let up = smooth(t / rise);
        if anim.held() { up } else { up * smooth((len - t) / rise) }
    };
    match anim {
        Anim::Wave => {
            // Hand up beside the head, swinging side to side.
            let e = env(0.4);
            let sweep = (t * 2.6 * TAU).sin() * smooth((t - 0.2) / 0.2);
            Pose {
                twist: -0.08,
                shoulder: [0.0, 0.25],
                arm_out: [0.0, 2.35 + 0.34 * sweep],
                elbow: [0.0, 0.35],
                nod: 0.05,
                ..Pose::default()
            }
            .scale(e)
        }
        Anim::Nod => Pose { nod: -0.24 * (t * 1.8 * TAU).sin().abs(), ..Pose::default() }.scale(env(0.15)),
        Anim::HeadShake => Pose { shake: 0.34 * (t * 2.0 * TAU).sin(), nod: -0.05, ..Pose::default() }.scale(env(0.15)),
        Anim::Shrug => {
            let e = env(0.3);
            Pose { arm_out: [0.35, 0.35], shoulder: [0.35, 0.35], elbow: [1.2, 1.2], nod: 0.08, roll: 0.04, ..Pose::default() }.scale(e)
        }
        Anim::Bow => Pose { lean: 0.65, nod: -0.35, shoulder: [-0.12, -0.12], knee: [0.08, 0.08], ..Pose::default() }.scale(env(0.45)),
        Anim::Point => Pose { twist: -0.15, shoulder: [0.0, 1.45], arm_out: [0.0, 0.08], elbow: [0.0, -0.1], ..Pose::default() }.scale(env(0.3)),
        Anim::Cheer => {
            let e = env(0.4);
            let bounce = (t * 2.2 * TAU).sin();
            Pose {
                arm_out: [2.5 + 0.15 * bounce, 2.5 + 0.15 * bounce],
                elbow: [0.25, 0.25],
                nod: 0.15,
                bob: 0.03 * bounce.max(0.0),
                ..Pose::default()
            }
            .scale(e)
        }
        Anim::Give => {
            // Reach out, hold it there to be taken, then the arm comes back.
            Pose {
                lean: 0.12,
                twist: -0.06,
                shoulder: [0.1, 1.35],
                arm_out: [0.0, -0.08],
                elbow: [0.1, 0.2],
                nod: -0.12,
                ..Pose::default()
            }
            .scale(env(0.4))
        }
        Anim::Sit => {
            // Thighs a little above level, shins down to the feet, hips
            // dropped until the seat is on the ground; hands on the knees.
            Pose {
                bob: -0.71 * leg,
                lean: -0.04,
                hip: [1.9, 1.9],
                knee: [1.4, 1.4],
                shoulder: [0.55, 0.55],
                arm_out: [-0.02, -0.02],
                elbow: [0.3, 0.3],
                ..Pose::default()
            }
            .scale(env(0.6))
        }
        Anim::Think => Pose {
            // Right hand to the chin, the left arm across under it.
            shoulder: [0.35, 0.55],
            arm_out: [-0.22, -0.3],
            elbow: [1.35, 2.25],
            nod: -0.12,
            ..Pose::default()
        }
        .scale(env(0.4)),
        Anim::Stand => Pose::default(),
    }
}

/// 0 below 0, 1 above 1, smooth in between.
fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Standing, after motion-capture idles: the weight rests on one leg for
/// several seconds (that knee locked, the other soft, the hip dropping on
/// the relaxed side, the shoulders tilting against it), then moves over to
/// the other; the body sways a little over the ankles, the chest rises with
/// each slow breath, the arms hang a little away from the body with soft
/// elbows and drift with the breath. `t` is seconds (give each body its own
/// offset so a crowd doesn't move in step).
pub fn idle(t: f32) -> Pose {
    let breath = (t * 1.6).sin();
    // Two slow waves pushed hard towards ±1: it holds on one foot, then
    // changes over in about a second, at uneven times.
    let hold = (2.6 * ((t * 0.29).sin() + 0.45 * (t * 0.71 + 1.3).sin())).tanh();
    let left = hold.max(0.0);
    let right = (-hold).max(0.0);
    let sway = (t * 0.55 + 0.4).sin();
    Pose {
        bob: 0.005 * breath - 0.008 * hold.abs(),
        shift: -0.03 * hold,
        roll: 0.055 * hold,
        lean: 0.02 + 0.008 * breath + 0.012 * sway,
        twist: 0.035 * (t * 0.23).sin() + 0.02 * hold,
        // The relaxed leg rests a little forward, the knee bent.
        hip: [0.05 * left - 0.02 * right, 0.05 * right - 0.02 * left],
        knee: [0.03 + 0.14 * left, 0.03 + 0.14 * right],
        shoulder: [0.025 * (t * 1.6 - 0.5).sin() + 0.02 * sway, 0.025 * (t * 1.6 + 0.3).sin() + 0.02 * sway],
        arm_out: [0.07 + 0.012 * breath + 0.02 * right, 0.07 + 0.012 * breath + 0.02 * left],
        elbow: [0.14 + 0.03 * left, 0.16 + 0.03 * right],
        ..Pose::default()
    }
}

/// A fighting stance blended `k` (0..1) over `stance`: the leading leg
/// forward, the other back, both knees bent so the hips sink and both feet
/// stay on the ground, weight even (no resting on one leg), leaning in.
/// `hip_y` scales the drop to the body (a person's hips are 0.76 up).
pub fn brace(stance: Pose, lead: usize, hip_y: f32, k: f32) -> Pose {
    let back = 1 - lead.min(1);
    let mut b = stance;
    b.bob = -0.065 * hip_y / 0.76;
    b.shift = 0.0;
    b.roll = 0.0;
    b.lean = stance.lean + 0.1;
    b.hip[lead] = 0.42;
    b.knee[lead] = 0.8;
    b.hip[back] = -0.12;
    b.knee[back] = 0.5;
    stance.lerp(b, k.clamp(0.0, 1.0))
}

/// How quickly each joint follows the stance (seconds; `Pose` order), so
/// the body moves with overlap like motion capture: hips and legs first, the
/// chest after them, upper arms behind the chest and forearms last, trailing
/// and settling after the rest (follow-through), the head kept quick.
pub const EASE: [f32; Pose::JOINTS] = [
    0.07, // bob
    0.11, // shift
    0.09, // roll
    0.09, // lean
    0.1,  // twist
    0.07, 0.07, // hip
    0.07, 0.07, // knee
    0.1, 0.1, // shoulder
    0.09, 0.09, // arm_out
    0.15, 0.15, // elbow
    0.07, // nod
    0.07, // shake
];

/// Small steps while turning on the spot (instead of the feet sliding round),
/// from the body's turn rate (radians a second): how big the steps are, as a
/// walking `pace`, and how fast the stride cycle runs (radians a second).
pub fn turn_steps(turn_rate: f32) -> (f32, f32) {
    let r = turn_rate.abs();
    let pace = (smooth((r - 0.4) / 2.0) * 0.45).min(0.45);
    (pace, r * 2.2)
}

/// How much of a run `pace` is: 0 up to walking pace (1), easing to a full
/// run by 1.5 (the player's sprint is about 1.55).
fn run_of(pace: f32) -> f32 {
    smooth((pace - 1.0) / 0.5)
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// A smooth hump between `from` and `to` (cycle fractions), 1 at its middle
/// and 0 with no slope at both ends.
fn hump(q: f32, from: f32, to: f32) -> f32 {
    if q <= from || q >= to {
        return 0.0;
    }
    let s = (PI * (q - from) / (to - from)).sin();
    s * s
}

/// How far the thigh reaches forward and back from the hip (radians): more
/// forward than back, as in a real gait, and further running.
fn reach_of(pace: f32) -> (f32, f32) {
    let run = run_of(pace);
    (mix(0.52, 0.78, run), mix(0.36, 0.48, run))
}

/// Ground covered by one full stride (two steps) at `pace`, blocks. Long,
/// unhurried strides: about two strides a second at walking speed; running
/// lengthens the stride more than it quickens the step.
pub fn stride(pace: f32) -> f32 {
    1.95 + 0.7 * run_of(pace)
}

/// One leg's thigh and knee at cycle fraction `q` (0 = heel strike with the
/// thigh furthest forward). `duty` is the share of the cycle the foot is on
/// the ground: the thigh sweeps back slowly while planted and whips forward
/// in the swing, so the timing is uneven like a real stride.
fn leg(q: f32, duty: f32, fwd: f32, back: f32, run: f32) -> (f32, f32) {
    // Warp the cycle so the stance takes `duty` of it and the swing the rest,
    // then a cosine, which has no slope at either end: no kinks at contact or
    // toe-off.
    let w = if q < duty { 0.5 * q / duty } else { 0.5 + 0.5 * (q - duty) / (1.0 - duty) };
    let mid = (fwd - back) * 0.5;
    let amp = (fwd + back) * 0.5;
    let hip = mid + amp * (TAU * w).cos();
    // Knee: a small give just after the heel strikes (taking the weight; deep
    // when running), then a big fold as the foot lifts and passes under the
    // body, straightening again to reach for the next step.
    let load = mix(0.22, 0.55, run) * hump(q, 0.0, mix(duty * 0.6, duty, run));
    let fold = mix(1.0, 1.9, run) * hump(q, duty - mix(0.12, 0.08, run), mix(1.0, 0.97, run));
    (hip, 0.05 + 0.08 * run + load + fold)
}

/// One stride of walking (`phase` in radians, a full turn = two steps) at
/// `pace` 0 (standing) .. 1 (walking) .. 1.5+ (running), after motion-capture
/// walk and run cycles (Mixamo-style):
///
/// - Legs: the foot is down 60% of a walk and under 40% of a run; the thigh
///   reaches further forward than back; the knee gives on landing and folds
///   high in the swing (heel up near the seat when running).
/// - Arms swing against the legs from the shoulder, the elbow bending more as
///   the arm comes forward; running, the elbows hold near a right angle and
///   pump.
/// - The chest counter-turns against the hips, the hips sway over the planted
///   foot, and a run leans forward and bounces (low at mid-stance, high in
///   the air). Walking stays level (no bob: Ethan found it too much).
pub fn walk(phase: f32, pace: f32) -> Pose {
    let a = pace.clamp(0.0, 2.0);
    let run = run_of(a);
    let (fwd, back) = reach_of(a);
    let duty = mix(0.6, 0.38, run);
    // Left heel strikes at phase π/2, the right half a cycle later.
    let q = |p: f32| ((p - PI / 2.0) / TAU).rem_euclid(1.0);
    let (lh, lk) = leg(q(phase), duty, fwd, back, run);
    let (rh, rk) = leg(q(phase + PI), duty, fwd, back, run);
    // The upper body trails the legs a little.
    let (ls, _) = (phase - 0.2).sin_cos();
    // Arms: each swings against its own side's leg.
    let arm = mix(0.32, 0.7, run);
    let arm_fwd = mix(0.05, 0.12, run);
    let sh = [arm_fwd - arm * ls, arm_fwd + arm * ls];
    // Elbows: soft when walking, more bent on the way forward; a pumping
    // right angle when running.
    let elbow = |s: f32| mix(0.2 + 0.3 * (s / arm).max(0.0), 1.45 + 0.25 * (s / arm), run);
    // Running bounces twice a stride: lowest at each foot's mid-stance.
    let mid_stance = PI / 2.0 + PI * duty;
    let bounce = -0.025 - 0.025 * (2.0 * (phase - mid_stance)).cos();
    Pose {
        bob: run * bounce,
        shift: -a * mix(0.025, 0.012, run) * ls,
        roll: a * mix(0.035, 0.025, run) * ls,
        lean: a.min(1.0) * 0.035 + run * 0.17,
        twist: -a * mix(0.11, 0.17, run) * ls,
        hip: [a * lh, a * rh],
        knee: [a * lk, a * rk],
        shoulder: [a * sh[0], a * sh[1]],
        arm_out: [a.min(1.0) * 0.06 + a * 0.02, a.min(1.0) * 0.06 + a * 0.02],
        elbow: [a * elbow(sh[0] - arm_fwd), a * elbow(sh[1] - arm_fwd)],
        ..Pose::default()
    }
}

/// Where the body faces while moving, Minecraft-style: it turns toward the
/// way you are going, but never more than `BODY_REACH` from where the head
/// looks; walking backwards it keeps facing forwards (the legs walk back).
/// `look` is the head's yaw, `going` the yaw of the movement.
pub fn moving_facing(look: f32, going: f32) -> f32 {
    let mut off = wrap(going - look);
    if off.abs() > BACKWARDS {
        off = wrap(off + PI);
    }
    look + off.clamp(-BODY_REACH, BODY_REACH)
}

/// The body turns at most this far from the head (Minecraft uses 75°).
pub const BODY_REACH: f32 = 75.0 * PI / 180.0;
/// Moving more than this far off the look direction counts as backwards.
const BACKWARDS: f32 = 95.0 * PI / 180.0;

/// Hands that move while talking, added on top of the stance. `energy` 0..1
/// is how much the speaker is putting into it; `t` is seconds.
pub fn gesture(t: f32, energy: f32) -> Pose {
    let e = energy.clamp(0.0, 1.0);
    // Like recorded talking: the leading (right) hand beats on uneven
    // rhythms, the other joins in only now and then and otherwise hangs; the
    // chest leans into the beats. Several waves so it never quite repeats.
    let beat = |a: f32, b: f32, c: f32| (t * a).sin() * 0.6 + (t * b + 0.7).sin() * 0.3 + (t * c + 2.1).sin() * 0.1;
    let r = beat(2.3, 3.7, 5.9);
    let l = beat(1.7, 2.9, 4.3);
    // The left hand joins for a few seconds at a time.
    let joins = smooth((t * 0.31 + 0.8).sin() * 1.5 + 0.3);
    Pose {
        lean: e * (0.025 * r + 0.015 * (t * 0.7).sin()),
        twist: e * (0.05 * r - 0.03 * l * joins),
        shoulder: [e * joins * (0.28 + 0.12 * l), e * (0.42 + 0.2 * r)],
        arm_out: [e * (0.04 + 0.08 * joins), e * (0.12 + 0.06 * (t * 1.3 + 1.1).sin())],
        elbow: [e * joins * (0.7 + 0.25 * l), e * (0.95 + 0.35 * r)],
        nod: e * 0.03 * r,
        ..Pose::default()
    }
}

/// How far the head turns before the pupils and shoulders take the rest.
pub const HEAD_YAW: f32 = 1.05;
pub const HEAD_PITCH: f32 = 0.55;
/// Pupil travel: an angle this far off-centre puts the pupil at the eye's edge.
pub const PUPIL_REACH: f32 = 0.45;

/// Where a body looks: the head turns on a slow spring, the pupils dart
/// ahead on a quick one, the eyes blink. With nothing to look at it glances
/// about by itself.
#[derive(Clone, Debug)]
pub struct Gaze {
    /// Head yaw / pitch relative to the body.
    pub head: [Spring; 2],
    /// Pupil offset, -1..1 across the eye.
    pub pupils: [Spring; 2],
    /// 0 = open, 1 = shut.
    pub blink: f32,
    /// Where it wants to look (yaw, pitch) when idle.
    wander: [f32; 2],
    /// Pupils' own small darts around the target.
    dart: [f32; 2],
    next_wander: f32,
    next_dart: f32,
    next_blink: f32,
    blink_t: f32,
    double: bool,
    rng: Rng,
}

pub struct Look {
    pub head_yaw: f32,
    pub head_pitch: f32,
    /// How much the shoulders join in (radians of twist).
    pub twist: f32,
    pub pupil: [f32; 2],
    pub blink: f32,
}

impl Gaze {
    pub fn new(seed: u64) -> Self {
        Self {
            head: [Spring::default(); 2],
            pupils: [Spring::default(); 2],
            blink: 0.0,
            wander: [0.0; 2],
            dart: [0.0; 2],
            next_wander: 1.0,
            next_dart: 0.5,
            next_blink: 2.0,
            blink_t: -1.0,
            double: false,
            rng: Rng(seed | 1),
        }
    }

    /// `focus` = (yaw, pitch) of what it is looking at, relative to the body.
    pub fn step(&mut self, dt: f32, focus: Option<[f32; 2]>) -> Look {
        // Idle glances: somewhere new every couple of seconds, mostly ahead.
        self.next_wander -= dt;
        if self.next_wander <= 0.0 {
            self.next_wander = self.rng.range(1.2, 4.0);
            let ahead = self.rng.unit() < 0.4;
            self.wander = if ahead {
                [0.0, self.rng.range(-0.08, 0.05)]
            } else {
                [self.rng.range(-0.9, 0.9), self.rng.range(-0.3, 0.2)]
            };
        }
        // Small darts of the eyes, even when fixed on something.
        self.next_dart -= dt;
        if self.next_dart <= 0.0 {
            self.next_dart = self.rng.range(0.35, 1.6);
            self.dart = [self.rng.range(-0.12, 0.12), self.rng.range(-0.08, 0.08)];
        }
        let want = focus.unwrap_or(self.wander);
        let yaw = want[0].clamp(-HEAD_YAW * 1.6, HEAD_YAW * 1.6);
        let pitch = want[1].clamp(-1.0, 1.0);
        // The head is slower than the eyes; when idle it's lazier still.
        let lazy = if focus.is_some() { 0.32 } else { 0.55 };
        let head_yaw = self.head[0].step(yaw.clamp(-HEAD_YAW, HEAD_YAW), lazy, dt);
        let head_pitch = self.head[1].step(pitch.clamp(-HEAD_PITCH, HEAD_PITCH), lazy, dt);
        // Pupils cover what the head hasn't turned yet: they lead.
        let px = ((yaw - head_yaw) / PUPIL_REACH + self.dart[0]).clamp(-1.0, 1.0);
        let py = ((pitch - head_pitch) / PUPIL_REACH + self.dart[1]).clamp(-1.0, 1.0);
        let pupil = [self.pupils[0].step(px, 0.05, dt), self.pupils[1].step(py, 0.05, dt)];
        let twist = (head_yaw.abs() - 0.6).max(0.0) * head_yaw.signum() * 0.5;
        Look { head_yaw, head_pitch, twist, pupil, blink: self.step_blink(dt) }
    }

    fn step_blink(&mut self, dt: f32) -> f32 {
        const BLINK: f32 = 0.16;
        if self.blink_t < 0.0 {
            self.next_blink -= dt;
            if self.next_blink <= 0.0 {
                self.blink_t = 0.0;
            }
        } else {
            self.blink_t += dt;
            if self.blink_t >= BLINK {
                self.blink_t = -1.0;
                // Now and then a second blink straight after.
                self.double = !self.double && self.rng.unit() < 0.2;
                self.next_blink = if self.double { 0.08 } else { self.rng.range(1.8, 5.5) };
            }
        }
        // Lids close fast and open a little slower.
        self.blink = if self.blink_t < 0.0 {
            0.0
        } else {
            let u = self.blink_t / BLINK;
            if u < 0.4 { (u / 0.4).powf(0.7) } else { 1.0 - ((u - 0.4) / 0.6).powf(1.4) }
        };
        self.blink
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Hip to sole, blocks (the body's leg length).
    const LEG: f32 = 0.76;

    #[test]
    fn brace_keeps_both_feet_down() {
        // A person's thigh (hip to knee) and shin (knee to sole).
        let (thigh, shin) = (0.40, LEG - 0.40);
        for lead in [0, 1] {
            let b = brace(Pose::default(), lead, LEG, 1.0);
            assert!(b.hip[lead] > 0.3 && b.hip[1 - lead] < 0.0, "leading leg forward, the other back");
            for i in 0..2 {
                let sole = LEG + b.bob - thigh * b.hip[i].cos() - shin * (b.hip[i] - b.knee[i]).cos();
                assert!(sole.abs() < 0.015, "leg {i} sole {sole}");
            }
        }
        assert_eq!(brace(Pose::default(), 1, LEG, 0.0), Pose::default());
    }

    #[test]
    fn spring_eases_without_overshoot() {
        let mut s = Spring::new(0.0);
        let mut last = 0.0;
        for _ in 0..120 {
            let x = s.step(1.0, 0.2, 1.0 / 60.0);
            assert!(x >= last - 1e-6, "never backs off");
            assert!(x <= 1.0 + 1e-4, "never overshoots");
            last = x;
        }
        assert!((last - 1.0).abs() < 0.01);
        // Starts slowly: the first frame moves less than a straight lerp would.
        let mut s = Spring::new(0.0);
        assert!(s.step(1.0, 0.2, 1.0 / 60.0) < 0.1);
    }

    #[test]
    fn angles_take_the_short_way() {
        let mut s = Spring::new(3.0);
        for _ in 0..200 {
            s.step_angle(-3.0, 0.1, 1.0 / 60.0);
        }
        // Through π, not back through 0.
        assert!((wrap(s.x - -3.0)).abs() < 0.01);
        let mut s = Spring::new(3.0);
        s.step_angle(-3.0, 0.1, 1.0 / 60.0);
        assert!(s.x.abs() > 2.9);
    }

    #[test]
    fn walk_is_smooth_and_alternates() {
        let a = walk(PI / 2.0, 1.0);
        assert!(a.hip[0] > 0.3 && a.hip[1] < -0.2, "left forward, right back");
        assert!(a.shoulder[0] < 0.0 && a.shoulder[1] > 0.0, "arms swing against the legs");
        // Standing pace is no motion at all.
        let still = walk(1.3, 0.0);
        assert_eq!(still.hip, [0.0, 0.0]);
        // Small steps of phase make small changes of pose: no snapping.
        for i in 0..400 {
            let p = i as f32 * 0.02;
            let (x, y) = (walk(p, 1.0).to_array(), walk(p + 0.02, 1.0).to_array());
            for j in 0..Pose::JOINTS {
                assert!((x[j] - y[j]).abs() < 0.05, "joint {j} jumps at phase {p}");
            }
        }
    }

    #[test]
    fn walking_is_unhurried_and_level() {
        // About two strides a second at walking speed (4.4 blocks/s), a bit
        // quicker jogging; the feet still reach most of the way.
        let per_second = |speed: f32, pace: f32| speed / stride(pace);
        assert!((1.9..2.5).contains(&per_second(4.4, 1.0)));
        assert!(per_second(6.8, 1.55) > per_second(4.4, 1.0));
        let (fwd, back) = reach_of(1.0);
        let reach = 2.0 * LEG * (fwd.sin() + back.sin());
        assert!(reach > stride(1.0) * 0.6, "feet reach most of the stride");
        // Walking doesn't bob the body up and down.
        for i in 0..100 {
            assert_eq!(walk(i as f32 * 0.07, 1.0).bob, 0.0);
        }
    }

    #[test]
    fn running_pumps_the_arms_and_folds_the_knees() {
        let max = |f: &dyn Fn(Pose) -> f32, pace: f32| (0..200).map(|i| f(walk(i as f32 * TAU / 200.0, pace))).fold(f32::MIN, f32::max);
        let min = |f: &dyn Fn(Pose) -> f32, pace: f32| (0..200).map(|i| f(walk(i as f32 * TAU / 200.0, pace))).fold(f32::MAX, f32::min);
        // Knees fold far higher in a run.
        assert!(max(&|p| p.knee[0], 1.0) > 0.9);
        assert!(max(&|p| p.knee[0], 1.6) > 1.8);
        // Running elbows stay near a right angle; walking ones stay soft.
        assert!(min(&|p| p.elbow[0], 1.6) > 1.0);
        assert!(max(&|p| p.elbow[0], 1.0) < 0.6);
        // A run leans in and bounces; it never rises above standing height.
        assert!(walk(0.0, 1.6).lean > 0.15);
        assert!(max(&|p| p.bob, 1.6) <= 1e-4 && min(&|p| p.bob, 1.6) < -0.04);
        // The knee gives a little just after the heel strikes when walking.
        let strike = walk(PI / 2.0, 1.0).knee[0];
        let loaded = walk(PI / 2.0 + 0.6, 1.0).knee[0];
        assert!(loaded > strike + 0.1);
        // Smooth while running too.
        for i in 0..400 {
            let p = i as f32 * 0.02;
            let (x, y) = (walk(p, 1.6).to_array(), walk(p + 0.02, 1.6).to_array());
            for j in 0..Pose::JOINTS {
                assert!((x[j] - y[j]).abs() < 0.06, "joint {j} jumps at phase {p}");
            }
        }
    }

    #[test]
    fn body_turns_toward_a_strafe_but_not_past_its_reach() {
        let look = 0.3;
        // Straight ahead: no turn.
        assert!((moving_facing(look, look) - look).abs() < 1e-5);
        // Diagonal forward-left: the body faces the way it goes.
        assert!((moving_facing(look, look + 0.7) - (look + 0.7)).abs() < 1e-5);
        // Sideways: turned as far as it may.
        assert!((moving_facing(look, look + PI / 2.0) - (look + BODY_REACH)).abs() < 1e-5);
        assert!((moving_facing(look, look - PI / 2.0) - (look - BODY_REACH)).abs() < 1e-5);
        // Backwards: still facing forwards; back-left turns the body right a little.
        assert!((wrap(moving_facing(look, look + PI) - look)).abs() < 1e-5);
        let back_left = moving_facing(look, look + PI - 0.5);
        assert!((wrap(back_left - (look - 0.5))).abs() < 1e-5);
    }

    #[test]
    fn gaze_turns_head_and_leads_with_the_eyes() {
        let mut g = Gaze::new(7);
        let first = g.step(1.0 / 60.0, Some([0.8, 0.0]));
        // Eyes are already on the way, the head has barely moved.
        assert!(first.pupil[0] > 0.0);
        assert!(first.head_yaw < 0.1);
        let mut last = first;
        for _ in 0..180 {
            last = g.step(1.0 / 60.0, Some([0.8, 0.0]));
        }
        assert!((last.head_yaw - 0.8).abs() < 0.02, "head ends up there");
        assert!(last.pupil[0].abs() < 0.35, "pupils come back near the middle");
        // Too far round for the head alone: it stops at its limit.
        for _ in 0..240 {
            last = g.step(1.0 / 60.0, Some([2.5, 0.0]));
        }
        assert!(last.head_yaw <= HEAD_YAW + 1e-3);
        assert!(last.pupil[0] > 0.9, "the eyes look the rest of the way");
    }

    #[test]
    fn one_off_animations_start_and_end_at_rest() {
        for a in [Anim::Wave, Anim::Nod, Anim::HeadShake, Anim::Shrug, Anim::Bow, Anim::Point, Anim::Cheer, Anim::Give] {
            assert_eq!(act(a, 0.0, LEG), Pose::default(), "{a:?} starts at rest");
            assert!(act(a, a.length(), LEG).to_array().iter().all(|x| x.abs() < 1e-4), "{a:?} ends at rest");
            let mid = act(a, a.length() * 0.4, LEG).to_array();
            assert!(mid.iter().any(|x| x.abs() > 0.05), "{a:?} moves");
            // No snapping from frame to frame.
            for i in 0..200 {
                let t = a.length() * i as f32 / 200.0;
                let (x, y) = (act(a, t, LEG).to_array(), act(a, t + 1.0 / 60.0, LEG).to_array());
                for j in 0..Pose::JOINTS {
                    assert!((x[j] - y[j]).abs() < 0.2, "{a:?} joint {j} jumps at {t}");
                }
            }
        }
    }

    #[test]
    fn sitting_holds_and_puts_the_seat_down() {
        let p = act(Anim::Sit, 5.0, LEG);
        assert_eq!(p, act(Anim::Sit, 50.0, LEG), "held");
        // Hip height after the drop: low, but still above the ground.
        let seat = LEG + p.bob;
        assert!((0.1..0.35).contains(&seat), "seat at {seat}");
        assert!(p.hip[0] > 1.5, "thighs forward");
    }

    #[test]
    fn idle_rests_on_one_leg_then_the_other() {
        // Most of the time the weight is clearly on one foot, not halfway.
        let n = 2000;
        let rolls: Vec<f32> = (0..n).map(|i| idle(i as f32 * 0.05).roll).collect();
        let settled = rolls.iter().filter(|r| r.abs() > 0.04).count();
        assert!(settled > n * 6 / 10, "settled {settled} of {n}");
        assert!(rolls.iter().any(|r| *r > 0.04) && rolls.iter().any(|r| *r < -0.04), "both feet");
        // The relaxed leg's knee is the bent one.
        let p = (0..n).map(|i| idle(i as f32 * 0.05)).find(|p| p.roll > 0.05).unwrap();
        assert!(p.knee[0] > p.knee[1] + 0.08);
        // No snapping.
        for i in 0..n {
            let (x, y) = (idle(i as f32 * 0.05).to_array(), idle(i as f32 * 0.05 + 1.0 / 60.0).to_array());
            for j in 0..Pose::JOINTS {
                assert!((x[j] - y[j]).abs() < 0.01, "joint {j} jumps");
            }
        }
    }

    #[test]
    fn steps_only_when_turning() {
        assert_eq!(turn_steps(0.0).0, 0.0);
        assert_eq!(turn_steps(0.3).0, 0.0, "a slow drift doesn't step");
        let (pace, rate) = turn_steps(4.0);
        assert!(pace > 0.3 && pace <= 0.45 && rate > 5.0);
    }

    #[test]
    fn talking_hands_beat_without_snapping() {
        for i in 0..1000 {
            let t = i as f32 * 0.03;
            let (x, y) = (gesture(t, 1.0).to_array(), gesture(t + 1.0 / 60.0, 1.0).to_array());
            for j in 0..Pose::JOINTS {
                assert!((x[j] - y[j]).abs() < 0.08, "joint {j} jumps at {t}");
            }
        }
        assert_eq!(gesture(3.0, 0.0), Pose::default());
    }

    #[test]
    fn eyes_blink_by_themselves() {
        let mut g = Gaze::new(3);
        let mut shut = 0;
        for _ in 0..(60 * 20) {
            if g.step(1.0 / 60.0, None).blink > 0.9 {
                shut += 1;
            }
        }
        assert!(shut > 3, "blinked over 20 seconds");
    }
}

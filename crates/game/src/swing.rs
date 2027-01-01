//! How the arm swings what it holds, and the moment the swing lands.
//!
//! Each item has a swing style (`swing:` in items.ron). A swing is a few
//! poses in time: wind up, strike, a small bounce off what you hit, back to
//! rest. Mining lands one blow at `Swing::contact`, the end of the strike, so
//! the block cracks and the knock sounds exactly when the tool meets it.
//! Pure: no Bevy systems here, `interact` times the blows and `hands` draws
//! the poses.

use bevy::math::{EulerRot, Quat, Vec3};
use serde::Deserialize;

/// How something in the hand is swung.
#[derive(Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Swing {
    /// A short punch forward (bare hand, blocks, torches, anything else).
    #[default]
    Jab,
    /// An axe: wound back out to the right, then a flat, heavy swing across into the trunk.
    Chop,
    /// A pick: raised high over the shoulder, then driven straight down.
    Overhead,
    /// A sword: drawn back high on the right, then a quick diagonal cut down
    /// and across, following through. Always a fighting swing, never mining.
    Slash,
    /// The second cut of a sword combo: back across from the left, the
    /// mirror of `Slash`.
    SlashBack,
    /// A charged sword cut (hold the button): raised high over the head and
    /// brought straight down hard. Breaks a guard.
    Heavy,
    /// A shovel: drawn back and up, thrust down into the ground, then levered
    /// up and the load tossed off to the side.
    Dig,
    /// A stab: drawn back at the hip, driven straight out ahead (spear,
    /// dagger, rapier).
    Thrust,
    /// A heavy stab: hauled far back, then the whole body lunges behind it.
    Lunge,
    /// The axe's heavy: wound far round to the right, then a full sweep
    /// across that hits everything around you.
    Spin,
    /// A hammer: raised high, brought down hard.
    Smash,
    /// The hammer's heavy: hauled over the head and slammed into the ground,
    /// knocking down everything close by.
    Slam,
}

#[derive(Clone, Copy)]
enum Ease {
    /// Speeds up into the key (a strike, hardest at the end).
    In,
    /// Slows into the key (a bounce settling).
    Out,
    /// Slow at both ends (winding up, going back to rest).
    InOut,
}

impl Ease {
    fn apply(self, x: f32) -> f32 {
        match self {
            Ease::In => x * x * x,
            Ease::Out => 1.0 - (1.0 - x).powi(2),
            Ease::InOut => x * x * (3.0 - 2.0 * x),
        }
    }
}

/// One pose: when (0..1 of the swing), how far the hand moves (metres in
/// camera space) and turns (radians about x, y, z), and how it eases in.
/// One pose: when (0..1 of the swing), the values it reaches, and how it
/// eases into them.
#[derive(Clone, Copy)]
struct Key<const N: usize> {
    t: f32,
    v: [f32; N],
    ease: Ease,
}

/// First-person keys: how far the hand moves (metres in camera space) and
/// turns (radians about x, y, z).
type Hand = Key<6>;

const fn key(t: f32, pos: [f32; 3], rot: [f32; 3], ease: Ease) -> Hand {
    Key { t, v: [pos[0], pos[1], pos[2], rot[0], rot[1], rot[2]], ease }
}

const REST: Hand = key(0.0, [0.0; 3], [0.0; 3], Ease::InOut);

/// Values `t` (0..1) of the way through a list of keys.
fn sample<const N: usize>(keys: &[Key<N>], t: f32) -> [f32; N] {
    let t = t.clamp(0.0, 1.0);
    let i = keys.iter().position(|k| k.t >= t).unwrap_or(keys.len() - 1).max(1);
    let (a, b) = (keys[i - 1], keys[i]);
    let x = if b.t > a.t { b.ease.apply((t - a.t) / (b.t - a.t)) } else { 1.0 };
    std::array::from_fn(|j| a.v[j] + (b.v[j] - a.v[j]) * x)
}

// Rotation x < 0 tips the tool forward and down, > 0 lifts it back toward
// you; y > 0 turns it left (toward the middle for the right hand); z > 0
// rolls it left.
const JAB: [Hand; 5] = [
    REST,
    key(0.15, [0.0, 0.02, 0.03], [0.25, 0.0, 0.0], Ease::InOut),
    key(0.45, [-0.05, -0.02, -0.15], [-0.55, 0.15, 0.0], Ease::In),
    key(0.55, [-0.045, -0.018, -0.13], [-0.48, 0.13, 0.0], Ease::Out),
    key(1.0, [0.0; 3], [0.0; 3], Ease::InOut),
];

/// The axe: a heavy horizontal swing. A small settle, a slow wind back out to
/// the right with the head laid flat, a fast whip across into the trunk, the
/// head biting and jarring back a little, a beat stuck in the wood, then
/// pulled free.
const CHOP: [Hand; 7] = [
    REST,
    key(0.10, [0.01, -0.02, 0.01], [-0.08, 0.06, 0.02], Ease::InOut),
    key(0.42, [0.15, 0.04, 0.10], [-0.35, -1.0, -0.4], Ease::InOut),
    key(0.54, [-0.17, 0.05, -0.15], [-0.38, 1.1, 0.3], Ease::In),
    key(0.60, [-0.145, 0.055, -0.13], [-0.35, 0.96, 0.26], Ease::Out),
    key(0.74, [-0.14, 0.05, -0.125], [-0.34, 0.93, 0.25], Ease::InOut),
    key(1.0, [0.0; 3], [0.0; 3], Ease::InOut),
];

/// The pick: a vertical swing. Raised high over the shoulder with the head
/// tipped back, then driven straight down, a jar off the stone, a beat, and
/// back up to rest.
const OVERHEAD: [Hand; 7] = [
    REST,
    key(0.10, [0.0, -0.02, 0.01], [-0.1, 0.0, 0.0], Ease::InOut),
    key(0.42, [0.02, 0.19, 0.10], [1.25, 0.04, 0.0], Ease::InOut),
    key(0.54, [-0.07, -0.03, -0.13], [-0.62, 0.12, 0.0], Ease::In),
    key(0.60, [-0.065, -0.02, -0.12], [-0.5, 0.11, 0.0], Ease::Out),
    key(0.74, [-0.06, -0.015, -0.115], [-0.47, 0.1, 0.0], Ease::InOut),
    key(1.0, [0.0; 3], [0.0; 3], Ease::InOut),
];

/// The shovel: a small settle, drawn back with the blade lifted, a hard
/// thrust forward and down into the ground (contact), a jar, then levered up
/// and rolled to toss the load aside, and back to rest.
const DIG: [Hand; 7] = [
    REST,
    key(0.10, [0.0, -0.02, 0.01], [-0.06, 0.0, 0.0], Ease::InOut),
    key(0.36, [0.02, 0.06, 0.08], [0.5, 0.05, 0.0], Ease::InOut),
    key(0.50, [-0.03, -0.10, -0.16], [-0.9, 0.1, 0.0], Ease::In),
    key(0.58, [-0.03, -0.09, -0.15], [-0.85, 0.1, 0.0], Ease::Out),
    key(0.78, [0.0, 0.04, -0.08], [0.35, 0.2, 0.35], Ease::InOut),
    key(1.0, [0.0; 3], [0.0; 3], Ease::InOut),
];

/// The sword: a quick settle, drawn back high over the right shoulder with
/// the blade laid back, a fast cut down and across to the left, a short
/// follow-through, back to rest. Lighter and quicker than the axe.
const SLASH: [Hand; 6] = [
    REST,
    key(0.08, [0.01, -0.01, 0.01], [-0.05, 0.04, 0.0], Ease::InOut),
    key(0.38, [0.14, 0.12, 0.08], [0.55, -0.85, -0.7], Ease::InOut),
    key(0.50, [-0.17, -0.07, -0.14], [-0.65, 1.05, 0.45], Ease::In),
    key(0.62, [-0.15, -0.09, -0.11], [-0.7, 0.98, 0.45], Ease::Out),
    key(1.0, [0.0; 3], [0.0; 3], Ease::InOut),
];

/// The backhand cut: the blade is already across on the left after the
/// first cut, so it draws back there and sweeps across to the right.
const SLASH_BACK: [Hand; 6] = [
    REST,
    key(0.08, [-0.01, -0.01, 0.01], [-0.05, -0.04, 0.0], Ease::InOut),
    key(0.36, [-0.16, 0.08, 0.04], [0.35, 1.0, 0.6], Ease::InOut),
    key(0.50, [0.15, -0.05, -0.14], [-0.55, -0.92, -0.4], Ease::In),
    key(0.62, [0.13, -0.07, -0.11], [-0.6, -0.84, -0.4], Ease::Out),
    key(1.0, [0.0; 3], [0.0; 3], Ease::InOut),
];

/// The charged cut: hauled high over the head with the blade laid back (the
/// pose held while charging), then brought straight down with the whole body,
/// a jar as it lands, a beat, and back up.
const HEAVY: [Hand; 7] = [
    REST,
    key(0.08, [0.0, -0.02, 0.01], [-0.1, 0.0, 0.0], Ease::InOut),
    key(0.40, [0.03, 0.22, 0.12], [1.4, 0.1, 0.2], Ease::InOut),
    key(0.52, [-0.06, -0.08, -0.15], [-0.85, 0.15, 0.0], Ease::In),
    key(0.60, [-0.055, -0.07, -0.14], [-0.75, 0.14, 0.0], Ease::Out),
    key(0.76, [-0.05, -0.06, -0.13], [-0.72, 0.13, 0.0], Ease::InOut),
    key(1.0, [0.0; 3], [0.0; 3], Ease::InOut),
];

/// A stab: settle, drawn back by the hip, driven straight out, a jar, back.
const THRUST: [Hand; 6] = [
    REST,
    key(0.08, [0.0, -0.01, 0.01], [-0.05, 0.0, 0.0], Ease::InOut),
    key(0.34, [0.03, 0.0, 0.09], [-0.15, 0.15, 0.0], Ease::InOut),
    key(0.46, [-0.05, 0.02, -0.22], [-0.25, 0.05, 0.0], Ease::In),
    key(0.58, [-0.045, 0.018, -0.19], [-0.24, 0.05, 0.0], Ease::Out),
    key(1.0, [0.0; 3], [0.0; 3], Ease::InOut),
];

/// The lunge: drawn far back, the whole arm driven out and held there a beat.
const LUNGE: [Hand; 7] = [
    REST,
    key(0.08, [0.0, -0.02, 0.01], [-0.05, 0.0, 0.0], Ease::InOut),
    key(0.40, [0.06, 0.03, 0.16], [-0.1, 0.3, 0.1], Ease::InOut),
    key(0.52, [-0.06, 0.03, -0.34], [-0.3, 0.0, 0.0], Ease::In),
    key(0.62, [-0.055, 0.025, -0.30], [-0.28, 0.0, 0.0], Ease::Out),
    key(0.76, [-0.05, 0.02, -0.28], [-0.27, 0.0, 0.0], Ease::InOut),
    key(1.0, [0.0; 3], [0.0; 3], Ease::InOut),
];

/// The spin: wound far round to the right, a full sweep across to the left.
const SPIN: [Hand; 7] = [
    REST,
    key(0.10, [0.01, -0.02, 0.01], [-0.08, 0.06, 0.02], Ease::InOut),
    key(0.42, [0.2, 0.05, 0.12], [-0.3, -1.4, -0.5], Ease::InOut),
    key(0.56, [-0.22, 0.05, -0.12], [-0.32, 1.5, 0.4], Ease::In),
    key(0.64, [-0.2, 0.05, -0.11], [-0.3, 1.38, 0.36], Ease::Out),
    key(0.78, [-0.18, 0.04, -0.1], [-0.28, 1.3, 0.33], Ease::InOut),
    key(1.0, [0.0; 3], [0.0; 3], Ease::InOut),
];

/// The hammer: raised high, brought down hard, a jar, held, back up.
const SMASH: [Hand; 7] = [
    REST,
    key(0.10, [0.0, -0.02, 0.01], [-0.1, 0.0, 0.0], Ease::InOut),
    key(0.42, [0.02, 0.2, 0.1], [1.3, 0.04, 0.0], Ease::InOut),
    key(0.54, [-0.07, -0.06, -0.14], [-0.8, 0.1, 0.0], Ease::In),
    key(0.60, [-0.065, -0.05, -0.13], [-0.7, 0.1, 0.0], Ease::Out),
    key(0.74, [-0.06, -0.045, -0.125], [-0.66, 0.1, 0.0], Ease::InOut),
    key(1.0, [0.0; 3], [0.0; 3], Ease::InOut),
];

/// The ground slam: hauled right over the head, driven down into the ground.
const SLAM: [Hand; 7] = [
    REST,
    key(0.10, [0.0, -0.02, 0.01], [-0.1, 0.0, 0.0], Ease::InOut),
    key(0.42, [0.03, 0.24, 0.13], [1.6, 0.1, 0.2], Ease::InOut),
    key(0.54, [-0.05, -0.14, -0.16], [-1.15, 0.1, 0.0], Ease::In),
    key(0.62, [-0.045, -0.12, -0.15], [-1.0, 0.1, 0.0], Ease::Out),
    key(0.78, [-0.04, -0.11, -0.14], [-0.95, 0.1, 0.0], Ease::InOut),
    key(1.0, [0.0; 3], [0.0; 3], Ease::InOut),
];

/// How far through `Heavy` the wind-up is: charging holds the arm there.
#[cfg(test)]
pub const HEAVY_WINDUP: f32 = 0.40;

/// Holding a sword up across the body to block: blade tipped up and to the
/// left, in front of the face.
const GUARD: [f32; 6] = [-0.13, 0.1, 0.03, 0.5, 1.15, 0.9];

/// The body's arms while holding and swinging (third person), all radians.
/// Signs as `npc::motion::Pose`; `yaw` > 0 turns the right arm in across the
/// chest; `wrist` is the held item's tip down (pitch) and roll about the forearm.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Limbs {
    pub twist: f32,
    pub lean: f32,
    /// Right arm.
    pub shoulder: f32,
    pub arm_out: f32,
    pub yaw: f32,
    pub elbow: f32,
    /// Left arm (it comes along on two-handed swings).
    pub left_shoulder: f32,
    pub left_elbow: f32,
    pub wrist: [f32; 2],
}

type Body = Key<10>;

const fn limbs(t: f32, v: [f32; 10], ease: Ease) -> Body {
    Key { t, v, ease }
}

/// [twist, lean, shoulder, arm_out, yaw, elbow, left_shoulder, left_elbow, wrist pitch, wrist roll]
const HOLD: [f32; 10] = [0.0, 0.0, 0.3, 0.08, 0.0, 0.75, 0.0, 0.15, 0.0, 0.0];

const BODY_JAB: [Body; 5] = [
    limbs(0.0, HOLD, Ease::InOut),
    limbs(0.15, [-0.1, 0.0, 0.5, 0.1, 0.0, 1.4, 0.0, 0.15, 0.2, 0.0], Ease::InOut),
    limbs(0.45, [0.2, 0.1, 1.45, 0.05, 0.25, 0.1, -0.2, 0.3, 0.0, 0.0], Ease::In),
    limbs(0.55, [0.18, 0.09, 1.35, 0.05, 0.22, 0.2, -0.18, 0.3, 0.0, 0.0], Ease::Out),
    limbs(1.0, HOLD, Ease::InOut),
];

const BODY_CHOP: [Body; 7] = [
    limbs(0.0, HOLD, Ease::InOut),
    limbs(0.10, [0.05, 0.03, 0.25, 0.08, 0.05, 0.85, 0.05, 0.2, 0.0, 0.0], Ease::InOut),
    limbs(0.42, [-0.85, -0.04, 1.35, 0.35, -1.35, 0.55, 0.9, 0.9, -1.3, -1.4], Ease::InOut),
    limbs(0.54, [0.55, 0.14, 1.45, 0.05, 0.6, 0.1, 1.2, 0.35, -1.3, -1.4], Ease::In),
    limbs(0.60, [0.45, 0.12, 1.42, 0.05, 0.5, 0.15, 1.15, 0.35, -1.25, -1.4], Ease::Out),
    limbs(0.74, [0.43, 0.12, 1.4, 0.05, 0.48, 0.16, 1.1, 0.35, -1.25, -1.4], Ease::InOut),
    limbs(1.0, HOLD, Ease::InOut),
];

const BODY_OVERHEAD: [Body; 7] = [
    limbs(0.0, HOLD, Ease::InOut),
    limbs(0.10, [0.0, 0.04, 0.2, 0.08, 0.0, 0.85, 0.0, 0.15, 0.0, 0.0], Ease::InOut),
    limbs(0.42, [-0.15, -0.15, 2.6, 0.15, 0.2, 0.3, 2.3, 0.6, 0.4, 0.0], Ease::InOut),
    limbs(0.54, [0.1, 0.38, 1.2, 0.05, 0.25, 0.1, 0.8, 0.3, -1.1, 0.0], Ease::In),
    limbs(0.60, [0.08, 0.33, 1.28, 0.05, 0.24, 0.12, 0.85, 0.3, -1.05, 0.0], Ease::Out),
    limbs(0.74, [0.08, 0.32, 1.3, 0.05, 0.23, 0.13, 0.85, 0.3, -1.05, 0.0], Ease::InOut),
    limbs(1.0, HOLD, Ease::InOut),
];

const BODY_SLASH: [Body; 6] = [
    limbs(0.0, HOLD, Ease::InOut),
    limbs(0.08, [0.04, 0.02, 0.3, 0.08, 0.04, 0.8, 0.0, 0.15, 0.0, 0.0], Ease::InOut),
    limbs(0.38, [-0.7, -0.06, 2.3, 0.45, -0.9, 0.9, 0.2, 0.3, 0.5, -1.0], Ease::InOut),
    limbs(0.50, [0.6, 0.16, 1.1, 0.05, 0.75, 0.1, -0.1, 0.3, -1.2, -1.2], Ease::In),
    limbs(0.62, [0.55, 0.18, 0.95, 0.05, 0.7, 0.15, -0.1, 0.3, -1.25, -1.2], Ease::Out),
    limbs(1.0, HOLD, Ease::InOut),
];

const BODY_SLASH_BACK: [Body; 6] = [
    limbs(0.0, HOLD, Ease::InOut),
    limbs(0.08, [-0.04, 0.02, 0.3, 0.08, -0.04, 0.8, 0.0, 0.15, 0.0, 0.0], Ease::InOut),
    limbs(0.36, [0.55, -0.04, 1.6, 0.05, 0.95, 1.0, 0.1, 0.3, 0.4, 1.0], Ease::InOut),
    limbs(0.50, [-0.6, 0.14, 1.3, 0.6, -0.7, 0.1, -0.1, 0.3, -1.1, 1.2], Ease::In),
    limbs(0.62, [-0.55, 0.15, 1.2, 0.6, -0.65, 0.15, -0.1, 0.3, -1.15, 1.2], Ease::Out),
    limbs(1.0, HOLD, Ease::InOut),
];

const BODY_HEAVY: [Body; 7] = [
    limbs(0.0, HOLD, Ease::InOut),
    limbs(0.08, [0.0, 0.04, 0.2, 0.08, 0.0, 0.85, 0.0, 0.15, 0.0, 0.0], Ease::InOut),
    limbs(0.40, [-0.2, -0.22, 2.8, 0.15, 0.25, 0.4, 2.5, 0.6, 0.6, 0.0], Ease::InOut),
    limbs(0.52, [0.1, 0.5, 1.1, 0.05, 0.3, 0.05, 1.0, 0.2, -1.3, 0.0], Ease::In),
    limbs(0.60, [0.08, 0.45, 1.18, 0.05, 0.28, 0.08, 1.02, 0.2, -1.25, 0.0], Ease::Out),
    limbs(0.76, [0.08, 0.44, 1.2, 0.05, 0.27, 0.1, 1.0, 0.2, -1.25, 0.0], Ease::InOut),
    limbs(1.0, HOLD, Ease::InOut),
];

const BODY_DIG: [Body; 7] = [
    limbs(0.0, HOLD, Ease::InOut),
    limbs(0.10, [0.0, 0.03, 0.25, 0.08, 0.0, 0.85, 0.3, 0.4, 0.0, 0.0], Ease::InOut),
    limbs(0.36, [-0.2, -0.05, 0.6, 0.1, 0.1, 1.2, 0.9, 0.9, 0.6, 0.0], Ease::InOut),
    limbs(0.50, [0.15, 0.35, 0.9, 0.05, 0.2, 0.15, 0.7, 0.3, -1.2, 0.0], Ease::In),
    limbs(0.58, [0.13, 0.33, 0.92, 0.05, 0.2, 0.18, 0.72, 0.3, -1.15, 0.0], Ease::Out),
    limbs(0.78, [0.35, 0.1, 1.3, 0.1, 0.4, 0.5, 1.1, 0.6, -0.3, -0.6], Ease::InOut),
    limbs(1.0, HOLD, Ease::InOut),
];

const BODY_THRUST: [Body; 6] = [
    limbs(0.0, HOLD, Ease::InOut),
    limbs(0.08, [0.0, 0.02, 0.3, 0.08, 0.0, 0.85, 0.0, 0.15, 0.0, 0.0], Ease::InOut),
    limbs(0.34, [-0.35, -0.06, 0.9, 0.15, -0.2, 1.7, 0.1, 0.3, 0.0, 0.0], Ease::InOut),
    limbs(0.46, [0.3, 0.18, 1.5, 0.05, 0.15, 0.05, -0.2, 0.3, 0.0, 0.0], Ease::In),
    limbs(0.58, [0.28, 0.16, 1.45, 0.05, 0.14, 0.1, -0.2, 0.3, 0.0, 0.0], Ease::Out),
    limbs(1.0, HOLD, Ease::InOut),
];

const BODY_LUNGE: [Body; 7] = [
    limbs(0.0, HOLD, Ease::InOut),
    limbs(0.08, [0.0, 0.03, 0.25, 0.08, 0.0, 0.85, 0.0, 0.15, 0.0, 0.0], Ease::InOut),
    limbs(0.40, [-0.5, -0.12, 0.8, 0.2, -0.3, 1.9, 0.3, 0.5, 0.0, 0.0], Ease::InOut),
    limbs(0.52, [0.45, 0.3, 1.55, 0.05, 0.2, 0.0, -0.4, 0.3, 0.0, 0.0], Ease::In),
    limbs(0.62, [0.43, 0.28, 1.5, 0.05, 0.19, 0.05, -0.4, 0.3, 0.0, 0.0], Ease::Out),
    limbs(0.76, [0.42, 0.27, 1.48, 0.05, 0.18, 0.06, -0.38, 0.3, 0.0, 0.0], Ease::InOut),
    limbs(1.0, HOLD, Ease::InOut),
];

const BODY_SPIN: [Body; 7] = [
    limbs(0.0, HOLD, Ease::InOut),
    limbs(0.10, [0.05, 0.03, 0.25, 0.08, 0.05, 0.85, 0.05, 0.2, 0.0, 0.0], Ease::InOut),
    limbs(0.42, [-1.2, -0.05, 1.35, 0.4, -1.5, 0.5, 1.0, 0.9, -1.3, -1.4], Ease::InOut),
    limbs(0.56, [0.9, 0.16, 1.45, 0.05, 0.8, 0.1, 1.2, 0.35, -1.3, -1.4], Ease::In),
    limbs(0.64, [0.8, 0.14, 1.42, 0.05, 0.72, 0.14, 1.15, 0.35, -1.25, -1.4], Ease::Out),
    limbs(0.78, [0.75, 0.13, 1.4, 0.05, 0.68, 0.15, 1.1, 0.35, -1.25, -1.4], Ease::InOut),
    limbs(1.0, HOLD, Ease::InOut),
];

const BODY_SMASH: [Body; 7] = [
    limbs(0.0, HOLD, Ease::InOut),
    limbs(0.10, [0.0, 0.04, 0.2, 0.08, 0.0, 0.85, 0.0, 0.15, 0.0, 0.0], Ease::InOut),
    limbs(0.42, [-0.15, -0.18, 2.7, 0.15, 0.2, 0.3, 2.4, 0.6, 0.5, 0.0], Ease::InOut),
    limbs(0.54, [0.1, 0.42, 1.1, 0.05, 0.25, 0.1, 0.85, 0.3, -1.2, 0.0], Ease::In),
    limbs(0.60, [0.08, 0.38, 1.16, 0.05, 0.24, 0.12, 0.88, 0.3, -1.15, 0.0], Ease::Out),
    limbs(0.74, [0.08, 0.37, 1.18, 0.05, 0.23, 0.13, 0.88, 0.3, -1.15, 0.0], Ease::InOut),
    limbs(1.0, HOLD, Ease::InOut),
];

const BODY_SLAM: [Body; 7] = [
    limbs(0.0, HOLD, Ease::InOut),
    limbs(0.10, [0.0, 0.04, 0.2, 0.08, 0.0, 0.85, 0.0, 0.15, 0.0, 0.0], Ease::InOut),
    limbs(0.42, [-0.2, -0.28, 2.9, 0.15, 0.25, 0.4, 2.7, 0.6, 0.7, 0.0], Ease::InOut),
    limbs(0.54, [0.1, 0.6, 0.9, 0.05, 0.3, 0.05, 0.9, 0.2, -1.4, 0.0], Ease::In),
    limbs(0.62, [0.08, 0.55, 0.95, 0.05, 0.28, 0.08, 0.92, 0.2, -1.35, 0.0], Ease::Out),
    limbs(0.78, [0.08, 0.53, 0.97, 0.05, 0.27, 0.1, 0.92, 0.2, -1.35, 0.0], Ease::InOut),
    limbs(1.0, HOLD, Ease::InOut),
];

/// Blocking: the sword arm up and across, blade raised in front of the face.
const BODY_GUARD: [f32; 10] = [0.3, 0.06, 1.55, 0.12, 0.85, 1.25, 0.4, 0.9, -0.35, -1.45];

/// A foe's sword guard: as `BODY_GUARD`, with the free left fist brought up
/// before the chest instead of hanging.
const BODY_FOE_GUARD: [f32; 10] = [0.3, 0.06, 1.55, 0.12, 0.85, 1.25, 0.8, 1.55, -0.35, -1.45];

/// Behind a shield: the left arm up with the forearm across the chest, the
/// right held back ready.
const BODY_SHIELD: [f32; 10] = [-0.15, 0.08, 0.35, 0.1, 0.0, 0.9, 1.45, 1.4, 0.0, 0.0];

/// A shield down: the forearm low at your side, the shield strapped to it
/// (`combat::shield::view_strap`) at the bottom left, its face out to the left.
const SHIELD_REST: [f32; 6] = [0.074, 0.051, -0.17, 0.574, 0.0, -0.387];
/// A shield raised: the forearm stood up before you, the shield across the
/// lower middle of the view (its top just under the crosshair), face to the front.
const SHIELD_UP: [f32; 6] = [-0.169, 0.163, 0.006, 1.491, -0.119, -0.01];

impl Limbs {
    fn from_array(v: [f32; 10]) -> Self {
        Self { twist: v[0], lean: v[1], shoulder: v[2], arm_out: v[3], yaw: v[4], elbow: v[5], left_shoulder: v[6], left_elbow: v[7], wrist: [v[8], v[9]] }
    }

    /// Arms holding something out in front, ready to use it.
    pub fn hold() -> Self {
        Self::from_array(HOLD)
    }

    /// Arms raised to block with a sword.
    pub fn guard() -> Self {
        Self::from_array(BODY_GUARD)
    }

    /// A foe raising its sword to block, the free fist up too.
    pub fn foe_guard() -> Self {
        Self::from_array(BODY_FOE_GUARD)
    }

    /// The left arm up behind a shield.
    pub fn shield() -> Self {
        Self::from_array(BODY_SHIELD)
    }

    /// `self` blended `k` (0..1) of the way to `other`.
    pub fn lerp(self, other: Self, k: f32) -> Self {
        let (a, b) = (self.to_array(), other.to_array());
        Self::from_array(std::array::from_fn(|i| a[i] + (b[i] - a[i]) * k))
    }

    fn to_array(self) -> [f32; 10] {
        [self.twist, self.lean, self.shoulder, self.arm_out, self.yaw, self.elbow, self.left_shoulder, self.left_elbow, self.wrist[0], self.wrist[1]]
    }
}

/// The first-person hand's offset and turn while blocking with a sword.
pub fn guard_pose() -> (Vec3, Quat) {
    let v = GUARD;
    (Vec3::new(v[0], v[1], v[2]), Quat::from_euler(EulerRot::XYZ, v[3], v[4], v[5]))
}

/// Seconds a blow that bounced off a guard takes to settle back to rest.
pub const RECOIL_TIME: f32 = 0.55;

/// How far the weapon is thrown back, `r` (0..1) through a recoil: snapped
/// back at once, then eased home.
pub fn recoil_kick(r: f32) -> f32 {
    let r = r.clamp(0.0, 1.0);
    if r < 0.1 {
        let x = r / 0.1;
        x * (2.0 - x)
    } else {
        let x = 1.0 - (r - 0.1) / 0.9;
        x * x
    }
}

/// The shudder of the weapon as it rings off the guard, dying away.
fn recoil_shake(r: f32) -> f32 {
    let r = r.clamp(0.0, 1.0);
    (r * 48.0).sin() * (1.0 - r).powi(3)
}

/// A blow that bounced off a guard: the hand's offset and turn `r` (0..1)
/// through the recoil, from where the swing (`style`, `at` through it) met
/// the guard. The weapon is knocked back up and away, shudders, and comes
/// home to rest.
pub fn recoil_pose(style: Swing, at: f32, r: f32) -> (Vec3, Quat) {
    let (pos, rot) = style.pose(at);
    let r = r.clamp(0.0, 1.0);
    let home = r * r * (3.0 - 2.0 * r);
    let k = recoil_kick(r);
    let shake = recoil_shake(r);
    let knock = Quat::from_rotation_x(1.0 * k + 0.12 * shake) * Quat::from_rotation_z(-0.45 * k + 0.08 * shake);
    (pos.lerp(Vec3::ZERO, home) + Vec3::new(0.07, 0.1, 0.16) * k, knock * rot.slerp(Quat::IDENTITY, home))
}

/// The body's arms in a recoil (third person), on the same timing.
pub fn recoil_limbs(style: Swing, at: f32, r: f32) -> Limbs {
    let r = r.clamp(0.0, 1.0);
    let home = r * r * (3.0 - 2.0 * r);
    let (k, shake) = (recoil_kick(r), recoil_shake(r));
    let mut l = style.limbs(at).lerp(Limbs::hold(), home);
    l.shoulder += 0.7 * k + 0.08 * shake;
    l.elbow += 0.5 * k;
    l.twist -= 0.25 * k;
    l.lean -= 0.12 * k;
    l
}

/// The left hand's offset and turn holding a shield, `up` (0..1) of the way
/// to raised, `bash` (0..1 through a bash) shoving it out ahead. In the right
/// hand's frame (`hands` mirrors it for the left).
pub fn shield_pose(up: f32, bash: Option<f32>) -> (Vec3, Quat) {
    let v: [f32; 6] = std::array::from_fn(|i| SHIELD_REST[i] + (SHIELD_UP[i] - SHIELD_REST[i]) * up.clamp(0.0, 1.0));
    let shove = bash.map_or(0.0, crate::combat::shield::bash_reach);
    let rot = Quat::from_euler(EulerRot::XYZ, v[3], v[4], v[5]);
    // The fist holds the shield's middle: it sits that far back along the
    // sleeve from where the shield's middle is wanted (`combat::shield::view_strap`).
    let grip = rot * Vec3::Z * crate::combat::shield::VIEW_ALONG;
    (Vec3::new(v[0], v[1], v[2] - shove * 0.22) + grip, rot)
}

impl Swing {
    fn keys(self) -> &'static [Hand] {
        match self {
            Swing::Jab => &JAB,
            Swing::Chop => &CHOP,
            Swing::Overhead => &OVERHEAD,
            Swing::Slash => &SLASH,
            Swing::SlashBack => &SLASH_BACK,
            Swing::Heavy => &HEAVY,
            Swing::Dig => &DIG,
            Swing::Thrust => &THRUST,
            Swing::Lunge => &LUNGE,
            Swing::Spin => &SPIN,
            Swing::Smash => &SMASH,
            Swing::Slam => &SLAM,
        }
    }

    fn body_keys(self) -> &'static [Body] {
        match self {
            Swing::Jab => &BODY_JAB,
            Swing::Chop => &BODY_CHOP,
            Swing::Overhead => &BODY_OVERHEAD,
            Swing::Slash => &BODY_SLASH,
            Swing::SlashBack => &BODY_SLASH_BACK,
            Swing::Heavy => &BODY_HEAVY,
            Swing::Dig => &BODY_DIG,
            Swing::Thrust => &BODY_THRUST,
            Swing::Lunge => &BODY_LUNGE,
            Swing::Spin => &BODY_SPIN,
            Swing::Smash => &BODY_SMASH,
            Swing::Slam => &BODY_SLAM,
        }
    }

    /// Which key is the contact pose (the end of the strike).
    fn contact_key(self) -> usize {
        match self {
            Swing::Jab => 2,
            _ => 3,
        }
    }

    /// Seconds one swing takes. Holding the button swings again and again,
    /// one blow per swing.
    pub fn period(self) -> f32 {
        match self {
            Swing::Jab => 0.32,
            Swing::Chop => 0.55,
            Swing::Overhead => 0.58,
            Swing::Slash => 0.42,
            Swing::SlashBack => 0.40,
            Swing::Heavy => 0.75,
            Swing::Dig => 0.6,
            Swing::Thrust => 0.36,
            Swing::Lunge => 0.7,
            Swing::Spin => 0.8,
            Swing::Smash => 0.62,
            Swing::Slam => 0.95,
        }
    }

    /// When the wind-up is all the way back (the key before contact):
    /// charging a heavy holds the arm there.
    pub fn windup(self) -> f32 {
        self.keys()[self.contact_key() - 1].t
    }

    /// When the blow lands, as a share of the swing (the end of the strike).
    pub fn contact(self) -> f32 {
        self.keys()[self.contact_key()].t
    }

    /// The hand's offset and turn `t` (0..1) of the way through a swing.
    pub fn pose(self, t: f32) -> (Vec3, Quat) {
        let v = sample(self.keys(), t);
        (Vec3::new(v[0], v[1], v[2]), Quat::from_euler(EulerRot::XYZ, v[3], v[4], v[5]))
    }

    /// How the view is nudged (pitch, yaw, roll kick, radians/s) when this
    /// move lands: towards where the blade goes (a slash right to left turns
    /// it left, an overhead nods it down, a thrust leans in).
    pub fn nudge(self) -> (f32, f32, f32) {
        match self {
            Swing::Slash => (-0.1, 0.55, 0.25),
            Swing::SlashBack => (-0.1, -0.55, -0.25),
            Swing::Heavy | Swing::Smash | Swing::Slam | Swing::Overhead | Swing::Chop => (-0.7, 0.0, 0.1),
            Swing::Thrust | Swing::Lunge | Swing::Jab | Swing::Dig => (-0.3, 0.0, 0.0),
            Swing::Spin => (0.0, 0.8, 0.2),
        }
    }

    /// How far (blocks) you step forward into this move, a light cut or a
    /// heavy one: slashes and every heavy move carry you in.
    pub fn step(self, heavy: bool) -> f32 {
        match (self, heavy) {
            (Swing::Lunge, _) => 0.9,
            (_, true) => 0.7,
            (Swing::Slash | Swing::SlashBack, false) => 0.35,
            _ => 0.0,
        }
    }

    /// A fighting swing (a weapon's move): it hits foes in its arc and never mines.
    pub fn fights(self) -> bool {
        matches!(self, Swing::Slash | Swing::SlashBack | Swing::Heavy | Swing::Thrust | Swing::Lunge | Swing::Spin | Swing::Smash | Swing::Slam)
    }

    /// The body's arms `t` (0..1) of the way through a swing (third person).
    /// Shares its timing with `pose`, so both land at `contact`.
    pub fn limbs(self, t: f32) -> Limbs {
        Limbs::from_array(sample(self.body_keys(), t))
    }
}

/// The hand's pose while charging a heavy move, `k` (0..1) of the way up.
pub fn charge_pose(heavy: Swing, k: f32) -> (Vec3, Quat) {
    heavy.pose(heavy.windup() * k.clamp(0.0, 1.0))
}

/// The body's arms while charging a heavy move.
pub fn charge_limbs(heavy: Swing, k: f32) -> Limbs {
    heavy.limbs(heavy.windup() * k.clamp(0.0, 1.0))
}

/// Did a swing that went from `before` to `after` (shares of the swing, 0..1)
/// pass its contact moment? Counts once, at the frame that crosses it.
pub fn lands(swing: Swing, before: f32, after: f32) -> bool {
    let c = swing.contact();
    before < c && after >= c
}

/// Blows needed to break something that takes `seconds` of steady work, if
/// each swing does one blow's share of it. Total time comes out close to the
/// old continuous mining: the first blow lands at the contact moment.
pub fn blow_share(swing: Swing, seconds: f32) -> f32 {
    if seconds <= 0.0 { 1.0 } else { swing.period() / seconds }
}

/// Where a weapon is carried while it's put away: short ones (swords,
/// daggers, hammers, pistols) hang at the left hip and are drawn across the
/// body; long ones (spears, rifles) are slung across the back and drawn
/// over the right shoulder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stow {
    Hip,
    Back,
}

impl Stow {
    /// How an item this many inventory cells tall is carried.
    pub fn of(cells_tall: u8) -> Self {
        if cells_tall >= 4 { Stow::Back } else { Stow::Hip }
    }
}

/// Seconds drawing or putting away a weapon takes.
pub const DRAW_TIME: f32 = 0.55;
/// Share of a draw at which the hand reaches the sheath and closes on the
/// weapon (the weapon changes hands there). Putting away mirrors it.
pub const DRAW_SWAP: f32 = 0.42;

/// Drawing from the hip: the hand reaches down and across to the left hip,
/// pulls the blade out up along itself, swings it up and out, settles.
const DRAW_HIP: [Hand; 5] = [
    REST,
    key(DRAW_SWAP, [-0.24, -0.34, 0.26], [-1.3, 0.7, 0.5], Ease::InOut),
    key(0.52, [-0.2, -0.28, 0.2], [-1.15, 0.6, 0.45], Ease::Out),
    key(0.78, [0.05, 0.1, -0.02], [0.7, -0.2, -0.4], Ease::Out),
    key(1.0, [0.0; 3], [0.0; 3], Ease::InOut),
];

/// Drawing from the back: up over the right shoulder, pulled up and
/// forward over it, brought down in front.
const DRAW_BACK: [Hand; 5] = [
    REST,
    key(DRAW_SWAP, [0.04, 0.34, 0.3], [1.6, 0.0, 0.3], Ease::InOut),
    key(0.52, [0.04, 0.32, 0.24], [1.45, 0.0, 0.25], Ease::Out),
    key(0.78, [0.04, 0.12, -0.05], [0.5, 0.0, -0.2], Ease::Out),
    key(1.0, [0.0; 3], [0.0; 3], Ease::InOut),
];

/// The body's arms drawing from the hip: chest turned left, the right hand
/// down at the left hip, tip down, the left hand steadying the sheath.
const BODY_DRAW_HIP: [Body; 5] = [
    limbs(0.0, HOLD, Ease::InOut),
    limbs(DRAW_SWAP, [0.35, 0.08, -0.15, 0.0, 0.9, 0.5, 0.1, 0.4, 1.6, 0.0], Ease::InOut),
    limbs(0.52, [0.3, 0.06, 0.1, 0.05, 0.8, 0.5, 0.1, 0.4, 1.3, 0.0], Ease::Out),
    limbs(0.78, [-0.15, 0.0, 1.3, 0.25, -0.2, 0.4, 0.0, 0.15, -0.3, 0.0], Ease::Out),
    limbs(1.0, HOLD, Ease::InOut),
];

/// The body's arms drawing from the back: the right arm up high, the hand
/// behind the head, then brought over and down in front.
const BODY_DRAW_BACK: [Body; 5] = [
    limbs(0.0, HOLD, Ease::InOut),
    limbs(DRAW_SWAP, [-0.1, -0.05, 2.6, 0.2, 0.1, 2.0, 0.0, 0.15, -1.2, 0.0], Ease::InOut),
    limbs(0.52, [-0.1, -0.04, 2.5, 0.2, 0.1, 1.8, 0.0, 0.15, -1.0, 0.0], Ease::Out),
    limbs(0.78, [0.0, 0.03, 1.2, 0.1, 0.0, 0.5, 0.0, 0.15, -0.2, 0.0], Ease::Out),
    limbs(1.0, HOLD, Ease::InOut),
];

/// A draw (`drawing`) or putting away, `t` (0..1) through, as a share of
/// the draw: putting away runs the draw backwards.
fn draw_t(drawing: bool, t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if drawing { t } else { 1.0 - t }
}

/// The first-person hand's offset and turn while drawing or putting away.
pub fn draw_pose(stow: Stow, drawing: bool, t: f32) -> (Vec3, Quat) {
    let keys: &[Hand] = match stow {
        Stow::Hip => &DRAW_HIP,
        Stow::Back => &DRAW_BACK,
    };
    let v = sample(keys, draw_t(drawing, t));
    (Vec3::new(v[0], v[1], v[2]), Quat::from_euler(EulerRot::XYZ, v[3], v[4], v[5]))
}

/// The body's arms while drawing or putting away.
pub fn draw_limbs(stow: Stow, drawing: bool, t: f32) -> Limbs {
    let keys: &[Body] = match stow {
        Stow::Hip => &BODY_DRAW_HIP,
        Stow::Back => &BODY_DRAW_BACK,
    };
    Limbs::from_array(sample(keys, draw_t(drawing, t)))
}

/// Is the weapon in the hand, `t` (0..1) through a draw or putting away?
/// Drawing, from the moment the hand reaches the sheath; putting away,
/// until the mirrored moment.
pub fn weapon_out(drawing: bool, t: f32) -> bool {
    draw_t(drawing, t) >= DRAW_SWAP
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recoil_snaps_back_and_comes_home() {
        assert_eq!(recoil_kick(0.0), 0.0);
        assert!((recoil_kick(0.1) - 1.0).abs() < 1e-6);
        assert!(recoil_kick(1.0) < 1e-6);
        // Back at rest at the end, whatever the swing.
        for style in [Swing::Slash, Swing::Heavy, Swing::Thrust] {
            let (p, q) = recoil_pose(style, style.contact(), 1.0);
            assert!(p.length() < 1e-4 && q.angle_between(Quat::IDENTITY) < 1e-3);
            // Thrown up and back from where it met the guard.
            let (start, _) = recoil_pose(style, style.contact(), 0.0);
            let (out, _) = recoil_pose(style, style.contact(), 0.1);
            assert!(out.y > start.y && out.z > start.z);
        }
    }

    const ALL: [Swing; 12] = [
        Swing::Jab,
        Swing::Chop,
        Swing::Overhead,
        Swing::Slash,
        Swing::SlashBack,
        Swing::Heavy,
        Swing::Dig,
        Swing::Thrust,
        Swing::Lunge,
        Swing::Spin,
        Swing::Smash,
        Swing::Slam,
    ];

    fn pitch(q: Quat) -> f32 {
        q.to_euler(EulerRot::XYZ).0
    }

    fn yaw(q: Quat) -> f32 {
        q.to_euler(EulerRot::XYZ).1
    }

    /// The angle each swing drives along: down for jabs and picks, across
    /// (toward the middle) for the axe. Smaller = further into the strike.
    fn drive(s: Swing, t: f32) -> f32 {
        let (p, q) = s.pose(t);
        match s {
            Swing::Thrust | Swing::Lunge => p.z,
            Swing::Chop | Swing::Slash | Swing::Spin => -yaw(q),
            Swing::SlashBack => yaw(q),
            _ => pitch(q),
        }
    }

    #[test]
    fn swings_start_and_end_at_rest() {
        for s in ALL {
            for t in [0.0, 1.0] {
                let (p, q) = s.pose(t);
                assert!(p.length() < 1e-5 && q.angle_between(Quat::IDENTITY) < 1e-5, "{s:?} at {t}");
                let (a, b) = (sample(s.body_keys(), t), HOLD);
                assert!(a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-5), "{s:?} body at {t}");
            }
        }
    }

    #[test]
    fn keys_are_in_order() {
        for s in ALL {
            let k = s.keys();
            assert!(k.windows(2).all(|w| w[0].t < w[1].t), "{s:?}");
            assert!(s.contact() > 0.0 && s.contact() < 1.0);
            // The body's keys share the hand's timing.
            let b = s.body_keys();
            assert_eq!(k.len(), b.len(), "{s:?}");
            assert!(k.iter().zip(b).all(|(a, b)| a.t == b.t), "{s:?}");
        }
    }

    #[test]
    fn the_blow_lands_at_the_deepest_point_of_the_strike() {
        // The tool is furthest into its strike exactly at contact: the
        // moment the hit is counted is the moment it looks like it hits.
        for s in ALL {
            let deepest = (0..=1000).map(|i| i as f32 / 1000.0).min_by(|a, b| drive(s, *a).total_cmp(&drive(s, *b))).unwrap();
            assert!((deepest - s.contact()).abs() < 0.002, "{s:?}: deepest at {deepest}, blow at {}", s.contact());
        }
    }

    #[test]
    fn strikes_speed_up_into_contact() {
        for s in ALL {
            let c = s.contact();
            let speed = |t: f32| (drive(s, t) - drive(s, t - 0.01)).abs();
            assert!(speed(c) > speed(c - 0.08), "{s:?} should hit hardest at contact");
            // Winding up is slower than the strike.
            assert!(speed(c) > 2.0 * speed(0.3), "{s:?}");
        }
    }

    #[test]
    fn pick_swings_down_and_axe_swings_across() {
        let windup = 0.42;
        // The pick comes from high above straight down: little turn, a big drop.
        let (p0, q0) = Swing::Overhead.pose(windup);
        let (p1, q1) = Swing::Overhead.pose(Swing::Overhead.contact());
        assert!((yaw(q0) - yaw(q1)).abs() < 0.25);
        assert!(p0.y - p1.y > 0.2 && pitch(q0) - pitch(q1) > 1.8);
        // The axe comes across flat: a wide sweep, hardly any drop.
        let (p0, q0) = Swing::Chop.pose(windup);
        let (p1, q1) = Swing::Chop.pose(Swing::Chop.contact());
        assert!(yaw(q1) - yaw(q0) > 2.0);
        assert!(p0.x - p1.x > 0.3 && (p0.y - p1.y).abs() < 0.08);
        // The body does the same: the axe twists the torso across, the pick
        // raises the arm high and brings it down.
        let (a, b) = (Swing::Chop.limbs(windup), Swing::Chop.limbs(Swing::Chop.contact()));
        assert!(b.twist - a.twist > 1.0 && b.yaw - a.yaw > 1.2 && (b.shoulder - a.shoulder).abs() < 0.3);
        let (a, b) = (Swing::Overhead.limbs(windup), Swing::Overhead.limbs(Swing::Overhead.contact()));
        assert!(a.shoulder - b.shoulder > 1.2 && (b.twist - a.twist).abs() < 0.4);
    }

    #[test]
    fn sword_cuts_down_and_across_quicker_than_the_axe() {
        let (p0, q0) = Swing::Slash.pose(0.38);
        let (p1, q1) = Swing::Slash.pose(Swing::Slash.contact());
        // Across (a big turn) and down (a drop), not flat like the axe.
        assert!(yaw(q1) - yaw(q0) > 1.5 && p0.y - p1.y > 0.15 && pitch(q0) - pitch(q1) > 0.8);
        assert!(Swing::Slash.period() < Swing::Chop.period());
        // The guard holds the blade up and across.
        let (_, g) = guard_pose();
        assert!(yaw(g) > 0.8);
        let l = Limbs::hold().lerp(Limbs::guard(), 1.0);
        assert_eq!(l, Limbs::guard());
    }

    #[test]
    fn combo_cuts_go_opposite_ways_and_the_heavy_comes_down() {
        // The second cut sweeps back the other way.
        let across = |s: Swing| yaw(s.pose(s.contact()).1) - yaw(s.pose(0.37).1);
        assert!(across(Swing::Slash) > 1.0 && across(Swing::SlashBack) < -1.0);
        // The heavy: raised high, then a big drop; slower than a light cut.
        let (p0, q0) = Swing::Heavy.pose(HEAVY_WINDUP);
        let (p1, q1) = Swing::Heavy.pose(Swing::Heavy.contact());
        assert!(p0.y - p1.y > 0.25 && pitch(q0) - pitch(q1) > 2.0);
        assert!(Swing::Heavy.period() > Swing::Slash.period() * 1.5);
        // Charging holds the arm on the way to the wind-up, ending there.
        assert_eq!(Swing::Heavy.windup(), HEAVY_WINDUP);
        assert_eq!(charge_pose(Swing::Heavy, 1.0), Swing::Heavy.pose(HEAVY_WINDUP));
        assert_eq!(charge_pose(Swing::Heavy, 0.0), Swing::Heavy.pose(0.0));
        assert!(Swing::Heavy.fights() && Swing::SlashBack.fights() && !Swing::Chop.fights());
    }

    #[test]
    fn weapon_moves_go_their_own_ways() {
        // Stabs go straight out ahead, hardly turning.
        for s in [Swing::Thrust, Swing::Lunge] {
            let (p0, q0) = s.pose(s.windup());
            let (p1, q1) = s.pose(s.contact());
            assert!(p0.z - p1.z > 0.25 && (yaw(q1) - yaw(q0)).abs() < 0.4, "{s:?}");
        }
        assert!(Swing::Lunge.period() > Swing::Thrust.period() * 1.5);
        // The spin sweeps wider than the chop; the slam drops further than the smash.
        let sweep = |s: Swing| yaw(s.pose(s.contact()).1) - yaw(s.pose(s.windup()).1);
        assert!(sweep(Swing::Spin) > sweep(Swing::Chop));
        let drop = |s: Swing| pitch(s.pose(s.windup()).1) - pitch(s.pose(s.contact()).1);
        assert!(drop(Swing::Slam) > drop(Swing::Smash) && drop(Swing::Smash) > 1.8);
        assert!(Swing::Thrust.fights() && Swing::Slam.fights() && !Swing::Dig.fights());
    }

    #[test]
    fn heavy_tools_bite_and_hold() {
        // After the hit the head stays near where it struck for a beat
        // before it comes back: chunky, not a bounce straight back to rest.
        for s in [Swing::Chop, Swing::Overhead] {
            let c = s.contact();
            let near = (drive(s, c + 0.15) - drive(s, c)).abs();
            let back = (drive(s, 0.0) - drive(s, c)).abs();
            assert!(near < back * 0.25, "{s:?}");
        }
    }

    #[test]
    fn one_blow_per_swing() {
        for s in ALL {
            let mut n = 0;
            let mut t = 0.0;
            while t < 1.0 {
                let next = t + 1.0 / 60.0 / s.period();
                n += lands(s, t, next) as u32;
                t = next;
            }
            assert_eq!(n, 1, "{s:?}");
        }
    }

    #[test]
    fn breaking_takes_about_as_long_as_before() {
        // Log with the stone axe: 2.5 hardness / 4 speed = 0.625 s.
        let s = Swing::Chop;
        let seconds = 0.625;
        let blows = (1.0 / blow_share(s, seconds)).ceil();
        let time = (blows - 1.0) * s.period() + s.contact() * s.period();
        assert!((time - seconds).abs() < 0.25, "{time}");
        assert_eq!(blow_share(s, 0.0), 1.0);
    }

    #[test]
    fn drawing_starts_and_ends_at_rest_and_swaps_at_the_sheath() {
        for stow in [Stow::Hip, Stow::Back] {
            for drawing in [true, false] {
                for t in [0.0, 1.0] {
                    let (p, r) = draw_pose(stow, drawing, t);
                    assert!(p.length() < 1e-5 && r.angle_between(Quat::IDENTITY) < 1e-4, "{stow:?} {drawing} {t}");
                    assert_eq!(draw_limbs(stow, drawing, t), Limbs::hold(), "{stow:?} {drawing} {t}");
                }
            }
            // The hand is furthest from rest when the weapon changes hands.
            let at = |t: f32| draw_pose(stow, true, t).0.length();
            assert!(at(DRAW_SWAP) > at(0.2) && at(DRAW_SWAP) > at(0.9));
        }
        assert!(!weapon_out(true, DRAW_SWAP - 0.01) && weapon_out(true, DRAW_SWAP));
        assert!(weapon_out(false, 1.0 - DRAW_SWAP - 0.01) && !weapon_out(false, 1.0 - DRAW_SWAP + 0.01));
        // Putting away runs the draw backwards.
        assert_eq!(draw_pose(Stow::Hip, false, 0.3), draw_pose(Stow::Hip, true, 0.7));
    }

    #[test]
    fn long_weapons_go_on_the_back() {
        assert_eq!(Stow::of(3), Stow::Hip);
        assert_eq!(Stow::of(2), Stow::Hip);
        assert_eq!(Stow::of(4), Stow::Back);
    }
}

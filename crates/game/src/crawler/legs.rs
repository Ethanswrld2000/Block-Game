//! Legs that find their own footing (pure). Each leg has a resting spot
//! beside the body; when the body has moved on far enough that its foot
//! trails, the leg lifts and steps to the nearest solid surface by where it
//! wants to be (`foothold`), arcing up off the surface on the way. A leg only
//! lifts while the legs beside it and across from it are down, which gives the
//! rippling wave walk of a spider without scripting it. Joints come from
//! two-bone IK with a tarsus that meets the ground steeply (`joints`).

use bevy::math::{IVec3, Quat, Vec3};

/// One leg's build, in the body's frame (x right, y up, -z forward).
#[derive(Debug, Clone, Copy)]
pub struct LegSpec {
    /// Where it joins the body.
    pub hip: Vec3,
    /// Where its foot rests when the body stands still.
    pub rest: Vec3,
    /// Segment lengths: hip to knee, knee to ankle, ankle to foot.
    pub femur: f32,
    pub tibia: f32,
    pub tarsus: f32,
}

impl LegSpec {
    pub fn reach(&self) -> f32 {
        self.femur + self.tibia + self.tarsus
    }
}

/// How a body steps.
#[derive(Debug, Clone, Copy)]
pub struct Gait {
    /// A foot this far from where it wants to be steps.
    pub stride: f32,
    /// Seconds a step takes.
    pub time: f32,
    /// How high a foot lifts off the surface mid-step.
    pub lift: f32,
}

/// One leg's state, in world space.
#[derive(Debug, Clone, Copy)]
pub struct Leg {
    /// Where the foot is now.
    pub foot: Vec3,
    /// The step under way: from, to, the surface's normal at `to`, and progress (>= 1 = down).
    from: Vec3,
    to: Vec3,
    pub normal: Vec3,
    t: f32,
    /// Is the foot on something (false = no surface in reach, it dangles)?
    pub gripping: bool,
}

impl Leg {
    pub fn new(at: Vec3, normal: Vec3) -> Self {
        Self { foot: at, from: at, to: at, normal, t: 1.0, gripping: true }
    }

    pub fn down(&self) -> bool {
        self.t >= 1.0
    }

    /// Lift the foot towards `to` (on a surface facing `normal`).
    fn lift(&mut self, to: Vec3, normal: Vec3, gripping: bool) {
        self.from = self.foot;
        self.to = to;
        self.normal = normal;
        self.t = 0.0;
        self.gripping = gripping;
    }
}

/// A body's place and turn: up = `rot * Y`, forward = `rot * -Z`.
#[derive(Debug, Clone, Copy)]
pub struct Frame {
    pub pos: Vec3,
    pub rot: Quat,
}

impl Frame {
    pub fn at(&self, local: Vec3) -> Vec3 {
        self.pos + self.rot * local
    }

    pub fn up(&self) -> Vec3 {
        self.rot * Vec3::Y
    }
}

/// The turn of a body standing on a surface facing `up`, heading `fwd`
/// (bent onto the surface; `fallback` if `fwd` points along `up`).
pub fn facing(up: Vec3, fwd: Vec3, fallback: Vec3) -> Quat {
    let up = up.normalize_or(Vec3::Y);
    let flat = |v: Vec3| v - up * v.dot(up);
    let f = [fwd, fallback, Vec3::NEG_Z, Vec3::X].into_iter().map(flat).find(|v| v.length_squared() > 1e-4).unwrap_or(Vec3::NEG_Z).normalize();
    let right = f.cross(up);
    Quat::from_mat3(&bevy::math::Mat3::from_cols(right, up, -f)).normalize()
}

/// Which legs a leg waits for: the ones before and after it on its side
/// and the one across. Legs are listed left side front to back, then right.
pub fn waits_for(i: usize, count: usize) -> impl Iterator<Item = usize> {
    let side = count / 2;
    let (s, k) = (i / side, i % side);
    let across = (1 - s) * side + k;
    let before = (k > 0).then(|| s * side + k - 1);
    let after = (k + 1 < side).then(|| s * side + k + 1);
    [Some(across), before, after].into_iter().flatten()
}

/// Where a foot can go near `ideal` on a body whose up is `up`: straight
/// down onto a surface first, else the closest point on any solid block
/// round it. The point and the surface's normal, or `None` with nothing in
/// `reach`.
pub fn foothold(solid: &impl Fn(i32, i32, i32) -> bool, ideal: Vec3, up: Vec3, reach: f32) -> Option<(Vec3, Vec3)> {
    if let Some(hit) = ray(solid, ideal + up * 0.6, -up, 1.4) {
        return Some(hit);
    }
    let c = IVec3::new(ideal.x.floor() as i32, ideal.y.floor() as i32, ideal.z.floor() as i32);
    if solid(c.x, c.y, c.z) {
        // The spot is buried: out onto the nearest face of its block that opens onto air.
        return open_face(solid, c, ideal).filter(|(d, ..)| *d <= reach).map(|(_, p, n)| (p, n));
    }
    let mut best: Option<(f32, Vec3, Vec3)> = None;
    for x in -1..=1 {
        for y in -1..=1 {
            for z in -1..=1 {
                let b = c + IVec3::new(x, y, z);
                if !solid(b.x, b.y, b.z) {
                    continue;
                }
                let lo = b.as_vec3();
                let p = ideal.clamp(lo, lo + Vec3::ONE);
                let d = p.distance(ideal);
                if d <= reach && best.is_none_or(|(bd, ..)| d < bd) {
                    // The face it's on: the axis it's pushed out furthest along.
                    let off = ideal - (lo + Vec3::splat(0.5));
                    let a = off.abs();
                    let n = if a.x >= a.y && a.x >= a.z {
                        Vec3::X * off.x.signum()
                    } else if a.y >= a.z {
                        Vec3::Y * off.y.signum()
                    } else {
                        Vec3::Z * off.z.signum()
                    };
                    best = Some((d, p, n));
                }
            }
        }
    }
    best.map(|(_, p, n)| (p, n))
}

/// The nearest face of block `b` (which holds `p`) that opens onto air: its
/// distance from `p`, the point on it, and its normal.
fn open_face(solid: &impl Fn(i32, i32, i32) -> bool, b: IVec3, p: Vec3) -> Option<(f32, Vec3, Vec3)> {
    let lo = b.as_vec3();
    let mut best: Option<(f32, Vec3, Vec3)> = None;
    for d in super::path::FACES {
        let n = b + d;
        if solid(n.x, n.y, n.z) {
            continue;
        }
        let dv = d.as_vec3();
        // Distance to that face along its axis, and the point on it.
        let (dist, q) = match d {
            IVec3 { x: 1, .. } => (lo.x + 1.0 - p.x, Vec3::new(lo.x + 1.0, p.y, p.z)),
            IVec3 { x: -1, .. } => (p.x - lo.x, Vec3::new(lo.x, p.y, p.z)),
            IVec3 { y: 1, .. } => (lo.y + 1.0 - p.y, Vec3::new(p.x, lo.y + 1.0, p.z)),
            IVec3 { y: -1, .. } => (p.y - lo.y, Vec3::new(p.x, lo.y, p.z)),
            IVec3 { z: 1, .. } => (lo.z + 1.0 - p.z, Vec3::new(p.x, p.y, lo.z + 1.0)),
            _ => (p.z - lo.z, Vec3::new(p.x, p.y, lo.z)),
        };
        if best.is_none_or(|(bd, ..)| dist < bd) {
            best = Some((dist, q, dv));
        }
    }
    best
}

/// The first solid block along a ray (grid walk): where it's met and the face's normal.
pub fn ray(solid: &impl Fn(i32, i32, i32) -> bool, from: Vec3, dir: Vec3, len: f32) -> Option<(Vec3, Vec3)> {
    let dir = dir.normalize_or_zero();
    if dir == Vec3::ZERO {
        return None;
    }
    let mut c = IVec3::new(from.x.floor() as i32, from.y.floor() as i32, from.z.floor() as i32);
    if solid(c.x, c.y, c.z) {
        return None;
    }
    let step = IVec3::new(dir.x.signum() as i32, dir.y.signum() as i32, dir.z.signum() as i32);
    let next = |p: f32, d: f32, c: i32| if d > 0.0 { (c as f32 + 1.0 - p) / d } else if d < 0.0 { (c as f32 - p) / d } else { f32::INFINITY };
    let mut t_max = Vec3::new(next(from.x, dir.x, c.x), next(from.y, dir.y, c.y), next(from.z, dir.z, c.z));
    let t_delta = Vec3::new(1.0 / dir.x.abs(), 1.0 / dir.y.abs(), 1.0 / dir.z.abs());
    loop {
        let (t, axis) = if t_max.x <= t_max.y && t_max.x <= t_max.z {
            (t_max.x, 0)
        } else if t_max.y <= t_max.z {
            (t_max.y, 1)
        } else {
            (t_max.z, 2)
        };
        if t > len {
            return None;
        }
        let mut n = Vec3::ZERO;
        match axis {
            0 => {
                c.x += step.x;
                t_max.x += t_delta.x;
                n.x = -step.x as f32;
            }
            1 => {
                c.y += step.y;
                t_max.y += t_delta.y;
                n.y = -step.y as f32;
            }
            _ => {
                c.z += step.z;
                t_max.z += t_delta.z;
                n.z = -step.z as f32;
            }
        }
        if solid(c.x, c.y, c.z) {
            return Some((from + dir * t, n));
        }
    }
}

/// Move every leg on by `dt` for a body at `frame` going at `vel`.
pub fn step(legs: &mut [Leg], specs: &[LegSpec], frame: Frame, vel: Vec3, gait: Gait, dt: f32, solid: &impl Fn(i32, i32, i32) -> bool) {
    let up = frame.up();
    let n = legs.len();
    for i in 0..n {
        let spec = specs[i];
        let leg = &mut legs[i];
        if !leg.down() {
            leg.t = (leg.t + dt / gait.time).min(1.0);
            let e = leg.t * leg.t * (3.0 - 2.0 * leg.t);
            let arc = (leg.t * std::f32::consts::PI).sin() * gait.lift;
            leg.foot = leg.from.lerp(leg.to, e) + (leg.normal + up).normalize_or(up) * arc;
            continue;
        }
        // Aim a little ahead of the body, so a step lands where the body is going.
        let ideal = frame.at(spec.rest) + vel * gait.time * 0.6;
        let hip = frame.at(spec.hip);
        let reach = spec.reach();
        let far = leg.foot.distance(ideal);
        let strained = leg.foot.distance(hip) > reach * 0.97;
        // Way off (fell, or was thrown): put it straight there.
        if far > reach * 2.5 {
            let (to, normal, grip) = foothold(solid, ideal, up, reach * 0.5).map_or((ideal, up, false), |(p, n)| (p, n, true));
            *leg = Leg { gripping: grip, ..Leg::new(to, normal) };
            continue;
        }
        let wants = far > gait.stride || strained || !leg.gripping && far > gait.stride * 0.3;
        // Past its full reach it can't wait for its neighbours: it would stretch.
        let over = leg.foot.distance(hip) > reach;
        if !wants || !over && !waits_for(i, n).all(|o| legs[o].down()) {
            continue;
        }
        let leg = &mut legs[i];
        match foothold(solid, ideal, up, reach * 0.5) {
            Some((p, normal)) => leg.lift(p, normal, true),
            None => leg.lift(ideal, up, false),
        }
    }
}

/// Legs of a body in the air (falling, leaping, thrown): nothing to stand
/// on, so each foot swings in towards a bent hanging spot under its hip.
pub fn dangle(legs: &mut [Leg], specs: &[LegSpec], frame: Frame, dt: f32) {
    let k = 1.0 - (-14.0 * dt).exp();
    for (leg, spec) in legs.iter_mut().zip(specs) {
        let hang = frame.at(spec.hip.lerp(spec.rest, 0.75));
        let foot = leg.foot.lerp(hang, k);
        *leg = Leg { gripping: false, ..Leg::new(foot, frame.up()) };
    }
}

/// Hip, knee, ankle and foot of a leg from `hip` to `foot` on a body whose up
/// is `up`: the knee bows up high over the hip, the tarsus comes down onto the
/// foot steeply from the body's side.
/// Every bone keeps its length: a foot out of reach is drawn at the end of the
/// straightened leg, never with a stretched bone.
pub fn joints(spec: &LegSpec, hip: Vec3, foot: Vec3, up: Vec3) -> [Vec3; 4] {
    let reach = spec.reach() * 0.999;
    let foot = hip + (foot - hip).clamp_length_max(reach);
    let out = {
        let d = foot - hip;
        (d - up * d.dot(up)).normalize_or(Vec3::X)
    };
    let mut ankle = foot + (up * 0.85 - out * 0.35).normalize() * spec.tarsus;
    if ankle.distance(hip) > (spec.femur + spec.tibia) * 0.999 {
        // Too far for the steep tarsus: point it back at the hip instead.
        ankle = foot + (hip - foot).normalize_or(up) * spec.tarsus;
    }
    let knee = two_bone(hip, ankle, spec.femur, spec.tibia, up + out * 0.2);
    [hip, knee, ankle, foot]
}

/// The middle joint of a two-bone chain from `a` to `c` (bones `la`, `lb`),
/// bent towards `pole`. Out of reach: the chain points straight at `c`.
pub fn two_bone(a: Vec3, c: Vec3, la: f32, lb: f32, pole: Vec3) -> Vec3 {
    let d = c - a;
    let dir = d.normalize_or(Vec3::X);
    let len = d.length().clamp((la - lb).abs() + 1e-4, la + lb - 1e-4);
    let cos = ((la * la + len * len - lb * lb) / (2.0 * la * len)).clamp(-1.0, 1.0);
    let sin = (1.0 - cos * cos).sqrt();
    let side = pole - dir * pole.dot(dir);
    let side = side.try_normalize().unwrap_or_else(|| dir.any_orthonormal_vector());
    a + dir * la * cos + side * la * sin
}

#[cfg(test)]
mod tests {
    use super::*;

    fn floor(_: i32, y: i32, _: i32) -> bool {
        y < 0
    }

    #[test]
    fn two_bone_keeps_its_lengths() {
        let (a, c) = (Vec3::ZERO, Vec3::new(1.2, -0.3, 0.4));
        let k = two_bone(a, c, 0.8, 0.9, Vec3::Y);
        assert!((k.distance(a) - 0.8).abs() < 1e-4);
        assert!((k.distance(c) - 0.9).abs() < 1e-4);
        assert!(k.y > 0.0, "bends towards the pole");
    }

    #[test]
    fn foothold_lands_on_the_floor_or_the_nearest_wall() {
        let (p, n) = foothold(&floor, Vec3::new(0.5, 0.3, 0.5), Vec3::Y, 1.0).unwrap();
        assert!((p.y - 0.0).abs() < 1e-4 && n == Vec3::Y);
        // Off a ledge: nothing below, but the ledge's side is right there.
        let ledge = |x: i32, y: i32, _: i32| y < 0 && x < 0;
        let (p, n) = foothold(&ledge, Vec3::new(0.3, 0.1, 0.5), Vec3::Y, 1.0).unwrap();
        assert!(p.x.abs() < 1e-4 && n == Vec3::X, "{p} {n}");
        assert!(foothold(&|_, _, _| false, Vec3::ZERO, Vec3::Y, 1.0).is_none());
    }

    #[test]
    fn a_foot_is_never_set_inside_a_block() {
        // Solid below y 1: the ideal spot is buried in the floor.
        let ground = |_: i32, y: i32, _: i32| y < 1;
        let (p, n) = foothold(&ground, Vec3::new(0.5, 0.2, 0.5), Vec3::Y, 1.0).unwrap();
        assert!((p.y - 1.0).abs() < 1e-4 && n == Vec3::Y, "{p} {n}");
    }

    #[test]
    fn bones_never_stretch() {
        let spec = LegSpec { hip: Vec3::ZERO, rest: Vec3::new(0.6, -0.3, 0.0), femur: 0.4, tibia: 0.45, tarsus: 0.3 };
        let hip = Vec3::new(0.0, 0.3, 0.0);
        for foot in [Vec3::new(5.0, 0.0, 0.0), Vec3::new(0.0, -4.0, 0.0), Vec3::new(1.0, 0.3, 0.0), Vec3::new(0.5, 0.0, 0.6)] {
            let j = joints(&spec, hip, foot, Vec3::Y);
            assert!(j[0].distance(j[1]) <= spec.femur + 1e-3, "femur {foot}");
            assert!(j[1].distance(j[2]) <= spec.tibia + 1e-3, "tibia {foot}: {}", j[1].distance(j[2]));
            assert!(j[2].distance(j[3]) <= spec.tarsus + 1e-3, "tarsus {foot}");
        }
    }

    #[test]
    fn a_foot_left_far_behind_steps_at_once() {
        let spec = LegSpec { hip: Vec3::ZERO, rest: Vec3::new(0.5, -0.3, 0.0), femur: 0.4, tibia: 0.4, tarsus: 0.25 };
        let specs = vec![spec; 8];
        let frame = Frame { pos: Vec3::new(0.5, 0.3, 0.5), rot: Quat::IDENTITY };
        let mut legs: Vec<Leg> = specs.iter().map(|s| Leg::new(frame.at(s.rest) - Vec3::Y * 0.3, Vec3::Y)).collect();
        // Every neighbour mid-step, and leg 0 trailing past its reach.
        for l in legs.iter_mut().skip(1) {
            l.t = 0.5;
        }
        legs[0].foot = frame.pos + Vec3::new(-1.6, -0.3, 0.0);
        let gait = Gait { stride: 0.3, time: 0.12, lift: 0.15 };
        step(&mut legs, &specs, frame, Vec3::ZERO, gait, 1.0 / 60.0, &floor);
        assert!(!legs[0].down(), "lifted without waiting");
    }

    #[test]
    fn neighbours_wait_for_each_other() {
        let w: Vec<usize> = waits_for(0, 8).collect();
        assert_eq!(w, vec![4, 1]);
        let w: Vec<usize> = waits_for(6, 8).collect();
        assert_eq!(w, vec![2, 5, 7]);
    }

    #[test]
    fn walking_legs_follow_and_never_all_lift() {
        let specs: Vec<LegSpec> = (0..8)
            .map(|i| {
                let (s, k) = (if i < 4 { -1.0 } else { 1.0 }, (i % 4) as f32);
                LegSpec { hip: Vec3::new(s * 0.1, 0.0, -0.15 + k * 0.1), rest: Vec3::new(s * 0.6, -0.3, -0.5 + k * 0.33), femur: 0.4, tibia: 0.4, tarsus: 0.25 }
            })
            .collect();
        let mut frame = Frame { pos: Vec3::new(0.5, 0.3, 0.5), rot: Quat::IDENTITY };
        let mut legs: Vec<Leg> = specs.iter().map(|s| Leg::new(frame.at(s.rest) - Vec3::Y * 0.3, Vec3::Y)).collect();
        let gait = Gait { stride: 0.3, time: 0.12, lift: 0.15 };
        let vel = Vec3::NEG_Z * 2.0;
        for _ in 0..300 {
            frame.pos += vel / 60.0;
            step(&mut legs, &specs, frame, vel, gait, 1.0 / 60.0, &floor);
            assert!(legs.iter().filter(|l| l.down()).count() >= 4, "at most half the legs up at once");
        }
        for (l, s) in legs.iter().zip(&specs) {
            assert!(l.foot.distance(frame.at(s.rest)) < 1.0, "legs kept up with the body");
            assert!(l.foot.y > -0.01, "feet stay on the floor's top or above it");
        }
    }

    #[test]
    fn facing_lies_on_the_surface() {
        let q = facing(Vec3::X, Vec3::new(0.0, 1.0, 0.0), Vec3::NEG_Z);
        assert!((q * Vec3::Y - Vec3::X).length() < 1e-4);
        assert!((q * Vec3::NEG_Z - Vec3::Y).length() < 1e-4);
    }
}

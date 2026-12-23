//! The void prism's pure rules: where it hovers, how it charges, fires and
//! cools, how its beam swings after you and whether it touches you. No Bevy
//! systems.

use bevy::math::Vec3;
use serde::Deserialize;

/// The prism kind (`assets/data/prism.ron`).
#[derive(Deserialize, Debug, Clone)]
pub struct PrismKind {
    pub name: String,
    /// Off: it never comes on the plane and the dev key does nothing.
    pub enabled: bool,
    pub threat: u8,
    pub most: u32,
    pub again: f32,
    pub width: f32,
    pub height: f32,
    pub health: f32,
    pub xp: f32,
    pub range: f32,
    pub hover: f32,
    pub speed: f32,
    pub near: f32,
    pub far: f32,
    pub rest: f32,
    pub charge: f32,
    pub fire: f32,
    pub cool: f32,
    pub beam_radius: f32,
    pub beam_range: f32,
    pub beam_dps: f32,
    pub track: f32,
    pub body_color: (f32, f32, f32),
    pub seam_color: (f32, f32, f32),
    pub beam_core: (f32, f32, f32),
    pub beam_glow: (f32, f32, f32),
}

pub fn load(text: &str) -> Result<PrismKind, String> {
    ron::from_str(text).map_err(|e| e.to_string())
}

/// How fast the aim follows you while it charges, as a multiple of `track`.
const CHARGE_TRACK: f32 = 6.0;
/// How fast it drifts round you while it waits, radians per second.
const ORBIT_RATE: f32 = 0.12;
/// Your eye height over your feet (where it sinks to while cooling, and where it aims).
pub const EYE: f32 = 1.6;

/// What the prism is up to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Hovering off from you, drifting round, waiting for its next shot.
    Drift,
    /// Still, glowing brighter, aim locked on you.
    Charge,
    /// The beam is out, swinging slowly after you.
    Fire,
    /// Spent: sinks to your eye height and hangs there.
    Cool,
}

/// Something worth a sound.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Charge,
    Fire,
    Cool,
}

#[derive(Debug, Clone)]
pub struct Prism {
    pub pos: Vec3,
    pub mode: Mode,
    /// Seconds left in this mode.
    pub timer: f32,
    /// The way it aims (unit).
    pub aim: Vec3,
    pub health: f32,
    /// Health and damage scale.
    pub boost: f32,
    /// Angle round you it hovers at (radians, from +x towards +z).
    pub orbit: f32,
    pub age: f32,
}

impl Prism {
    pub fn new(k: &PrismKind, pos: Vec3, boost: f32, orbit: f32) -> Self {
        Self { pos, mode: Mode::Drift, timer: k.rest * 0.5, aim: Vec3::NEG_Z, health: k.health * boost, boost, orbit, age: 0.0 }
    }

    pub fn firing(&self) -> bool {
        self.mode == Mode::Fire
    }

    /// Damage per second the beam does to you.
    pub fn dps(&self, k: &PrismKind) -> f32 {
        k.beam_dps * self.boost
    }

    /// Take a blow; true if it breaks.
    pub fn hit(&mut self, damage: f32) -> bool {
        self.health -= damage;
        self.health <= 0.0
    }

    /// One step. `you` is your feet (None when it can't see you: flying, dead);
    /// `solid` says whether a point is inside a block.
    pub fn step(&mut self, k: &PrismKind, dt: f32, you: Option<Vec3>, solid: impl Fn(Vec3) -> bool) -> Option<Event> {
        self.age += dt;
        let Some(you) = you else {
            // Nobody to shoot: the beam goes out and it waits.
            if self.mode != Mode::Drift {
                self.mode = Mode::Drift;
                self.timer = k.rest;
            }
            return None;
        };
        let eye = you + Vec3::Y * EYE;
        let to_you = (eye - self.pos).normalize_or(Vec3::NEG_Z);
        self.timer -= dt;
        let mut event = None;
        match self.mode {
            Mode::Drift => {
                self.orbit += ORBIT_RATE * dt;
                let spot = you + Vec3::new(self.orbit.cos(), 0.0, self.orbit.sin()) * k.range + Vec3::Y * k.hover;
                self.glide(spot, k.speed, dt, &solid);
                self.aim = turn_toward(self.aim, to_you, (k.track * CHARGE_TRACK).to_radians() * dt);
                if self.timer <= 0.0 && self.pos.distance(eye) <= k.beam_range {
                    self.mode = Mode::Charge;
                    self.timer = k.charge;
                    event = Some(Event::Charge);
                }
            }
            Mode::Charge => {
                self.aim = turn_toward(self.aim, to_you, (k.track * CHARGE_TRACK).to_radians() * dt);
                if self.timer <= 0.0 {
                    self.mode = Mode::Fire;
                    self.timer = k.fire;
                    event = Some(Event::Fire);
                }
            }
            Mode::Fire => {
                self.aim = turn_toward(self.aim, to_you, k.track.to_radians() * dt);
                if self.timer <= 0.0 {
                    self.mode = Mode::Cool;
                    self.timer = k.cool;
                    event = Some(Event::Cool);
                }
            }
            Mode::Cool => {
                let spot = Vec3::new(self.pos.x, eye.y, self.pos.z);
                self.glide(spot, k.speed, dt, &solid);
                if self.timer <= 0.0 {
                    self.mode = Mode::Drift;
                    self.timer = k.rest;
                    // Carry on round you from where it is now.
                    let off = self.pos - you;
                    self.orbit = off.z.atan2(off.x);
                }
            }
        }
        event
    }

    /// Move towards `spot` at up to `speed`, not into blocks.
    fn glide(&mut self, spot: Vec3, speed: f32, dt: f32, solid: &impl Fn(Vec3) -> bool) {
        let d = spot - self.pos;
        let step = d.clamp_length_max(speed * dt);
        let next = self.pos + step;
        if !solid(next) {
            self.pos = next;
        }
    }
}

/// `from` turned towards `to` by at most `max` radians (both unit).
pub fn turn_toward(from: Vec3, to: Vec3, max: f32) -> Vec3 {
    let angle = from.angle_between(to);
    if angle <= max || angle < 1e-5 {
        return to;
    }
    from.slerp(to, max / angle).normalize_or(to)
}

/// Does a beam from `origin` along `dir` (unit), `len` long and `radius` thick,
/// touch a standing body (feet `foot`, `height` tall, `body` wide)?
pub fn beam_touches(origin: Vec3, dir: Vec3, len: f32, radius: f32, foot: Vec3, height: f32, body: f32) -> bool {
    segment_gap(origin, origin + dir * len, foot, foot + Vec3::Y * height) <= radius + body
}

/// Closest distance between segments ab and cd.
fn segment_gap(a: Vec3, b: Vec3, c: Vec3, d: Vec3) -> f32 {
    let (u, v, w) = (b - a, d - c, a - c);
    let (uu, uv, vv, uw, vw) = (u.dot(u), u.dot(v), v.dot(v), u.dot(w), v.dot(w));
    let den = uu * vv - uv * uv;
    let mut s = if den > 1e-6 { ((uv * vw - vv * uw) / den).clamp(0.0, 1.0) } else { 0.0 };
    let mut t = if vv > 1e-6 { ((uv * s + vw) / vv).clamp(0.0, 1.0) } else { 0.0 };
    // t was clamped: find the best s for it again.
    if uu > 1e-6 {
        s = ((uv * t - uw) / uu).clamp(0.0, 1.0);
    }
    if vv > 1e-6 {
        t = ((uv * s + vw) / vv).clamp(0.0, 1.0);
    }
    ((a + u * s) - (c + v * t)).length()
}

/// Should another prism come? Threat level `threat`, `live` already about,
/// `since` seconds since the last one fell (None if none has).
pub fn due(k: &PrismKind, threat: u8, live: u32, since: Option<f32>) -> bool {
    k.enabled && threat >= k.threat && live < k.most && since.is_none_or(|s| s >= k.again)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind() -> PrismKind {
        load(include_str!("../../../../assets/data/prism.ron")).expect("prism.ron")
    }

    #[test]
    fn comes_only_once_the_threat_is_high_enough() {
        let mut k = kind();
        k.enabled = true;
        assert!(!due(&k, k.threat - 1, 0, None));
        assert!(due(&k, k.threat, 0, None));
        assert!(due(&k, 10, 0, None));
        assert!(!due(&k, 10, k.most, None));
        assert!(!due(&k, 10, 0, Some(k.again * 0.5)));
        assert!(due(&k, 10, 0, Some(k.again)));
    }

    #[test]
    fn never_comes_while_turned_off() {
        let mut k = kind();
        k.enabled = false;
        assert!(!due(&k, 10, 0, None));
    }

    #[test]
    fn waits_charges_fires_cools_and_waits_again() {
        let k = kind();
        let you = Vec3::ZERO;
        let mut p = Prism::new(&k, Vec3::new(k.range, k.hover, 0.0), 1.0, 0.0);
        let mut seen = Vec::new();
        for _ in 0..((k.rest + k.charge + k.fire + k.cool + k.rest) * 20.0) as usize {
            if let Some(e) = p.step(&k, 0.05, Some(you), |_| false) {
                seen.push(e);
            }
        }
        assert_eq!(&seen[..3], &[Event::Charge, Event::Fire, Event::Cool]);
        assert!(seen.len() >= 4, "it shoots again after resting: {seen:?}");
    }

    #[test]
    fn aims_at_you_while_charging_and_swings_slowly_while_firing() {
        let k = kind();
        let mut p = Prism::new(&k, Vec3::new(0.0, EYE, -14.0), 1.0, 0.0);
        p.mode = Mode::Charge;
        p.timer = 10.0;
        p.aim = Vec3::X;
        for _ in 0..40 {
            p.step(&k, 0.05, Some(Vec3::ZERO), |_| false);
        }
        assert!(p.aim.angle_between(Vec3::Z) < 0.01, "locked on: {:?}", p.aim);
        // Firing, you step far to the side: the beam lags behind.
        p.mode = Mode::Fire;
        p.timer = 10.0;
        let side = Vec3::new(8.0, 0.0, 0.0);
        p.step(&k, 0.1, Some(side), |_| false);
        let want = (side + Vec3::Y * EYE - p.pos).normalize();
        let turned = p.aim.angle_between(Vec3::Z);
        assert!((turned - (k.track * 0.1).to_radians()).abs() < 1e-3);
        assert!(p.aim.angle_between(want) > 0.2);
    }

    #[test]
    fn backs_off_as_you_come_close_and_hangs_low_after_firing() {
        let k = kind();
        let mut p = Prism::new(&k, Vec3::new(3.0, k.hover, 0.0), 1.0, 0.0);
        p.timer = 99.0;
        for _ in 0..200 {
            p.step(&k, 0.05, Some(Vec3::ZERO), |_| false);
        }
        assert!(p.pos.distance(Vec3::Y * k.hover) > k.range - 1.0);
        p.mode = Mode::Cool;
        p.timer = 99.0;
        for _ in 0..200 {
            p.step(&k, 0.05, Some(Vec3::ZERO), |_| false);
        }
        assert!((p.pos.y - EYE).abs() < 0.01);
    }

    #[test]
    fn never_moves_into_blocks() {
        let k = kind();
        let start = Vec3::new(10.0, 10.0, 0.0);
        let mut p = Prism::new(&k, start, 1.0, 0.0);
        p.step(&k, 0.1, Some(Vec3::ZERO), |_| true);
        assert_eq!(p.pos, start);
    }

    #[test]
    fn beam_touches_a_body_in_its_way_only() {
        let o = Vec3::new(0.0, 1.0, -20.0);
        assert!(beam_touches(o, Vec3::Z, 40.0, 1.0, Vec3::ZERO, 1.8, 0.3));
        // Stopped short by a wall.
        assert!(!beam_touches(o, Vec3::Z, 10.0, 1.0, Vec3::ZERO, 1.8, 0.3));
        // Off to the side, but within its width.
        assert!(beam_touches(o, Vec3::Z, 40.0, 1.0, Vec3::new(1.2, 0.0, 0.0), 1.8, 0.3));
        assert!(!beam_touches(o, Vec3::Z, 40.0, 1.0, Vec3::new(1.5, 0.0, 0.0), 1.8, 0.3));
        // Over your head.
        assert!(!beam_touches(Vec3::new(0.0, 4.0, -20.0), Vec3::Z, 40.0, 1.0, Vec3::ZERO, 1.8, 0.3));
    }

    #[test]
    fn breaks_when_its_health_runs_out() {
        let k = kind();
        let mut p = Prism::new(&k, Vec3::ZERO, 2.0, 0.0);
        assert!(!p.hit(k.health));
        assert!(p.hit(k.health));
    }
}

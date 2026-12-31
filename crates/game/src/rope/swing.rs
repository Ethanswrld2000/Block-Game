//! A body hanging from a rope or vine, as a pendulum (pure). Shared by
//! everything that swings: the player, a loose strand swinging back to rest,
//! and any creature that uses ropes (give it its own [`Feel`]: a gorilla
//! with `damping: 0.0` and a `release_boost`).
//!
//! The grip moves freely under gravity and a push, then is put back on the
//! sphere `length` round the anchor and loses the speed along the rope, so
//! the swing comes out of the numbers on its own: a longer rope swings
//! slower and wider and carries more speed at the bottom.

use bevy::math::Vec3;

/// How something swings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Feel {
    /// Pull down, blocks/s².
    pub gravity: f32,
    /// Share of speed lost per second (natural damping); 0 = none.
    pub damping: f32,
    /// Push (blocks/s²) from leaning the way you want to swing.
    pub pump: f32,
    /// Share of the push kept when it works against the way you're moving,
    /// so holding a direction builds the swing that way.
    pub against: f32,
    /// Extra share of sideways speed given when letting go (0 = none).
    pub release_boost: f32,
    /// Furthest the rope swings from hanging straight down, radians.
    pub max_angle: f32,
}

impl Feel {
    /// The player on a rope: gentle natural damping.
    pub const PLAYER: Feel = Feel { gravity: 30.0, damping: 0.3, pump: 10.0, against: 0.35, release_boost: 0.0, max_angle: 1.3 };
    /// A strand nobody holds, swinging back to rest.
    pub const LOOSE: Feel = Feel { gravity: 30.0, damping: 1.4, pump: 0.0, against: 0.0, release_boost: 0.0, max_angle: 1.3 };
}

/// One swinging grip on a rope.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Swing {
    /// Where the rope is tied (top of the strand).
    pub anchor: Vec3,
    /// From the anchor to the grip, blocks.
    pub length: f32,
    /// Where the hands hold on.
    pub grip: Vec3,
    /// The grip's velocity, blocks/s.
    pub vel: Vec3,
}

/// Longest step of the sum; longer frames are cut up.
const STEP: f32 = 1.0 / 120.0;

impl Swing {
    /// Take hold `length` down a rope tied at `anchor`, as near `at` as the
    /// rope reaches, moving at `vel` (the speed along the rope is lost).
    pub fn new(anchor: Vec3, length: f32, at: Vec3, vel: Vec3) -> Self {
        let mut s = Self { anchor, length: length.max(0.1), grip: at, vel };
        s.constrain(&Feel::PLAYER);
        s
    }

    /// Unit vector from the anchor to the grip.
    pub fn dir(&self) -> Vec3 {
        (self.grip - self.anchor).try_normalize().unwrap_or(Vec3::NEG_Y)
    }

    /// Angle from hanging straight down, radians.
    #[allow(dead_code)] // for creatures that swing
    pub fn angle(&self) -> f32 {
        self.dir().dot(Vec3::NEG_Y).clamp(-1.0, 1.0).acos()
    }

    /// Advance by `dt` seconds. `push` is the way the swinger leans (only its
    /// level part counts; longer than 1 is cut to 1).
    pub fn step(&mut self, dt: f32, push: Vec3, feel: &Feel) {
        let push = Vec3::new(push.x, 0.0, push.z).clamp_length_max(1.0);
        let steps = (dt / STEP).ceil().max(1.0) as usize;
        let h = dt / steps as f32;
        for _ in 0..steps {
            let flat = Vec3::new(self.vel.x, 0.0, self.vel.z);
            let with = if flat.dot(push) >= 0.0 { 1.0 } else { feel.against };
            let accel = Vec3::NEG_Y * feel.gravity + push * feel.pump * with;
            let dir = self.dir();
            self.vel += (accel - dir * accel.dot(dir)) * h;
            self.vel *= (-feel.damping * h).exp();
            // Round the sphere, keeping the speed (cutting the speed along the
            // rope off a straight step would damp the swing by itself).
            let speed = self.vel.length();
            self.grip += self.vel * h;
            if !self.constrain(feel)
                && let Some(v) = self.vel.try_normalize()
            {
                self.vel = v * speed;
            }
        }
    }

    /// The grip was moved (stopped by a wall): put it there, still on the rope.
    pub fn set_grip(&mut self, at: Vec3, feel: &Feel) {
        let moved = at - self.grip;
        self.grip = at;
        // Speed into what stopped it is gone.
        if let Some(n) = moved.try_normalize() {
            let into = self.vel.dot(n);
            if into < 0.0 {
                self.vel -= n * into;
            }
        }
        self.constrain(feel);
    }

    /// Velocity when letting go, with the feel's boost on the level part.
    pub fn release(&self, feel: &Feel) -> Vec3 {
        Vec3::new(self.vel.x * (1.0 + feel.release_boost), self.vel.y, self.vel.z * (1.0 + feel.release_boost))
    }

    /// Back onto the rope's sphere, within `max_angle`, and no speed along the
    /// rope. True if it was held at `max_angle`.
    fn constrain(&mut self, feel: &Feel) -> bool {
        let mut dir = self.dir();
        let angle = dir.dot(Vec3::NEG_Y).clamp(-1.0, 1.0).acos();
        let limited = angle > feel.max_angle;
        if limited {
            let flat = Vec3::new(dir.x, 0.0, dir.z).try_normalize().unwrap_or(Vec3::X);
            dir = flat * feel.max_angle.sin() - Vec3::Y * feel.max_angle.cos();
        }
        self.grip = self.anchor + dir * self.length;
        self.vel -= dir * self.vel.dot(dir);
        if limited {
            // At the limit, no speed further out along the swing.
            let out = Vec3::new(dir.x, 0.0, dir.z).try_normalize().unwrap_or(Vec3::X);
            let tangent = (out * feel.max_angle.cos() + Vec3::Y * feel.max_angle.sin()).normalize();
            let away = self.vel.dot(tangent);
            if away > 0.0 {
                self.vel -= tangent * away;
            }
        }
        limited
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(s: &mut Swing, secs: f32, push: Vec3, feel: &Feel) -> f32 {
        // Highest angle seen in the last half.
        let mut most = 0.0f32;
        let n = (secs * 60.0) as usize;
        for i in 0..n {
            s.step(1.0 / 60.0, push, feel);
            if i > n / 2 {
                most = most.max(s.angle());
            }
        }
        most
    }

    #[test]
    fn stays_on_the_rope() {
        let mut s = Swing::new(Vec3::ZERO, 5.0, Vec3::new(3.0, -3.0, 0.0), Vec3::ZERO);
        for _ in 0..600 {
            s.step(1.0 / 60.0, Vec3::X, &Feel::PLAYER);
            assert!(((s.grip - s.anchor).length() - 5.0).abs() < 1e-3);
            assert!(s.vel.dot(s.dir()).abs() < 1e-3);
        }
    }

    #[test]
    fn damping_settles_it() {
        let start = Vec3::new(4.0, -3.0, 0.0);
        let mut s = Swing::new(Vec3::ZERO, 5.0, start, Vec3::ZERO);
        let late = run(&mut s, 30.0, Vec3::ZERO, &Feel::PLAYER);
        assert!(late < 0.15, "still swinging {late}");
    }

    #[test]
    fn no_damping_keeps_swinging() {
        let feel = Feel { damping: 0.0, ..Feel::PLAYER };
        let mut s = Swing::new(Vec3::ZERO, 5.0, Vec3::new(4.0, -3.0, 0.0), Vec3::ZERO);
        let start = s.angle();
        let late = run(&mut s, 20.0, Vec3::ZERO, &feel);
        assert!((late - start).abs() < 0.05, "{start} -> {late}");
    }

    #[test]
    fn leaning_builds_the_swing() {
        let mut s = Swing::new(Vec3::ZERO, 5.0, Vec3::new(0.0, -5.0, 0.0), Vec3::ZERO);
        let most = run(&mut s, 12.0, Vec3::X, &Feel::PLAYER);
        assert!(most > 0.8, "only {most}");
        assert!(most <= Feel::PLAYER.max_angle + 1e-3);
    }

    #[test]
    fn longer_rope_is_faster_at_the_bottom() {
        let speed = |len: f32| {
            let a = 0.9f32;
            let mut s = Swing::new(Vec3::ZERO, len, Vec3::new(a.sin(), -a.cos(), 0.0) * len, Vec3::ZERO);
            let feel = Feel { damping: 0.0, ..Feel::PLAYER };
            (0..600).map(|_| {
                s.step(1.0 / 120.0, Vec3::ZERO, &feel);
                s.vel.length()
            }).fold(0.0f32, f32::max)
        };
        assert!(speed(8.0) > speed(3.0) * 1.4);
    }

    #[test]
    fn release_boosts_only_sideways() {
        let s = Swing { anchor: Vec3::ZERO, length: 4.0, grip: Vec3::new(0.0, -4.0, 0.0), vel: Vec3::new(6.0, 2.0, 0.0) };
        let feel = Feel { release_boost: 0.2, ..Feel::PLAYER };
        assert!(s.release(&feel).distance(Vec3::new(7.2, 2.0, 0.0)) < 1e-4);
        assert_eq!(s.release(&Feel::PLAYER), s.vel);
    }

    #[test]
    fn a_wall_stops_the_speed_into_it() {
        let mut s = Swing { anchor: Vec3::ZERO, length: 4.0, grip: Vec3::new(0.0, -4.0, 0.0), vel: Vec3::new(6.0, 0.0, 0.0) };
        s.set_grip(Vec3::new(-0.2, -4.0, 0.0), &Feel::PLAYER);
        assert!(s.vel.x.abs() < 1e-3);
    }
}

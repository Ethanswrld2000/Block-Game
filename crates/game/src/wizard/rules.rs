//! The eyeball wizard's pure rules: how it floats, keeps its distance, casts,
//! and where its meteor falls. No Bevy systems.
//!
//! Wander (drifts round where it came in) -> Stalk once it sees you (keeps
//! `keep_near`..`keep_far` away, sidestepping) -> Channel every `cast_every`
//! seconds (staff up, the mark on the ground follows your feet) -> Loose (the
//! mark stops where you are and a meteor comes down on it) -> Recover -> Stalk.
//! A blow at any time knocks it back into Hurt, which breaks off a cast.

use bevy::math::Vec3;
use serde::Deserialize;

#[derive(Deserialize, Debug, Clone)]
pub struct MeteorKind {
    pub height: f32,
    pub slant: f32,
    pub fall: f32,
    pub radius: f32,
    pub damage: f32,
    pub trail: f32,
    pub size: f32,
}

#[derive(Deserialize, Debug, Clone)]
pub struct Spawning {
    pub areas: Vec<u8>,
    pub first: f32,
    pub every: f32,
    pub every_min: f32,
    pub cap: u32,
    pub cap_per_minute: f32,
    pub cap_max: u32,
    pub near: f32,
    pub far: f32,
}

#[derive(Deserialize, Debug, Clone)]
pub struct WizardKind {
    pub name: String,
    pub hover: f32,
    pub bob: f32,
    pub health: f32,
    pub speed: f32,
    pub accel: f32,
    pub roam: f32,
    pub wander_every: f32,
    pub sense: f32,
    pub forget: f32,
    pub keep_near: f32,
    pub keep_far: f32,
    pub cast_every: f32,
    pub first_cast: f32,
    pub channel: f32,
    pub recover: f32,
    pub knock: f32,
    pub hurt_time: f32,
    pub ledge: f32,
    pub xp: f32,
    pub meteor: MeteorKind,
    pub spawn: Spawning,
    pub robe_color: (f32, f32, f32),
    pub trim_color: (f32, f32, f32),
    pub skin_color: (f32, f32, f32),
    pub eye_color: (f32, f32, f32),
    pub vein_color: (f32, f32, f32),
    pub iris_color: (f32, f32, f32),
    pub staff_color: (f32, f32, f32),
    pub orb_color: (f32, f32, f32),
}

pub fn load(text: &str) -> Result<WizardKind, String> {
    ron::from_str(text).map_err(|e| e.to_string())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Wander,
    Stalk,
    Channel,
    Recover,
    Hurt,
}

impl Mode {
    pub fn hunting(self) -> bool {
        matches!(self, Mode::Stalk | Mode::Channel | Mode::Recover)
    }
}

/// Something worth a sound, a mark or a meteor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Event {
    Noticed,
    /// Staff up: the cast has begun.
    Channel,
    /// The meteor comes down on this point (your feet when the cast ended).
    Loose(Vec3),
}

#[derive(Debug, Clone)]
pub struct Wizard {
    /// The bottom of its robe (it floats `hover` over the ground).
    pub pos: Vec3,
    /// Sideways speed (it floats, so height follows the ground).
    pub vel: Vec3,
    pub mode: Mode,
    pub timer: f32,
    pub home: Vec3,
    pub goal: Vec3,
    pub health: f32,
    pub boost: f32,
    /// Seconds to the next cast.
    pub cooldown: f32,
    /// Where the mark is (your feet while channelling).
    pub mark: Vec3,
    /// What it looks at.
    pub look: Vec3,
    /// Which way it sidesteps round you (+1 / -1).
    pub spin: f32,
    /// The last ground height under it.
    pub ground: f32,
    pub age: f32,
}

impl Wizard {
    pub fn new(k: &WizardKind, at: Vec3, boost: f32, spin: f32) -> Self {
        Self {
            pos: at,
            vel: Vec3::ZERO,
            mode: Mode::Wander,
            timer: 0.0,
            home: at,
            goal: at,
            health: k.health * boost,
            boost,
            cooldown: k.first_cast,
            mark: at,
            look: at + Vec3::NEG_Z,
            spin: if spin < 0.5 { 1.0 } else { -1.0 },
            ground: at.y - 0.01,
            age: 0.0,
        }
    }

    /// How far through the cast it is (0..1), or `None` when not channelling.
    pub fn charge(&self, k: &WizardKind) -> Option<f32> {
        (self.mode == Mode::Channel).then(|| (self.timer / k.channel).clamp(0.0, 1.0))
    }

    /// A blow: knocked back from `from`, the cast broken off. True if it fell.
    pub fn hit(&mut self, k: &WizardKind, damage: f32, from: Vec3) -> bool {
        self.health -= damage;
        let away = Vec3::new(self.pos.x - from.x, 0.0, self.pos.z - from.z).normalize_or(Vec3::X);
        self.vel = away * k.knock;
        self.mode = Mode::Hurt;
        self.timer = 0.0;
        // A broken cast comes back a little sooner than a full one.
        self.cooldown = self.cooldown.max(k.cast_every * 0.5);
        self.health <= 0.0
    }

    /// One step. `you` = your feet, if it can come for you; `ground(p)` = the
    /// top of the ground under `p` within reach, if any; `roll` = 0..1.
    pub fn step(&mut self, k: &WizardKind, dt: f32, you: Option<Vec3>, ground: impl Fn(Vec3) -> Option<f32>, roll: &mut impl FnMut() -> f32) -> Option<Event> {
        self.age += dt;
        self.timer += dt;
        let mut event = None;
        let flat = |v: Vec3| Vec3::new(v.x, 0.0, v.z);
        let seen = you.filter(|y| flat(*y - self.pos).length() <= if self.mode.hunting() { k.forget } else { k.sense });
        // Where it wants to be going (sideways).
        let mut want = Vec3::ZERO;
        match self.mode {
            Mode::Wander => {
                if let Some(y) = seen {
                    self.mode = Mode::Stalk;
                    self.timer = 0.0;
                    self.look = y;
                    event = Some(Event::Noticed);
                } else {
                    if self.timer > k.wander_every || flat(self.goal - self.pos).length() < 0.6 {
                        let a = roll() * std::f32::consts::TAU;
                        let r = roll() * k.roam;
                        self.goal = self.home + Vec3::new(a.cos() * r, 0.0, a.sin() * r);
                        self.timer = 0.0;
                    }
                    want = flat(self.goal - self.pos).normalize_or_zero() * k.speed * 0.4;
                    if want.length() > 0.01 {
                        self.look = self.pos + want + Vec3::Y * 1.6;
                    }
                }
            }
            Mode::Stalk | Mode::Channel | Mode::Recover => {
                let Some(y) = seen else {
                    self.mode = Mode::Wander;
                    self.timer = 0.0;
                    self.home = self.pos;
                    self.goal = self.pos;
                    return None;
                };
                self.look = y + Vec3::Y * 1.5;
                let to = flat(y - self.pos);
                let d = to.length();
                let dir = to.normalize_or(Vec3::X);
                let side = Vec3::new(-dir.z, 0.0, dir.x) * self.spin;
                match self.mode {
                    Mode::Stalk => {
                        // In or out to its band, sidestepping all the while.
                        let radial = if d < k.keep_near {
                            -1.0
                        } else if d > k.keep_far {
                            1.0
                        } else {
                            0.0
                        };
                        want = (dir * radial + side * 0.6).normalize_or_zero() * k.speed;
                        self.cooldown -= dt;
                        if self.cooldown <= 0.0 {
                            self.mode = Mode::Channel;
                            self.timer = 0.0;
                            self.mark = y;
                            event = Some(Event::Channel);
                        }
                    }
                    Mode::Channel => {
                        // Hangs still with its staff up, the mark on your feet.
                        self.mark = y;
                        if self.timer >= k.channel {
                            self.mode = Mode::Recover;
                            self.timer = 0.0;
                            self.cooldown = k.cast_every * (0.8 + 0.4 * roll());
                            event = Some(Event::Loose(y));
                        }
                    }
                    _ => {
                        if d < k.keep_near {
                            want = -dir * k.speed * 0.6;
                        }
                        if self.timer >= k.recover {
                            self.mode = Mode::Stalk;
                            self.timer = 0.0;
                            if roll() < 0.35 {
                                self.spin = -self.spin;
                            }
                        }
                    }
                }
            }
            Mode::Hurt => {
                if self.timer >= k.hurt_time {
                    self.mode = if seen.is_some() { Mode::Stalk } else { Mode::Wander };
                    self.timer = 0.0;
                }
            }
        }
        // Ease the sideways speed (a knock-back just slows down).
        let ease = if self.mode == Mode::Hurt { 4.0 } else { k.accel };
        self.vel += (want - self.vel) * (1.0 - (-ease * dt).exp());
        let next = self.pos + self.vel * dt;
        // It never floats off an edge: only where there's ground close under it.
        match ground(next).filter(|g| *g > self.pos.y - k.hover - k.ledge) {
            Some(g) => {
                self.pos.x = next.x;
                self.pos.z = next.z;
                self.ground = g;
            }
            None => {
                self.vel = Vec3::ZERO;
                if self.mode == Mode::Stalk {
                    self.spin = -self.spin;
                }
            }
        }
        // Height follows the ground with a slow bob.
        let want_y = self.ground + k.hover + (self.age * 1.7).sin() * k.bob;
        self.pos.y += (want_y - self.pos.y) * (1.0 - (-3.0 * dt).exp());
        event
    }
}

/// One meteor coming down out of the sky on a point.
#[derive(Debug, Clone)]
pub struct Meteor {
    pub from: Vec3,
    pub to: Vec3,
    pub age: f32,
    pub boost: f32,
}

impl Meteor {
    /// Down on `to` from high up, slanting in from the way `angle` (radians) says.
    pub fn new(k: &MeteorKind, to: Vec3, angle: f32, boost: f32) -> Self {
        Self { from: to + Vec3::new(angle.cos() * k.slant, k.height, angle.sin() * k.slant), to, age: 0.0, boost }
    }

    /// How far down it is (0..1), speeding up as it falls.
    pub fn t(&self, k: &MeteorKind) -> f32 {
        let t = (self.age / k.fall).clamp(0.0, 1.0);
        t * t
    }

    pub fn pos(&self, k: &MeteorKind) -> Vec3 {
        self.from.lerp(self.to, self.t(k))
    }

    pub fn landed(&self, k: &MeteorKind) -> bool {
        self.age >= k.fall
    }

    /// The blow at `dist` blocks from where it lands: full near the middle,
    /// nothing past `radius`.
    pub fn damage(&self, k: &MeteorKind, dist: f32) -> f32 {
        let inner = k.radius * 0.4;
        let f = if dist <= inner { 1.0 } else { (1.0 - (dist - inner) / (k.radius - inner)).max(0.0) };
        k.damage * self.boost * f
    }
}

/// Seconds to the next wizard on the astral plane, coming faster with the
/// plane's pressure (`every` from `astral::rules::pressure`, `start` its first value).
pub fn next_in(s: &Spawning, every: f32, start: f32) -> f32 {
    (s.every * every / start.max(0.01)).max(s.every_min)
}

/// Most wizards at once, `seconds` into a visit.
pub fn cap(s: &Spawning, seconds: f32) -> u32 {
    (s.cap + (seconds / 60.0 * s.cap_per_minute) as u32).min(s.cap_max)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind() -> WizardKind {
        load(include_str!("../../../../assets/data/wizard.ron")).unwrap()
    }

    fn flat_ground(_: Vec3) -> Option<f32> {
        Some(0.0)
    }

    #[test]
    fn file_parses() {
        let k = kind();
        assert!(k.keep_near < k.keep_far);
        assert!(k.meteor.radius > 0.0 && k.meteor.fall > 0.0);
    }

    #[test]
    fn floats_over_the_ground() {
        let k = kind();
        let mut w = Wizard::new(&k, Vec3::new(0.0, 0.0, 0.0), 1.0, 0.0);
        let mut roll = || 0.5;
        for _ in 0..600 {
            w.step(&k, 1.0 / 60.0, None, flat_ground, &mut roll);
        }
        assert!((w.pos.y - k.hover).abs() <= k.bob + 0.05, "{}", w.pos.y);
    }

    #[test]
    fn notices_casts_and_looses_on_your_feet() {
        let k = kind();
        let mut w = Wizard::new(&k, Vec3::new(0.0, k.hover, 0.0), 1.0, 0.0);
        let you = Vec3::new((k.keep_near + k.keep_far) / 2.0, 0.0, 0.0);
        let mut roll = || 0.5;
        let mut seen = vec![];
        for _ in 0..((k.first_cast + k.channel + 1.0) * 60.0) as usize {
            if let Some(e) = w.step(&k, 1.0 / 60.0, Some(you), flat_ground, &mut roll) {
                seen.push(e);
            }
        }
        assert_eq!(seen[0], Event::Noticed);
        assert!(seen.contains(&Event::Channel));
        assert!(seen.contains(&Event::Loose(you)));
    }

    #[test]
    fn a_blow_breaks_the_cast() {
        let k = kind();
        let mut w = Wizard::new(&k, Vec3::ZERO, 1.0, 0.0);
        w.mode = Mode::Channel;
        assert!(!w.hit(&k, 1.0, Vec3::new(-2.0, 0.0, 0.0)));
        assert_eq!(w.mode, Mode::Hurt);
        assert!(w.vel.x > 0.0);
        assert!(w.cooldown > 0.0);
    }

    #[test]
    fn never_floats_off_an_edge() {
        let k = kind();
        let mut w = Wizard::new(&k, Vec3::new(0.0, k.hover, 0.0), 1.0, 0.0);
        w.vel = Vec3::new(5.0, 0.0, 0.0);
        let edge = |p: Vec3| (p.x < 0.05).then_some(0.0);
        let mut roll = || 0.5;
        for _ in 0..120 {
            w.step(&k, 1.0 / 60.0, None, edge, &mut roll);
        }
        assert!(w.pos.x < 0.05);
    }

    #[test]
    fn meteor_falls_onto_its_mark_and_hurts_less_further_out() {
        let k = kind();
        let m = Meteor::new(&k.meteor, Vec3::new(4.0, 2.0, 4.0), 1.0, 1.0);
        let mut m2 = m.clone();
        assert!(m.pos(&k.meteor).y > 2.0 + k.meteor.height * 0.9);
        m2.age = k.meteor.fall;
        assert!(m2.landed(&k.meteor));
        assert!(m2.pos(&k.meteor).distance(m.to) < 1e-4);
        assert_eq!(m.damage(&k.meteor, 0.0), k.meteor.damage);
        assert!(m.damage(&k.meteor, k.meteor.radius * 0.7) < k.meteor.damage);
        assert_eq!(m.damage(&k.meteor, k.meteor.radius + 0.1), 0.0);
    }
}

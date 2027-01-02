//! The mermaid's pure rules: how it swims through the air, keeps its
//! distance, throws, and where the trident goes. No Bevy systems.
//!
//! Wander (drifts round where it came in) -> Stalk once it sees you (keeps
//! `keep_near`..`keep_far` away, circling) -> Windup every `throw_every`
//! seconds (trident drawn back over its shoulder) -> Throw (aimed a little
//! ahead of where you're going) -> Rearm (empty hand, a new trident forms)
//! -> Stalk. A blow at any time knocks it back into Hurt, which breaks off a
//! throw.

use bevy::math::Vec3;
use serde::Deserialize;

#[derive(Deserialize, Debug, Clone)]
pub struct TridentKind {
    pub speed: f32,
    pub gravity: f32,
    pub damage: f32,
    pub lead: f32,
    pub stick: f32,
    pub life: f32,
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
pub struct MermaidKind {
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
    pub throw_every: f32,
    pub first_throw: f32,
    pub windup: f32,
    pub rearm: f32,
    pub knock: f32,
    pub hurt_time: f32,
    pub ledge: f32,
    pub xp: f32,
    pub trident: TridentKind,
    pub spawn: Spawning,
    pub tail_color: (f32, f32, f32),
    pub fin_color: (f32, f32, f32),
    pub skin_color: (f32, f32, f32),
    pub hair_color: (f32, f32, f32),
    pub eye_color: (f32, f32, f32),
    pub shell_color: (f32, f32, f32),
    pub trident_color: (f32, f32, f32),
    pub glint_color: (f32, f32, f32),
}

pub fn load(text: &str) -> Result<MermaidKind, String> {
    ron::from_str(text).map_err(|e| e.to_string())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Wander,
    Stalk,
    Windup,
    Rearm,
    Hurt,
}

impl Mode {
    pub fn hunting(self) -> bool {
        matches!(self, Mode::Stalk | Mode::Windup | Mode::Rearm)
    }
}

/// Something worth a sound or a trident.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Event {
    Noticed,
    /// Trident drawn back: the throw is coming.
    Windup,
    /// Thrown at this point (a little ahead of you).
    Throw(Vec3),
}

#[derive(Debug, Clone)]
pub struct Mermaid {
    /// The tip of its tail (it floats `hover` over the ground).
    pub pos: Vec3,
    /// Sideways speed (height follows the ground).
    pub vel: Vec3,
    pub mode: Mode,
    pub timer: f32,
    pub home: Vec3,
    pub goal: Vec3,
    pub health: f32,
    pub boost: f32,
    /// Seconds to the next throw.
    pub cooldown: f32,
    /// What it looks at.
    pub look: Vec3,
    /// Which way it circles round you (+1 / -1).
    pub spin: f32,
    /// The last ground height under it.
    pub ground: f32,
    pub age: f32,
}

impl Mermaid {
    pub fn new(k: &MermaidKind, at: Vec3, boost: f32, spin: f32) -> Self {
        Self {
            pos: at,
            vel: Vec3::ZERO,
            mode: Mode::Wander,
            timer: 0.0,
            home: at,
            goal: at,
            health: k.health * boost,
            boost,
            cooldown: k.first_throw,
            look: at + Vec3::NEG_Z,
            spin: if spin < 0.5 { 1.0 } else { -1.0 },
            ground: at.y - 0.01,
            age: 0.0,
        }
    }

    /// How far the trident is drawn back (0..1), or `None` when not winding up.
    pub fn draw_back(&self, k: &MermaidKind) -> Option<f32> {
        (self.mode == Mode::Windup).then(|| (self.timer / k.windup).clamp(0.0, 1.0))
    }

    /// How much of the trident is in its hand (0 = just thrown, 1 = whole).
    pub fn armed(&self, k: &MermaidKind) -> f32 {
        if self.mode == Mode::Rearm { (self.timer / k.rearm).clamp(0.0, 1.0) } else { 1.0 }
    }

    /// A blow: knocked back from `from`, the throw broken off. True if it fell.
    pub fn hit(&mut self, k: &MermaidKind, damage: f32, from: Vec3) -> bool {
        self.health -= damage;
        let away = Vec3::new(self.pos.x - from.x, 0.0, self.pos.z - from.z).normalize_or(Vec3::X);
        self.vel = away * k.knock;
        // An empty hand stays empty till it's grown back.
        if self.mode != Mode::Rearm {
            self.mode = Mode::Hurt;
            self.timer = 0.0;
        }
        self.cooldown = self.cooldown.max(k.throw_every * 0.5);
        self.health <= 0.0
    }

    /// One step. `you` = your feet and your velocity, if it can come for you;
    /// `ground(p)` = the top of the ground under `p` within reach, if any;
    /// `roll` = 0..1.
    pub fn step(&mut self, k: &MermaidKind, dt: f32, you: Option<(Vec3, Vec3)>, ground: impl Fn(Vec3) -> Option<f32>, roll: &mut impl FnMut() -> f32) -> Option<Event> {
        self.age += dt;
        self.timer += dt;
        let mut event = None;
        let flat = |v: Vec3| Vec3::new(v.x, 0.0, v.z);
        let seen = you.filter(|(y, _)| flat(*y - self.pos).length() <= if self.mode.hunting() { k.forget } else { k.sense });
        let mut want = Vec3::ZERO;
        match self.mode {
            Mode::Wander => {
                if let Some((y, _)) = seen {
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
            Mode::Stalk | Mode::Windup | Mode::Rearm => {
                let Some((y, yv)) = seen else {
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
                let radial = if d < k.keep_near {
                    -1.0
                } else if d > k.keep_far {
                    1.0
                } else {
                    0.0
                };
                match self.mode {
                    Mode::Stalk => {
                        want = (dir * radial + side * 0.7).normalize_or_zero() * k.speed;
                        self.cooldown -= dt;
                        if self.cooldown <= 0.0 {
                            self.mode = Mode::Windup;
                            self.timer = 0.0;
                            event = Some(Event::Windup);
                        }
                    }
                    Mode::Windup => {
                        // Slows to a hover, trident back, eyes on you.
                        want = side * k.speed * 0.15;
                        if self.timer >= k.windup {
                            self.mode = Mode::Rearm;
                            self.timer = 0.0;
                            self.cooldown = k.throw_every * (0.8 + 0.4 * roll());
                            let flight = d / k.trident.speed.max(0.1);
                            event = Some(Event::Throw(y + flat(yv) * flight * k.trident.lead));
                        }
                    }
                    _ => {
                        want = (dir * radial.min(0.0) + side * 0.5).normalize_or_zero() * k.speed * 0.7;
                        if self.timer >= k.rearm {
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
        let ease = if self.mode == Mode::Hurt { 4.0 } else { k.accel };
        self.vel += (want - self.vel) * (1.0 - (-ease * dt).exp());
        let next = self.pos + self.vel * dt;
        // It never swims off an edge: only where there's ground close under it.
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
        // Height follows the ground with a slow, swimming bob.
        let want_y = self.ground + k.hover + (self.age * 1.4).sin() * k.bob;
        self.pos.y += (want_y - self.pos.y) * (1.0 - (-3.0 * dt).exp());
        event
    }
}

/// A trident in the air: falls a little under gravity.
#[derive(Debug, Clone)]
pub struct Flight {
    pub pos: Vec3,
    pub vel: Vec3,
    pub age: f32,
    pub damage: f32,
}

impl Flight {
    /// Thrown from `from` to land on `to`.
    pub fn new(k: &TridentKind, from: Vec3, to: Vec3, boost: f32) -> Self {
        Self { pos: from, vel: crate::tensillator::rules::aim_throw(from, to, k.speed, k.gravity), age: 0.0, damage: k.damage * boost }
    }

    /// One step; returns the new position.
    pub fn step(&mut self, k: &TridentKind, dt: f32) -> Vec3 {
        self.age += dt;
        self.vel.y -= k.gravity * dt;
        self.pos += self.vel * dt;
        self.pos
    }

    pub fn spent(&self, k: &TridentKind) -> bool {
        self.age >= k.life
    }
}

/// Seconds to the next mermaid on the astral plane, coming faster with the
/// plane's pressure (`every` from `astral::rules::pressure`, `start` its first value).
pub fn next_in(s: &Spawning, every: f32, start: f32) -> f32 {
    (s.every * every / start.max(0.01)).max(s.every_min)
}

/// Most mermaids at once, `seconds` into a visit (after the calm start).
pub fn cap(s: &Spawning, seconds: f32) -> u32 {
    (s.cap + (seconds / 60.0 * s.cap_per_minute) as u32).min(s.cap_max)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind() -> MermaidKind {
        load(include_str!("../../../../assets/data/mermaid.ron")).unwrap()
    }

    fn flat_ground(_: Vec3) -> Option<f32> {
        Some(0.0)
    }

    #[test]
    fn file_parses_and_comes_to_the_flooded_crypt() {
        let k = kind();
        assert!(k.keep_near < k.keep_far);
        assert!(k.spawn.areas.contains(&2));
        assert_eq!(cap(&k.spawn, 0.0), 1, "one at a time at first");
    }

    #[test]
    fn floats_over_the_ground() {
        let k = kind();
        let mut m = Mermaid::new(&k, Vec3::ZERO, 1.0, 0.0);
        let mut roll = || 0.5;
        for _ in 0..600 {
            m.step(&k, 1.0 / 60.0, None, flat_ground, &mut roll);
        }
        assert!((m.pos.y - k.hover).abs() <= k.bob + 0.05, "{}", m.pos.y);
    }

    #[test]
    fn notices_winds_up_and_throws_ahead_of_you() {
        let k = kind();
        let mut m = Mermaid::new(&k, Vec3::new(0.0, k.hover, 0.0), 1.0, 0.0);
        let you = Vec3::new((k.keep_near + k.keep_far) / 2.0, 0.0, 0.0);
        let going = Vec3::new(0.0, 0.0, 4.0);
        let mut roll = || 0.5;
        let mut seen = vec![];
        for _ in 0..((k.first_throw + k.windup + 1.0) * 60.0) as usize {
            if let Some(e) = m.step(&k, 1.0 / 60.0, Some((you, going)), flat_ground, &mut roll) {
                seen.push(e);
            }
        }
        assert_eq!(seen[0], Event::Noticed);
        assert!(seen.contains(&Event::Windup));
        let Some(Event::Throw(at)) = seen.iter().copied().find(|e| matches!(e, Event::Throw(_))) else { panic!("never threw: {seen:?}") };
        assert!(at.z > you.z, "aims ahead of where you're going");
        assert_eq!(m.mode, Mode::Rearm);
        assert!(m.armed(&k) < 1.0);
    }

    #[test]
    fn a_blow_breaks_the_throw() {
        let k = kind();
        let mut m = Mermaid::new(&k, Vec3::ZERO, 1.0, 0.0);
        m.mode = Mode::Windup;
        assert!(!m.hit(&k, 1.0, Vec3::new(-2.0, 0.0, 0.0)));
        assert_eq!(m.mode, Mode::Hurt);
        assert!(m.vel.x > 0.0);
        assert!(m.hit(&k, k.health, Vec3::ZERO));
    }

    #[test]
    fn never_swims_off_an_edge() {
        let k = kind();
        let mut m = Mermaid::new(&k, Vec3::new(0.0, k.hover, 0.0), 1.0, 0.0);
        m.vel = Vec3::new(5.0, 0.0, 0.0);
        let edge = |p: Vec3| (p.x < 0.05).then_some(0.0);
        let mut roll = || 0.5;
        for _ in 0..120 {
            m.step(&k, 1.0 / 60.0, None, edge, &mut roll);
        }
        assert!(m.pos.x < 0.05);
    }

    #[test]
    fn trident_reaches_its_mark() {
        let k = kind();
        let from = Vec3::new(0.0, 3.0, 0.0);
        let to = Vec3::new(12.0, 1.0, 0.0);
        let mut f = Flight::new(&k.trident, from, to, 1.0);
        let mut best = f32::MAX;
        for _ in 0..240 {
            best = best.min(f.step(&k.trident, 1.0 / 120.0).distance(to));
        }
        assert!(best < 0.3, "misses by {best}");
    }
}

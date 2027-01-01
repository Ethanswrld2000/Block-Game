//! Bats' pure rules: how one flies, circles you, dives at your head and, for
//! a kind with a `latch`, clamps onto your face and drinks until you tear it
//! off. No Bevy systems.
//!
//! Roam (flutters round where it came in) -> Circle once it senses you (an
//! uneven, jinking orbit over your head) -> Swoop after a few seconds (a
//! straight dive at your eyes) -> Climb (pulls up and away) -> Circle. A dive
//! that meets you bites (`landed`), or, for a latching kind with your guard
//! down, grabs your face (`latch`): Latched until enough attack clicks
//! (`shake`) tear it off or it lets go when full. A blow or a raised guard
//! throws it (Hurt), tumbling, then it circles again.

use bevy::math::Vec3;
use serde::Deserialize;

#[derive(Deserialize, Debug, Clone)]
pub struct Book {
    /// Astral places (astral.ron `chain`) where bats come in flocks.
    pub places: Vec<u8>,
    pub kinds: Vec<BatKind>,
}

#[derive(Deserialize, Debug, Clone, Copy)]
pub struct Latch {
    /// Blood (of 100) drunk per second.
    pub drain: f32,
    /// Attack clicks that tear it off.
    pub clicks: u32,
    /// Clicks forgotten per second.
    pub fade: f32,
    /// Seconds before it lets go by itself.
    pub hold: f32,
    /// Damage it takes when torn off.
    pub tear: f32,
}

#[derive(Deserialize, Debug, Clone, Copy)]
pub struct Flock {
    pub first: f32,
    pub every: f32,
    pub count: (u32, u32),
    pub cap: u32,
    pub near: f32,
    pub far: f32,
}

#[derive(Deserialize, Debug, Clone)]
pub struct BatKind {
    pub name: String,
    pub title: String,
    #[serde(default)]
    pub ghost: bool,
    pub size: f32,
    pub span: f32,
    pub health: f32,
    pub speed: f32,
    pub accel: f32,
    pub sense: f32,
    pub forget: f32,
    pub circle_radius: f32,
    pub circle_height: f32,
    pub flit: f32,
    pub swoop: (f32, f32),
    pub swoop_speed: f32,
    pub bite: f32,
    pub climb: f32,
    pub knock: f32,
    pub hurt_time: f32,
    pub xp: f32,
    #[serde(default)]
    pub latch: Option<Latch>,
    /// Astral places this kind comes to, if not the book's `places`.
    #[serde(default)]
    pub places: Option<Vec<u8>>,
    pub flock: Flock,
    pub body: (f32, f32, f32),
    pub wing: (f32, f32, f32),
    pub eye: (f32, f32, f32),
}

impl BatKind {
    /// Whether flocks of this kind come to astral place `chain`.
    pub fn comes(&self, book: &Book, chain: u8) -> bool {
        self.places.as_ref().unwrap_or(&book.places).contains(&chain)
    }
}

pub fn load(text: &str) -> Result<Book, String> {
    ron::from_str(text).map_err(|e| format!("bats.ron: {e}"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Roam,
    Circle,
    Swoop,
    Climb,
    Latched,
    Hurt,
}

/// What it knows this frame.
pub struct Senses {
    /// Your eyes, if you can be hunted (not flying, not dead).
    pub you: Option<Vec3>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Noticed,
    Swoop,
    /// It let go of your face by itself (full).
    LetGo,
}

/// Longest a dive lasts before it gives up and climbs.
const SWOOP_MAX: f32 = 1.4;
/// Seconds between jinks while circling.
const JINK_EVERY: f32 = 0.22;
/// How far it roams from home.
const ROAM: f32 = 8.0;
/// Bounce kept off a wall when thrown.
const WALL_BOUNCE: f32 = 0.4;

#[derive(Debug, Clone)]
pub struct Bat {
    pub kind: usize,
    pub pos: Vec3,
    pub vel: Vec3,
    pub home: Vec3,
    pub mode: Mode,
    /// Seconds in this mode.
    pub t: f32,
    /// Seconds of circling left before the next dive.
    pub next_swoop: f32,
    pub health: f32,
    pub boost: f32,
    pub age: f32,
    /// Where it orbits round you (radians, advancing).
    pub orbit: f32,
    /// Which way round it circles (+1 / -1).
    pub turn: f32,
    /// The jink it's flying now, and seconds to the next.
    jink: Vec3,
    jink_in: f32,
    /// Where a dive aims.
    aim: Vec3,
    /// Clicks against it while latched (fading).
    pub shaken: f32,
}

impl Bat {
    pub fn new(k: &BatKind, kind: usize, at: Vec3, boost: f32, orbit: f32) -> Self {
        Bat {
            kind,
            pos: at,
            vel: Vec3::ZERO,
            home: at,
            mode: Mode::Roam,
            t: 0.0,
            next_swoop: k.swoop.1,
            health: k.health * boost,
            boost,
            age: orbit,
            orbit,
            turn: if orbit.sin() >= 0.0 { 1.0 } else { -1.0 },
            jink: Vec3::ZERO,
            jink_in: 0.0,
            aim: at,
            shaken: 0.0,
        }
    }

    fn go(&mut self, mode: Mode) {
        self.mode = mode;
        self.t = 0.0;
    }

    pub fn damage(&self, k: &BatKind) -> f32 {
        k.bite * self.boost
    }

    /// A dive under way that could meet you.
    pub fn biting(&self) -> bool {
        self.mode == Mode::Swoop
    }

    /// Hurt it; true when it falls. A blow throws it away from `from`.
    pub fn hit(&mut self, k: &BatKind, damage: f32, from: Vec3) -> bool {
        self.health -= damage;
        self.thrown(k, from, 1.0);
        self.health <= 0.0
    }

    /// Thrown off (a blow, your guard, or torn off your face).
    pub fn thrown(&mut self, k: &BatKind, from: Vec3, strength: f32) {
        let away = (self.pos - from).normalize_or(Vec3::Y);
        self.vel = (away + Vec3::Y * 0.4).normalize() * k.knock * strength;
        self.shaken = 0.0;
        self.go(Mode::Hurt);
    }

    /// Its dive met you and bit: it pulls up and away.
    pub fn landed(&mut self, from: Vec3) {
        let away = (self.pos - from).normalize_or(Vec3::Y);
        self.vel = (Vec3::new(away.x, 0.0, away.z).normalize_or(Vec3::X) + Vec3::Y * 1.2).normalize() * self.vel.length().max(4.0) * 0.6;
        self.go(Mode::Climb);
    }

    /// Its dive met your face: it holds on.
    pub fn latch(&mut self) {
        self.vel = Vec3::ZERO;
        self.shaken = 0.0;
        self.go(Mode::Latched);
    }

    /// One attack click while it's on your face. True when that tears it off.
    pub fn shake(&mut self, k: &BatKind) -> bool {
        let Some(l) = k.latch else { return false };
        if self.mode != Mode::Latched {
            return false;
        }
        self.shaken += 1.0;
        self.shaken >= l.clicks as f32
    }

    /// Torn off your face (at `you`): it takes `tear` damage and is flung. True when that kills it.
    pub fn torn(&mut self, k: &BatKind, you: Vec3, facing: Vec3) -> bool {
        let tear = k.latch.map_or(0.0, |l| l.tear);
        self.pos = you + facing * 0.6;
        self.health -= tear;
        self.thrown(k, you, 1.0);
        self.health <= 0.0
    }

    /// Blood it drinks this step (0 unless latched).
    pub fn drink(&self, k: &BatKind, dt: f32) -> f32 {
        match (self.mode, k.latch) {
            (Mode::Latched, Some(l)) => l.drain * self.boost.sqrt() * dt,
            _ => 0.0,
        }
    }

    pub fn step(&mut self, k: &BatKind, dt: f32, s: &Senses, solid: impl Fn(Vec3) -> bool, roll: &mut impl FnMut() -> f32) -> Option<Event> {
        self.t += dt;
        self.age += dt;
        let mut event = None;
        let near = s.you.filter(|y| y.distance(self.pos) < k.sense);
        let lost = s.you.is_none_or(|y| y.distance(self.pos) > k.forget);
        // Jinks: a new sideways and up-down kick every so often, so it never flies a smooth line.
        self.jink_in -= dt;
        if self.jink_in <= 0.0 {
            self.jink_in = JINK_EVERY * (0.6 + roll() * 0.8);
            self.jink = Vec3::new(roll() - 0.5, (roll() - 0.5) * 0.8, roll() - 0.5) * 2.0 * k.flit;
        }
        let want = match self.mode {
            Mode::Roam => {
                if near.is_some() {
                    self.go(Mode::Circle);
                    self.next_swoop = k.swoop.0 + roll() * (k.swoop.1 - k.swoop.0);
                    event = Some(Event::Noticed);
                }
                let a = self.age * 0.7 + self.orbit;
                let spot = self.home + Vec3::new(a.cos() * ROAM, (self.age * 0.9).sin() * 1.5, (a * 1.3).sin() * ROAM * 0.6);
                (spot - self.pos).clamp_length_max(1.0) * k.speed * 0.5 + self.jink * 0.3
            }
            Mode::Circle => {
                let Some(you) = s.you.filter(|_| !lost) else {
                    self.home = self.pos;
                    self.go(Mode::Roam);
                    return None;
                };
                self.orbit += self.turn * k.speed / k.circle_radius.max(0.5) * dt;
                let bob = (self.age * 2.3 + self.orbit).sin() * 0.6;
                let spot = you + Vec3::new(self.orbit.cos() * k.circle_radius, k.circle_height + bob, self.orbit.sin() * k.circle_radius);
                self.next_swoop -= dt;
                if self.next_swoop <= 0.0 {
                    self.aim = you;
                    self.go(Mode::Swoop);
                    event = Some(Event::Swoop);
                }
                (spot - self.pos).clamp_length_max(2.0) * k.speed + self.jink
            }
            Mode::Swoop => {
                // It homes on your eyes, a little lazily, so a step aside can make it miss.
                if let Some(you) = s.you {
                    self.aim = self.aim.lerp(you, (dt * 3.0).min(1.0));
                }
                if self.t > SWOOP_MAX || self.pos.distance(self.aim) < 0.25 {
                    self.vel.y = self.vel.y.max(2.0);
                    self.go(Mode::Climb);
                }
                (self.aim - self.pos).normalize_or(Vec3::NEG_Y) * k.swoop_speed
            }
            Mode::Climb => {
                if self.t > k.climb {
                    self.go(Mode::Circle);
                    self.next_swoop = k.swoop.0 + roll() * (k.swoop.1 - k.swoop.0);
                    // Sometimes it comes round the other way.
                    if roll() < 0.35 {
                        self.turn = -self.turn;
                    }
                }
                let flat = Vec3::new(self.vel.x, 0.0, self.vel.z).normalize_or(Vec3::X);
                (flat + Vec3::Y * 0.9).normalize() * k.speed
            }
            Mode::Latched => {
                // Held in place by the face it's on (the game moves it); it drinks till full.
                if k.latch.is_some_and(|l| self.t > l.hold) || s.you.is_none() {
                    self.vel = Vec3::Y * k.speed;
                    self.go(Mode::Climb);
                    return Some(Event::LetGo);
                }
                if let Some(l) = k.latch {
                    self.shaken = (self.shaken - l.fade * dt).max(0.0);
                }
                return None;
            }
            Mode::Hurt => {
                if self.t > k.hurt_time {
                    self.go(if s.you.is_some() && !lost { Mode::Circle } else { Mode::Roam });
                    self.home = self.pos;
                    self.next_swoop = k.swoop.1;
                }
                // Tumbling: it slows as it rights itself.
                self.vel * (1.0 - 2.5 * dt).max(0.0)
            }
        };
        let accel = if self.mode == Mode::Swoop { k.accel * 2.0 } else { k.accel };
        let change = (want - self.vel).clamp_length_max(accel * dt);
        if self.mode == Mode::Hurt {
            self.vel = want;
        } else {
            self.vel += change;
        }
        self.travel(k, dt, solid);
        event
    }

    /// Move one axis at a time, stopping on blocks (bouncing when thrown).
    fn travel(&mut self, k: &BatKind, dt: f32, solid: impl Fn(Vec3) -> bool) {
        let r = k.size * 0.5;
        for axis in 0..3 {
            let d = self.vel[axis] * dt;
            if d == 0.0 {
                continue;
            }
            let mut next = self.pos;
            next[axis] += d;
            let mut edge = next;
            edge[axis] += r * d.signum();
            if solid(edge) {
                self.vel[axis] *= if self.mode == Mode::Hurt { -WALL_BOUNCE } else { 0.0 };
                // A dive into a wall ends it.
                if self.mode == Mode::Swoop {
                    self.go(Mode::Climb);
                }
            } else {
                self.pos = next;
            }
        }
    }
}

/// How many a flock holds: from `count`, never past what the cap leaves room for.
pub fn flock_size(f: &Flock, live: u32, roll: f32) -> u32 {
    let n = f.count.0 + ((f.count.1 - f.count.0 + 1) as f32 * roll).floor() as u32;
    n.min(f.count.1).min(f.cap.saturating_sub(live))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book() -> Book {
        load(include_str!("../../../../assets/data/bats.ron")).unwrap()
    }

    fn roller() -> impl FnMut() -> f32 {
        let mut n = 7u32;
        move || {
            n = n.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (n >> 8) as f32 / (1u32 << 24) as f32
        }
    }

    fn air(_: Vec3) -> bool {
        false
    }

    #[test]
    fn bats_ron_has_a_swarming_bat_and_a_latching_one() {
        let b = book();
        let spirit = b.kinds.iter().find(|k| k.name == "spirit_bat").unwrap();
        let night = b.kinds.iter().find(|k| k.name == "night_bat").unwrap();
        assert!(spirit.ghost && spirit.latch.is_none() && spirit.flock.count.0 >= 3);
        assert!(night.latch.is_some() && night.flock.count.1 <= 3);
        // The jungle gets the spirit version of the face bat, not the plain one.
        let spirit_night = b.kinds.iter().find(|k| k.name == "spirit_night_bat").unwrap();
        assert!(spirit_night.ghost && spirit_night.latch.is_some() && spirit_night.comes(&b, 1));
        assert!(!night.comes(&b, 1) && spirit.comes(&b, 1));
        for k in &b.kinds {
            assert!(k.sense < k.forget && k.swoop.0 <= k.swoop.1 && k.health > 0.0, "{}", k.name);
        }
    }

    #[test]
    fn it_circles_you_then_dives_at_your_eyes() {
        let b = book();
        let k = &b.kinds[0];
        let mut roll = roller();
        let you = Vec3::new(0.0, 2.0, 0.0);
        let mut bat = Bat::new(k, 0, Vec3::new(10.0, 4.0, 0.0), 1.0, 0.3);
        let s = Senses { you: Some(you) };
        let mut events = vec![];
        let mut closest = f32::MAX;
        for _ in 0..(60 * 6) {
            if let Some(e) = bat.step(k, 1.0 / 60.0, &s, air, &mut roll) {
                events.push(e);
            }
            if bat.biting() {
                closest = closest.min(bat.pos.distance(you));
            }
        }
        assert_eq!(events.first(), Some(&Event::Noticed));
        assert!(events.contains(&Event::Swoop));
        assert!(closest < 0.8, "a dive comes at your head: {closest}");
    }

    #[test]
    fn it_forgets_you_far_off() {
        let b = book();
        let k = &b.kinds[0];
        let mut roll = roller();
        let mut bat = Bat::new(k, 0, Vec3::ZERO, 1.0, 0.0);
        bat.mode = Mode::Circle;
        bat.step(k, 0.05, &Senses { you: Some(Vec3::new(k.forget + 5.0, 0.0, 0.0)) }, air, &mut roll);
        assert_eq!(bat.mode, Mode::Roam);
    }

    #[test]
    fn a_latched_bat_drinks_until_clicked_off() {
        let b = book();
        let k = b.kinds.iter().find(|k| k.latch.is_some()).unwrap();
        let l = k.latch.unwrap();
        let mut roll = roller();
        let mut bat = Bat::new(k, 1, Vec3::ZERO, 1.0, 0.0);
        let s = Senses { you: Some(Vec3::ZERO) };
        bat.latch();
        let mut drunk = 0.0;
        for _ in 0..60 {
            bat.step(k, 1.0 / 60.0, &s, air, &mut roll);
            drunk += bat.drink(k, 1.0 / 60.0);
        }
        assert!((drunk - l.drain).abs() < 0.1, "a second on your face drinks `drain`: {drunk}");
        // Slow clicks fade away; quick ones tear it off.
        for _ in 0..5 {
            assert!(!bat.shake(k));
            for _ in 0..60 {
                bat.step(k, 1.0 / 60.0, &s, air, &mut roll);
            }
        }
        assert_eq!(bat.mode, Mode::Latched, "one click a second never gets it off");
        let mut off = false;
        // Spammed (eight a second) it's off within a couple of seconds.
        for _ in 0..16 {
            off = bat.shake(k);
            if off {
                break;
            }
            bat.step(k, 0.125, &s, air, &mut roll);
        }
        assert!(off);
        let hp = bat.health;
        bat.torn(k, Vec3::ZERO, Vec3::Z);
        assert_eq!(bat.mode, Mode::Hurt);
        assert!(bat.health < hp && bat.drink(k, 1.0) == 0.0);
    }

    #[test]
    fn a_full_bat_lets_go_by_itself() {
        let b = book();
        let k = b.kinds.iter().find(|k| k.latch.is_some()).unwrap();
        let mut roll = roller();
        let mut bat = Bat::new(k, 1, Vec3::ZERO, 1.0, 0.0);
        bat.latch();
        let s = Senses { you: Some(Vec3::ZERO) };
        let mut let_go = false;
        for _ in 0..(60.0 * (k.latch.unwrap().hold + 1.0)) as usize {
            let_go |= bat.step(k, 1.0 / 60.0, &s, air, &mut roll) == Some(Event::LetGo);
        }
        assert!(let_go && bat.mode != Mode::Latched);
    }

    #[test]
    fn a_dive_stops_at_walls() {
        let b = book();
        let k = &b.kinds[0];
        let mut roll = roller();
        let mut bat = Bat::new(k, 0, Vec3::new(0.0, 5.0, 0.0), 1.0, 0.0);
        bat.mode = Mode::Swoop;
        bat.aim = Vec3::new(0.0, 0.0, 0.0);
        let floor = |p: Vec3| p.y < 3.0;
        for _ in 0..120 {
            bat.step(k, 1.0 / 60.0, &Senses { you: Some(Vec3::ZERO) }, floor, &mut roll);
            assert!(bat.pos.y >= 3.0 - k.size);
        }
    }

    #[test]
    fn flocks_never_pass_the_cap() {
        let f = Flock { first: 0.0, every: 1.0, count: (4, 7), cap: 10, near: 1.0, far: 2.0 };
        assert!((0..20).all(|i| (4..=7).contains(&flock_size(&f, 0, i as f32 / 20.0))));
        assert_eq!(flock_size(&f, 8, 0.9), 2);
        assert_eq!(flock_size(&f, 12, 0.5), 0);
    }
}

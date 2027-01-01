//! The watcher angel's pure rules: what it does in each state, how it moves
//! through the air, and when flocks come on the astral plane. No Bevy systems.
//!
//! Wander (drifts round where it came in) -> Circle once it sees you (orbits
//! you, watching your guard) -> Scream if your guard stays down `guard_wait`
//! seconds (hangs still and shrieks) -> a hard Lunge; or, if you keep your
//! guard up, a plain Windup -> Lunge after `circle_max`. After a lunge it
//! circles again. A blow at any time sends it into Hurt (thrown away from
//! you, tumbling) -> Dazed (drifts, eye rolling about) -> Regain (turns to
//! look at you) -> Windup -> Lunge.

use bevy::math::Vec3;
use serde::Deserialize;

#[derive(Deserialize, Debug, Clone)]
pub struct Flock {
    /// Astral places (astral.ron `chain`) they come to.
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
pub struct WatcherKind {
    pub name: String,
    pub size: f32,
    pub health: f32,
    pub accel: f32,
    pub wander_speed: f32,
    pub roam: f32,
    pub wander_every: f32,
    pub sense: f32,
    pub forget: f32,
    pub circle_radius: f32,
    pub circle_height: f32,
    pub circle_speed: f32,
    pub guard_wait: f32,
    pub circle_max: f32,
    pub scream_time: f32,
    pub windup: f32,
    pub lunge_speed: f32,
    pub scream_speed: f32,
    pub lunge_time: f32,
    pub overshoot: f32,
    pub lunge_damage: f32,
    pub scream_mult: f32,
    pub knock: f32,
    pub hurt_time: f32,
    pub dazed_time: f32,
    pub regain_time: f32,
    pub xp: f32,
    pub flock: Flock,
    pub eye_color: (f32, f32, f32),
    pub vein_color: (f32, f32, f32),
    pub iris_color: (f32, f32, f32),
    pub wing_color: (f32, f32, f32),
    pub halo_color: (f32, f32, f32),
}

pub fn load(text: &str) -> Result<WatcherKind, String> {
    ron::from_str(text).map_err(|e| e.to_string())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Wander,
    Circle,
    Scream,
    Windup,
    Lunge,
    Hurt,
    Dazed,
    Regain,
}

impl Mode {
    /// Is it after you (as opposed to drifting or reeling)?
    pub fn hunting(self) -> bool {
        matches!(self, Mode::Circle | Mode::Scream | Mode::Windup | Mode::Lunge | Mode::Regain)
    }
}

/// What it knows of you this frame.
#[derive(Debug, Clone, Copy)]
pub struct Senses {
    /// Your eyes, if it can come for you (not flying, not in a menu-free state it ignores).
    pub you: Option<Vec3>,
    /// Your guard is up.
    pub guarding: bool,
}

/// Something worth a sound or a burst.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Event {
    Noticed,
    Scream,
    Lunge { heavy: bool },
}

#[derive(Debug, Clone)]
pub struct Watcher {
    pub pos: Vec3,
    pub vel: Vec3,
    pub mode: Mode,
    /// Seconds in the current mode.
    pub timer: f32,
    pub home: Vec3,
    pub goal: Vec3,
    pub health: f32,
    /// Health and damage scale (the plane's pressure).
    pub boost: f32,
    /// Where it is round you while circling (radians) and which way it goes (+1 / -1).
    pub orbit: f32,
    pub spin: f32,
    /// Seconds your guard has been down while it circles.
    pub open: f32,
    /// Where a lunge heads, and whether it's the scream's hard one.
    pub aim: Vec3,
    pub heavy: bool,
    /// This lunge has already hit (or been blocked).
    pub struck: bool,
    /// The point it looks at (the eye turns there).
    pub look: Vec3,
    /// Seconds to the next idle glance.
    glance: f32,
    /// Seconds alive (for its bob).
    pub age: f32,
}

/// Drag on a thrown or dazed eye, per second.
const DRAG: f32 = 2.5;
/// How strongly circling pulls it to its spot on the orbit.
const ORBIT_PULL: f32 = 3.0;
/// How far it draws back during a windup, blocks per second.
const DRAW_BACK: f32 = 3.5;
/// A lunge that runs into a wall bounces off this fast.
const WALL_BOUNCE: f32 = 0.45;

impl Watcher {
    pub fn new(k: &WatcherKind, at: Vec3, boost: f32, orbit: f32) -> Self {
        Self {
            pos: at,
            vel: Vec3::ZERO,
            mode: Mode::Wander,
            timer: 0.0,
            home: at,
            goal: at,
            health: k.health * boost,
            boost,
            orbit,
            spin: if orbit.sin() >= 0.0 { 1.0 } else { -1.0 },
            open: 0.0,
            aim: at,
            heavy: false,
            struck: false,
            look: at + Vec3::NEG_Z,
            glance: 0.0,
            age: orbit,
        }
    }

    fn go(&mut self, mode: Mode) {
        self.mode = mode;
        self.timer = 0.0;
    }

    /// The damage its lunge does now.
    pub fn damage(&self, k: &WatcherKind) -> f32 {
        k.lunge_damage * self.boost * if self.heavy { k.scream_mult } else { 1.0 }
    }

    /// A blow: it loses health and is thrown away from `from`. True if it's dead.
    pub fn hit(&mut self, k: &WatcherKind, damage: f32, from: Vec3) -> bool {
        self.health -= damage;
        self.thrown(k, from, 1.0);
        self.health <= 0.0
    }

    /// Thrown back from `from` (a blow, or a lunge caught on your guard) at `strength` of `knock`.
    pub fn thrown(&mut self, k: &WatcherKind, from: Vec3, strength: f32) {
        let away = (self.pos - from).normalize_or(Vec3::Y);
        self.vel = (away + Vec3::Y * 0.3).normalize() * k.knock * strength;
        self.struck = true;
        self.go(Mode::Hurt);
    }

    /// The lunge met you: it bounces off and goes back to circling.
    pub fn landed(&mut self, from: Vec3) {
        self.struck = true;
        let away = (self.pos - from).normalize_or(Vec3::Y);
        self.vel = away * self.vel.length().min(12.0) * 0.5 + Vec3::Y * 2.0;
        self.open = 0.0;
        self.heavy = false;
        self.go(Mode::Circle);
    }

    /// Can its lunge hurt you right now?
    pub fn biting(&self) -> bool {
        self.mode == Mode::Lunge && !self.struck
    }

    /// One step of `dt` seconds. `solid` says if a point is inside a block; `roll` gives 0..1.
    pub fn step(&mut self, k: &WatcherKind, dt: f32, s: &Senses, solid: impl Fn(Vec3) -> bool, roll: &mut impl FnMut() -> f32) -> Option<Event> {
        self.timer += dt;
        self.age += dt;
        let mut event = None;
        // Forget you when you're far off (or gone).
        let you = s.you.filter(|y| y.distance(self.pos) < if self.mode == Mode::Wander { k.sense } else { k.forget });
        if you.is_none() && self.mode.hunting() {
            self.home = self.pos;
            self.go(Mode::Wander);
        }
        let bob = Vec3::Y * (self.age * 2.1).sin() * 0.35;
        let mut want: Option<Vec3> = None;
        match self.mode {
            Mode::Wander => {
                if self.timer > k.wander_every || self.pos.distance(self.goal) < 1.0 {
                    let a = roll() * std::f32::consts::TAU;
                    let r = roll() * k.roam;
                    self.goal = self.home + Vec3::new(a.cos() * r, (roll() - 0.5) * 4.0, a.sin() * r);
                    self.timer = 0.0;
                }
                want = Some(((self.goal - self.pos).normalize_or_zero() * k.wander_speed) + bob);
                self.glance -= dt;
                if self.glance <= 0.0 {
                    self.glance = 0.6 + roll() * 1.4;
                    let a = roll() * std::f32::consts::TAU;
                    self.look = self.pos + (self.goal - self.pos).normalize_or(Vec3::NEG_Z) * 4.0 + Vec3::new(a.cos(), (roll() - 0.5) * 1.5, a.sin()) * 2.0;
                }
                if let Some(y) = you {
                    // Take its place on the orbit from where it is.
                    let d = self.pos - y;
                    self.orbit = d.z.atan2(d.x);
                    self.open = 0.0;
                    self.go(Mode::Circle);
                    event = Some(Event::Noticed);
                }
            }
            Mode::Circle => {
                let y = you.unwrap_or(self.pos);
                self.look = y;
                self.orbit += self.spin * k.circle_speed / k.circle_radius.max(0.5) * dt;
                let spot = y + Vec3::new(self.orbit.cos() * k.circle_radius, k.circle_height, self.orbit.sin() * k.circle_radius) + bob;
                want = Some(((spot - self.pos) * ORBIT_PULL).clamp_length_max(k.circle_speed * 1.6));
                self.open = if s.guarding { 0.0 } else { self.open + dt };
                if self.open >= k.guard_wait {
                    self.go(Mode::Scream);
                    event = Some(Event::Scream);
                } else if self.timer >= k.circle_max {
                    self.heavy = false;
                    self.go(Mode::Windup);
                }
            }
            Mode::Scream => {
                self.look = you.unwrap_or(self.look);
                want = Some(Vec3::ZERO);
                if self.timer >= k.scream_time {
                    self.heavy = true;
                    event = Some(self.lunge(k, you));
                }
            }
            Mode::Windup => {
                let y = you.unwrap_or(self.look);
                self.look = y;
                want = Some(-(y - self.pos).normalize_or_zero() * DRAW_BACK);
                if self.timer >= k.windup {
                    event = Some(self.lunge(k, you));
                }
            }
            Mode::Lunge => {
                let ahead = self.vel.normalize_or_zero();
                self.look = self.pos + ahead * 4.0;
                if self.timer >= k.lunge_time || (self.aim - self.pos).dot(ahead) < 0.0 {
                    self.open = 0.0;
                    self.heavy = false;
                    self.struck = false;
                    self.go(Mode::Circle);
                }
            }
            Mode::Hurt => {
                self.vel *= (-DRAG * dt).exp();
                if self.timer >= k.hurt_time {
                    let a = roll() * std::f32::consts::TAU;
                    self.goal = self.pos + Vec3::new(a.cos(), (roll() - 0.5) * 0.6, a.sin()) * 3.0;
                    self.go(Mode::Dazed);
                }
            }
            Mode::Dazed => {
                want = Some((self.goal - self.pos).normalize_or_zero() * k.wander_speed * 0.6 + bob);
                self.glance -= dt;
                if self.glance <= 0.0 {
                    // Its eye rolls about while it finds its bearings.
                    self.glance = 0.2 + roll() * 0.2;
                    self.look = self.pos + Vec3::new(roll() - 0.5, roll() - 0.5, roll() - 0.5).normalize_or(Vec3::X) * 3.0;
                }
                if self.timer >= k.dazed_time {
                    self.go(if you.is_some() { Mode::Regain } else { Mode::Wander });
                    self.home = self.pos;
                }
            }
            Mode::Regain => {
                self.look = you.unwrap_or(self.look);
                want = Some(Vec3::ZERO + bob * 0.5);
                if self.timer >= k.regain_time {
                    self.heavy = false;
                    self.go(Mode::Windup);
                }
            }
        }
        if let Some(w) = want {
            self.vel += (w - self.vel).clamp_length_max(k.accel * dt);
        }
        self.travel(k, dt, solid);
        event
    }

    /// Start a lunge through where you are (or straight on if you're gone).
    fn lunge(&mut self, k: &WatcherKind, you: Option<Vec3>) -> Event {
        let y = you.unwrap_or(self.pos + self.vel.normalize_or(Vec3::NEG_Z) * 6.0);
        let dir = (y - self.pos).normalize_or(Vec3::NEG_Z);
        self.aim = y + dir * k.overshoot;
        self.vel = dir * if self.heavy { k.scream_speed } else { k.lunge_speed };
        self.struck = false;
        self.go(Mode::Lunge);
        Event::Lunge { heavy: self.heavy }
    }

    /// Move one axis at a time, stopping (or bouncing, if thrown) on blocks.
    fn travel(&mut self, k: &WatcherKind, dt: f32, solid: impl Fn(Vec3) -> bool) {
        let r = k.size * 0.45;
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
                self.vel[axis] *= if matches!(self.mode, Mode::Hurt | Mode::Lunge) { -WALL_BOUNCE } else { 0.0 };
                // A lunge into a wall knocks it silly.
                if self.mode == Mode::Lunge {
                    self.struck = true;
                    self.go(Mode::Hurt);
                }
            } else {
                self.pos = next;
            }
        }
    }
}

/// How many may be up at once after `seconds` on the plane.
pub fn cap(f: &Flock, seconds: f32) -> u32 {
    (f.cap as f32 + f.cap_per_minute * seconds / 60.0).floor().min(f.cap_max as f32) as u32
}

/// Seconds to the next flock; `every` is the plane's wave gap now (shrinking
/// as the pressure grows) against its first gap (`first_every`).
pub fn next_in(f: &Flock, every: f32, first_every: f32) -> f32 {
    (f.every * every / first_every.max(1.0)).max(f.every_min)
}

/// A flock's size: 1-3, bigger ones more likely the longer you stay.
pub fn size(seconds: f32, roll: f32) -> u32 {
    let most = (1.0 + seconds / 120.0).min(3.0);
    (1.0 + roll * most).floor().clamp(1.0, 3.0) as u32
}

/// Seats round a flock's point, spread out so they don't start on top of each other: (offset, orbit angle).
pub fn seats(n: u32, start: f32) -> Vec<(Vec3, f32)> {
    (0..n)
        .map(|i| {
            let a = start + i as f32 * std::f32::consts::TAU / n.max(1) as f32;
            let off = if n == 1 { Vec3::ZERO } else { Vec3::new(a.cos() * 2.2, (i as f32 - 1.0) * 0.6, a.sin() * 2.2) };
            (off, a)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind() -> WatcherKind {
        load(include_str!("../../../../assets/data/watcher.ron")).unwrap()
    }

    fn roller() -> impl FnMut() -> f32 {
        let mut x = 0x1234_5678u32;
        move || {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (x >> 8) as f32 / (1u32 << 24) as f32
        }
    }

    fn air(_: Vec3) -> bool {
        false
    }

    fn run(w: &mut Watcher, k: &WatcherKind, s: &Senses, secs: f32, roll: &mut impl FnMut() -> f32) -> Vec<Event> {
        let mut out = Vec::new();
        for _ in 0..(secs * 60.0) as usize {
            if let Some(e) = w.step(k, 1.0 / 60.0, s, air, roll) {
                out.push(e);
            }
        }
        out
    }

    #[test]
    fn it_wanders_near_home_until_it_sees_you() {
        let k = kind();
        let mut roll = roller();
        let mut w = Watcher::new(&k, Vec3::new(0.0, 50.0, 0.0), 1.0, 0.3);
        let far = Senses { you: Some(Vec3::new(500.0, 50.0, 0.0)), guarding: false };
        assert!(run(&mut w, &k, &far, 20.0, &mut roll).is_empty());
        assert_eq!(w.mode, Mode::Wander);
        assert!(w.pos.distance(w.home) < k.roam + 4.0);
        let near = Senses { you: Some(w.pos + Vec3::new(10.0, 0.0, 0.0)), guarding: true };
        assert_eq!(w.step(&k, 1.0 / 60.0, &near, air, &mut roll), Some(Event::Noticed));
        assert_eq!(w.mode, Mode::Circle);
    }

    #[test]
    fn an_open_guard_gets_a_scream_and_a_hard_lunge() {
        let k = kind();
        let mut roll = roller();
        let you = Vec3::new(0.0, 50.0, 0.0);
        let mut w = Watcher::new(&k, you + Vec3::new(8.0, 1.0, 0.0), 1.0, 0.3);
        let open = Senses { you: Some(you), guarding: false };
        let events = run(&mut w, &k, &open, k.guard_wait + 0.1, &mut roll);
        assert_eq!(events, vec![Event::Noticed, Event::Scream]);
        assert_eq!(w.mode, Mode::Scream);
        let events = run(&mut w, &k, &open, k.scream_time + 0.05, &mut roll);
        assert_eq!(events, vec![Event::Lunge { heavy: true }]);
        assert!(w.biting());
        assert_eq!(w.damage(&k), k.lunge_damage * k.scream_mult);
    }

    #[test]
    fn a_raised_guard_only_gets_a_plain_lunge() {
        let k = kind();
        let mut roll = roller();
        let you = Vec3::new(0.0, 50.0, 0.0);
        let mut w = Watcher::new(&k, you + Vec3::new(8.0, 1.0, 0.0), 1.0, 0.3);
        let guarded = Senses { you: Some(you), guarding: true };
        let events = run(&mut w, &k, &guarded, k.circle_max + k.windup + 0.1, &mut roll);
        assert_eq!(events, vec![Event::Noticed, Event::Lunge { heavy: false }]);
        assert_eq!(w.damage(&k), k.lunge_damage);
        // While it circled it kept round you at about its radius.
        let flat = Vec3::new(w.pos.x - you.x, 0.0, w.pos.z - you.z).length();
        assert!(flat > k.circle_radius * 0.5 && flat < k.circle_radius * 2.0, "{flat}");
    }

    #[test]
    fn lowering_the_guard_late_restarts_the_count() {
        let k = kind();
        let mut roll = roller();
        let you = Vec3::new(0.0, 50.0, 0.0);
        let mut w = Watcher::new(&k, you + Vec3::new(6.0, 1.0, 0.0), 1.0, 0.0);
        let open = Senses { you: Some(you), guarding: false };
        let guarded = Senses { you: Some(you), guarding: true };
        run(&mut w, &k, &open, k.guard_wait * 0.8, &mut roll);
        run(&mut w, &k, &guarded, 0.1, &mut roll);
        let events = run(&mut w, &k, &open, k.guard_wait * 0.8, &mut roll);
        assert!(!events.contains(&Event::Scream));
        assert_eq!(w.mode, Mode::Circle);
    }

    #[test]
    fn a_blow_throws_it_away_then_it_finds_you_and_attacks() {
        let k = kind();
        let mut roll = roller();
        let you = Vec3::new(0.0, 50.0, 0.0);
        let mut w = Watcher::new(&k, you + Vec3::new(3.0, 0.0, 0.0), 1.0, 0.0);
        let s = Senses { you: Some(you), guarding: true };
        w.step(&k, 1.0 / 60.0, &s, air, &mut roll);
        let before = w.pos.distance(you);
        assert!(!w.hit(&k, 3.0, you));
        assert_eq!(w.mode, Mode::Hurt);
        run(&mut w, &k, &s, k.hurt_time - 0.05, &mut roll);
        assert_eq!(w.mode, Mode::Hurt);
        assert!(w.pos.distance(you) > before + 2.0, "thrown away from you");
        let mut seen = vec![w.mode];
        for _ in 0..((0.05 + k.dazed_time + k.regain_time + k.windup + 0.3) * 60.0) as usize {
            w.step(&k, 1.0 / 60.0, &s, air, &mut roll);
            if seen.last() != Some(&w.mode) {
                seen.push(w.mode);
            }
        }
        assert_eq!(seen, vec![Mode::Hurt, Mode::Dazed, Mode::Regain, Mode::Windup, Mode::Lunge]);
        assert!(w.hit(&k, 100.0, you), "dead");
    }

    #[test]
    fn a_lunge_ends_past_you_and_never_goes_through_walls() {
        let k = kind();
        let mut roll = roller();
        let you = Vec3::new(0.0, 50.0, 0.0);
        let mut w = Watcher::new(&k, you + Vec3::new(8.0, 0.0, 0.0), 1.0, 0.0);
        w.mode = Mode::Windup;
        w.timer = k.windup;
        let s = Senses { you: Some(you), guarding: true };
        // A wall between it and you.
        let wall = |p: Vec3| p.x < 4.0 && p.x > 3.0;
        for _ in 0..60 {
            w.step(&k, 1.0 / 60.0, &s, wall, &mut roll);
            assert!(w.pos.x > 3.0, "{:?}", w.pos);
        }
        assert_ne!(w.mode, Mode::Lunge);
    }

    #[test]
    fn flocks_grow_and_come_faster_but_stay_small() {
        let k = kind();
        let f = &k.flock;
        assert_eq!(size(0.0, 0.99), 1);
        for s in [0.0, 100.0, 600.0, 1e6] {
            for r in [0.0, 0.5, 0.999] {
                assert!((1..=3).contains(&size(s, r)));
            }
        }
        assert_eq!(size(1e6, 0.999), 3);
        assert!(cap(f, 600.0) > cap(f, 0.0));
        assert_eq!(cap(f, 1e6), f.cap_max);
        assert_eq!(next_in(f, 28.0, 28.0), f.every);
        assert!(next_in(f, 8.0, 28.0) < f.every && next_in(f, 8.0, 28.0) >= f.every_min);
        let s = seats(3, 0.0);
        for i in 0..3 {
            for j in i + 1..3 {
                assert!(s[i].0.distance(s[j].0) > 2.0);
            }
        }
    }
}

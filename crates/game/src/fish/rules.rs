//! Flying fish's pure rules: how one swims, leaps out of the water at you,
//! flops about when it lands on dry ground and hops its way back to water.
//! No Bevy systems.
//!
//! Swim (under the surface; once it senses you it follows you along the
//! water and rises) -> Leap when it's at the surface near you (a glide aimed
//! through your eyes; a leap that meets you bites once) -> Fall (what's left
//! of the arc, or thrown by a blow or your guard) -> back in the water: Swim,
//! or on dry ground: Flop (hops towards the nearest water it can find, or any
//! way if none). Out of the water too long it starts to dry out and dies.

use bevy::math::Vec3;
use serde::Deserialize;

#[derive(Deserialize, Debug, Clone)]
pub struct Book {
    /// Astral places (astral.ron `chain`) where fish live in the water.
    pub places: Vec<u8>,
    pub kinds: Vec<FishKind>,
}

#[derive(Deserialize, Debug, Clone, Copy)]
pub struct School {
    /// Seconds into a visit before the first ones come.
    pub first: f32,
    /// Seconds between schools (shortened by the plane's pressure).
    pub every: f32,
    /// How many in a school while the plane is calm (threat 1-3), and after.
    pub calm: (u32, u32),
    pub late: (u32, u32),
    /// Most alive at once while calm; after the calm, `cap` plus one per threat level past 3.
    pub calm_cap: u32,
    pub cap: u32,
    /// How far from you a school comes in (in water).
    pub near: f32,
    pub far: f32,
}

#[derive(Deserialize, Debug, Clone)]
pub struct FishKind {
    pub name: String,
    pub size: f32,
    pub health: f32,
    /// Swimming speed and how fast it gets there.
    pub speed: f32,
    pub accel: f32,
    pub sense: f32,
    pub forget: f32,
    /// Leaps when it's this near you (flat distance) and at the surface.
    pub leap_range: f32,
    /// Flat speed of a leap; its arc is worked out from it.
    pub leap_speed: f32,
    /// Gravity's share while gliding on its fins (1 = falls like a stone).
    pub glide: f32,
    /// Seconds between leaps (min, max).
    pub rest: (f32, f32),
    pub bite: f32,
    pub knock: f32,
    /// Seconds between flops on land, how high and far one goes.
    pub flop_every: (f32, f32),
    pub flop_up: f32,
    pub flop_side: f32,
    /// How far round it looks for water from dry ground.
    pub water_reach: i32,
    /// Seconds out of water before it starts to dry out, then health lost a second.
    pub dry_after: f32,
    pub dry: f32,
    pub xp: f32,
    pub school: School,
    pub body: (f32, f32, f32),
    pub belly: (f32, f32, f32),
    pub fin: (f32, f32, f32),
    pub eye: (f32, f32, f32),
}

pub fn load(text: &str) -> Result<Book, String> {
    ron::from_str(text).map_err(|e| format!("fish.ron: {e}"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Swim,
    Leap,
    Fall,
    Flop,
}

/// What it knows this frame.
pub struct Senses {
    /// Your eyes, if you can be hunted (not flying, not dead).
    pub you: Option<Vec3>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Noticed,
    Leap,
    /// Came down in water.
    Splash,
    /// Came down (or flopped) on dry ground.
    Flop,
    /// Dried out on land.
    Dried,
}

pub const GRAVITY: f32 = 22.0;
/// How far under the surface it swims while waiting.
const DEPTH: f32 = 1.2;
/// Longest a leap's flight is aimed for.
const LEAP_TIME_MAX: f32 = 1.1;
/// How far round home it swims when it has nobody to hunt.
const ROAM: f32 = 5.0;

#[derive(Debug, Clone)]
pub struct Fish {
    pub kind: usize,
    pub pos: Vec3,
    pub vel: Vec3,
    pub home: Vec3,
    pub mode: Mode,
    /// Seconds in this mode.
    pub t: f32,
    pub health: f32,
    pub boost: f32,
    pub age: f32,
    /// Seconds before it may leap again.
    pub rest: f32,
    /// Seconds to the next flop.
    pub flop_in: f32,
    /// Seconds out of the water.
    pub dry_for: f32,
    /// Whether it has sensed you.
    pub hunting: bool,
    /// Whether this leap has bitten already.
    pub bit: bool,
}

impl Fish {
    pub fn new(k: &FishKind, kind: usize, at: Vec3, boost: f32, age: f32) -> Self {
        Fish {
            kind,
            pos: at,
            vel: Vec3::ZERO,
            home: at,
            mode: Mode::Swim,
            t: 0.0,
            health: k.health * boost,
            boost,
            age,
            rest: k.rest.0,
            flop_in: 0.0,
            dry_for: 0.0,
            hunting: false,
            bit: false,
        }
    }

    fn go(&mut self, mode: Mode) {
        self.mode = mode;
        self.t = 0.0;
    }

    pub fn damage(&self, k: &FishKind) -> f32 {
        k.bite * self.boost
    }

    /// A leap under way that hasn't bitten yet.
    pub fn biting(&self) -> bool {
        self.mode == Mode::Leap && !self.bit
    }

    /// Hurt it; true when it falls. A blow throws it away from `from`.
    pub fn hit(&mut self, k: &FishKind, damage: f32, from: Vec3) -> bool {
        self.health -= damage;
        self.thrown(k, from, 1.0);
        self.health <= 0.0
    }

    /// Thrown off (a blow or your guard): it tumbles down wherever that takes it.
    pub fn thrown(&mut self, k: &FishKind, from: Vec3, strength: f32) {
        let away = self.pos - from;
        let flat = Vec3::new(away.x, 0.0, away.z).normalize_or(Vec3::X);
        self.vel = (flat + Vec3::Y * 0.6).normalize() * k.knock * strength;
        self.bit = true;
        self.go(Mode::Fall);
    }

    /// Its leap met you and bit: it carries on past, falling.
    pub fn landed(&mut self) {
        self.bit = true;
        self.vel *= Vec3::new(0.5, 0.3, 0.5);
        self.go(Mode::Fall);
    }

    pub fn step(&mut self, k: &FishKind, dt: f32, s: &Senses, solid: impl Fn(Vec3) -> bool, wet: impl Fn(Vec3) -> bool, roll: &mut impl FnMut() -> f32) -> Option<Event> {
        self.t += dt;
        self.age += dt;
        self.rest -= dt;
        let mut event = None;
        let in_water = wet(self.pos);
        if in_water {
            self.dry_for = 0.0;
        } else {
            self.dry_for += dt;
        }
        let lost = s.you.is_none_or(|y| y.distance(self.pos) > k.forget);
        if lost {
            self.hunting = false;
        }
        match self.mode {
            Mode::Swim => {
                if !in_water {
                    // Its water ran out from under it (or it was set down dry).
                    self.go(if solid(self.pos - Vec3::Y * (k.size * 0.5 + 0.05)) { Mode::Flop } else { Mode::Fall });
                    return None;
                }
                if !self.hunting && s.you.is_some_and(|y| y.distance(self.pos) < k.sense) {
                    self.hunting = true;
                    event = Some(Event::Noticed);
                }
                let covered = wet(self.pos + Vec3::Y * 0.7);
                let want = match s.you.filter(|_| self.hunting) {
                    Some(you) => {
                        let flat = Vec3::new(you.x - self.pos.x, 0.0, you.z - self.pos.z);
                        let ready = self.rest <= 0.0;
                        if ready && !covered && flat.length() <= k.leap_range {
                            // At the surface and near enough: out it comes.
                            self.vel = aim_leap(self.pos, you, k);
                            self.bit = false;
                            self.rest = k.rest.0 + roll() * (k.rest.1 - k.rest.0);
                            self.go(Mode::Leap);
                            return Some(Event::Leap);
                        }
                        // Follow you along the water, just under the top; rise when ready.
                        let up = if ready { k.speed * 0.8 } else if covered { 0.0 } else { -k.speed * 0.3 };
                        let toward = if flat.length() > k.leap_range * 0.6 { flat.normalize() * k.speed } else { Vec3::new(-flat.z, 0.0, flat.x).normalize_or(Vec3::X) * k.speed * 0.5 };
                        toward + Vec3::Y * up
                    }
                    None => {
                        let a = self.age * 0.6 + self.kind as f32;
                        let spot = self.home + Vec3::new(a.cos() * ROAM, -DEPTH, a.sin() * ROAM);
                        (spot - self.pos).clamp_length_max(1.0) * k.speed * 0.4
                    }
                };
                let change = (want - self.vel).clamp_length_max(k.accel * dt);
                self.vel += change;
                self.swim(k, dt, &solid, &wet);
            }
            Mode::Leap | Mode::Fall => {
                let g = if self.mode == Mode::Leap { GRAVITY * k.glide } else { GRAVITY };
                self.vel.y -= g * dt;
                // A leap that's past you and dropping is just falling now.
                if self.mode == Mode::Leap && self.t > LEAP_TIME_MAX * 1.5 {
                    self.go(Mode::Fall);
                }
                let down = self.fly(k, dt, &solid);
                if wet(self.pos) && self.vel.y <= 0.0 && self.t > 0.1 {
                    self.vel *= 0.3;
                    self.home = self.pos;
                    self.go(Mode::Swim);
                    return Some(Event::Splash);
                }
                if down {
                    self.vel = Vec3::ZERO;
                    self.flop_in = k.flop_every.0;
                    self.go(Mode::Flop);
                    return Some(Event::Flop);
                }
            }
            Mode::Flop => {
                if in_water {
                    self.vel *= 0.3;
                    self.home = self.pos;
                    self.go(Mode::Swim);
                    return Some(Event::Splash);
                }
                if self.dry_for > k.dry_after {
                    self.health -= k.dry * dt;
                    if self.health <= 0.0 {
                        return Some(Event::Dried);
                    }
                }
                self.vel.y -= GRAVITY * dt;
                self.vel.x *= (1.0 - 3.0 * dt).max(0.0);
                self.vel.z *= (1.0 - 3.0 * dt).max(0.0);
                let down = self.fly(k, dt, &solid);
                if down {
                    self.vel.x *= 0.5;
                    self.vel.z *= 0.5;
                    self.flop_in -= dt;
                    if self.flop_in <= 0.0 {
                        self.flop_in = k.flop_every.0 + roll() * (k.flop_every.1 - k.flop_every.0);
                        // Towards water if it can see some, else any way; a flop now and then goes wrong.
                        let way = match nearest_water(self.pos, k.water_reach, &wet) {
                            Some(w) if roll() > 0.2 => Vec3::new(w.x - self.pos.x, 0.0, w.z - self.pos.z).normalize_or(Vec3::X),
                            _ => {
                                let a = roll() * std::f32::consts::TAU;
                                Vec3::new(a.cos(), 0.0, a.sin())
                            }
                        };
                        let up = k.flop_up * (0.7 + roll() * 0.6);
                        self.vel = way * k.flop_side * (0.6 + roll() * 0.6) + Vec3::Y * up;
                        event = Some(Event::Flop);
                    }
                }
            }
        }
        event
    }

    /// Swim one axis at a time, kept inside the water and out of blocks.
    fn swim(&mut self, k: &FishKind, dt: f32, solid: &impl Fn(Vec3) -> bool, wet: &impl Fn(Vec3) -> bool) {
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
            // Up to the surface is fine (that's where it leaps from); out sideways isn't.
            if solid(edge) || !wet(next) {
                self.vel[axis] = 0.0;
            } else {
                self.pos = next;
            }
        }
    }

    /// Move through the air one axis at a time; true if it came down on something.
    fn fly(&mut self, k: &FishKind, dt: f32, solid: &impl Fn(Vec3) -> bool) -> bool {
        let r = k.size * 0.5;
        let mut down = false;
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
                if axis == 1 && d < 0.0 {
                    down = true;
                }
                self.vel[axis] = if axis == 1 { 0.0 } else { -self.vel[axis] * 0.3 };
            } else {
                self.pos = next;
            }
        }
        down || (self.vel.y <= 0.0 && solid(self.pos - Vec3::Y * (r + 0.02)))
    }
}

/// The launch that carries a gliding fish from `from` through `to`.
pub fn aim_leap(from: Vec3, to: Vec3, k: &FishKind) -> Vec3 {
    let flat = Vec3::new(to.x - from.x, 0.0, to.z - from.z);
    let time = (flat.length() / k.leap_speed).clamp(0.35, LEAP_TIME_MAX);
    let g = GRAVITY * k.glide;
    let up = (to.y - from.y) / time + 0.5 * g * time;
    flat / time + Vec3::Y * up
}

/// The nearest water cell's centre within `reach` blocks (flat) and a few up or down.
pub fn nearest_water(from: Vec3, reach: i32, wet: &impl Fn(Vec3) -> bool) -> Option<Vec3> {
    let base = from.floor();
    let mut best: Option<(f32, Vec3)> = None;
    for dy in -3..=1 {
        for dx in -reach..=reach {
            for dz in -reach..=reach {
                let c = base + Vec3::new(dx as f32, dy as f32, dz as f32) + Vec3::splat(0.5);
                let d = (c - from).length_squared();
                if best.is_none_or(|(b, _)| d < b) && wet(c) {
                    best = Some((d, c));
                }
            }
        }
    }
    best.map(|(_, c)| c)
}

/// How many a school holds: from the calm or late count, never past the cap.
pub fn school_size(s: &School, calm: bool, threat: u8, live: u32, roll: f32) -> u32 {
    let (lo, hi) = if calm { s.calm } else { s.late };
    let cap = if calm { s.calm_cap } else { s.cap + threat.saturating_sub(3) as u32 };
    let n = lo + ((hi - lo + 1) as f32 * roll).floor() as u32;
    n.min(hi).min(cap.saturating_sub(live))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book() -> Book {
        load(include_str!("../../../../assets/data/fish.ron")).unwrap()
    }

    fn roller() -> impl FnMut() -> f32 {
        let mut n = 11u32;
        move || {
            n = n.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (n >> 8) as f32 / (1u32 << 24) as f32
        }
    }

    /// A pool (x < 0, y below 0) next to dry ground (x >= 0), floor at y -4 / y 0.
    fn solid(p: Vec3) -> bool {
        if p.x < 0.0 { p.y < -4.0 } else { p.y < 0.0 }
    }
    fn wet(p: Vec3) -> bool {
        p.x < 0.0 && (-4.0..0.0).contains(&p.y)
    }

    #[test]
    fn fish_ron_lives_in_the_flooded_crypt() {
        let b = book();
        assert!(b.places.contains(&2));
        for k in &b.kinds {
            assert!(k.sense < k.forget && k.rest.0 <= k.rest.1 && k.health > 0.0, "{}", k.name);
            assert!(k.school.calm.1 <= k.school.calm_cap && k.school.calm_cap <= 2, "{}: few while calm", k.name);
        }
    }

    #[test]
    fn it_leaps_out_of_the_water_through_your_head() {
        let b = book();
        let k = &b.kinds[0];
        let mut roll = roller();
        let you = Vec3::new(-2.0, 1.6, 0.0);
        let mut f = Fish::new(k, 0, Vec3::new(-6.0, -2.0, 0.0), 1.0, 0.0);
        f.rest = 0.0;
        let s = Senses { you: Some(you) };
        let mut events = vec![];
        let mut closest = f32::MAX;
        for _ in 0..(60 * 6) {
            if let Some(e) = f.step(k, 1.0 / 60.0, &s, solid, wet, &mut roll) {
                events.push(e);
            }
            if f.biting() {
                closest = closest.min(f.pos.distance(you));
            }
        }
        assert_eq!(events.first(), Some(&Event::Noticed));
        assert!(events.contains(&Event::Leap), "{events:?}");
        assert!(closest < 0.6, "a leap comes through your head: {closest}");
    }

    #[test]
    fn a_leap_aims_through_the_target() {
        let b = book();
        let k = &b.kinds[0];
        let from = Vec3::new(0.0, 0.0, 0.0);
        let to = Vec3::new(3.0, 2.5, 1.0);
        let v = aim_leap(from, to, k);
        let time = Vec3::new(3.0, 0.0, 1.0).length() / Vec3::new(v.x, 0.0, v.z).length();
        let y = v.y * time - 0.5 * GRAVITY * k.glide * time * time;
        assert!((y - to.y).abs() < 0.01);
    }

    #[test]
    fn stranded_it_flops_back_to_the_water() {
        let b = book();
        let k = &b.kinds[0];
        let mut roll = roller();
        let mut f = Fish::new(k, 0, Vec3::new(2.5, 0.5, 0.0), 1.0, 0.0);
        f.mode = Mode::Flop;
        let s = Senses { you: None };
        let mut splashed = false;
        for _ in 0..(60 * 20) {
            if f.step(k, 1.0 / 60.0, &s, solid, wet, &mut roll) == Some(Event::Splash) {
                splashed = true;
                break;
            }
        }
        assert!(splashed, "it got back in: at {}", f.pos);
        assert_eq!(f.mode, Mode::Swim);
    }

    #[test]
    fn with_no_water_near_it_dries_out() {
        let b = book();
        let k = &b.kinds[0];
        let mut roll = roller();
        let mut f = Fish::new(k, 0, Vec3::new(0.0, 0.5, 0.0), 1.0, 0.0);
        f.mode = Mode::Flop;
        let floor = |p: Vec3| p.y < 0.0;
        let dry = |_: Vec3| false;
        let mut dried = false;
        for _ in 0..(60.0 * (k.dry_after + k.health / k.dry + 2.0)) as usize {
            dried |= f.step(k, 1.0 / 60.0, &Senses { you: None }, floor, dry, &mut roll) == Some(Event::Dried);
            if dried {
                break;
            }
        }
        assert!(dried);
    }

    #[test]
    fn it_never_swims_out_of_its_water() {
        let b = book();
        let k = &b.kinds[0];
        let mut roll = roller();
        // You stand well inland, out of leaping range: it waits at the pool's edge.
        let s = Senses { you: Some(Vec3::new(k.leap_range + 8.0, 1.6, 0.0)) };
        let mut f = Fish::new(k, 0, Vec3::new(-3.0, -2.0, 0.0), 1.0, 0.0);
        f.hunting = true;
        for _ in 0..(60 * 8) {
            f.step(k, 1.0 / 60.0, &s, solid, wet, &mut roll);
            assert_eq!(f.mode, Mode::Swim);
            assert!(wet(f.pos), "left the water at {}", f.pos);
        }
    }

    #[test]
    fn schools_are_small_while_calm() {
        let s = School { first: 0.0, every: 1.0, calm: (1, 1), late: (2, 4), calm_cap: 1, cap: 4, near: 1.0, far: 2.0 };
        assert_eq!(school_size(&s, true, 1, 0, 0.9), 1);
        assert_eq!(school_size(&s, true, 3, 1, 0.9), 0);
        assert!((0..20).all(|i| (2..=4).contains(&school_size(&s, false, 4, 0, i as f32 / 20.0))));
        assert_eq!(school_size(&s, false, 6, 5, 0.9), 2);
    }
}

//! The giant worm's pure rules: how the head steers in each mood, how the
//! body follows it, and how blows split it into new worms. No Bevy systems;
//! `T` is whatever the game hangs on each segment (its entity).

use bevy::math::{Quat, Vec3};
use serde::Deserialize;

/// Pulls a leaping or stranded worm down, blocks/s².
pub const GRAVITY: f32 = 25.0;
/// A leap that hasn't come back down by now gives up and burrows.
const LEAP_MAX: f32 = 6.0;
/// How far under you it heads while chasing from afar.
const UNDER: f32 = 6.0;
/// How deep it dives to win room for a leap when it's close but too high.
const DIVE: f32 = 14.0;
/// The head steers clear of its own body within this many sizes.
const SHY: f32 = 1.6;
/// Body segments keep this share of their summed half sizes apart.
const ROOM: f32 = 0.95;

/// A worm kind (`assets/data/worm.ron`).
#[derive(Deserialize, Debug, Clone)]
pub struct WormKind {
    pub name: String,
    pub segments: usize,
    pub size: f32,
    pub taper: f32,
    pub length: f32,
    pub spacing: f32,
    pub head_health: f32,
    pub segment_health: f32,
    pub min_segments: usize,
    pub wander_speed: f32,
    pub burrow_speed: f32,
    pub turn: f32,
    pub wander_turn: f32,
    pub wander_every: f32,
    pub bend: f32,
    pub turn_ease: f32,
    pub sway: f32,
    pub sway_rate: f32,
    pub roam: f32,
    pub sense: f32,
    pub leap_range: f32,
    pub leap_depth: f32,
    pub leap_over: f32,
    pub leap_cooldown: f32,
    pub leap_speed: f32,
    pub bite: f32,
    pub body_damage: f32,
    pub hit_every: f32,
    pub head_color: (f32, f32, f32),
    pub body_color: (f32, f32, f32),
    pub ring_color: (f32, f32, f32),
    pub fang_color: (f32, f32, f32),
}

pub fn load(text: &str) -> Result<WormKind, String> {
    ron::from_str(text).map_err(|e| e.to_string())
}

/// What the worm is up to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Meandering underground round its home, nobody about.
    Wander,
    /// Tunnelling after you.
    Burrow,
    /// Bursting out of the ground at you, then falling back in.
    Leap,
}

/// One body section.
#[derive(Debug, Clone, PartialEq)]
pub struct Seg<T> {
    pub pos: Vec3,
    pub size: f32,
    pub health: f32,
    pub max: f32,
    pub part: T,
}

/// Something worth a sound or a spray of dirt.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Event {
    /// The head broke out of the ground here.
    Breach(Vec3),
    /// The head went back into the ground here.
    Dive(Vec3),
    /// It launched a leap from here.
    Leap(Vec3),
}

#[derive(Debug, Clone)]
pub struct Worm<T> {
    /// Head first.
    pub segs: Vec<Seg<T>>,
    pub vel: Vec3,
    pub mode: Mode,
    /// Where it wanders round.
    pub home: Vec3,
    /// Where it's heading while wandering.
    pub goal: Vec3,
    /// Seconds in this mood (or since the last wander goal).
    pub timer: f32,
    /// Seconds until it may leap again.
    pub cooldown: f32,
    /// Seconds until it may hurt you again.
    pub hit_cd: f32,
    /// The head was in the ground last step.
    pub buried: bool,
    /// Seconds alive (drives the weave).
    pub age: f32,
}

/// A small random source: a 0..1 number per call.
pub trait Dice {
    fn next(&mut self) -> f32;
}

impl<F: FnMut() -> f32> Dice for F {
    fn next(&mut self) -> f32 {
        self()
    }
}

impl<T> Worm<T> {
    /// A worm lying in a straight line from `head` back along `back`.
    pub fn new(kind: &WormKind, head: Vec3, back: Vec3, mut part: impl FnMut(usize) -> T) -> Self {
        let back = back.normalize_or(Vec3::NEG_Y);
        let n = kind.segments.max(1);
        let mut segs = Vec::with_capacity(n);
        let mut at = head;
        for i in 0..n {
            let f = if n > 1 { i as f32 / (n - 1) as f32 } else { 0.0 };
            let size = kind.size * (1.0 + (kind.taper - 1.0) * f);
            if i > 0 {
                at += back * gap(kind, segs.last().map_or(size, |s: &Seg<T>| s.size), size);
            }
            let max = if i == 0 { kind.head_health } else { kind.segment_health };
            segs.push(Seg { pos: at, size, health: max, max, part: part(i) });
        }
        Self { segs, vel: -back * kind.wander_speed, mode: Mode::Wander, home: head, goal: head, timer: kind.wander_every, cooldown: 0.0, hit_cd: 0.0, buried: true, age: 0.0 }
    }

    pub fn head(&self) -> Vec3 {
        self.segs[0].pos
    }

    /// Which way the head faces.
    pub fn facing(&self) -> Vec3 {
        match self.segs.get(1) {
            _ if self.vel.length_squared() > 0.01 => self.vel.normalize(),
            Some(s) => (self.segs[0].pos - s.pos).normalize_or(Vec3::Z),
            None => Vec3::Z,
        }
    }

    /// One step: pick a mood, steer the head (in the ground it swims any
    /// way it likes; in the air it falls), then drag the body after it.
    /// `target` is where you stand (feet), if it can go after you; `solid`
    /// says whether a point is inside the ground.
    pub fn step(&mut self, kind: &WormKind, dt: f32, target: Option<Vec3>, solid: impl Fn(Vec3) -> bool, dice: &mut impl Dice) -> Option<Event> {
        let head = self.head();
        let buried = solid(head);
        self.timer += dt;
        self.age += dt;
        self.cooldown = (self.cooldown - dt).max(0.0);
        self.hit_cd = (self.hit_cd - dt).max(0.0);
        let near = target.filter(|t| t.distance(head) <= kind.sense);
        let kept = target.filter(|t| t.distance(head) <= kind.sense * 2.0);
        let mut event = None;

        match self.mode {
            Mode::Wander if near.is_some() => self.set(Mode::Burrow),
            Mode::Burrow if kept.is_none() => {
                self.home = if buried { head } else { head - Vec3::Y * UNDER };
                self.set(Mode::Wander);
            }
            Mode::Leap if (self.vel.y < 0.0 && buried) || self.timer > LEAP_MAX => {
                self.cooldown = kind.leap_cooldown;
                self.set(if kept.is_some() { Mode::Burrow } else { Mode::Wander });
            }
            _ => {}
        }

        // Where the head wants to go, and how fast.
        let want = match self.mode {
            Mode::Wander => {
                if self.timer >= kind.wander_every || self.goal.distance(head) < kind.size * 2.0 {
                    self.timer = 0.0;
                    let a = dice.next() * std::f32::consts::TAU;
                    let r = kind.roam * (0.5 + 0.5 * dice.next());
                    let y = -(2.0 + dice.next() * 6.0);
                    self.goal = self.home + Vec3::new(a.cos() * r, y, a.sin() * r);
                }
                Some((self.goal, kind.wander_speed, kind.wander_turn))
            }
            Mode::Burrow => {
                let t = kept.unwrap_or(head);
                let flat = Vec3::new(t.x - head.x, 0.0, t.z - head.z).length();
                let depth = t.y - head.y;
                if buried && flat <= kind.leap_range && depth >= kind.leap_depth && self.cooldown <= 0.0 {
                    self.vel = leap_velocity(kind, head, t);
                    self.set(Mode::Leap);
                    event = Some(Event::Leap(head));
                    None
                } else if flat <= kind.leap_range {
                    Some((t - Vec3::Y * DIVE, kind.burrow_speed, kind.turn))
                } else {
                    Some((t - Vec3::Y * UNDER, kind.burrow_speed, kind.turn))
                }
            }
            Mode::Leap => None,
        };

        match want {
            Some((goal, speed, turn)) if buried => {
                let mut desired = (goal - head).normalize_or(self.facing());
                // Weave gently side to side, like something swimming.
                let side = Vec3::Y.cross(desired).normalize_or_zero();
                let weave = (self.age * kind.sway_rate * std::f32::consts::TAU).sin() * kind.sway.to_radians();
                desired = (desired + side * weave.tan()).normalize_or(desired);
                // Steer clear of its own body.
                desired = (desired + self.shy_of_self()).normalize_or(desired);
                let dir = turn_towards(self.vel.normalize_or(desired), desired, turn.to_radians() * dt);
                let now = self.vel.length();
                let speed = now + (speed - now) * (dt * 2.0).min(1.0);
                self.vel = dir * speed;
            }
            // Out of the ground: it falls like anything else.
            _ => self.vel.y -= GRAVITY * dt,
        }

        let next = head + self.vel * dt;
        self.segs[0].pos = next;
        self.follow(kind);
        let now_buried = solid(next);
        if event.is_none() && now_buried != self.buried {
            event = Some(if now_buried { Event::Dive(next) } else { Event::Breach(next) });
        }
        self.buried = now_buried;
        event
    }

    fn set(&mut self, mode: Mode) {
        self.mode = mode;
        self.timer = 0.0;
    }

    /// Each segment hangs its gap behind the one ahead (a chain pulled by the
    /// head), each joint bending at most `bend`, and never inside an earlier
    /// part of the body.
    pub fn follow(&mut self, kind: &WormKind) {
        let bend = kind.bend.to_radians();
        let mut ahead_dir = self.facing();
        for i in 1..self.segs.len() {
            let (ahead, size) = (self.segs[i - 1].pos, self.segs[i - 1].size);
            let want = gap(kind, size, self.segs[i].size);
            let pull = (ahead - self.segs[i].pos).normalize_or(ahead_dir);
            let dir = turn_towards(ahead_dir, pull, bend);
            let mut at = ahead - dir * want;
            // Pushed out of any earlier segment it would sit in.
            for j in 0..i.saturating_sub(2) {
                let o = &self.segs[j];
                let room = (o.size + self.segs[i].size) / 2.0 * ROOM;
                let d = at - o.pos;
                let len = d.length();
                if len < room {
                    at = o.pos + d.normalize_or(-dir) * room;
                    at = ahead + (at - ahead).normalize_or(-dir) * want;
                }
            }
            ahead_dir = (ahead - at).normalize_or(ahead_dir);
            self.segs[i].pos = at;
        }
    }

    /// A push away from the body for the head, stronger the closer it is.
    fn shy_of_self(&self) -> Vec3 {
        let head = self.head();
        let mut push = Vec3::ZERO;
        for s in self.segs.iter().skip(4) {
            let reach = (self.segs[0].size + s.size) / 2.0 * SHY;
            let d = head - s.pos;
            let len = d.length();
            if len < reach && len > 1e-3 {
                push += d / len * (1.0 - len / reach) * 2.0;
            }
        }
        push
    }

    /// Which way the body runs at segment `i`: along the line from the one
    /// behind to the one ahead, so each segment shares the bend with its
    /// neighbours (the head faces where it's going).
    pub fn tangent(&self, i: usize) -> Vec3 {
        let n = self.segs.len();
        if i == 0 || n < 2 {
            return self.facing();
        }
        let ahead = self.segs[i - 1].pos;
        let behind = if i + 1 < n { self.segs[i + 1].pos } else { self.segs[i].pos };
        (ahead - behind).normalize_or(self.facing())
    }

    /// A blow on segment `i`. Returns true if it was destroyed.
    pub fn hit(&mut self, i: usize, damage: f32) -> bool {
        let Some(s) = self.segs.get_mut(i) else { return false };
        s.health -= damage;
        s.health <= 0.0
    }

    /// After blows: break the worm at every destroyed segment. Each run of
    /// living segments at least `min_segments` long becomes a worm with its
    /// first segment as the head; the rest is returned to crumble away.
    pub fn split(self, kind: &WormKind) -> Split<T> {
        if self.segs.iter().all(|s| s.health > 0.0) {
            return Split { worms: vec![self], gone: Vec::new() };
        }
        let Worm { segs, vel, mode, home, goal, timer, cooldown, hit_cd, buried, age } = self;
        let mut out = Split { worms: Vec::new(), gone: Vec::new() };
        let mut pieces: Vec<(usize, Vec<Seg<T>>)> = Vec::new();
        for (i, s) in segs.into_iter().enumerate() {
            if s.health <= 0.0 {
                out.gone.push(s);
            } else {
                match pieces.last_mut() {
                    Some((start, run)) if *start + run.len() == i => run.push(s),
                    _ => pieces.push((i, vec![s])),
                }
            }
        }
        for (start, piece) in pieces {
            if piece.len() < kind.min_segments.max(1) {
                out.gone.extend(piece);
            } else if start == 0 {
                // Still the old head: it carries on as it was.
                out.worms.push(Worm { segs: piece, vel, mode, home, goal, timer, cooldown, hit_cd, buried, age });
            } else {
                // A new head: it heads on the way it was facing and hunts.
                let head = piece[0].pos;
                let dir = piece.get(1).map_or(Vec3::NEG_Y, |s| (head - s.pos).normalize_or(Vec3::NEG_Y));
                out.worms.push(Worm { segs: piece, vel: dir * kind.wander_speed, mode: Mode::Burrow, home: head, goal: head, timer: 0.0, cooldown: kind.leap_cooldown * 0.5, hit_cd: kind.hit_every, buried, age });
            }
        }
        out
    }
}

/// What's left after `split`.
#[derive(Debug)]
pub struct Split<T> {
    pub worms: Vec<Worm<T>>,
    /// Destroyed segments and pieces too short to live.
    pub gone: Vec<Seg<T>>,
}

/// Gap between two neighbouring segments' centres.
pub fn gap(kind: &WormKind, a: f32, b: f32) -> f32 {
    a.max(b) * kind.spacing
}

/// Turn `from` towards `to` by at most `max` radians (both unit vectors).
pub fn turn_towards(from: Vec3, to: Vec3, max: f32) -> Vec3 {
    let angle = from.angle_between(to);
    if !angle.is_finite() || angle <= max {
        return to;
    }
    let q = Quat::from_rotation_arc(from, to);
    (Quat::IDENTITY.slerp(q, max / angle) * from).normalize_or(to)
}

/// The launch that tops out `leap_over` above the target, as near over it
/// as the worm's leap speed allows.
pub fn leap_velocity(kind: &WormKind, from: Vec3, target: Vec3) -> Vec3 {
    let rise = (target.y + kind.leap_over - from.y).max(2.0);
    let up = (2.0 * GRAVITY * rise).sqrt();
    let to_top = up / GRAVITY;
    let flat = Vec3::new(target.x - from.x, 0.0, target.z - from.z);
    let along = (flat.length() / to_top).min(kind.leap_speed);
    flat.normalize_or_zero() * along + Vec3::Y * up
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind() -> WormKind {
        load(include_str!("../../../../assets/data/worm.ron")).unwrap()
    }

    fn dice() -> impl Dice {
        let mut s = 0x1234_5678u32;
        move || {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            (s % 10_000) as f32 / 10_000.0
        }
    }

    /// Ground below y = 0.
    fn ground(p: Vec3) -> bool {
        p.y < 0.0
    }

    fn worm() -> Worm<usize> {
        Worm::new(&kind(), Vec3::new(0.0, -8.0, 0.0), Vec3::X, |i| i)
    }

    #[test]
    fn loads_and_lays_out() {
        let k = kind();
        let w = worm();
        assert_eq!(w.segs.len(), k.segments);
        assert!(w.segs.windows(2).all(|p| p[1].size <= p[0].size));
        assert_eq!(w.segs[0].max, k.head_health);
    }

    #[test]
    fn body_keeps_its_gaps() {
        let k = kind();
        let mut w = worm();
        let mut d = dice();
        for _ in 0..600 {
            w.step(&k, 1.0 / 60.0, None, ground, &mut d);
        }
        for p in w.segs.windows(2) {
            assert!(p[0].pos.distance(p[1].pos) <= gap(&k, p[0].size, p[1].size) + 1e-3);
        }
        assert_eq!(w.mode, Mode::Wander);
    }

    #[test]
    fn wanders_round_home_underground() {
        let k = kind();
        let mut w = worm();
        let mut d = dice();
        for _ in 0..60 * 30 {
            w.step(&k, 1.0 / 60.0, None, ground, &mut d);
            assert!(w.head().distance(w.home) < k.roam + 30.0);
        }
    }

    #[test]
    fn notices_chases_and_leaps() {
        let k = kind();
        let mut w = worm();
        let mut d = dice();
        let you = Vec3::new(20.0, 0.0, 5.0);
        let mut leapt = false;
        let mut breached = false;
        for _ in 0..60 * 20 {
            match w.step(&k, 1.0 / 60.0, Some(you), ground, &mut d) {
                Some(Event::Leap(_)) => leapt = true,
                Some(Event::Breach(_)) => breached = true,
                _ => {}
            }
            if leapt && breached {
                break;
            }
        }
        assert!(leapt, "never leapt");
        assert!(breached, "never broke the surface");
    }

    /// Hunting you round and round for a minute: no joint bends past the
    /// limit (a little slack for the pushes apart) and no two segments that
    /// aren't neighbours overlap.
    #[test]
    fn bends_and_stays_out_of_itself() {
        let k = kind();
        let mut w = worm();
        let mut d = dice();
        for f in 0..60 * 60 {
            let t = f as f32 / 60.0;
            let you = Vec3::new((t * 0.7).cos() * 10.0, 0.0, (t * 0.7).sin() * 10.0);
            w.step(&k, 1.0 / 60.0, Some(you), ground, &mut d);
            for i in 2..w.segs.len() {
                let a = (w.segs[i - 2].pos - w.segs[i - 1].pos).normalize();
                let b = (w.segs[i - 1].pos - w.segs[i].pos).normalize();
                assert!(a.angle_between(b).to_degrees() <= k.bend * 2.0 + 1.0, "joint {i} bent {}", a.angle_between(b).to_degrees());
            }
            for i in 3..w.segs.len() {
                for j in 0..i - 2 {
                    let room = (w.segs[i].size + w.segs[j].size) / 2.0 * 0.8;
                    assert!(w.segs[i].pos.distance(w.segs[j].pos) >= room, "{i} inside {j}");
                }
            }
        }
    }

    #[test]
    fn leap_tops_out_above_you() {
        let k = kind();
        let from = Vec3::new(0.0, -6.0, 0.0);
        let you = Vec3::new(4.0, 0.0, 0.0);
        let v = leap_velocity(&k, from, you);
        let top = from.y + v.y * v.y / (2.0 * GRAVITY);
        assert!((top - (you.y + k.leap_over)).abs() < 1e-3);
        let at_top = from.x + v.x * v.y / GRAVITY;
        assert!((at_top - you.x).abs() < 1e-3);
    }

    #[test]
    fn falls_back_in_after_a_leap() {
        let k = kind();
        let mut w = worm();
        w.vel = leap_velocity(&k, w.head(), Vec3::new(3.0, 0.0, 0.0));
        w.mode = Mode::Leap;
        let mut d = dice();
        for _ in 0..60 * 4 {
            w.step(&k, 1.0 / 60.0, Some(Vec3::new(3.0, 0.0, 0.0)), ground, &mut d);
        }
        assert_ne!(w.mode, Mode::Leap);
        assert!(w.cooldown > 0.0 || w.mode == Mode::Burrow);
    }

    #[test]
    fn turning_is_limited() {
        let v = turn_towards(Vec3::X, Vec3::NEG_X, 0.5);
        assert!((v.angle_between(Vec3::X) - 0.5).abs() < 1e-3);
        assert_eq!(turn_towards(Vec3::X, Vec3::Y, 3.0), Vec3::Y);
    }

    #[test]
    fn segments_take_their_own_damage() {
        let k = kind();
        let mut w = worm();
        assert!(!w.hit(5, k.segment_health - 1.0));
        assert_eq!(w.segs[5].health, 1.0);
        assert!(w.segs.iter().enumerate().all(|(i, s)| i == 5 || s.health == s.max));
    }

    #[test]
    fn middle_cut_makes_two_worms() {
        let k = kind();
        let mut w = worm();
        let cut = k.segments / 2 - 1;
        w.hit(cut, 1000.0);
        let s = w.split(&k);
        assert_eq!(s.worms.len(), 2);
        assert_eq!(s.gone.iter().map(|g| g.part).collect::<Vec<_>>(), vec![cut]);
        assert_eq!(s.worms[0].segs[0].part, 0);
        assert_eq!(s.worms[0].segs.len(), cut);
        // The back half's front segment is its new head, and it's on the hunt.
        assert_eq!(s.worms[1].segs[0].part, cut + 1);
        assert_eq!(s.worms[1].segs.len(), k.segments - cut - 1);
        assert_eq!(s.worms[1].mode, Mode::Burrow);
    }

    #[test]
    fn head_cut_promotes_the_next() {
        let k = kind();
        let mut w = worm();
        w.hit(0, 1000.0);
        let s = w.split(&k);
        assert_eq!(s.worms.len(), 1);
        assert_eq!(s.worms[0].segs[0].part, 1);
    }

    #[test]
    fn short_pieces_crumble() {
        let k = kind();
        let mut w = worm();
        let n = k.segments;
        w.hit(n - 2, 1000.0);
        w.hit(2, 1000.0);
        let s = w.split(&k);
        // 0..2 is two long (crumbles), 3..n-2 lives, the last one crumbles.
        assert_eq!(s.worms.len(), 1);
        assert_eq!(s.worms[0].segs[0].part, 3);
        let mut gone: Vec<usize> = s.gone.iter().map(|g| g.part).collect();
        gone.sort();
        assert_eq!(gone, vec![0, 1, 2, n - 2, n - 1]);
    }

    #[test]
    fn whole_worm_untouched_stays_one() {
        let k = kind();
        let s = worm().split(&k);
        assert_eq!(s.worms.len(), 1);
        assert!(s.gone.is_empty());
    }
}

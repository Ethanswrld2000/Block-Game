//! The bone serpent's pure rules: how the skull steers in each mood, the
//! vertical slither, how the vertebrae follow, the shared health pool and
//! which vertebrae loose spirit flames. No Bevy systems; `T` is whatever the
//! game hangs on each vertebra (its entity).

use bevy::math::Vec3;
use serde::Deserialize;

use crate::worm::rules::turn_towards;

/// A swoop that hasn't come near you by now gives up.
const SWOOP_FAR: f32 = 2.0;
/// How far round the circle (radians) the skull aims ahead of where it is.
const LEAD: f32 = 0.6;
/// The last few vertebrae are too small to carry a flame.
const TAIL_BARE: usize = 3;

/// The serpent kind (`assets/data/serpent.ron`).
#[derive(Deserialize, Debug, Clone)]
pub struct SerpentKind {
    pub name: String,
    pub segments: usize,
    pub size: f32,
    pub taper: f32,
    pub spacing: f32,
    pub health: f32,
    pub speed: f32,
    pub turn: f32,
    pub bend: f32,
    pub radius: f32,
    pub low: f32,
    pub high: f32,
    pub rise_every: f32,
    pub slither: f32,
    pub slither_rate: f32,
    pub sense: f32,
    pub roam: f32,
    pub wander_every: f32,
    pub swoop_every: f32,
    pub swoop_speed: f32,
    pub swoop_turn: f32,
    pub swoop_max: f32,
    pub flame_every: usize,
    pub flame_range: f32,
    pub flame_cooldown: f32,
    pub flame_speed: f32,
    pub flame_damage: f32,
    pub bite: f32,
    pub body_damage: f32,
    pub hit_every: f32,
    pub xp: f32,
    pub spawn_roll: f32,
    pub spawn_chance: f32,
    pub spawn_per_threat: f32,
    pub bone_color: (f32, f32, f32),
    pub skull_color: (f32, f32, f32),
    pub flame_color: (f32, f32, f32),
}

pub fn load(text: &str) -> Result<SerpentKind, String> {
    ron::from_str(text).map_err(|e| e.to_string())
}

/// What the serpent is up to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Coming up out of its portal, skull first, straight up; eyes shut.
    Rise,
    /// Drifting round where it started, nobody about.
    Wander,
    /// Circling above you, flames flying.
    Circle,
    /// Diving at you to bite, then back up to the circle.
    Swoop,
}

/// One vertebra (the first is the skull).
#[derive(Debug, Clone, PartialEq)]
pub struct Seg<T> {
    pub pos: Vec3,
    pub size: f32,
    /// Carries a spirit flame.
    pub flame: bool,
    /// Seconds until its flame can fly again.
    pub cooldown: f32,
    pub part: T,
}

/// A flame loosed this step: from where, how fast.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Flame {
    pub from: Vec3,
    pub vel: Vec3,
}

pub trait Dice {
    fn next(&mut self) -> f32;
}

impl<F: FnMut() -> f32> Dice for F {
    fn next(&mut self) -> f32 {
        self()
    }
}

#[derive(Debug, Clone)]
pub struct Serpent<T> {
    pub segs: Vec<Seg<T>>,
    pub health: f32,
    pub max: f32,
    /// Where the skull's path runs; the skull itself rides the slither wave above and below it.
    pub core: Vec3,
    /// Way the path heads (unit).
    pub dir: Vec3,
    pub mode: Mode,
    pub home: Vec3,
    pub goal: Vec3,
    /// Which way round it circles you (+1 or -1).
    pub spin: f32,
    /// Seconds in this mode.
    pub timer: f32,
    /// Seconds until it swoops again.
    pub swoop_cd: f32,
    /// Seconds until a touch hurts again.
    pub hit_cd: f32,
    /// Slither wave phase, radians.
    pub phase: f32,
    pub age: f32,
    /// While rising: seconds to wait for the portal to open, then seconds to rise.
    pub wait: f32,
    pub rise_for: f32,
}

/// Head to tail, blocks.
pub fn length(kind: &SerpentKind) -> f32 {
    (1..kind.segments).map(|i| size_at(kind, i - 1).max(size_at(kind, i)) * kind.spacing).sum()
}

/// The astral threat level after this many seconds on the plane: one more every
/// two minutes, 1..=10. The same as `astral::rules::threat` in the threat level
/// change; use that once it is in.
pub fn threat(seconds: f32) -> u8 {
    (1.0 + (seconds.max(0.0) / 120.0).floor()).min(10.0) as u8
}

/// The chance a serpent comes on one roll at this threat level.
pub fn spawn_chance(kind: &SerpentKind, threat: u8) -> f32 {
    (kind.spawn_chance + kind.spawn_per_threat * threat.saturating_sub(1) as f32).clamp(0.0, 1.0)
}

/// Vertebra `i`'s size along the taper.
pub fn size_at(kind: &SerpentKind, i: usize) -> f32 {
    let n = kind.segments.max(2) - 1;
    let t = i as f32 / n as f32;
    kind.size * (1.0 - t * (1.0 - kind.taper))
}

/// Seconds from the skull coming up to the tail clearing the portal.
pub fn rise_seconds(kind: &SerpentKind) -> f32 {
    (length(kind) + kind.size * 2.0) / kind.speed.max(0.1)
}

/// Does vertebra `i` carry a flame?
pub fn has_flame(kind: &SerpentKind, i: usize) -> bool {
    let n = kind.flame_every.max(1);
    i > 0 && i + TAIL_BARE < kind.segments && i % n == n / 2
}

impl<T> Serpent<T> {
    /// A serpent with its skull at `head`, the body laid out along `back`.
    pub fn new(kind: &SerpentKind, head: Vec3, back: Vec3, mut part: impl FnMut(usize) -> T) -> Self {
        let back = back.normalize_or(Vec3::X);
        let mut segs = Vec::with_capacity(kind.segments);
        let mut at = head;
        for i in 0..kind.segments {
            let size = size_at(kind, i);
            if i > 0 {
                at += back * segs.last().map_or(size, |s: &Seg<T>| s.size.max(size)) * kind.spacing;
            }
            let flame = has_flame(kind, i);
            // Flames start out of step, so they don't all fly at once.
            let cooldown = if flame { kind.flame_cooldown * (0.5 + 0.5 * (i as f32 * 0.37).fract()) } else { 0.0 };
            segs.push(Seg { pos: at, size, flame, cooldown, part: part(i) });
        }
        Self { segs, health: kind.health, max: kind.health, core: head, dir: -back, mode: Mode::Wander, home: head, goal: head, spin: 1.0, timer: 0.0, swoop_cd: kind.swoop_every, hit_cd: 0.0, phase: 0.0, age: 0.0, wait: 0.0, rise_for: 0.0 }
    }

    /// A serpent coming up through a flat portal at `mouth`: the skull just under it,
    /// the body hanging straight down. It waits `wait` seconds (the portal opening),
    /// then rises until its tail is out.
    pub fn rising(kind: &SerpentKind, mouth: Vec3, wait: f32, part: impl FnMut(usize) -> T) -> Self {
        let mut s = Self::new(kind, mouth - Vec3::Y * kind.size, Vec3::NEG_Y, part);
        s.mode = Mode::Rise;
        s.wait = wait;
        s.rise_for = rise_seconds(kind);
        s
    }

    /// Its eyes are open (shut while it rises).
    pub fn awake(&self) -> bool {
        self.mode != Mode::Rise
    }

    pub fn head(&self) -> Vec3 {
        self.segs.first().map_or(self.core, |s| s.pos)
    }

    pub fn alive(&self) -> bool {
        self.health > 0.0
    }

    /// Health left as a share of the whole (for the bar).
    pub fn share(&self) -> f32 {
        (self.health / self.max.max(1.0)).clamp(0.0, 1.0)
    }

    /// A blow anywhere on the body comes off the one pool. True if it killed.
    pub fn hit(&mut self, damage: f32) -> bool {
        let was = self.alive();
        self.health -= damage;
        if matches!(self.mode, Mode::Wander) {
            self.set(Mode::Circle);
        }
        was && !self.alive()
    }

    fn set(&mut self, mode: Mode) {
        self.mode = mode;
        self.timer = 0.0;
    }

    /// How high above you it hovers now (drifts within `low..high`).
    pub fn hover(&self, kind: &SerpentKind) -> f32 {
        let mid = (kind.low + kind.high) / 2.0;
        let half = (kind.high - kind.low) / 2.0;
        mid + half * (self.age * std::f32::consts::TAU / kind.rise_every.max(0.1)).sin()
    }

    /// The point on its circle round `target` it steers for: a little ahead of
    /// where it is, at `radius`, `hover` above.
    pub fn circle_point(&self, kind: &SerpentKind, target: Vec3) -> Vec3 {
        let off = self.core - target;
        let a = off.z.atan2(off.x) + self.spin * LEAD;
        target + Vec3::new(a.cos() * kind.radius, self.hover(kind), a.sin() * kind.radius)
    }

    /// One step. `target` is where you stand (None = it leaves you be);
    /// `solid` says whether a point is inside the ground. Returns true when a
    /// swoop starts.
    pub fn step(&mut self, kind: &SerpentKind, dt: f32, target: Option<Vec3>, solid: impl Fn(Vec3) -> bool, dice: &mut impl Dice) -> bool {
        self.age += dt;
        self.timer += dt;
        self.hit_cd = (self.hit_cd - dt).max(0.0);
        if self.mode == Mode::Rise {
            if self.timer >= self.wait {
                self.dir = Vec3::Y;
                self.core += Vec3::Y * kind.speed * dt;
                if let Some(h) = self.segs.first_mut() {
                    h.pos = self.core;
                }
                self.follow(kind);
            }
            if self.timer >= self.wait + self.rise_for {
                self.home = self.core;
                self.set(Mode::Wander);
            }
            return false;
        }
        let mut swooped = false;
        let near = target.filter(|t| self.core.distance(*t) <= kind.sense * if self.mode == Mode::Wander { 1.0 } else { 2.0 });
        match (self.mode, near) {
            (Mode::Wander, Some(_)) => {
                self.spin = if dice.next() < 0.5 { 1.0 } else { -1.0 };
                self.set(Mode::Circle);
            }
            (Mode::Circle | Mode::Swoop, None) => {
                self.home = self.core;
                self.set(Mode::Wander);
            }
            _ => {}
        }
        let (want, speed, turn) = match (self.mode, near) {
            (Mode::Circle, Some(t)) => {
                self.swoop_cd -= dt;
                // Only from the circle: it must be up there to dive.
                if self.swoop_cd <= 0.0 && (self.core - t).y > kind.low * 0.5 {
                    self.set(Mode::Swoop);
                    swooped = true;
                }
                (self.circle_point(kind, t), kind.speed, kind.turn)
            }
            (Mode::Swoop, Some(t)) => {
                let chest = t + Vec3::Y * 0.9;
                if self.timer > kind.swoop_max || self.core.distance(chest) < SWOOP_FAR {
                    self.swoop_cd = kind.swoop_every * (0.8 + 0.4 * dice.next());
                    self.set(Mode::Circle);
                }
                (chest, kind.swoop_speed, kind.swoop_turn)
            }
            _ => {
                if self.timer >= kind.wander_every || self.core.distance(self.goal) < 3.0 {
                    let a = dice.next() * std::f32::consts::TAU;
                    let r = kind.roam * (0.3 + 0.7 * dice.next());
                    self.goal = self.home + Vec3::new(a.cos() * r, (dice.next() - 0.5) * kind.high * 2.0, a.sin() * r);
                    self.timer = 0.0;
                }
                (self.goal, kind.speed * 0.6, kind.turn * 0.6)
            }
        };
        let mut to = (want - self.core).normalize_or(self.dir);
        // Climbs over ground in its way.
        if solid(self.core + self.dir * kind.size * 2.5) {
            to = (to + Vec3::Y * 2.0).normalize_or(Vec3::Y);
        }
        self.dir = turn_towards(self.dir, to, kind.turn.max(turn).to_radians() * dt);
        let next = self.core + self.dir * speed * dt;
        // Never into the ground: blocked, it rises straight up instead.
        if solid(next) {
            self.core += Vec3::Y * speed * dt;
            self.dir = turn_towards(self.dir, Vec3::Y, turn.to_radians() * dt);
        } else {
            self.core = next;
        }
        // The slither: the skull rides a wave above and below its path, which
        // the body traces behind it. Flatter in a swoop so the bite lands.
        self.phase = (self.phase + kind.slither_rate * std::f32::consts::TAU * dt) % std::f32::consts::TAU;
        let amp = if self.mode == Mode::Swoop { kind.slither * 0.3 } else { kind.slither };
        if let Some(h) = self.segs.first_mut() {
            h.pos = self.core + Vec3::Y * amp * self.phase.sin();
        }
        self.follow(kind);
        swooped
    }

    /// Each vertebra hangs its gap behind the one ahead, each joint bending at most `bend`.
    pub fn follow(&mut self, kind: &SerpentKind) {
        let bend = kind.bend.to_radians();
        let mut ahead_dir = self.dir;
        for i in 1..self.segs.len() {
            let (ahead, size) = (self.segs[i - 1].pos, self.segs[i - 1].size);
            let want = size.max(self.segs[i].size) * kind.spacing;
            let pull = (ahead - self.segs[i].pos).normalize_or(ahead_dir);
            let dir = turn_towards(ahead_dir, pull, bend);
            let at = ahead - dir * want;
            ahead_dir = (ahead - at).normalize_or(ahead_dir);
            self.segs[i].pos = at;
        }
    }

    /// Which way the body runs at vertebra `i` (the skull faces its path).
    pub fn tangent(&self, i: usize) -> Vec3 {
        let n = self.segs.len();
        if i == 0 || n < 2 {
            return (self.segs[0].pos - self.segs[1.min(n - 1)].pos).normalize_or(self.dir);
        }
        let ahead = self.segs[i - 1].pos;
        let behind = if i + 1 < n { self.segs[i + 1].pos } else { self.segs[i].pos };
        (ahead - behind).normalize_or(self.dir)
    }

    /// Flames loosed this step at `target` (your chest): only while circling,
    /// from flame vertebrae in range with a clear line (`clear(from, to)`).
    pub fn fire(&mut self, kind: &SerpentKind, dt: f32, target: Option<Vec3>, clear: impl Fn(Vec3, Vec3) -> bool, dice: &mut impl Dice) -> Vec<Flame> {
        let mut out = Vec::new();
        let circling = self.mode == Mode::Circle;
        for s in self.segs.iter_mut().filter(|s| s.flame) {
            s.cooldown = (s.cooldown - dt).max(0.0);
            let Some(t) = target.filter(|_| circling) else { continue };
            if s.cooldown > 0.0 || s.pos.distance(t) > kind.flame_range || !clear(s.pos, t) {
                continue;
            }
            let vel = (t - s.pos).normalize_or(Vec3::NEG_Y) * kind.flame_speed;
            out.push(Flame { from: s.pos, vel });
            s.cooldown = kind.flame_cooldown * (0.75 + 0.5 * dice.next());
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind() -> SerpentKind {
        load(include_str!("../../../../assets/data/serpent.ron")).unwrap()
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

    fn air(_: Vec3) -> bool {
        false
    }

    fn serpent() -> Serpent<usize> {
        Serpent::new(&kind(), Vec3::new(30.0, 20.0, 0.0), Vec3::X, |i| i)
    }

    #[test]
    fn rarer_early_commoner_as_the_threat_rises() {
        let k = kind();
        assert_eq!(threat(0.0), 1);
        assert_eq!(threat(125.0), 2);
        assert_eq!(threat(99_999.0), 10);
        let chances: Vec<f32> = (1..=10).map(|l| spawn_chance(&k, l)).collect();
        assert!(chances.windows(2).all(|w| w[1] > w[0]));
        assert!(chances[0] < 0.1, "rare at first: {}", chances[0]);
        assert!(chances[9] > chances[0] * 5.0);
    }

    #[test]
    fn rises_out_of_its_portal_skull_first() {
        let k = kind();
        let mouth = Vec3::new(0.0, 30.0, 0.0);
        let mut s = Serpent::rising(&k, mouth, 0.5, |i| i);
        let mut d = dice();
        assert!(!s.awake());
        assert!(s.segs.iter().all(|g| g.pos.y < mouth.y && g.pos.x == 0.0));
        let start = s.head();
        // Still while the portal opens.
        for _ in 0..20 {
            s.step(&k, 1.0 / 60.0, Some(Vec3::ZERO), air, &mut d);
        }
        assert_eq!(s.head(), start);
        let mut flames = 0;
        while s.mode == Mode::Rise {
            s.step(&k, 1.0 / 60.0, Some(Vec3::ZERO), air, &mut d);
            flames += s.fire(&k, 1.0 / 60.0, Some(Vec3::ZERO), |_, _| true, &mut d).len();
            assert!(s.timer < 20.0);
        }
        assert_eq!(flames, 0, "no flames while rising");
        assert!(s.awake());
        // The whole body came up through the hole, straight.
        assert!(s.segs.iter().all(|g| g.pos.y > mouth.y && g.pos.x.abs() < 1e-3 && g.pos.z.abs() < 1e-3));
    }

    #[test]
    fn loads_and_lays_out() {
        let k = kind();
        let s = serpent();
        assert_eq!(s.segs.len(), k.segments);
        assert!(s.segs.windows(2).all(|w| w[1].size <= w[0].size));
        assert!(s.segs.iter().any(|s| s.flame));
        assert!(!s.segs[0].flame);
        assert!(!s.segs.last().unwrap().flame);
    }

    #[test]
    fn one_health_pool_for_every_part() {
        let k = kind();
        let mut s = serpent();
        assert!(!s.hit(k.health * 0.5));
        assert!(!s.hit(k.health * 0.4));
        assert_eq!(s.segs.len(), k.segments, "it never splits");
        assert!((s.share() - 0.1).abs() < 1e-3);
        assert!(s.hit(k.health));
        assert!(!s.alive());
        assert!(!s.hit(10.0), "only the killing blow counts");
    }

    /// Runs it at you (standing at the origin) until it's had time to settle into its circle.
    fn circling() -> (SerpentKind, Serpent<usize>, impl Dice) {
        let k = kind();
        let mut s = serpent();
        let mut d = dice();
        s.swoop_cd = 1e9;
        for _ in 0..60 * 30 {
            s.step(&k, 1.0 / 60.0, Some(Vec3::ZERO), air, &mut d);
        }
        (k, s, d)
    }

    #[test]
    fn circles_above_you_at_its_radius() {
        let (k, mut s, mut d) = circling();
        assert_eq!(s.mode, Mode::Circle);
        let mut turned = 0.0;
        let mut last = s.core.z.atan2(s.core.x);
        for _ in 0..60 * 20 {
            s.step(&k, 1.0 / 60.0, Some(Vec3::ZERO), air, &mut d);
            let flat = Vec3::new(s.core.x, 0.0, s.core.z).length();
            assert!((flat - k.radius).abs() < 3.0, "flat distance {flat}");
            let h = s.head().y;
            assert!(h > k.low - k.slither - 1.0 && h < k.high + k.slither + 1.0, "height {h}");
            let a = s.core.z.atan2(s.core.x);
            let mut da = a - last;
            if da > std::f32::consts::PI {
                da -= std::f32::consts::TAU;
            } else if da < -std::f32::consts::PI {
                da += std::f32::consts::TAU;
            }
            turned += da;
            last = a;
        }
        assert!(turned.abs() > std::f32::consts::TAU, "it goes all the way round ({turned} rad)");
    }

    #[test]
    fn slithers_up_and_down() {
        let (k, mut s, mut d) = circling();
        let (mut lo, mut hi) = (f32::MAX, f32::MIN);
        for _ in 0..60 * 4 {
            s.step(&k, 1.0 / 60.0, Some(Vec3::ZERO), air, &mut d);
            let off = s.head().y - s.core.y;
            lo = lo.min(off);
            hi = hi.max(off);
        }
        assert!(hi > k.slither * 0.9 && lo < -k.slither * 0.9, "{lo}..{hi}");
        // The wave runs down the body: vertebrae along it sit at different heights from each other.
        let ys: Vec<f32> = s.segs.iter().map(|g| g.pos.y).collect();
        let spread = ys.iter().cloned().fold(f32::MIN, f32::max) - ys.iter().cloned().fold(f32::MAX, f32::min);
        assert!(spread > 1.0, "body height spread {spread}");
    }

    #[test]
    fn body_keeps_its_gaps_and_bend() {
        let (k, s, _) = circling();
        for i in 1..s.segs.len() {
            let gap = s.segs[i - 1].pos.distance(s.segs[i].pos);
            let want = s.segs[i - 1].size.max(s.segs[i].size) * k.spacing;
            assert!((gap - want).abs() < 1e-3, "gap {i}: {gap} vs {want}");
        }
    }

    #[test]
    fn swoops_at_you_and_climbs_back() {
        let (k, mut s, mut d) = circling();
        s.swoop_cd = 0.0;
        let mut started = false;
        let mut back = false;
        let mut closest = f32::MAX;
        for _ in 0..60 * 6 {
            started |= s.step(&k, 1.0 / 60.0, Some(Vec3::ZERO), air, &mut d);
            if s.mode == Mode::Swoop {
                closest = closest.min(s.head().distance(Vec3::Y * 0.9));
            }
            back |= started && s.mode == Mode::Circle;
        }
        assert!(started);
        assert!(closest < 3.0, "came within {closest}");
        assert!(back, "back up to the circle after the bite");
        assert!(s.swoop_cd > 0.0 || s.mode == Mode::Swoop);
    }

    #[test]
    fn flames_fly_at_you_while_circling() {
        let (k, mut s, mut d) = circling();
        let chest = Vec3::Y * 0.9;
        let mut flames = Vec::new();
        for _ in 0..60 * 5 {
            flames.extend(s.fire(&k, 1.0 / 60.0, Some(chest), |_, _| true, &mut d));
        }
        assert!(flames.len() >= 3, "{} flames", flames.len());
        for f in &flames {
            assert!(f.vel.normalize().dot((chest - f.from).normalize()) > 0.99);
        }
        // Blocked line: nothing flies.
        let mut s2 = s.clone();
        for g in &mut s2.segs {
            g.cooldown = 0.0;
        }
        assert!(s2.fire(&k, 0.0, Some(chest), |_, _| false, &mut d).is_empty());
    }

    #[test]
    fn wanders_when_you_are_away() {
        let k = kind();
        let mut s = serpent();
        let mut d = dice();
        let home = s.home;
        for _ in 0..60 * 60 {
            s.step(&k, 1.0 / 60.0, None, air, &mut d);
            assert!(s.core.distance(home) < k.roam * 2.0);
        }
        assert_eq!(s.mode, Mode::Wander);
        let mut d2 = dice();
        assert!(s.fire(&k, 10.0, Some(home), |_, _| true, &mut d2).is_empty(), "no flames while wandering");
    }

    #[test]
    fn climbs_over_ground_in_its_way() {
        let k = kind();
        let mut s = serpent();
        let mut d = dice();
        // A wall below y 18 between it and you.
        let wall = |p: Vec3| p.y < 18.0 && p.x > 10.0 && p.x < 20.0;
        for _ in 0..60 * 5 {
            s.step(&k, 1.0 / 60.0, Some(Vec3::new(0.0, 0.0, 0.0)), wall, &mut d);
            assert!(!wall(s.core), "inside the wall at {:?}", s.core);
        }
    }
}

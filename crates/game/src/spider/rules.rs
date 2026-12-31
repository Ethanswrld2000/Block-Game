//! Spider rules (pure): kinds from `assets/data/spiders.ron`, and what a
//! spider does each step. It moves with `crawler::Crawler`, so it goes up
//! walls and along ceilings to get at you.
//!
//! Wander (roams round home) -> Hunt (finds a way to you over any surface)
//! -> Windup (rears up, front legs high) -> bite -> Recover -> Hunt.
//! Hanging over you from a ceiling it lets go and drops on you (`Drop`); on
//! the floor a few blocks off it may leap (`Leap`). A blow knocks it off
//! whatever it holds (`Hurt`) and it comes back once it lands.

use bevy::math::Vec3;
use serde::Deserialize;

use crate::crawler::{self, Crawler, cell_of};

#[derive(Debug, Clone, Deserialize)]
pub struct Book {
    pub kinds: Vec<Kind>,
    pub astral: Packs,
}

/// Spider packs on the astral plane.
#[derive(Debug, Clone, Deserialize)]
pub struct Packs {
    pub kind: String,
    /// astral.ron chain numbers of the places they come in.
    pub areas: Vec<u8>,
    pub first: f32,
    pub every: f32,
    pub every_min: f32,
    pub pack_min: u32,
    pub pack_max: u32,
    pub cap: u32,
    pub cap_per_minute: f32,
    pub cap_max: u32,
}

impl Packs {
    /// Seconds to the next pack once `seconds` into a visit (`push` = how much faster than at the start, >= 1).
    pub fn gap(&self, push: f32) -> f32 {
        (self.every / push.max(1.0)).max(self.every_min)
    }

    /// Most spiders up at once `seconds` into a visit.
    pub fn most(&self, seconds: f32) -> u32 {
        (self.cap + (seconds / 60.0 * self.cap_per_minute) as u32).min(self.cap_max)
    }

    /// Spiders in a pack, from a roll in 0..1.
    pub fn pack(&self, roll: f32) -> u32 {
        let span = self.pack_max.saturating_sub(self.pack_min) + 1;
        self.pack_min + ((roll * span as f32) as u32).min(span - 1)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum Bite {
    /// Fangs: start at Blood and bleed.
    Piercing,
    /// A spirit's cold touch: wears Fatigue.
    Chill,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Kind {
    pub name: String,
    pub title: String,
    /// Scales the whole body (1 = legs spanning about two blocks).
    pub size: f32,
    pub health: f32,
    /// Blocks per second over any surface.
    pub speed: f32,
    pub damage: f32,
    pub bite: Bite,
    /// Bites when its head is this close to your body.
    pub reach: f32,
    /// Seconds rearing up before a bite, and resting after.
    pub windup: f32,
    pub rest: f32,
    /// Notices you within `sense`, gives up past `forget`; roams `roam` round home.
    pub sense: f32,
    pub forget: f32,
    pub roam: f32,
    /// Leaps at you from this far (0 = never), at this speed, then waits `leap_every`.
    pub leap: f32,
    pub leap_speed: f32,
    pub leap_every: f32,
    /// Drops from a ceiling onto you from at most this high above (0 = never).
    pub drop: f32,
    /// How hard a blow throws it.
    pub knock: f32,
    pub xp: f32,
    /// A spirit: glows, opaque glowing colours, trails wisps.
    pub ghost: bool,
    pub body_color: (f32, f32, f32),
    pub leg_color: (f32, f32, f32),
    /// Bands on the legs and the marks on its back.
    pub band_color: (f32, f32, f32),
    pub eye_color: (f32, f32, f32),
    pub fang_color: (f32, f32, f32),
}

pub fn load(text: &str) -> Result<Book, String> {
    let book: Book = ron::from_str(text).map_err(|e| e.to_string())?;
    if book.kinds.is_empty() {
        return Err("no spider kinds".into());
    }
    if book.find(&book.astral.kind).is_none() {
        return Err(format!("astral kind {:?} isn't listed", book.astral.kind));
    }
    Ok(book)
}

impl Book {
    pub fn find(&self, name: &str) -> Option<usize> {
        self.kinds.iter().position(|k| k.name == name)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Wander,
    Hunt,
    Windup,
    Recover,
    Drop,
    Leap,
    Hurt,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Noticed,
    /// Its fangs snap shut: the game sees if they met you.
    Bite,
    /// Let go of a ceiling or sprang off the floor at you.
    Pounce,
    Landed,
}

/// What a spider knows of you this step.
#[derive(Debug, Clone, Copy)]
pub struct Senses {
    /// Your feet and the middle of your body, if it may go for you.
    pub you: Option<(Vec3, Vec3)>,
}

/// Body's centre above the surface, for a spider of size 1.
pub const RIDE: f32 = 0.22;
/// Seconds between new ways to you.
pub const REPATH: f32 = 0.4;
/// Furthest a way is looked for.
pub const RADIUS: i32 = 28;

#[derive(Debug, Clone)]
pub struct Spider {
    pub c: Crawler,
    pub mode: Mode,
    pub health: f32,
    pub boost: f32,
    pub home: Vec3,
    /// Seconds left in the mode, to the next new way, and before it can leap again.
    pub timer: f32,
    repath: f32,
    leap_wait: f32,
    pub age: f32,
    /// A drop or leap has hit you already.
    pub landed_hit: bool,
}

impl Spider {
    pub fn new(k: &Kind, at: Vec3, boost: f32, phase: f32) -> Self {
        Self {
            c: Crawler::new(at, RIDE * k.size),
            mode: Mode::Wander,
            health: k.health * boost,
            boost,
            home: at,
            timer: 0.0,
            repath: phase * REPATH,
            leap_wait: 1.0,
            age: phase * 10.0,
            landed_hit: false,
        }
    }

    pub fn damage(&self, k: &Kind) -> f32 {
        k.damage * self.boost * if self.mode == Mode::Drop { 1.5 } else { 1.0 }
    }

    /// In the air at you: a drop or a leap that hasn't hit yet.
    pub fn pouncing(&self) -> bool {
        matches!(self.mode, Mode::Drop | Mode::Leap) && !self.landed_hit
    }

    /// The front of its head.
    pub fn head(&self, k: &Kind) -> Vec3 {
        self.c.pos + self.c.rot * Vec3::new(0.0, 0.0, -0.32 * k.size)
    }

    /// A blow: thrown away from `from`. True if it's dead.
    pub fn hit(&mut self, k: &Kind, damage: f32, from: Vec3) -> bool {
        self.health -= damage;
        let away = (self.c.pos - from).normalize_or(Vec3::X);
        let away = Vec3::new(away.x, 0.0, away.z).normalize_or(Vec3::X);
        self.c.let_go(away * k.knock + Vec3::Y * k.knock * 0.5);
        self.mode = Mode::Hurt;
        self.health <= 0.0
    }

    pub fn step(&mut self, k: &Kind, dt: f32, senses: &Senses, solid: &impl Fn(i32, i32, i32) -> bool, roll: &mut impl FnMut() -> f32) -> Option<Event> {
        self.age += dt;
        self.timer -= dt;
        self.repath -= dt;
        self.leap_wait -= dt;
        let mut event = None;
        let speed = k.speed * if self.mode == Mode::Wander { 0.45 } else { 1.0 };
        // Recovering or rearing, it holds still on its surface.
        if matches!(self.mode, Mode::Windup | Mode::Recover) && !self.c.falling {
            self.c.way.clear();
        }
        let falling = self.c.falling;
        if self.c.step(solid, speed, dt) {
            event = Some(Event::Landed);
        }
        if falling && !self.c.falling && self.mode != Mode::Wander {
            // Back on something after a drop, leap or blow: after you again.
            self.mode = if senses.you.is_some() { Mode::Hunt } else { Mode::Wander };
            self.landed_hit = false;
            self.repath = 0.0;
        }
        if self.c.falling {
            return event;
        }
        let you = senses.you;
        match self.mode {
            Mode::Wander => {
                if let Some((feet, _)) = you
                    && feet.distance(self.c.pos) <= k.sense
                {
                    self.mode = Mode::Hunt;
                    self.repath = 0.0;
                    return Some(Event::Noticed);
                }
                if self.c.way.is_empty() && self.timer <= 0.0 {
                    self.timer = 2.0 + roll() * 4.0;
                    let a = roll() * std::f32::consts::TAU;
                    let r = roll() * k.roam;
                    let goal = self.home + Vec3::new(a.cos() * r, (roll() - 0.5) * 4.0, a.sin() * r);
                    self.c.seek(solid, cell_of(goal), RADIUS);
                }
            }
            Mode::Hunt => {
                let Some((feet, body)) = you else {
                    self.mode = Mode::Wander;
                    return event;
                };
                let d = body.distance(self.c.pos);
                if d > k.forget {
                    self.mode = Mode::Wander;
                    self.c.way.clear();
                    return event;
                }
                if self.head(k).distance(body) <= k.reach + 0.4 * k.size {
                    self.mode = Mode::Windup;
                    self.timer = k.windup;
                    return event;
                }
                // Hanging over you: let go.
                let flat = Vec3::new(body.x - self.c.pos.x, 0.0, body.z - self.c.pos.z).length();
                let above = self.c.pos.y - body.y;
                if k.drop > 0.0 && self.c.up.y < -0.6 && flat < 1.4 && above > 0.5 && above < k.drop {
                    self.c.let_go(Vec3::new(body.x - self.c.pos.x, 0.0, body.z - self.c.pos.z) * 2.0);
                    self.mode = Mode::Drop;
                    self.landed_hit = false;
                    return Some(Event::Pounce);
                }
                // On the ground a few blocks off: spring at you.
                if k.leap > 0.0 && self.leap_wait <= 0.0 && self.c.up.y > 0.7 && d > 2.2 && d < k.leap && (body.y - self.c.pos.y).abs() < 1.5 {
                    self.leap_wait = k.leap_every;
                    let t = (d / k.leap_speed).max(0.15);
                    let v = (body - self.c.pos) / t + Vec3::Y * 0.5 * crawler::GRAVITY * t;
                    self.c.let_go(v);
                    self.mode = Mode::Leap;
                    self.landed_hit = false;
                    return Some(Event::Pounce);
                }
                if self.repath <= 0.0 || self.c.way.is_empty() {
                    self.repath = REPATH;
                    let goal = cell_of(feet + Vec3::Y * 0.5);
                    self.c.seek(solid, goal, RADIUS);
                }
            }
            Mode::Windup => {
                if let Some((_, body)) = you {
                    self.c.face(body, dt);
                }
                if self.timer <= 0.0 {
                    self.mode = Mode::Recover;
                    self.timer = k.rest;
                    event = Some(Event::Bite);
                }
            }
            Mode::Recover => {
                if let Some((_, body)) = you {
                    self.c.face(body, dt);
                }
                if self.timer <= 0.0 {
                    self.mode = if you.is_some() { Mode::Hunt } else { Mode::Wander };
                    self.repath = 0.0;
                }
            }
            // Landed above (handled with `falling` above); nothing more to do.
            Mode::Drop | Mode::Leap | Mode::Hurt => self.mode = Mode::Hunt,
        }
        event
    }

    /// Its drop or leap met you: it clings on a moment, then falls off.
    pub fn struck_you(&mut self) {
        self.landed_hit = true;
        self.c.vel *= -0.2;
    }

    /// Caught on your guard: thrown back off it.
    pub fn bounced(&mut self, k: &Kind, from: Vec3) {
        let away = (self.c.pos - from).normalize_or(Vec3::X);
        self.c.let_go(Vec3::new(away.x, 0.3, away.z).normalize_or(Vec3::Y) * k.knock * 0.8);
        self.mode = Mode::Hurt;
        self.landed_hit = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::math::IVec3;

    fn kinds() -> Book {
        load(include_str!("../../../../assets/data/spiders.ron")).unwrap()
    }

    fn run(s: &mut Spider, k: &Kind, solid: &impl Fn(i32, i32, i32) -> bool, you: Option<(Vec3, Vec3)>, secs: f32) -> Vec<Event> {
        let mut dice = 0.37f32;
        let mut roll = move || {
            dice = (dice * 9.13 + 0.17).fract();
            dice
        };
        let mut out = Vec::new();
        for _ in 0..(secs * 60.0) as usize {
            out.extend(s.step(k, 1.0 / 60.0, &Senses { you }, solid, &mut roll));
        }
        out
    }

    #[test]
    fn data_loads() {
        let b = kinds();
        assert!(b.find("cave_spider").is_some());
        assert!(b.find("spirit_spider").is_some_and(|i| b.kinds[i].ghost));
    }

    #[test]
    fn packs_grow_and_come_faster() {
        let p = kinds().astral;
        assert!(p.areas.contains(&1), "the spirit jungle");
        assert!(p.gap(4.0) < p.gap(1.0) && p.gap(100.0) >= p.every_min);
        assert!(p.most(600.0) > p.most(0.0) && p.most(1e6) == p.cap_max);
        assert_eq!((p.pack(0.0), p.pack(0.999)), (p.pack_min, p.pack_max));
    }

    #[test]
    fn climbs_a_wall_to_bite_you_on_top() {
        let b = kinds();
        let k = &b.kinds[b.find("cave_spider").unwrap()];
        // You stand on a 4-high block wall at x 0..=2; the spider starts on the floor beside it.
        let solid = |x: i32, y: i32, _z: i32| y < 0 || ((0..=2).contains(&x) && y < 4);
        let mut s = Spider::new(k, Vec3::new(-4.5, 0.4, 0.5), 1.0, 0.0);
        let feet = Vec3::new(1.5, 4.0, 0.5);
        let events = run(&mut s, k, &solid, Some((feet, feet + Vec3::Y * 0.9)), 8.0);
        assert!(events.contains(&Event::Noticed));
        assert!(events.contains(&Event::Bite), "got up the wall to bite: {events:?}, at {}", s.c.pos);
    }

    #[test]
    fn drops_from_the_ceiling_onto_you() {
        let b = kinds();
        let k = &b.kinds[b.find("cave_spider").unwrap()];
        // A room 6 high; the spider hangs from the ceiling over you.
        let solid = |_x: i32, y: i32, _z: i32| !(0..6).contains(&y);
        let mut s = Spider::new(k, Vec3::new(0.5, 5.7, 0.5), 1.0, 0.0);
        s.c.falling = false;
        s.c.cell = IVec3::new(0, 5, 0);
        s.c.up = Vec3::NEG_Y;
        s.mode = Mode::Hunt;
        let feet = Vec3::new(0.6, 0.0, 0.4);
        let events = run(&mut s, k, &solid, Some((feet, feet + Vec3::Y * 0.9)), 0.3);
        assert!(events.contains(&Event::Pounce));
        assert_eq!(s.mode, Mode::Drop);
    }

    #[test]
    fn a_blow_knocks_it_off_and_it_comes_back() {
        let b = kinds();
        let k = &b.kinds[b.find("cave_spider").unwrap()];
        let solid = |_x: i32, y: i32, _z: i32| y < 0;
        let mut s = Spider::new(k, Vec3::new(0.5, 0.3, 0.5), 1.0, 0.0);
        run(&mut s, k, &solid, None, 0.5);
        assert!(!s.hit(k, 1.0, Vec3::new(-2.0, 0.0, 0.5)));
        assert!(s.c.falling && s.mode == Mode::Hurt);
        let you = Vec3::new(-6.0, 0.0, 0.5);
        run(&mut s, k, &solid, Some((you, you + Vec3::Y)), 3.0);
        assert!(!s.c.falling && s.mode != Mode::Hurt);
        assert!(s.hit(k, 1000.0, you), "dead");
    }
}

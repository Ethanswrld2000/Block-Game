//! The great jungle gorilla's pure rules: how it chases, swings on vines,
//! swipes, grabs and throws you, and pounds the ground on the music's drop.
//! No Bevy systems: the game hands in where you are, the ground and the vines.

use bevy::math::Vec3;
use serde::Deserialize;

/// Beats before a drop at which it stops to get set (the first boom is 2 before).
pub const PREP_BEATS: f32 = 3.0;
/// Highest step it walks up without jumping.
pub const STEP: f32 = 1.1;
/// Longest it hangs on one vine before letting go.
const SWING_MAX: f32 = 4.0;
/// A leap to a vine flies at least / at most this long.
const LEAP_MIN: f32 = 0.35;
const LEAP_MAX: f32 = 1.1;
/// It lets go once its flat speed points this well at you.
const AIM_RELEASE: f32 = 0.85;

/// The gorilla kind (`assets/data/gorilla.ron`).
#[derive(Deserialize, Debug, Clone)]
pub struct GorillaKind {
    pub name: String,
    pub health: f32,
    /// Size of the model (1 = about 3 blocks tall standing up).
    pub scale: f32,
    pub walk: f32,
    pub run: f32,
    /// Degrees per second.
    pub turn: f32,
    pub sense: f32,
    pub gravity: f32,
    pub jump: f32,
    pub reach: f32,
    pub swipe_windup: f32,
    pub swipe_damage: f32,
    pub grab_every: f32,
    pub grab_windup: f32,
    pub grab_lunge: f32,
    pub grab_reach: f32,
    pub hold: f32,
    pub throw_speed: f32,
    pub throw_up: f32,
    pub throw_damage: f32,
    pub recover: f32,
    pub miss_recover: f32,
    /// Vines: used when you're further than `vine_min`; a vine's bottom within `vine_reach`.
    pub vine_min: f32,
    pub vine_reach: f32,
    pub vine_every: f32,
    /// Push along the swing towards you (blocks/s²); there is no damping at all.
    pub pump: f32,
    /// Extra share of its speed when it lets go of a vine.
    pub release_boost: f32,
    pub release_min: f32,
    pub pound_radius: f32,
    pub pound_damage: f32,
    /// Upward speed of the launch on the third boom (about 3-4 blocks high at 9-10).
    pub pound_launch: f32,
    pub pound_rest: f32,
    /// Below this share of health it is enraged: faster and grabs more.
    pub rage_below: f32,
    pub rage_speed: f32,
    pub xp: f32,
    pub track: Track,
    pub fur: (f32, f32, f32),
    pub skin: (f32, f32, f32),
    pub chest: (f32, f32, f32),
    pub eyes: (f32, f32, f32),
    /// The silver saddle down its back.
    pub silver: (f32, f32, f32),
    /// Its glowing spirit marks.
    pub spirit: (f32, f32, f32),
    /// Drum wood and belt leather.
    pub wood: (f32, f32, f32),
    pub hide: (f32, f32, f32),
    /// Its fur (`game::fur`); the silver back is a little shorter.
    pub coat: crate::fur::FurStyle,
}

pub fn load(text: &str) -> Result<GorillaKind, String> {
    ron::from_str(text).map_err(|e| e.to_string())
}

/// The boss music: a loop with drops on known beats. The ground pounds land
/// on the two beats before each drop and on the drop itself.
#[derive(Deserialize, Debug, Clone)]
pub struct Track {
    pub name: String,
    pub bpm: f32,
    /// Beats in one loop.
    pub beats: f32,
    /// Beats in the loop where a drop lands (the third boom).
    pub drops: Vec<f32>,
}

impl Track {
    pub fn beat(&self, seconds: f32) -> f32 {
        seconds * self.bpm / 60.0
    }

    /// The first drop (absolute beat) after `beat`.
    pub fn next_drop(&self, beat: f32) -> Option<f32> {
        let lap = (beat / self.beats).floor();
        (0..3)
            .flat_map(|k| self.drops.iter().map(move |d| (lap + k as f32) * self.beats + d))
            .filter(|d| *d > beat)
            .min_by(|a, b| a.total_cmp(b))
    }

    /// Booms between `from` (not counted) and `to` (counted): (the drop they lead to, 1..=3).
    pub fn booms(&self, from: f32, to: f32) -> Vec<(f32, u8)> {
        let mut out = Vec::new();
        let mut at = from - 2.0;
        while let Some(d) = self.next_drop(at) {
            if d - 2.0 > to {
                break;
            }
            for n in 1..=3u8 {
                let b = d - 3.0 + n as f32;
                if b > from && b <= to {
                    out.push((d, n));
                }
            }
            at = d;
        }
        out
    }
}

/// What it's up to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mode {
    /// Waiting for the fight to start (the cutscene plays first).
    Asleep,
    Chase,
    /// Flying to a vine's bottom; grabs it on arrival.
    Leap,
    Swing,
    /// In the air with nothing to hold (let go of a vine, knocked off, jumped).
    Air,
    Swipe,
    Grab,
    /// Holding you over its head.
    Hold,
    /// Set for a drop: booms come from the music.
    Pound,
    Recover,
    Dead,
}

/// A vine it can swing on: where it hangs from and its lowest point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vine {
    pub anchor: Vec3,
    pub bottom: Vec3,
}

/// Things that happened in a step, for the game to show and apply.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Event {
    /// A swipe landed on you.
    Swiped(f32),
    /// It has you.
    Grabbed,
    /// Thrown: your new velocity and the damage.
    Thrown(Vec3, f32),
    /// It let you go without throwing (hurt while holding you).
    Dropped,
    Gripped,
    LetGo,
    Landed,
    /// A ground pound: which (1..=3), and on the third, whether it caught you.
    Boom(u8, bool),
    Roar,
}

#[derive(Debug, Clone)]
pub struct Gorilla {
    /// Middle of the feet.
    pub pos: Vec3,
    pub vel: Vec3,
    pub yaw: f32,
    pub health: f32,
    pub max: f32,
    pub mode: Mode,
    pub timer: f32,
    pub on_ground: bool,
    /// The vine it's on or leaping to.
    pub vine: Option<Vine>,
    /// Vine length while swinging.
    rope: f32,
    /// Leap: where its hands are going and the flight time left.
    leap_to: Vec3,
    /// Since the last grab try / vine.
    since_grab: f32,
    since_vine: f32,
    /// The drop it's pounding for and the booms done.
    pub drop: f32,
    pub booms: u8,
    /// Seconds since the last boom (for the arms).
    pub since_boom: f32,
    /// Running clock for the walk cycle.
    pub stride: f32,
    swipes: u32,
}

/// Its hands' height above its feet when it hangs or reaches up.
pub fn hands_up(kind: &GorillaKind) -> f32 {
    3.4 * kind.scale
}

/// Standing height.
pub fn height(kind: &GorillaKind) -> f32 {
    2.9 * kind.scale
}

/// Half its width.
pub fn half(kind: &GorillaKind) -> f32 {
    0.9 * kind.scale
}

fn flat(v: Vec3) -> Vec3 {
    Vec3::new(v.x, 0.0, v.z)
}

/// Yaw (radians, turning from -Z) facing along `d`.
pub fn yaw_of(d: Vec3) -> f32 {
    (-d.x).atan2(-d.z)
}

pub fn facing(yaw: f32) -> Vec3 {
    Vec3::new(-yaw.sin(), 0.0, -yaw.cos())
}

fn turn_to(yaw: f32, want: f32, most: f32) -> f32 {
    let mut d = (want - yaw) % std::f32::consts::TAU;
    if d > std::f32::consts::PI {
        d -= std::f32::consts::TAU;
    } else if d < -std::f32::consts::PI {
        d += std::f32::consts::TAU;
    }
    yaw + d.clamp(-most, most)
}

impl Gorilla {
    pub fn new(kind: &GorillaKind, pos: Vec3, boost: f32) -> Self {
        let max = kind.health * boost.max(0.1);
        Self {
            pos,
            vel: Vec3::ZERO,
            yaw: 0.0,
            health: max,
            max,
            mode: Mode::Asleep,
            timer: 0.0,
            on_ground: false,
            vine: None,
            rope: 0.0,
            leap_to: pos,
            since_grab: 0.0,
            since_vine: 0.0,
            drop: f32::NEG_INFINITY,
            booms: 0,
            since_boom: 10.0,
            stride: 0.0,
            swipes: 0,
        }
    }

    pub fn alive(&self) -> bool {
        self.mode != Mode::Dead
    }

    pub fn share(&self) -> f32 {
        (self.health / self.max).clamp(0.0, 1.0)
    }

    pub fn enraged(&self, kind: &GorillaKind) -> bool {
        self.share() < kind.rage_below
    }

    /// The fight starts: it drops in from above (or stands where it is).
    pub fn wake(&mut self) {
        if self.mode == Mode::Asleep {
            self.mode = Mode::Air;
        }
    }

    /// Where its hands are (the grip on a vine, or over its head holding you).
    pub fn hands(&self, kind: &GorillaKind) -> Vec3 {
        self.pos + Vec3::Y * hands_up(kind)
    }

    /// Where you are held while it has you.
    pub fn held_at(&self, kind: &GorillaKind) -> Vec3 {
        self.pos + facing(self.yaw) * (0.6 * kind.scale) + Vec3::Y * (hands_up(kind) - 0.6)
    }

    /// A blow. Returns true when it falls. Struck on a vine it lets go;
    /// struck while holding you it drops you.
    pub fn hit(&mut self, damage: f32, events: &mut Vec<Event>) -> bool {
        if !self.alive() || self.mode == Mode::Asleep {
            return false;
        }
        self.health -= damage;
        if self.health <= 0.0 {
            self.health = 0.0;
            self.mode = Mode::Dead;
            return true;
        }
        match self.mode {
            Mode::Swing | Mode::Leap => {
                self.vine = None;
                self.mode = Mode::Air;
                events.push(Event::LetGo);
            }
            Mode::Hold => {
                self.mode = Mode::Recover;
                self.timer = 0.8;
                events.push(Event::Dropped);
            }
            _ => {}
        }
        false
    }

    /// Whether it can break off to get set for the drop coming.
    pub fn can_pound(&self) -> bool {
        matches!(self.mode, Mode::Chase | Mode::Recover) && self.on_ground
    }

    /// Get set for a drop at absolute beat `drop`.
    pub fn start_pound(&mut self, drop: f32) {
        self.mode = Mode::Pound;
        self.drop = drop;
        self.booms = 0;
        self.vel = Vec3::ZERO;
    }

    /// A boom of the drop it's set for. `you`: your feet, if you're on the ground.
    pub fn boom(&mut self, kind: &GorillaKind, n: u8, you: Option<Vec3>, events: &mut Vec<Event>) {
        if self.mode != Mode::Pound {
            return;
        }
        self.booms = n;
        self.since_boom = 0.0;
        let caught = n == 3 && you.is_some_and(|p| flat(p - self.pos).length() <= kind.pound_radius && (p.y - self.pos.y).abs() < 2.5);
        events.push(Event::Boom(n, caught));
        if n == 3 {
            self.mode = Mode::Recover;
            self.timer = kind.pound_rest;
            events.push(Event::Roar);
        }
    }

    /// One step. `you`: your feet (None = it has nobody to fight). `top(x, z, y)`:
    /// the top of the highest solid block at or below height `y` there.
    pub fn step(&mut self, kind: &GorillaKind, dt: f32, you: Option<Vec3>, vines: &[Vine], top: impl Fn(f32, f32, f32) -> Option<f32>, mut roll: impl FnMut() -> f32) -> Vec<Event> {
        let mut ev = Vec::new();
        self.since_grab += dt;
        self.since_vine += dt;
        self.since_boom += dt;
        if matches!(self.mode, Mode::Asleep | Mode::Dead) {
            return ev;
        }
        let rage = if self.enraged(kind) { kind.rage_speed } else { 1.0 };
        let turn = kind.turn.to_radians() * rage * dt;
        let to = you.map(|p| p - self.pos);
        let dist = to.map_or(f32::INFINITY, |d| flat(d).length());
        match self.mode {
            Mode::Asleep | Mode::Dead => {}
            Mode::Chase => {
                let Some(d) = to.filter(|_| dist < kind.sense) else {
                    self.vel.x = 0.0;
                    self.vel.z = 0.0;
                    return self.fall(kind, dt, &top, ev);
                };
                self.yaw = turn_to(self.yaw, yaw_of(d), turn);
                let grab_ready = self.since_grab >= kind.grab_every / rage;
                if dist <= kind.reach && self.on_ground {
                    self.vel = Vec3::new(0.0, self.vel.y, 0.0);
                    if grab_ready || self.swipes >= 2 {
                        self.mode = Mode::Grab;
                        self.timer = kind.grab_windup / rage;
                        self.since_grab = 0.0;
                        self.swipes = 0;
                    } else {
                        self.mode = Mode::Swipe;
                        self.timer = kind.swipe_windup / rage;
                        self.swipes += 1;
                    }
                    return self.fall(kind, dt, &top, ev);
                }
                // Far off or up high: a vine that brings it nearer.
                if self.on_ground && self.since_vine >= kind.vine_every && (dist > kind.vine_min || d.y > 3.0) {
                    let you = self.pos + d;
                    let h = self.hands(kind);
                    let best = vines
                        .iter()
                        .filter(|v| v.bottom.distance(h) <= kind.vine_reach && v.bottom.y >= self.pos.y && flat(v.anchor - you).length() < dist - 2.0)
                        .min_by(|a, b| flat(a.anchor - you).length().total_cmp(&flat(b.anchor - you).length()));
                    if let Some(v) = best {
                        let grip = v.bottom;
                        let t = (grip.distance(h) / (kind.run * 1.6)).clamp(LEAP_MIN, LEAP_MAX);
                        self.vel = (grip - h) / t + Vec3::Y * (0.5 * kind.gravity * t);
                        self.timer = t;
                        self.leap_to = grip;
                        self.vine = Some(*v);
                        self.mode = Mode::Leap;
                        self.on_ground = false;
                        self.since_vine = 0.0;
                        return ev;
                    }
                }
                let along = facing(self.yaw);
                let speed = if dist > kind.reach * 3.0 { kind.run } else { kind.walk } * rage;
                self.vel.x = along.x * speed;
                self.vel.z = along.z * speed;
                self.stride += speed * dt;
                return self.fall(kind, dt, &top, ev);
            }
            Mode::Leap => {
                self.timer -= dt;
                self.vel.y -= kind.gravity * dt;
                self.pos += self.vel * dt;
                let h = self.hands(kind);
                if self.timer <= 0.0 || h.distance(self.leap_to) < 0.6 {
                    if let Some(v) = self.vine {
                        self.rope = h.distance(v.anchor).max(1.0);
                        self.mode = Mode::Swing;
                        self.timer = SWING_MAX;
                        ev.push(Event::Gripped);
                    } else {
                        self.mode = Mode::Air;
                    }
                }
            }
            Mode::Swing => {
                let Some(v) = self.vine else {
                    self.mode = Mode::Air;
                    return ev;
                };
                self.timer -= dt;
                // A pendulum with no damping: gravity, a push towards you, the rope.
                let mut h = self.hands(kind);
                let mut push = Vec3::ZERO;
                if let Some(d) = to {
                    let fd = flat(d).normalize_or_zero();
                    push = fd * kind.pump * rage;
                    self.yaw = turn_to(self.yaw, yaw_of(fd), turn);
                }
                self.vel += (Vec3::NEG_Y * kind.gravity + push) * dt;
                h += self.vel * dt;
                let r = (h - v.anchor).normalize_or(Vec3::NEG_Y);
                h = v.anchor + r * self.rope;
                self.vel -= r * self.vel.dot(r).max(0.0);
                self.pos = h - Vec3::Y * hands_up(kind);
                let fv = flat(self.vel);
                let aimed = to.is_some_and(|d| fv.length() >= kind.release_min && fv.normalize().dot(flat(d).normalize_or_zero()) >= AIM_RELEASE);
                if aimed || self.timer <= 0.0 {
                    self.vel *= 1.0 + kind.release_boost;
                    self.vine = None;
                    self.mode = Mode::Air;
                    ev.push(Event::LetGo);
                }
            }
            Mode::Air => {
                return self.fall(kind, dt, &top, ev);
            }
            Mode::Swipe => {
                self.timer -= dt;
                self.vel.x = 0.0;
                self.vel.z = 0.0;
                if let Some(d) = to {
                    self.yaw = turn_to(self.yaw, yaw_of(d), turn * 0.5);
                }
                if self.timer <= 0.0 {
                    let ahead = to.is_some_and(|d| flat(d).normalize_or_zero().dot(facing(self.yaw)) > 0.3);
                    if dist <= kind.reach + 0.6 && ahead && to.is_some_and(|d| d.y.abs() < 2.5) {
                        ev.push(Event::Swiped(kind.swipe_damage));
                    }
                    self.mode = Mode::Recover;
                    self.timer = kind.recover;
                }
                return self.fall(kind, dt, &top, ev);
            }
            Mode::Grab => {
                self.timer -= dt;
                if let Some(d) = to {
                    self.yaw = turn_to(self.yaw, yaw_of(d), turn * 0.7);
                }
                // The last part of the wind-up is a lunge.
                let lunging = self.timer < 0.3;
                let f = facing(self.yaw) * if lunging { kind.grab_lunge } else { 0.0 };
                self.vel.x = f.x;
                self.vel.z = f.z;
                if self.timer <= 0.0 || (lunging && dist <= kind.grab_reach * 0.6) {
                    if dist <= kind.grab_reach && to.is_some_and(|d| d.y.abs() < 2.5) {
                        self.mode = Mode::Hold;
                        self.timer = kind.hold;
                        self.vel.x = 0.0;
                        self.vel.z = 0.0;
                        ev.push(Event::Grabbed);
                    } else {
                        self.mode = Mode::Recover;
                        self.timer = kind.miss_recover;
                    }
                }
                return self.fall(kind, dt, &top, ev);
            }
            Mode::Hold => {
                self.timer -= dt;
                // Turns round with you held up, then throws you the way it faces, a little to one side.
                self.yaw += turn * 0.6;
                if self.timer <= 0.0 {
                    let side = if roll() < 0.5 { -0.35 } else { 0.35 };
                    let f = facing(self.yaw + side);
                    ev.push(Event::Thrown(f * kind.throw_speed + Vec3::Y * kind.throw_up, kind.throw_damage));
                    self.mode = Mode::Recover;
                    self.timer = kind.recover;
                    ev.push(Event::Roar);
                }
                return self.fall(kind, dt, &top, ev);
            }
            Mode::Pound => {
                self.vel.x = 0.0;
                self.vel.z = 0.0;
                if let Some(d) = to {
                    self.yaw = turn_to(self.yaw, yaw_of(d), turn * 0.5);
                }
                return self.fall(kind, dt, &top, ev);
            }
            Mode::Recover => {
                self.timer -= dt;
                self.vel.x *= 0.5;
                self.vel.z *= 0.5;
                if self.timer <= 0.0 {
                    self.mode = Mode::Chase;
                }
                return self.fall(kind, dt, &top, ev);
            }
        }
        ev
    }

    /// Walk or fly with gravity: up steps, stopped by walls, landing on ground.
    fn fall(&mut self, kind: &GorillaKind, dt: f32, top: &impl Fn(f32, f32, f32) -> Option<f32>, mut ev: Vec<Event>) -> Vec<Event> {
        self.vel.y -= kind.gravity * dt;
        let was = self.on_ground;
        let next = self.pos + self.vel * dt;
        let ground_here = |x: f32, z: f32| top(x, z, self.pos.y + STEP);
        // Sideways: blocked by anything over a step high.
        let tall = |x: f32, z: f32| top(x, z, self.pos.y + height(kind)).is_some_and(|t| t > self.pos.y + STEP);
        let (mut nx, mut nz) = (next.x, next.z);
        if tall(nx, self.pos.z) {
            nx = self.pos.x;
            if self.mode == Mode::Chase && self.on_ground {
                self.vel.y = kind.jump;
            }
            self.vel.x = 0.0;
        }
        if tall(nx, nz) {
            nz = self.pos.z;
            if self.mode == Mode::Chase && self.on_ground {
                self.vel.y = kind.jump;
            }
            self.vel.z = 0.0;
        }
        let mut y = next.y;
        let floor = ground_here(nx, nz);
        self.on_ground = false;
        if let Some(f) = floor
            && y <= f
            && self.vel.y <= 0.0
        {
            y = f;
            self.vel.y = 0.0;
            self.on_ground = true;
        }
        // A step up onto a block while walking.
        if let Some(f) = floor
            && was
            && f > self.pos.y
            && f <= self.pos.y + STEP
        {
            y = y.max(f);
            self.on_ground = true;
        }
        self.pos = Vec3::new(nx, y, nz);
        if self.on_ground && !was {
            ev.push(Event::Landed);
            if self.mode == Mode::Air {
                self.mode = Mode::Chase;
                self.vel.x = 0.0;
                self.vel.z = 0.0;
            }
        }
        ev
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind() -> GorillaKind {
        load(include_str!("../../../../assets/data/gorilla.ron")).expect("gorilla.ron loads")
    }

    fn flat_ground(_: f32, _: f32, y: f32) -> Option<f32> {
        (y >= 0.0).then_some(0.0)
    }

    fn awake(k: &GorillaKind, at: Vec3) -> Gorilla {
        let mut g = Gorilla::new(k, at, 1.0);
        g.wake();
        for _ in 0..30 {
            g.step(k, 0.05, None, &[], flat_ground, || 0.5);
        }
        assert_eq!(g.mode, Mode::Chase);
        g
    }

    #[test]
    fn booms_land_on_the_two_beats_before_a_drop_and_on_it() {
        let t = kind().track;
        let d = t.drops[0] + t.beats;
        let all = t.booms(0.0, d + 0.5);
        assert_eq!(all, vec![(d, 1), (d, 2), (d, 3)]);
        assert_eq!(t.booms(d - 2.0, d - 1.0), vec![(d, 2)]);
        // The very start of the track is no drop to pound for.
        assert!(t.booms(0.0, 1.0).iter().all(|(d, _)| *d > 0.0));
    }

    #[test]
    fn it_chases_and_closes_in() {
        let k = kind();
        let mut g = awake(&k, Vec3::ZERO);
        let you = Vec3::new(0.0, 0.0, -10.0);
        for _ in 0..80 {
            g.step(&k, 0.05, Some(you), &[], flat_ground, || 0.5);
            if g.mode != Mode::Chase {
                break;
            }
        }
        assert!(matches!(g.mode, Mode::Swipe | Mode::Grab), "{:?}", g.mode);
        assert!(g.pos.distance(you) <= k.reach + 0.5);
    }

    #[test]
    fn a_grab_holds_then_throws_you() {
        let k = kind();
        let mut g = awake(&k, Vec3::ZERO);
        g.since_grab = 100.0;
        let you = facing(g.yaw) * 1.5;
        let mut got = Vec::new();
        for _ in 0..200 {
            got.extend(g.step(&k, 0.05, Some(you), &[], flat_ground, || 0.5));
        }
        assert!(got.contains(&Event::Grabbed));
        let thrown = got.iter().find_map(|e| if let Event::Thrown(v, _) = e { Some(*v) } else { None }).expect("thrown");
        assert!(thrown.y > 0.0 && flat(thrown).length() > k.throw_speed * 0.9);
    }

    #[test]
    fn struck_while_holding_it_drops_you() {
        let k = kind();
        let mut g = awake(&k, Vec3::ZERO);
        g.mode = Mode::Hold;
        let mut ev = Vec::new();
        assert!(!g.hit(1.0, &mut ev));
        assert_eq!(ev, vec![Event::Dropped]);
        assert_eq!(g.mode, Mode::Recover);
    }

    #[test]
    fn vines_swing_without_losing_energy_and_let_go_towards_you() {
        let k = kind();
        let mut g = awake(&k, Vec3::ZERO);
        g.since_vine = 100.0;
        let you = Vec3::new(0.0, 0.0, -30.0);
        let vine = Vine { anchor: Vec3::new(0.0, 14.0, -6.0), bottom: Vec3::new(0.0, 5.0, -6.0) };
        let ev = g.step(&k, 0.05, Some(you), &[vine], flat_ground, || 0.5);
        assert_eq!(g.mode, Mode::Leap, "{ev:?}");
        let mut all = Vec::new();
        let mut swung = false;
        for _ in 0..200 {
            all.extend(g.step(&k, 0.02, Some(you), &[vine], flat_ground, || 0.5));
            swung |= g.mode == Mode::Swing;
            if swung && g.mode == Mode::Swing {
                // Hands stay on the rope's circle.
                assert!((g.hands(&k).distance(vine.anchor) - g.rope).abs() < 0.05);
            }
            if all.contains(&Event::LetGo) {
                break;
            }
        }
        assert!(all.contains(&Event::Gripped) && all.contains(&Event::LetGo), "{all:?}");
        assert!(g.vel.z < 0.0, "flies towards you: {:?}", g.vel);
    }

    #[test]
    fn pendulum_keeps_its_height_with_no_push() {
        let mut k = kind();
        k.pump = 0.0;
        let mut g = Gorilla::new(&k, Vec3::ZERO, 1.0);
        let anchor = Vec3::new(0.0, 20.0, 0.0);
        g.vine = Some(Vine { anchor, bottom: anchor - Vec3::Y * 8.0 });
        g.rope = 8.0;
        g.mode = Mode::Swing;
        g.timer = 1000.0;
        // Start out to one side, still.
        g.pos = anchor + Vec3::new(8.0 * 0.5, -8.0 * 0.866, 0.0) - Vec3::Y * hands_up(&k);
        let start = g.hands(&k).y;
        let mut high = f32::MIN;
        for i in 0..2000 {
            g.step(&k, 0.002, None, &[], |_, _, _| None, || 0.5);
            if i > 1000 {
                high = high.max(g.hands(&k).y);
            }
        }
        assert!((high - start).abs() < 0.3, "no damping: back up to {high}, started {start}");
    }

    #[test]
    fn the_third_boom_catches_you_only_close_and_on_the_ground() {
        let k = kind();
        let mut g = awake(&k, Vec3::ZERO);
        g.start_pound(48.0);
        let mut ev = Vec::new();
        g.boom(&k, 1, Some(Vec3::new(2.0, 0.0, 0.0)), &mut ev);
        g.boom(&k, 2, Some(Vec3::new(2.0, 0.0, 0.0)), &mut ev);
        g.boom(&k, 3, Some(Vec3::new(2.0, 0.0, 0.0)), &mut ev);
        assert!(ev.contains(&Event::Boom(3, true)));
        assert_eq!(g.mode, Mode::Recover);
        let mut g = awake(&k, Vec3::ZERO);
        g.start_pound(48.0);
        let mut ev = Vec::new();
        g.boom(&k, 3, None, &mut ev);
        assert!(ev.contains(&Event::Boom(3, false)));
    }
}

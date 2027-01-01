//! Ghost ships: pure rules, no ECS. A ghost ship sails the water
//! (`boat::sail`), finding its way round anything that isn't water (A* over
//! water cells, `path`), and makes passes at you: it runs past you broadside
//! a few blocks out, turns and comes back the other way, its cannons firing
//! whenever you're off one side. The legendary ship can also lift off the
//! water, fly its passes over you and come back down to sail again.

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};

use bevy::math::{IVec2, IVec3, Vec2, Vec3};
use serde::Deserialize;

use crate::boat::sail::{self, Helm, Hull, Vessel, SAME_WATER};
use crate::npc::data::Looks;

/// The numbers for one kind of ghost ship (`assets/data/ghost_ships.ron`).
#[derive(Deserialize, Debug, Clone)]
pub struct ShipKind {
    pub id: String,
    pub name: String,
    pub health: f32,
    pub sail: sail::Spec,
    pub hull: Hull,
    /// Size of the model and where the crew stand (1 = the usual ghost ship).
    pub scale: f32,
    /// Notices you within this (flat), loses you past `forget`.
    pub sense: f32,
    pub forget: f32,
    /// A pass runs this far to your side, and this far past you either way.
    pub pass_side: f32,
    pub pass_reach: f32,
    /// Its cannons: range, half the arc off the beam they cover (degrees),
    /// seconds to reload each, and before the first shot once it's seen you.
    pub fire_range: f32,
    pub arc: f32,
    pub reload: f32,
    pub first_shot: f32,
    /// The ball: muzzle speed, damage where it lands (less out to `splash`), aim wobble (blocks).
    pub ball_speed: f32,
    pub ball_damage: f32,
    pub splash: f32,
    pub spread: f32,
    pub xp: f32,
    /// The legendary ship's flight; `None` = it never leaves the water.
    #[serde(default)]
    pub fly: Option<Flight>,
    pub hull_color: (f32, f32, f32),
    pub trim_color: (f32, f32, f32),
    pub sail_color: (f32, f32, f32),
    pub glow_color: (f32, f32, f32),
}

/// How the legendary ship flies.
#[derive(Deserialize, Debug, Clone, Copy)]
pub struct Flight {
    /// Its keel this far over your head on a pass.
    pub height: f32,
    pub speed: f32,
    /// Blocks per second up or down.
    pub climb: f32,
    /// Degrees per second.
    pub turn: f32,
    /// Seconds of sailing before it lifts off, and of flying before it comes back down.
    pub sail_time: f32,
    pub fly_time: f32,
}

/// When they come to the astral plane.
#[derive(Deserialize, Debug, Clone)]
pub struct Spawning {
    /// Places (astral.ron `chain`) with water they sail.
    pub areas: Vec<u8>,
    /// Seconds (counted from the calm start's end) before the first, then between them (easing to `every_min`).
    pub first: f32,
    pub every: f32,
    pub every_min: f32,
    /// Most at once, one more per `1 / cap_per_minute` minutes, up to `cap_max`.
    pub cap: u32,
    pub cap_per_minute: f32,
    pub cap_max: u32,
    /// They come up out of the water this far (flat) from you.
    pub near: f32,
    pub far: f32,
    /// The legendary ship: from this threat level, rolled at this chance each time a ship is due, once per visit.
    pub legendary_threat: u8,
    pub legendary_chance: f32,
}

/// The crew's looks: a captain at the helm, two rowers, two at the cannons.
#[derive(Deserialize, Debug, Clone)]
pub struct Crew {
    pub captain: Looks,
    pub rower: Looks,
    pub gunner: Looks,
}

#[derive(Deserialize, Debug, Clone)]
pub struct Book {
    pub ships: Vec<ShipKind>,
    pub spawn: Spawning,
    pub crew: Crew,
    /// Seconds rising out of its portal.
    pub rise: f32,
    /// Seconds sinking when beaten.
    pub sink: f32,
}

impl Book {
    pub fn kind(&self, id: &str) -> Option<usize> {
        self.ships.iter().position(|k| k.id == id)
    }
}

pub fn load(text: &str) -> Result<Book, String> {
    let b: Book = ron::from_str(text).map_err(|e| e.to_string())?;
    if b.ships.is_empty() {
        return Err("no ships".into());
    }
    Ok(b)
}

/// Height of a deck over the water line, at scale 1.
pub const DECK: f32 = 0.9;
/// From the keel to the masthead, at scale 1 (for flying clear of blocks).
pub const HEIGHT: f32 = 8.0;
/// Where the cannons stand (starboard one; port mirrors it), ship frame at scale 1.
pub const CANNON: Vec3 = Vec3::new(1.35, DECK + 0.35, -1.9);
/// A pass leg is done this near its end.
const LEG_DONE: f32 = 5.0;
/// Seconds between paths.
const REPATH: f32 = 1.0;
/// Cells the path search may open.
const BUDGET: usize = 1800;
/// Seconds with no headway before it gives up on a pass and tries another way.
const STUCK: f32 = 6.0;

/// What a ghost ship is doing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mode {
    /// Coming up out of the water through its portal.
    Rise,
    /// Sailing about where it came up, not seen you yet.
    Wander,
    /// Making passes at you on the water.
    Hunt,
    /// (Legendary) leaving the water.
    Lift,
    /// (Legendary) flying passes over you.
    Fly,
    /// (Legendary) going back to its water.
    Land,
    /// Beaten: going down.
    Sink,
}

/// A cannon shot: where from, at what speed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shot {
    pub from: Vec3,
    pub vel: Vec3,
    /// -1 port, +1 starboard.
    pub side: f32,
}

#[derive(Debug, Clone)]
pub struct Ship {
    pub kind: usize,
    pub v: Vessel,
    pub mode: Mode,
    /// Seconds in this mode.
    pub timer: f32,
    pub health: f32,
    pub max: f32,
    /// Its water: where it last sailed (flat) and the level there.
    pub home: Vec3,
    /// Reload left on the port and starboard cannons.
    pub reload: [f32; 2],
    /// The pass it's on: which way it runs and which side of you.
    pub run: Vec2,
    pub side: f32,
    /// Still coming in to the start of its pass.
    pub approach: bool,
    pub path: Vec<IVec2>,
    repath: f32,
    /// Where it was and how long since it got anywhere.
    progress: (Vec2, f32),
    /// Sailing or flying clock for the legendary ship's turns.
    pub phase: f32,
    /// Seconds since its cannons last fired (for the crew's recoil).
    pub fired: [f32; 2],
}

fn flat(v: Vec3) -> Vec2 {
    Vec2::new(v.x, v.z)
}

fn wrap(a: f32) -> f32 {
    let t = std::f32::consts::TAU;
    (a + std::f32::consts::PI).rem_euclid(t) - std::f32::consts::PI
}

/// The yaw that points the bow along a flat direction.
pub fn yaw_to(d: Vec2) -> f32 {
    (-d.x).atan2(-d.y)
}

impl Ship {
    /// A ship rising out of the water at `at` (the surface), bow `yaw`.
    pub fn rising(kind: usize, k: &ShipKind, at: Vec3, yaw: f32) -> Self {
        Self {
            kind,
            v: Vessel::new(at, yaw),
            mode: Mode::Rise,
            timer: 0.0,
            health: k.health,
            max: k.health,
            home: at,
            reload: [k.first_shot; 2],
            run: Vec2::new(-yaw.sin(), -yaw.cos()),
            side: 1.0,
            approach: true,
            path: Vec::new(),
            repath: 0.0,
            progress: (flat(at), 0.0),
            phase: 0.0,
            fired: [9.0; 2],
        }
    }

    pub fn alive(&self) -> bool {
        self.mode != Mode::Sink
    }

    pub fn share(&self) -> f32 {
        (self.health / self.max.max(1.0)).clamp(0.0, 1.0)
    }

    /// A blow; true if it sinks the ship.
    pub fn hit(&mut self, damage: f32) -> bool {
        if !self.alive() || self.mode == Mode::Rise {
            return false;
        }
        self.health -= damage;
        if self.mode == Mode::Wander {
            self.set(Mode::Hunt);
        }
        if self.health <= 0.0 {
            self.health = 0.0;
            self.set(Mode::Sink);
            return true;
        }
        false
    }

    fn set(&mut self, mode: Mode) {
        self.mode = mode;
        self.timer = 0.0;
        self.path.clear();
        self.repath = 0.0;
    }

    /// How high its model stands over the water line while rising or sinking (negative = under).
    pub fn sunk(&self, book: &Book) -> f32 {
        let deep = HEIGHT * book.ships[self.kind].scale + 1.0;
        match self.mode {
            Mode::Rise => -deep * (1.0 - (self.timer / book.rise.max(0.01)).clamp(0.0, 1.0)),
            Mode::Sink => -deep * (self.timer / book.sink.max(0.01)).clamp(0.0, 1.0),
            _ => 0.0,
        }
    }

    /// The end of the pass leg it's on: the start of the pass while coming in,
    /// else its far end.
    pub fn leg_goal(&self, k: &ShipKind, you: Vec2) -> Vec2 {
        let across = Vec2::new(self.run.y, -self.run.x) * self.side;
        let beside = you + across * k.pass_side;
        if self.approach { beside - self.run * k.pass_reach } else { beside + self.run * k.pass_reach }
    }

    /// One step. `you` is where you stand (`None` = it leaves you be);
    /// `surface(x, z, near)` the water's top in a column; `solid` blocks for
    /// flying. Returns true when it's done sinking (gone).
    #[allow(clippy::too_many_arguments)]
    pub fn step(
        &mut self,
        book: &Book,
        dt: f32,
        you: Option<Vec3>,
        surface: &dyn Fn(i32, i32, f32) -> Option<f32>,
        solid: &dyn Fn(IVec3) -> bool,
        roll: &mut dyn FnMut() -> f32,
    ) -> bool {
        let k = &book.ships[self.kind];
        self.timer += dt;
        for s in 0..2 {
            self.reload[s] = (self.reload[s] - dt).max(0.0);
            self.fired[s] += dt;
        }
        match self.mode {
            Mode::Rise => {
                if self.timer >= book.rise {
                    // Come up with no water under it (only the legend does): it flies.
                    let wet = sail::afloat(self.v.pos, self.v.yaw, k.hull, surface);
                    self.set(if !wet && k.fly.is_some() { Mode::Fly } else { Mode::Wander });
                }
                return false;
            }
            Mode::Sink => {
                if k.fly.is_some() && self.v.pos.y > self.home.y + 0.5 {
                    // A flying ship falls.
                    self.v.pos.y -= (4.0 + self.timer * 9.0) * dt;
                }
                return self.timer >= book.sink;
            }
            _ => {}
        }
        // Sees you, or loses you.
        let near = you.map(|y| flat(y).distance(flat(self.v.pos)));
        match self.mode {
            Mode::Wander if near.is_some_and(|d| d <= k.sense) => {
                self.set(Mode::Hunt);
                self.run = pick_run(flat(self.v.pos), flat(you.unwrap_or_default()));
                self.side = if roll() < 0.5 { 1.0 } else { -1.0 };
                self.approach = true;
            }
            Mode::Hunt | Mode::Fly | Mode::Lift if near.is_none_or(|d| d > k.forget) => {
                self.set(if self.mode == Mode::Hunt { Mode::Wander } else { Mode::Land });
            }
            _ => {}
        }
        match self.mode {
            Mode::Wander => {
                // Drift slowly round where it came up.
                let goal = flat(self.home) + Vec2::from_angle(self.timer * 0.05 + self.home.x * 0.01) * 14.0;
                self.sail_to(k, goal, 0.45, dt, surface);
            }
            Mode::Hunt => {
                let you = flat(you.unwrap_or_default());
                self.next_leg(k, you, roll);
                let goal = self.leg_goal(k, you);
                let unreachable = self.sail_to(k, goal, 1.0, dt, surface);
                self.home = self.v.pos;
                if let Some(f) = k.fly {
                    self.phase += dt;
                    if self.phase >= f.sail_time || unreachable > k.pass_reach + 8.0 && self.timer > 5.0 {
                        self.phase = 0.0;
                        self.set(Mode::Lift);
                    }
                }
            }
            Mode::Lift | Mode::Fly => {
                let f = k.fly.expect("only flying ships lift");
                let you3 = you.unwrap_or(self.home);
                self.next_leg(k, flat(you3), roll);
                let goal = self.leg_goal(k, flat(you3));
                let height = (you3.y + f.height).max(self.home.y + 4.0);
                self.fly_to(k, f, Vec3::new(goal.x, height, goal.y), dt, solid);
                if self.mode == Mode::Lift && self.v.pos.y >= height - 1.0 {
                    self.set(Mode::Fly);
                }
                if self.mode == Mode::Fly {
                    self.phase += dt;
                    if self.phase >= f.fly_time {
                        self.phase = 0.0;
                        self.set(Mode::Land);
                    }
                }
            }
            Mode::Land => {
                let f = k.fly.expect("only flying ships land");
                let home = flat(self.home);
                let d = home.distance(flat(self.v.pos));
                let height = if d > 3.0 { self.v.pos.y.max(self.home.y + 4.0) } else { self.home.y };
                self.fly_to(k, f, Vec3::new(home.x, height, home.y), dt, solid);
                if d <= 3.0 && (self.v.pos.y - self.home.y).abs() < 0.15 {
                    self.v.pos.y = self.home.y;
                    if sail::afloat(self.v.pos, self.v.yaw, k.hull, surface) {
                        self.set(if you.is_some() { Mode::Hunt } else { Mode::Wander });
                    } else {
                        // Its water is gone: up again.
                        self.set(Mode::Fly);
                    }
                }
            }
            Mode::Rise | Mode::Sink => {}
        }
        false
    }

    /// Done with a leg: the next runs back the other way (the other side
    /// of the ship facing you now). No headway for a while: another way.
    fn next_leg(&mut self, k: &ShipKind, you: Vec2, roll: &mut dyn FnMut() -> f32) {
        let here = flat(self.v.pos);
        if here.distance(self.leg_goal(k, you)) <= LEG_DONE {
            if self.approach {
                self.approach = false;
            } else {
                self.run = -self.run;
            }
            self.path.clear();
            self.repath = 0.0;
        }
        if here.distance(self.progress.0) > 3.0 {
            self.progress = (here, self.timer);
        } else if self.timer - self.progress.1 > STUCK {
            self.progress = (here, self.timer);
            self.run = Vec2::from_angle(roll() * std::f32::consts::TAU);
            self.side = -self.side;
            self.approach = true;
            self.path.clear();
            self.repath = 0.0;
        }
    }

    /// Sail towards a goal on the water at `pace` (0..1), by a path round the
    /// land. Returns how far short of the goal the best way ends.
    fn sail_to(&mut self, k: &ShipKind, goal: Vec2, pace: f32, dt: f32, surface: &dyn Fn(i32, i32, f32) -> Option<f32>) -> f32 {
        self.repath -= dt;
        let here = flat(self.v.pos);
        let cell = |p: Vec2| IVec2::new(p.x.floor() as i32, p.y.floor() as i32);
        let mut short = 0.0;
        if self.repath <= 0.0 || self.path.is_empty() {
            self.repath = REPATH;
            let level = self.v.pos.y;
            let clear = (k.hull.half.x - 0.4).round().max(1.0) as i32;
            self.path = path(cell(here), cell(goal), clear, &|x, z| surface(x, z, level).is_some_and(|s| (s - level).abs() <= SAME_WATER));
            short = self.path.last().map_or(here.distance(goal), |c| centre(*c).distance(goal));
        }
        // Steer for a point a few cells along the way.
        while self.path.first().is_some_and(|c| centre(*c).distance(here) < 2.5) {
            self.path.remove(0);
        }
        let aim = self.path.get(3.min(self.path.len().saturating_sub(1))).map(|c| centre(*c));
        // No way found (hemmed in): head straight for it; the hull still keeps to the water.
        let helm = steer(self.v.yaw, aim.unwrap_or(goal) - here, if aim.is_some() { pace } else { pace * 0.6 });
        sail::step(&mut self.v, helm, &k.sail, k.hull, dt, surface);
        short
    }

    /// Fly towards a point, turning at the flight's rate, climbing over anything in the way.
    fn fly_to(&mut self, k: &ShipKind, f: Flight, goal: Vec3, dt: f32, solid: &dyn Fn(IVec3) -> bool) {
        let here = flat(self.v.pos);
        let to = flat(goal) - here;
        let want = if to.length() > 0.5 { yaw_to(to) } else { self.v.yaw };
        let turn = wrap(want - self.v.yaw).clamp(-f.turn.to_radians() * dt, f.turn.to_radians() * dt);
        self.v.yaw += turn;
        let speed = if to.length() > 2.0 { f.speed } else { f.speed * to.length() / 2.0 };
        let ahead = self.v.forward() * speed;
        let mut next = self.v.pos + ahead * dt;
        let mut rise = (goal.y - self.v.pos.y).clamp(-f.climb * dt, f.climb * dt);
        if blocked(k, next, self.v.yaw, solid) {
            // Something in the way: climb over it instead of going on.
            next = self.v.pos;
            rise = f.climb * dt;
        }
        next.y += rise;
        if !blocked(k, next, self.v.yaw, solid) || blocked(k, self.v.pos, self.v.yaw, solid) {
            self.v.pos = next;
        }
        self.v.vel = ahead;
    }

    /// The shots its cannons fire this frame: a cannon fires when you're off
    /// its side within its arc and range, it's loaded, and nothing's in the way.
    pub fn fire(&mut self, k: &ShipKind, target: Option<Vec3>, gravity: f32, clear: &dyn Fn(Vec3, Vec3) -> bool, roll: &mut dyn FnMut() -> f32) -> Vec<Shot> {
        let mut shots = Vec::new();
        let Some(t) = target else { return shots };
        if !matches!(self.mode, Mode::Hunt | Mode::Fly | Mode::Lift) {
            return shots;
        }
        for (i, side) in [(0usize, -1.0f32), (1, 1.0)] {
            let from = self.v.to_world(cannon(side) * k.scale);
            if self.reload[i] > 0.0 || !in_arc(k, self.v, from, t, side) || !clear(from, t) {
                continue;
            }
            let wobble = Vec3::new(roll() - 0.5, 0.0, roll() - 0.5) * 2.0 * k.spread;
            shots.push(Shot { from, vel: aim_throw(from, t + wobble, k.ball_speed, gravity), side });
            self.reload[i] = k.reload * (0.85 + 0.3 * roll());
            self.fired[i] = 0.0;
        }
        shots
    }
}

/// The cannon on one side (-1 port, +1 starboard), ship frame at scale 1.
pub fn cannon(side: f32) -> Vec3 {
    Vec3::new(CANNON.x * side, CANNON.y, CANNON.z)
}

/// Is a point off this side of the ship, within the cannons' arc and range?
pub fn in_arc(k: &ShipKind, v: Vessel, from: Vec3, t: Vec3, side: f32) -> bool {
    let local = v.to_local(t);
    let out = local.x * side;
    out > 0.0 && local.z.abs() <= out * k.arc.to_radians().tan() && from.distance(t) <= k.fire_range
}

/// The first run of a hunt: across the line from the ship to you, so it
/// comes in alongside rather than head on.
pub fn pick_run(ship: Vec2, you: Vec2) -> Vec2 {
    let to = (you - ship).normalize_or(Vec2::X);
    Vec2::new(-to.y, to.x)
}

/// Rudder and oars towards a flat direction: hard over when far off, slower
/// while turning sharply.
pub fn steer(yaw: f32, to: Vec2, pace: f32) -> Helm {
    if to.length_squared() < 1e-4 {
        return Helm::default();
    }
    let off = wrap(yaw_to(to) - yaw);
    Helm { turn: (off * 2.0).clamp(-1.0, 1.0), ahead: pace * if off.abs() < 1.0 { 1.0 } else { 0.35 } }
}

/// The launch velocity that lands a ball at `to` from `from` at `speed` (the
/// lower arc; 45 degrees if out of reach).
pub fn aim_throw(from: Vec3, to: Vec3, speed: f32, gravity: f32) -> Vec3 {
    let d = to - from;
    let flat = Vec3::new(d.x, 0.0, d.z);
    let x = flat.length().max(1e-3);
    let v2 = speed * speed;
    let disc = v2 * v2 - gravity * (gravity * x * x + 2.0 * d.y * v2);
    let angle = if disc >= 0.0 { ((v2 - disc.sqrt()) / (gravity * x)).atan() } else { std::f32::consts::FRAC_PI_4 };
    flat / x * speed * angle.cos() + Vec3::Y * speed * angle.sin()
}

/// Would a flying ship at `pos` touch a solid block? Its footprint, keel to masthead.
pub fn blocked(k: &ShipKind, pos: Vec3, yaw: f32, solid: &dyn Fn(IVec3) -> bool) -> bool {
    let rot = bevy::math::Quat::from_rotation_y(yaw);
    let h = HEIGHT * k.scale;
    sail::footprint(k.hull).iter().any(|p| {
        let w = pos + rot * Vec3::new(p.x, 0.0, p.y);
        let mut y = -0.4;
        while y <= h {
            if solid((w + Vec3::Y * y).floor().as_ivec3()) {
                return true;
            }
            y += 1.0;
        }
        false
    })
}

fn centre(c: IVec2) -> Vec2 {
    Vec2::new(c.x as f32 + 0.5, c.y as f32 + 0.5)
}

#[derive(PartialEq, Eq)]
struct Open {
    f: i32,
    cell: IVec2,
}

impl Ord for Open {
    fn cmp(&self, o: &Self) -> Ordering {
        o.f.cmp(&self.f).then_with(|| (self.cell.x, self.cell.y).cmp(&(o.cell.x, o.cell.y)))
    }
}

impl PartialOrd for Open {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

/// A way over water cells from `from` to `to` (A*, eight ways, no cutting
/// corners), each cell with `clear` cells of water to every side. If `to`
/// can't be reached (or the search runs out), the way to the cell nearest
/// it. Leaves out `from`; empty if there's nowhere better to go.
pub fn path(from: IVec2, to: IVec2, clear: i32, water: &dyn Fn(i32, i32) -> bool) -> Vec<IVec2> {
    let mut seen: HashMap<IVec2, bool> = HashMap::new();
    let mut open_water = |c: IVec2| -> bool {
        *seen.entry(c).or_insert_with(|| {
            water(c.x, c.y) && [IVec2::X, IVec2::NEG_X, IVec2::Y, IVec2::NEG_Y].iter().all(|d| (1..=clear).all(|r| water(c.x + d.x * r, c.y + d.y * r)))
        })
    };
    let h = |c: IVec2| {
        let d = (c - to).abs();
        10 * d.x.max(d.y) + 4 * d.x.min(d.y)
    };
    let mut came: HashMap<IVec2, (i32, IVec2)> = HashMap::new();
    let mut heap = BinaryHeap::new();
    came.insert(from, (0, from));
    heap.push(Open { f: h(from), cell: from });
    let mut best = (h(from), from);
    let mut opened = 0;
    while let Some(Open { cell, .. }) = heap.pop() {
        if cell == to {
            best = (0, cell);
            break;
        }
        opened += 1;
        if opened > BUDGET {
            break;
        }
        let g = came[&cell].0;
        for dx in -1..=1 {
            for dz in -1..=1 {
                if dx == 0 && dz == 0 {
                    continue;
                }
                let n = cell + IVec2::new(dx, dz);
                if !open_water(n) || (dx != 0 && dz != 0 && !(open_water(cell + IVec2::new(dx, 0)) && open_water(cell + IVec2::new(0, dz)))) {
                    continue;
                }
                let ng = g + if dx != 0 && dz != 0 { 14 } else { 10 };
                if came.get(&n).is_none_or(|(og, _)| ng < *og) {
                    came.insert(n, (ng, cell));
                    let hn = h(n);
                    if hn < best.0 {
                        best = (hn, n);
                    }
                    heap.push(Open { f: ng + hn, cell: n });
                }
            }
        }
    }
    let mut way = Vec::new();
    let mut c = best.1;
    while c != from {
        way.push(c);
        c = came[&c].1;
    }
    way.reverse();
    way
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book() -> Book {
        load(include_str!("../../../../assets/data/ghost_ships.ron")).unwrap()
    }

    /// A sea at height 10.9 over x, z in -60..60, with a stone island at x, z in -6..6.
    fn sea(x: i32, z: i32, _near: f32) -> Option<f32> {
        let island = (-6..6).contains(&x) && (-6..6).contains(&z);
        ((-60..60).contains(&x) && (-60..60).contains(&z) && !island).then_some(10.9)
    }

    fn rock(p: IVec3) -> bool {
        (-6..6).contains(&p.x) && (-6..6).contains(&p.z) && p.y <= 13
    }

    fn dice() -> impl FnMut() -> f32 {
        let mut r = crate::creatures::brain::Rng(0xBADC0FFE);
        move || r.unit()
    }

    #[test]
    fn the_book_loads_with_a_sailing_ship_and_a_flying_legend() {
        let b = book();
        let plain = &b.ships[b.kind("ghost_ship").unwrap()];
        let legend = &b.ships[b.kind("legendary_ghost_ship").unwrap()];
        assert!(plain.fly.is_none() && legend.fly.is_some());
        assert!(legend.health > plain.health * 2.0);
        assert!(b.spawn.legendary_threat > 3, "the legend waits for the calm start to pass");
    }

    #[test]
    fn the_path_goes_round_the_island() {
        let water = |x: i32, z: i32| sea(x, z, 0.0).is_some();
        let way = path(IVec2::new(-20, 0), IVec2::new(20, 0), 1, &water);
        assert_eq!(way.last(), Some(&IVec2::new(20, 0)));
        for c in &way {
            assert!(water(c.x, c.y) && water(c.x + 1, c.y) && water(c.x - 1, c.y) && water(c.x, c.y + 1) && water(c.x, c.y - 1), "{c}");
        }
        // A goal on the island: as near as the water goes.
        let way = path(IVec2::new(-20, 0), IVec2::new(0, 0), 1, &water);
        let end = *way.last().unwrap();
        assert!(water(end.x, end.y) && end.as_vec2().distance(Vec2::ZERO) < 10.0, "{end}");
    }

    #[test]
    fn it_hunts_you_in_passes_and_never_leaves_the_water() {
        let b = book();
        let kind = b.kind("ghost_ship").unwrap();
        let mut s = Ship::rising(kind, &b.ships[kind], Vec3::new(-40.5, 10.9, 20.5), 0.0);
        let mut roll = dice();
        // You stand on the island.
        let you = Vec3::new(0.0, 14.0, 0.0);
        let mut nearest = f32::MAX;
        let (mut prev, mut turns, mut shots) = (s.run, 0, 0);
        for _ in 0..(120.0 * 30.0) as usize {
            s.step(&b, 1.0 / 30.0, Some(you), &sea, &rock, &mut roll);
            shots += s.fire(&b.ships[kind], Some(you), 20.0, &|_, _| true, &mut roll).len();
            if s.mode == Mode::Hunt {
                assert!(sail::afloat(s.v.pos, s.v.yaw, b.ships[kind].hull, &sea) || s.timer < 1.0, "aground at {}", s.v.pos);
                nearest = nearest.min(flat(s.v.pos).distance(flat(you)));
            }
            if s.run.dot(prev) < -0.5 {
                turns += 1;
            }
            prev = s.run;
        }
        assert_eq!(s.mode, Mode::Hunt);
        assert!(turns >= 1, "it turned and came back for another pass");
        assert!(nearest < 14.0, "it came close by: {nearest}");
        assert!(shots >= 3, "its cannons fired: {shots}");
    }

    #[test]
    fn cannons_fire_only_off_their_side() {
        let b = book();
        let k = &b.ships[0];
        let v = Vessel::new(Vec3::new(0.0, 10.0, 0.0), 0.0);
        // Bow toward -z: +x is starboard.
        let star = Vec3::new(12.0, 10.0, 0.0);
        assert!(in_arc(k, v, v.to_world(cannon(1.0)), star, 1.0));
        assert!(!in_arc(k, v, v.to_world(cannon(-1.0)), star, -1.0));
        // Dead ahead: neither.
        let ahead = Vec3::new(0.0, 10.0, -20.0);
        assert!(!in_arc(k, v, v.to_world(cannon(1.0)), ahead, 1.0) && !in_arc(k, v, v.to_world(cannon(-1.0)), ahead, -1.0));
        // Out of range: neither.
        assert!(!in_arc(k, v, v.to_world(cannon(1.0)), Vec3::new(k.fire_range + 5.0, 10.0, 0.0), 1.0));
    }

    #[test]
    fn a_ball_lands_where_it_was_aimed() {
        let (from, to, g) = (Vec3::new(0.0, 12.0, 0.0), Vec3::new(18.0, 14.0, 6.0), 20.0);
        let mut vel = aim_throw(from, to, 24.0, g);
        let mut p = from;
        let mut best = f32::MAX;
        for _ in 0..400 {
            vel.y -= g / 120.0;
            p += vel / 120.0;
            best = best.min(p.distance(to));
        }
        assert!(best < 0.5, "{best}");
    }

    #[test]
    fn the_legend_lifts_off_flies_over_you_and_comes_back_down() {
        let b = book();
        let kind = b.kind("legendary_ghost_ship").unwrap();
        let k = &b.ships[kind];
        let f = k.fly.unwrap();
        let mut s = Ship::rising(kind, k, Vec3::new(-40.5, 10.9, 20.5), 0.0);
        let mut roll = dice();
        let you = Vec3::new(0.0, 14.0, 0.0);
        let (mut flew, mut landed, mut highest) = (false, false, 0.0f32);
        for _ in 0..((b.rise + f.sail_time + f.fly_time + 60.0) * 30.0) as usize {
            s.step(&b, 1.0 / 30.0, Some(you), &sea, &rock, &mut roll);
            assert!(!blocked(k, s.v.pos, s.v.yaw, &rock) || s.mode == Mode::Hunt, "flew into the rock at {}", s.v.pos);
            if s.mode == Mode::Fly {
                flew = true;
                highest = highest.max(s.v.pos.y);
            }
            if flew && s.mode == Mode::Hunt {
                landed = true;
                assert!(sail::afloat(s.v.pos, s.v.yaw, k.hull, &sea), "landed on water: {}", s.v.pos);
                break;
            }
        }
        assert!(flew && landed, "flew {flew} landed {landed}");
        assert!(highest > you.y + f.height - 2.0, "{highest}");
    }

    #[test]
    fn beaten_it_sinks_and_is_gone() {
        let b = book();
        let mut s = Ship::rising(0, &b.ships[0], Vec3::new(-40.5, 10.9, 20.5), 0.0);
        assert!(!s.hit(1000.0), "nothing hurts it while it's rising");
        let mut roll = dice();
        while s.mode == Mode::Rise {
            s.step(&b, 0.1, None, &sea, &rock, &mut roll);
        }
        assert!(s.hit(1000.0));
        assert!(!s.alive());
        let mut gone = false;
        for _ in 0..200 {
            gone |= s.step(&b, 0.1, None, &sea, &rock, &mut roll);
        }
        assert!(gone);
    }
}

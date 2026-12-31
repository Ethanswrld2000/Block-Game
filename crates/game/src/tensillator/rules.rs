//! The tensillator's pure rules: what it does in each state, the pieces stuck
//! in its body, and how a thrown piece flies. No Bevy systems.
//!
//! Wander (round where it came in) -> Approach once it sees you. Close by it
//! rips a piece out of its body (Rip) and swings it at you (Windup -> Swing,
//! `swings` times), then pushes it back in (Reattach). Further off it rips
//! one out and throws it (Rip -> Throw); a held piece is thrown too if you
//! back off out of reach. A thrown piece is gone until it grows back
//! (`regrow`). With every piece gone it bashes with its bare arm. A blow
//! makes it reel (Stagger), and a hard one knocks a piece loose.

use bevy::math::{Quat, Vec3};
use serde::Deserialize;

/// What a piece looks like (the game draws each its own way).
#[derive(Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    Bone,
    Blade,
    Plank,
    Rock,
    Pipe,
}

#[derive(Deserialize, Debug, Clone)]
pub struct PieceDef {
    pub look: Look,
    /// Where it goes into the body (feet = 0, front = -Z).
    pub at: (f32, f32, f32),
    /// Which way it sticks out.
    pub dir: (f32, f32, f32),
    pub length: f32,
    pub width: f32,
    pub color: (f32, f32, f32),
}

/// One box of the lumpy body (centre from the feet, size, colour, tilt in degrees).
#[derive(Deserialize, Debug, Clone)]
pub struct Lump {
    pub at: (f32, f32, f32),
    pub size: (f32, f32, f32),
    pub color: (f32, f32, f32),
    #[serde(default)]
    pub tilt: (f32, f32, f32),
}

/// One leg: hip (from the feet), length, thickness, colour.
#[derive(Deserialize, Debug, Clone)]
pub struct LegDef {
    pub hip: (f32, f32, f32),
    pub length: f32,
    pub width: f32,
    pub color: (f32, f32, f32),
}

/// Where it comes on the astral plane.
#[derive(Deserialize, Debug, Clone)]
pub struct Spawning {
    /// astral.ron chains it comes in.
    pub areas: Vec<u8>,
    /// Seconds into a visit the first one comes, then seconds between.
    pub first: f32,
    pub every: f32,
    /// Most up at once.
    pub most: u32,
    /// How far from you (flat) it comes in.
    pub near: f32,
    pub far: f32,
}

#[derive(Deserialize, Debug, Clone)]
pub struct Kind {
    pub name: String,
    pub height: f32,
    pub half: f32,
    pub health: f32,
    pub walk_speed: f32,
    pub chase_speed: f32,
    pub gravity: f32,
    pub roam: f32,
    pub wander_every: f32,
    pub sense: f32,
    pub forget: f32,
    pub reach: f32,
    pub throw_min: f32,
    pub throw_max: f32,
    pub throw_every: f32,
    pub rip_time: f32,
    pub windup: f32,
    pub swing_time: f32,
    pub swings: u32,
    pub reattach_time: f32,
    pub throw_windup: f32,
    pub throw_speed: f32,
    pub swing_damage: f32,
    pub bash_damage: f32,
    pub throw_damage: f32,
    pub regrow: f32,
    pub stagger_time: f32,
    pub knock: f32,
    /// A blow at least this hard knocks a stuck piece loose.
    pub shed_at: f32,
    pub xp: f32,
    /// Shoulder of the ripping arm (from the feet).
    pub shoulder: (f32, f32, f32),
    pub arm_width: f32,
    pub arm_color: (f32, f32, f32),
    pub eye_color: (f32, f32, f32),
    pub body: Vec<Lump>,
    pub legs: Vec<LegDef>,
    pub pieces: Vec<PieceDef>,
    pub spawning: Spawning,
}

pub fn load(text: &str) -> Result<Kind, String> {
    let k: Kind = ron::from_str(text).map_err(|e| e.to_string())?;
    if k.pieces.is_empty() {
        return Err("a tensillator needs pieces".into());
    }
    Ok(k)
}

pub fn v(t: (f32, f32, f32)) -> Vec3 {
    Vec3::new(t.0, t.1, t.2)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mode {
    Wander,
    Approach,
    /// Pulling piece `held` out; then it swings (or throws, if `throwing`).
    Rip,
    Windup,
    Swing,
    Reattach,
    Throw,
    Stagger,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Slot {
    Stuck,
    Held,
    /// Thrown or knocked off: grows back in this many seconds.
    Gone(f32),
}

#[derive(Debug, Clone, Copy)]
pub struct Senses {
    /// Your feet, if it can come for you.
    pub you: Option<Vec3>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Event {
    Noticed,
    Ripped(usize),
    /// A swing lands now: hurts you if you're in reach (`None` = its bare arm).
    Swing {
        piece: Option<usize>,
        damage: f32,
    },
    /// Let go of a piece: from, velocity.
    Throw {
        piece: usize,
        from: Vec3,
        vel: Vec3,
    },
    Reattached(usize),
    /// A piece grew back.
    Regrown(usize),
}

#[derive(Debug, Clone)]
pub struct Tensillator {
    /// Feet.
    pub pos: Vec3,
    pub vel: Vec3,
    /// Facing (radians about Y; 0 = -Z).
    pub yaw: f32,
    pub mode: Mode,
    pub timer: f32,
    pub home: Vec3,
    pub goal: Vec3,
    pub health: f32,
    pub boost: f32,
    pub slots: Vec<Slot>,
    pub held: Option<usize>,
    throwing: bool,
    swings_left: u32,
    /// Seconds until it may throw again.
    pub throw_wait: f32,
    /// Its wanted flat walking velocity (the game moves it).
    pub want: Vec3,
    pub on_ground: bool,
    /// Distance walked, for the legs.
    pub stride: f32,
    pub age: f32,
}

impl Tensillator {
    pub fn new(k: &Kind, at: Vec3, boost: f32) -> Self {
        Self {
            pos: at,
            vel: Vec3::ZERO,
            yaw: 0.0,
            mode: Mode::Wander,
            timer: 0.0,
            home: at,
            goal: at,
            health: k.health * boost,
            boost,
            slots: vec![Slot::Stuck; k.pieces.len()],
            held: None,
            throwing: false,
            swings_left: 0,
            throw_wait: k.throw_every * 0.5,
            want: Vec3::ZERO,
            on_ground: false,
            stride: 0.0,
            age: 0.0,
        }
    }

    fn go(&mut self, mode: Mode) {
        self.mode = mode;
        self.timer = 0.0;
    }

    /// Its eyes (what aims its throws), feet at `pos`.
    pub fn chest(&self, k: &Kind) -> Vec3 {
        self.pos + Vec3::Y * k.height * 0.6
    }

    /// The stuck piece nearest its ripping arm, if any.
    fn pick(&self, k: &Kind) -> Option<usize> {
        let sh = v(k.shoulder);
        (0..self.slots.len())
            .filter(|i| self.slots[*i] == Slot::Stuck)
            .min_by(|a, b| {
                let da = v(k.pieces[*a].at).distance(sh);
                let db = v(k.pieces[*b].at).distance(sh);
                da.total_cmp(&db)
            })
    }

    /// The damage its blow does now.
    fn swing_damage(&self, k: &Kind) -> f32 {
        self.boost
            * if self.held.is_some() {
                k.swing_damage
            } else {
                k.bash_damage
            }
    }

    /// A blow from `from` of `damage`: it loses health, reels back, and a hard
    /// one knocks a stuck piece loose. Returns (dead, piece knocked off).
    pub fn hit(&mut self, k: &Kind, damage: f32, from: Vec3, roll: f32) -> (bool, Option<usize>) {
        self.health -= damage;
        let away = Vec3::new(self.pos.x - from.x, 0.0, self.pos.z - from.z).normalize_or(Vec3::Z);
        self.vel += away * k.knock + Vec3::Y * k.knock * 0.3;
        let mut shed = None;
        if damage >= k.shed_at {
            let stuck: Vec<usize> = (0..self.slots.len())
                .filter(|i| self.slots[*i] == Slot::Stuck)
                .collect();
            if !stuck.is_empty() {
                let i = stuck[((roll * stuck.len() as f32) as usize).min(stuck.len() - 1)];
                self.slots[i] = Slot::Gone(k.regrow);
                shed = Some(i);
            }
        }
        // Reeling, it keeps hold of what it carries.
        self.go(Mode::Stagger);
        (self.health <= 0.0, shed)
    }

    /// One step of `dt`. `roll` gives 0..1. Doesn't move it (the game does,
    /// from `want` and `vel`, against the blocks).
    pub fn step(
        &mut self,
        k: &Kind,
        dt: f32,
        s: &Senses,
        roll: &mut impl FnMut() -> f32,
    ) -> Vec<Event> {
        self.timer += dt;
        self.age += dt;
        self.throw_wait = (self.throw_wait - dt).max(0.0);
        let mut out = Vec::new();
        for (i, slot) in self.slots.iter_mut().enumerate() {
            if let Slot::Gone(t) = slot {
                *t -= dt;
                if *t <= 0.0 {
                    *slot = Slot::Stuck;
                    out.push(Event::Regrown(i));
                }
            }
        }
        let range = if self.mode == Mode::Wander {
            k.sense
        } else {
            k.forget
        };
        let you = s.you.filter(|y| y.distance(self.pos) < range);
        if you.is_none() && self.mode != Mode::Wander && self.mode != Mode::Stagger {
            self.put_back();
            self.home = self.pos;
            self.go(Mode::Wander);
        }
        let flat = |d: Vec3| Vec3::new(d.x, 0.0, d.z);
        let to = you.map(|y| flat(y - self.pos)).unwrap_or(Vec3::ZERO);
        let dist = to.length();
        let face = |me: &mut Self, d: Vec3, dt: f32, rate: f32| {
            if d.length_squared() > 1e-4 {
                let want = (-d.x).atan2(-d.z);
                let mut diff = (want - me.yaw).rem_euclid(std::f32::consts::TAU);
                if diff > std::f32::consts::PI {
                    diff -= std::f32::consts::TAU;
                }
                me.yaw += diff.clamp(-rate * dt, rate * dt);
            }
        };
        self.want = Vec3::ZERO;
        match self.mode {
            Mode::Wander => {
                if self.timer > k.wander_every || flat(self.goal - self.pos).length() < 1.0 {
                    let a = roll() * std::f32::consts::TAU;
                    let r = roll() * k.roam;
                    self.goal = self.home + Vec3::new(a.cos() * r, 0.0, a.sin() * r);
                    self.timer = 0.0;
                }
                let d = flat(self.goal - self.pos);
                self.want = d.normalize_or_zero() * k.walk_speed;
                face(self, d, dt, 2.0);
                if you.is_some() {
                    self.go(Mode::Approach);
                    out.push(Event::Noticed);
                }
            }
            Mode::Approach => {
                face(self, to, dt, 4.0);
                if dist <= k.reach {
                    self.held = self.pick(k);
                    self.throwing = false;
                    match self.held {
                        Some(i) => {
                            self.slots[i] = Slot::Held;
                            self.go(Mode::Rip);
                        }
                        None => {
                            self.swings_left = 1;
                            self.go(Mode::Windup);
                        }
                    }
                } else if (k.throw_min..=k.throw_max).contains(&dist)
                    && self.throw_wait <= 0.0
                    && let Some(i) = self.pick(k)
                {
                    self.held = Some(i);
                    self.slots[i] = Slot::Held;
                    self.throwing = true;
                    self.go(Mode::Rip);
                } else {
                    self.want = to.normalize_or_zero() * k.chase_speed;
                }
            }
            Mode::Rip => {
                face(self, to, dt, 4.0);
                if self.timer >= k.rip_time {
                    if let Some(i) = self.held {
                        out.push(Event::Ripped(i));
                    }
                    if self.throwing {
                        self.go(Mode::Throw);
                    } else {
                        self.swings_left = k.swings;
                        self.go(Mode::Windup);
                    }
                }
            }
            Mode::Windup => {
                face(self, to, dt, 5.0);
                // Backed off out of reach with a piece in hand: throw it instead.
                if self.held.is_some() && dist > k.reach * 1.6 && dist <= k.throw_max {
                    self.throwing = true;
                    self.go(Mode::Throw);
                } else if self.timer >= k.windup {
                    out.push(Event::Swing {
                        piece: self.held,
                        damage: self.swing_damage(k),
                    });
                    self.go(Mode::Swing);
                }
            }
            Mode::Swing => {
                if self.timer >= k.swing_time {
                    self.swings_left = self.swings_left.saturating_sub(1);
                    if self.swings_left > 0 && dist <= k.reach * 1.2 {
                        self.go(Mode::Windup);
                    } else if self.held.is_some() {
                        self.go(Mode::Reattach);
                    } else {
                        self.go(Mode::Approach);
                    }
                }
            }
            Mode::Reattach => {
                if self.timer >= k.reattach_time {
                    if let Some(i) = self.put_back() {
                        out.push(Event::Reattached(i));
                    }
                    self.go(Mode::Approach);
                }
            }
            Mode::Throw => {
                face(self, to, dt, 6.0);
                if self.timer >= k.throw_windup {
                    if let (Some(i), Some(y)) = (self.held.take(), you) {
                        let from = self.pos + Vec3::Y * k.height;
                        let target = y + Vec3::Y * 1.0;
                        let vel = aim_throw(from, target, k.throw_speed, k.gravity);
                        self.slots[i] = Slot::Gone(k.regrow);
                        out.push(Event::Throw {
                            piece: i,
                            from,
                            vel,
                        });
                    } else {
                        self.put_back();
                    }
                    self.throw_wait = k.throw_every;
                    self.throwing = false;
                    self.go(Mode::Approach);
                }
            }
            Mode::Stagger => {
                if self.timer >= k.stagger_time {
                    let next = match (you, self.held) {
                        (None, _) => {
                            self.put_back();
                            self.home = self.pos;
                            Mode::Wander
                        }
                        (Some(_), Some(_)) => Mode::Windup,
                        (Some(_), None) => Mode::Approach,
                    };
                    self.swings_left = self.swings_left.max(1);
                    self.go(next);
                }
            }
        }
        out
    }

    /// Push a held piece back into its socket.
    fn put_back(&mut self) -> Option<usize> {
        let i = self.held.take()?;
        self.slots[i] = Slot::Stuck;
        Some(i)
    }

    pub fn turn(&self) -> Quat {
        Quat::from_rotation_y(self.yaw)
    }

    /// Where the ripping hand is now, in its own frame (from the feet), and
    /// the way a held piece points from it.
    pub fn hand(&self, k: &Kind) -> (Vec3, Vec3) {
        let sh = v(k.shoulder);
        let rest = sh + Vec3::new(0.35, -0.9, -0.5);
        let high = sh + Vec3::new(0.2, 0.9, 0.5);
        let low = sh + Vec3::new(-0.9, -0.6, -1.0);
        let ease = |a: f32| a * a * (3.0 - 2.0 * a);
        let p = |t: f32, len: f32| ease((t / len.max(1e-3)).clamp(0.0, 1.0));
        let up = Vec3::new(0.2, 1.0, -0.3).normalize();
        match self.mode {
            Mode::Rip | Mode::Reattach => {
                let socket = self.held.map(|i| v(k.pieces[i].at)).unwrap_or(rest);
                let f = if self.mode == Mode::Rip {
                    p(self.timer, k.rip_time)
                } else {
                    1.0 - p(self.timer, k.reattach_time)
                };
                // It tugs: the hand jerks as the piece comes free.
                let tug = if self.mode == Mode::Rip && f < 0.7 {
                    (self.timer * 40.0).sin() * 0.05
                } else {
                    0.0
                };
                let at = socket.lerp(rest, f) + Vec3::splat(tug);
                let out = self
                    .held
                    .map(|i| v(k.pieces[i].dir).normalize_or(up))
                    .unwrap_or(up);
                (at, out.lerp(up, f).normalize_or(up))
            }
            Mode::Windup => (
                rest.lerp(high, p(self.timer, k.windup)),
                Vec3::new(0.0, 0.6, 1.0)
                    .normalize()
                    .lerp(up, 0.3)
                    .normalize(),
            ),
            Mode::Swing => {
                let f = p(self.timer, k.swing_time * 0.5);
                (
                    high.lerp(low, f),
                    up.lerp(Vec3::new(-0.6, -0.3, -1.0).normalize(), f)
                        .normalize(),
                )
            }
            Mode::Throw => {
                let f = p(self.timer, k.throw_windup);
                // Drawn back, then flung forward at the end.
                let back = sh + Vec3::new(0.3, 0.7, 1.0);
                let ahead = sh + Vec3::new(0.0, 0.5, -1.2);
                let at = if f < 0.8 {
                    rest.lerp(back, f / 0.8)
                } else {
                    back.lerp(ahead, (f - 0.8) / 0.2)
                };
                (at, Vec3::new(0.0, 0.8, 0.6).normalize())
            }
            _ => {
                let sway = (self.stride * 1.3).sin() * 0.12;
                (rest + Vec3::new(0.0, 0.0, sway), up)
            }
        }
    }
}

/// The launch velocity to hit `to` from `from` at `speed` under `gravity`
/// (the low arc); too far for that speed, the 45° throw towards it.
pub fn aim_throw(from: Vec3, to: Vec3, speed: f32, gravity: f32) -> Vec3 {
    let d = to - from;
    let flat = Vec3::new(d.x, 0.0, d.z);
    let x = flat.length().max(1e-3);
    let y = d.y;
    let dir = flat / x;
    let v2 = speed * speed;
    let disc = v2 * v2 - gravity * (gravity * x * x + 2.0 * y * v2);
    let angle = if disc >= 0.0 {
        ((v2 - disc.sqrt()) / (gravity * x)).atan()
    } else {
        std::f32::consts::FRAC_PI_4
    };
    dir * speed * angle.cos() + Vec3::Y * speed * angle.sin()
}

/// One step of a thrown piece: falls, spins. Returns the new position.
pub fn fly(pos: Vec3, vel: &mut Vec3, gravity: f32, dt: f32) -> Vec3 {
    vel.y -= gravity * dt;
    pos + *vel * dt
}

/// Does this astral place (chain) get them?
pub fn comes(s: &Spawning, chain: u8) -> bool {
    s.areas.contains(&chain)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind() -> Kind {
        load(include_str!("../../../../assets/data/tensillator.ron")).unwrap()
    }

    fn roller() -> impl FnMut() -> f32 {
        let mut x = 0x1234_5678u32;
        move || {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (x >> 8) as f32 / (1u32 << 24) as f32
        }
    }

    /// Run with you held at `you` and it walked by hand at its wanted speed.
    fn run(
        t: &mut Tensillator,
        k: &Kind,
        you: Vec3,
        secs: f32,
        roll: &mut impl FnMut() -> f32,
    ) -> Vec<Event> {
        let s = Senses { you: Some(you) };
        let mut out = Vec::new();
        for _ in 0..(secs * 60.0) as usize {
            out.extend(t.step(k, 1.0 / 60.0, &s, roll));
            t.pos += t.want / 60.0;
        }
        out
    }

    #[test]
    fn the_data_loads_and_has_its_parts() {
        let k = kind();
        assert!(k.pieces.len() >= 4);
        assert!(k.legs.len() >= 3);
        assert!(k.throw_min > k.reach && k.throw_max > k.throw_min);
        assert!(comes(&k.spawning, 1), "the jungle (chain 1)");
    }

    #[test]
    fn close_by_it_rips_a_piece_out_and_swings_it() {
        let k = kind();
        let mut roll = roller();
        let you = Vec3::new(0.0, 0.0, -2.0);
        let mut t = Tensillator::new(&k, Vec3::ZERO, 1.0);
        let ev = run(&mut t, &k, you, k.rip_time + k.windup + 0.3, &mut roll);
        assert_eq!(ev[0], Event::Noticed);
        let ripped = ev
            .iter()
            .find_map(|e| {
                if let Event::Ripped(i) = e {
                    Some(*i)
                } else {
                    None
                }
            })
            .expect("ripped");
        assert_eq!(t.slots[ripped], Slot::Held);
        assert!(ev.iter().any(|e| matches!(e, Event::Swing { piece: Some(p), damage } if *p == ripped && *damage == k.swing_damage)));
        // After its swings it pushes the piece back in.
        let ev = run(
            &mut t,
            &k,
            you,
            (k.windup + k.swing_time) * k.swings as f32 + k.reattach_time + 0.2,
            &mut roll,
        );
        // (You're still in reach, so it may already be ripping it out again.)
        assert!(ev.contains(&Event::Reattached(ripped)));
    }

    #[test]
    fn further_off_it_throws_a_piece_that_grows_back() {
        let k = kind();
        let mut roll = roller();
        let you = Vec3::new(0.0, 0.0, -(k.throw_min + k.throw_max) / 2.0);
        let mut t = Tensillator::new(&k, Vec3::ZERO, 1.0);
        t.throw_wait = 0.0;
        // Hold it still so it doesn't walk into reach.
        let s = Senses { you: Some(you) };
        let mut ev = Vec::new();
        for _ in 0..((k.rip_time + k.throw_windup + 0.2) * 60.0) as usize {
            ev.extend(t.step(&k, 1.0 / 60.0, &s, &mut roll));
        }
        let (piece, from, vel) = ev
            .iter()
            .find_map(|e| {
                if let Event::Throw { piece, from, vel } = e {
                    Some((*piece, *from, *vel))
                } else {
                    None
                }
            })
            .expect("threw");
        assert!(matches!(t.slots[piece], Slot::Gone(_)));
        // The throw comes down near you.
        let (mut p, mut v) = (from, vel);
        let mut best = f32::MAX;
        for _ in 0..600 {
            p = fly(p, &mut v, k.gravity, 1.0 / 120.0);
            best = best.min(p.distance(you + Vec3::Y));
        }
        assert!(best < 0.6, "{best}");
        for _ in 0..((k.regrow + 0.1) * 60.0) as usize {
            ev.extend(t.step(&k, 1.0 / 60.0, &Senses { you: None }, &mut roll));
        }
        assert!(ev.contains(&Event::Regrown(piece)));
    }

    #[test]
    fn with_every_piece_gone_it_bashes() {
        let k = kind();
        let mut roll = roller();
        let mut t = Tensillator::new(&k, Vec3::ZERO, 1.0);
        for s in &mut t.slots {
            *s = Slot::Gone(1e6);
        }
        let ev = run(
            &mut t,
            &k,
            Vec3::new(0.0, 0.0, -2.0),
            k.windup + 0.2,
            &mut roll,
        );
        assert!(ev.iter().any(
            |e| matches!(e, Event::Swing { piece: None, damage } if *damage == k.bash_damage)
        ));
    }

    #[test]
    fn a_hard_blow_knocks_a_piece_off_and_enough_kill_it() {
        let k = kind();
        let mut t = Tensillator::new(&k, Vec3::ZERO, 1.0);
        let (dead, shed) = t.hit(&k, k.shed_at - 0.1, Vec3::new(0.0, 0.0, -2.0), 0.5);
        assert!(!dead && shed.is_none());
        assert_eq!(t.mode, Mode::Stagger);
        assert!(t.vel.z > 0.0, "knocked away from the blow");
        let (_, shed) = t.hit(&k, k.shed_at, Vec3::new(0.0, 0.0, -2.0), 0.5);
        assert!(matches!(t.slots[shed.unwrap()], Slot::Gone(_)));
        assert!(t.hit(&k, 1e6, Vec3::ZERO, 0.0).0);
    }

    #[test]
    fn backing_off_with_a_piece_in_hand_gets_it_thrown() {
        let k = kind();
        let mut roll = roller();
        let mut t = Tensillator::new(&k, Vec3::ZERO, 1.0);
        run(
            &mut t,
            &k,
            Vec3::new(0.0, 0.0, -2.0),
            k.rip_time + 0.05,
            &mut roll,
        );
        assert_eq!(t.mode, Mode::Windup);
        let far = Vec3::new(0.0, 0.0, -(k.reach * 2.0).max(k.throw_min));
        let s = Senses { you: Some(far) };
        let mut ev = Vec::new();
        for _ in 0..((k.throw_windup + 0.1) * 60.0) as usize {
            ev.extend(t.step(&k, 1.0 / 60.0, &s, &mut roll));
        }
        assert!(ev.iter().any(|e| matches!(e, Event::Throw { .. })));
    }

    #[test]
    fn it_forgets_you_far_off_and_keeps_its_pieces() {
        let k = kind();
        let mut roll = roller();
        let mut t = Tensillator::new(&k, Vec3::ZERO, 1.0);
        run(
            &mut t,
            &k,
            Vec3::new(0.0, 0.0, -2.0),
            k.rip_time * 0.5,
            &mut roll,
        );
        assert!(t.held.is_some());
        run(
            &mut t,
            &k,
            Vec3::new(0.0, 0.0, -(k.forget + 10.0)),
            0.1,
            &mut roll,
        );
        assert_eq!(t.mode, Mode::Wander);
        assert!(t.held.is_none() && t.slots.iter().all(|s| *s == Slot::Stuck));
    }
}

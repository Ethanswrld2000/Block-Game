//! Small pure rules for how creatures decide, kept apart from the systems so
//! they can be tested (and later run on a server).

use bevy::math::Vec3;

/// When spirits walk.
pub fn spirit_hours(hour: f32) -> bool {
    !(5.5..19.5).contains(&hour)
}

/// How close a light keeps a spirit back.
pub const TORCH_FEAR: f32 = 6.0;

/// Away from the nearest light that is too close, if any (horizontal, unit length).
pub fn flee_light(pos: Vec3, lights: impl IntoIterator<Item = Vec3>) -> Option<Vec3> {
    let mut best: Option<(f32, Vec3)> = None;
    for l in lights {
        let d = pos - l;
        let dist = d.length();
        if dist < TORCH_FEAR && best.is_none_or(|(b, _)| dist < b) {
            best = Some((dist, d));
        }
    }
    best.map(|(_, d)| {
        let flat = Vec3::new(d.x, 0.0, d.z);
        if flat.length_squared() < 1e-4 { Vec3::X } else { flat.normalize() }
    })
}

/// A tiny random number generator (xorshift), so creatures don't need a crate.
#[derive(Debug, Clone)]
pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    /// 0..1
    pub fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }

    pub fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.unit()
    }

    pub fn pick<'a, T>(&mut self, list: &'a [T]) -> Option<&'a T> {
        (!list.is_empty()).then(|| &list[(self.next() % list.len() as u64) as usize])
    }
}

/// What a shy grazer (a `Skittish` creature, the fen stag) is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mood {
    /// Head down, standing still, eating.
    #[default]
    Graze,
    /// Walking to a new patch near the herd.
    Amble,
    /// Head up, stock still, staring at you.
    Alert,
    /// Bounding away.
    Flee,
}

/// A shy grazer's mind: its mood and how long it has been in it.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Shy {
    pub mood: Mood,
    /// Seconds left in a Graze/Amble spell, or the least time left to run.
    pub timer: f32,
}

/// What a shy grazer knows this moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Senses {
    /// Distance to you (f32::MAX when you can't be hunted: flying, dead).
    pub dist: f32,
    pub crouching: bool,
    pub sprinting: bool,
    /// A herd mate close by is running.
    pub herd_fleeing: bool,
    /// Just hit (or otherwise frightened).
    pub scared: bool,
}

/// It notices you this far off (walking, crouching).
pub const NOTICE: (f32, f32) = (20.0, 9.0);
/// It bolts this close (walking, crouching); sprinting it bolts once it notices you.
pub const BOLT: (f32, f32) = (10.0, 4.0);
/// It runs until you're this far away (and at least `FLEE_MIN` seconds).
pub const SAFE: f32 = 30.0;
pub const FLEE_MIN: f32 = 4.0;

/// One step of a shy grazer's mind. `roll` is 0..1 (random), used to pick spells.
pub fn shy_step(s: Shy, see: Senses, dt: f32, roll: f32) -> Shy {
    let (notice, bolt) = if see.crouching { (NOTICE.1, BOLT.1) } else { (NOTICE.0, BOLT.0) };
    let timer = s.timer - dt;
    let flee = Shy { mood: Mood::Flee, timer: FLEE_MIN + roll * 2.0 };
    if (see.scared || see.herd_fleeing) && s.mood != Mood::Flee {
        return flee;
    }
    match s.mood {
        Mood::Graze | Mood::Amble => {
            if see.dist < bolt {
                flee
            } else if see.dist < notice {
                Shy { mood: Mood::Alert, timer: 0.0 }
            } else if timer <= 0.0 {
                // Alternate: graze a while, then amble to a new patch.
                if s.mood == Mood::Graze {
                    Shy { mood: Mood::Amble, timer: 3.0 + roll * 4.0 }
                } else {
                    Shy { mood: Mood::Graze, timer: 4.0 + roll * 8.0 }
                }
            } else {
                Shy { timer, ..s }
            }
        }
        Mood::Alert => {
            if see.dist < bolt || see.sprinting && see.dist < notice {
                flee
            } else if see.dist > notice + 4.0 {
                // Calmed: back to eating, after a moment.
                Shy { mood: Mood::Graze, timer: 2.0 + roll * 4.0 }
            } else {
                Shy { timer, ..s }
            }
        }
        Mood::Flee => {
            if timer <= 0.0 && see.dist > SAFE {
                // Stop and look back before going back to eating.
                Shy { mood: Mood::Alert, timer: 0.0 }
            } else {
                Shy { timer, ..s }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;


    fn grazing() -> Shy {
        Shy { mood: Mood::Graze, timer: 10.0 }
    }

    fn see(dist: f32) -> Senses {
        Senses { dist, crouching: false, sprinting: false, herd_fleeing: false, scared: false }
    }

    #[test]
    fn grazers_look_up_then_bolt() {
        let s = grazing();
        assert_eq!(shy_step(s, see(60.0), 0.1, 0.5).mood, Mood::Graze);
        let alert = shy_step(s, see(15.0), 0.1, 0.5);
        assert_eq!(alert.mood, Mood::Alert);
        // Standing still at a distance it just watches.
        assert_eq!(shy_step(alert, see(15.0), 5.0, 0.5).mood, Mood::Alert);
        // Coming closer, or sprinting at it, it runs.
        assert_eq!(shy_step(alert, see(8.0), 0.1, 0.5).mood, Mood::Flee);
        assert_eq!(shy_step(alert, Senses { sprinting: true, ..see(15.0) }, 0.1, 0.5).mood, Mood::Flee);
        // Walking away, it calms down.
        assert_eq!(shy_step(alert, see(30.0), 0.1, 0.5).mood, Mood::Graze);
    }

    #[test]
    fn crouching_gets_closer() {
        let crouch = |d| Senses { crouching: true, ..see(d) };
        assert_eq!(shy_step(grazing(), crouch(12.0), 0.1, 0.5).mood, Mood::Graze);
        assert_eq!(shy_step(grazing(), crouch(7.0), 0.1, 0.5).mood, Mood::Alert);
        assert_eq!(shy_step(grazing(), crouch(3.0), 0.1, 0.5).mood, Mood::Flee);
    }

    #[test]
    fn the_herd_runs_together_and_stops_when_safe() {
        let s = shy_step(grazing(), Senses { herd_fleeing: true, ..see(60.0) }, 0.1, 0.5);
        assert_eq!(s.mood, Mood::Flee);
        // Runs at least a few seconds, and until you're far.
        assert_eq!(shy_step(s, see(60.0), 1.0, 0.5).mood, Mood::Flee);
        assert_eq!(shy_step(s, see(20.0), 10.0, 0.5).mood, Mood::Flee);
        assert_eq!(shy_step(s, see(40.0), 10.0, 0.5).mood, Mood::Alert);
    }

    #[test]
    fn spirits_keep_away_from_torches() {
        let p = Vec3::new(10.0, 64.0, 10.0);
        assert!(flee_light(p, [Vec3::new(40.0, 64.0, 40.0)]).is_none());
        let away = flee_light(p, [Vec3::new(8.0, 64.0, 10.0)]).unwrap();
        assert!(away.x > 0.9, "{away}");
        assert!(spirit_hours(23.0) && spirit_hours(3.0) && !spirit_hours(12.0));
    }

    #[test]
    fn rng_spreads() {
        let mut r = Rng(12345);
        let xs: Vec<f32> = (0..1000).map(|_| r.unit()).collect();
        let mean = xs.iter().sum::<f32>() / 1000.0;
        assert!((0.4..0.6).contains(&mean) && xs.iter().all(|x| (0.0..1.0).contains(x)));
    }
}

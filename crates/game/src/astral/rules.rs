//! The astral plane's rules (pure): what the vision lists and how hard a visit gets.

use serde::Deserialize;

/// What kind of place the vision sends you to.
#[derive(Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A run of the dungeon's floors (`game::delve`).
    Dungeon,
    /// A field of floating islands (`worldgen::astral`).
    Islands,
}

/// One place in the vision (`assets/data/astral.ron`).
#[derive(Deserialize, Debug, Clone)]
pub struct Place {
    pub chain: u8,
    pub kind: Kind,
    pub title: String,
    pub text: String,
    #[serde(default)]
    pub prisoner: Option<String>,
    #[serde(default)]
    pub found: Option<String>,
    /// An item Brindlespheimer must be brought before this place opens (`crystal_flag` once given).
    #[serde(default)]
    pub crystal: Option<String>,
    /// How hard its foes are: health and damage scale, on top of the time pressure (1 = the first place).
    #[serde(default = "one")]
    pub strength: f32,
}

fn one() -> f32 {
    1.0
}

#[derive(Deserialize, Debug, Clone)]
pub struct AstralData {
    /// Foes of the plane itself (foes.ron), joining every place's theme foes.
    #[serde(default)]
    pub foes: Vec<String>,
    pub areas: Vec<Place>,
    #[serde(default)]
    pub cult: Cult,
}

/// Cultist groups (`astral.ron` `cult`): unseen but for their glowing eyes, they
/// wait on some plain islands and seal the island in a sphere once you step on.
#[derive(Deserialize, Debug, Clone)]
#[serde(default)]
pub struct Cult {
    /// The foe kind (foes.ron).
    pub foe: String,
    /// Chance a plain island from `min_ring` out holds a group.
    pub chance: f32,
    pub min_ring: i32,
    /// Fewest and most in a group.
    pub group: (u32, u32),
    /// They're set out on their island once you come this near (blocks, flat).
    pub near: f32,
    /// The sphere's radius past the island's edge (blocks).
    pub margin: f32,
}

impl Default for Cult {
    fn default() -> Self {
        Cult { foe: "astral_cultist".into(), chance: 0.12, min_ring: 2, group: (4, 6), near: 70.0, margin: 8.0 }
    }
}

impl Cult {
    /// Does a plain island at this ring with this roll (0..1) hold a group?
    pub fn holds(&self, ring: i32, roll: f32) -> bool {
        ring >= self.min_ring && roll < self.chance
    }

    /// How many in the group, from a second roll (0..1).
    pub fn size(&self, roll: f32) -> u32 {
        let (lo, hi) = (self.group.0.min(self.group.1), self.group.0.max(self.group.1));
        (lo + (roll.clamp(0.0, 0.999) * (hi - lo + 1) as f32) as u32).min(hi)
    }

    /// Sphere radius round an island of this radius.
    pub fn sphere(&self, radius: i32) -> f32 {
        radius as f32 + self.margin
    }
}

/// Keep a point (body middle) inside a sphere, `pad` short of its shell: the
/// point to use instead, if it was outside.
pub fn keep_inside(p: [f32; 3], centre: [f32; 3], radius: f32, pad: f32) -> Option<[f32; 3]> {
    let d = [p[0] - centre[0], p[1] - centre[1], p[2] - centre[2]];
    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    let r = (radius - pad).max(0.0);
    (len > r && len > 0.0).then(|| {
        let k = r / len;
        [centre[0] + d[0] * k, centre[1] + d[1] * k, centre[2] + d[2] * k]
    })
}

impl AstralData {
    /// The strength of story place `chain` (1 when it isn't listed).
    pub fn strength(&self, chain: u8) -> f32 {
        self.areas.iter().find(|a| a.chain == chain).map_or(1.0, |a| a.strength)
    }
}

pub fn load(text: &str) -> Result<AstralData, String> {
    ron::from_str(text).map_err(|e| format!("astral.ron: {e}"))
}

/// A place opens once the story dungeon before it is cleared.
pub fn open(chain: u8, cleared: u8) -> bool {
    chain <= cleared.saturating_add(1)
}

/// The story flag set when a place's crystal has been given to Brindlespheimer.
pub fn crystal_flag(chain: u8) -> String {
    format!("crystal:{chain}")
}

/// Has this place's crystal been given (or does it need none)?
pub fn crystal_given(place: &Place, flags: &std::collections::BTreeSet<String>) -> bool {
    place.crystal.is_none() || flags.contains(&crystal_flag(place.chain))
}

/// The place a crystal you hold goes to: the first in order that asks for one you have and
/// hasn't had it yet. `have` counts an item in your pockets.
pub fn crystal_for<'a>(data: &'a AstralData, flags: &std::collections::BTreeSet<String>, have: impl Fn(&str) -> u32) -> Option<&'a Place> {
    data.areas.iter().find(|p| p.crystal.as_deref().is_some_and(|c| have(c) > 0) && !crystal_given(p, flags))
}

/// How hard the plane pushes after this many seconds there.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pressure {
    /// Seconds between waves.
    pub every: f32,
    /// Foes per wave.
    pub group: u32,
    /// Health and damage scale.
    pub boost: f32,
    /// Chance each one is an elite.
    pub elite: f32,
    /// Most foes up at once.
    pub cap: usize,
}

/// The first wave comes this long after you arrive (seconds).
pub const FIRST_WAVE: f32 = 45.0;

/// The calm start of a visit (seconds): threat levels 1-3 (`THREAT_STEP` each) are only a few
/// of the place's own foes, building up; at threat 4 it is as busy as the first minutes used to be,
/// and the plane's other creatures (bats, spiders, wizards, tensillators, serpents) start coming.
pub const CALM: f32 = 3.0 * THREAT_STEP;

/// Seconds past the calm start (0 until threat 4): the clock the plane's other creatures go by.
pub fn clock(seconds: f32) -> f32 {
    (seconds - CALM).max(0.0)
}

/// Gets harder the longer you stay: waves come faster, bigger, tougher, with more elites.
/// Calm through threat 1-3 (a lone foe now and then, one more allowed each level), then `late`.
pub fn pressure(seconds: f32) -> Pressure {
    let s = seconds.max(0.0);
    if s >= CALM {
        return late(s - CALM);
    }
    let f = s / CALM;
    let after = late(0.0);
    Pressure {
        every: 60.0 + (after.every - 60.0) * f,
        group: 1,
        boost: 0.8 + (after.boost - 0.8) * f,
        elite: 0.0,
        cap: 1 + (s / THREAT_STEP) as usize,
    }
}

/// The pressure `seconds` past the calm start.
pub fn late(seconds: f32) -> Pressure {
    let m = (seconds / 60.0).max(0.0);
    Pressure {
        every: (28.0 - 2.5 * m).max(8.0),
        group: (1 + (m / 2.5) as u32).min(5),
        boost: (1.0 + 0.1 * m).min(3.0),
        elite: (0.025 * m).min(0.35),
        cap: (4 + (m / 2.0) as usize).min(12),
    }
}

/// Threat levels shown on screen, 1..=`THREAT_NAMES.len()`: one more every
/// `THREAT_STEP` seconds, following `pressure` (which it only describes).
pub const THREAT_STEP: f32 = 120.0;
pub const THREAT_NAMES: [&str; 10] = ["Quiet", "Stirring", "Uneasy", "Restless", "Hostile", "Fierce", "Dire", "Savage", "Relentless", "Overwhelming"];

/// The threat level after this many seconds on the plane, and how far it is (0..1) to the next.
pub fn threat(seconds: f32) -> (u8, f32) {
    let steps = (seconds.max(0.0) / THREAT_STEP).min((THREAT_NAMES.len() - 1) as f32);
    let level = steps.floor() as u8 + 1;
    let to_next = if level as usize == THREAT_NAMES.len() { 1.0 } else { steps.fract() };
    (level, to_next)
}

pub fn threat_name(level: u8) -> &'static str {
    THREAT_NAMES[(level.max(1) as usize - 1).min(THREAT_NAMES.len() - 1)]
}

/// A boss island's boss, scaled by the time spent.
pub fn boss_boost(seconds: f32) -> f32 {
    (1.0 + 0.04 * seconds / 60.0).min(1.8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn threat_rises_a_level_every_two_minutes_up_to_ten() {
        assert_eq!(threat(0.0), (1, 0.0));
        assert_eq!(threat(60.0).0, 1);
        assert_eq!(threat(125.0).0, 2);
        assert_eq!(threat(20.0 * 60.0), (10, 1.0));
        assert_eq!(threat(99_999.0).0, 10);
        assert_eq!(threat_name(1), "Quiet");
        assert_eq!(threat_name(10), "Overwhelming");
        let mut last = 0;
        for s in 0..2000 {
            let (l, _) = threat(s as f32);
            assert!(l >= last);
            last = l;
        }
    }

    #[test]
    fn cult_groups_and_their_sphere() {
        let c = Cult::default();
        assert!(!c.holds(1, 0.0) && c.holds(2, 0.05) && !c.holds(5, 0.5));
        for i in 0..100 {
            let n = c.size(i as f32 / 100.0);
            assert!((4..=6).contains(&n));
        }
        assert_eq!(c.size(0.0), 4);
        assert_eq!(c.size(1.0), 6);
        assert_eq!(keep_inside([1.0, 0.0, 0.0], [0.0; 3], 10.0, 1.0), None);
        let p = keep_inside([20.0, 0.0, 0.0], [0.0; 3], 10.0, 1.0).unwrap();
        assert!((p[0] - 9.0).abs() < 1e-5 && p[1] == 0.0);
    }

    #[test]
    fn the_longer_you_stay_the_harder_it_gets() {
        let mut last = pressure(0.0);
        assert_eq!(last.group, 1);
        assert_eq!(last.cap, 1);
        assert!(last.boost < 1.0 && last.elite == 0.0);
        for s in (0..3600).step_by(10) {
            let p = pressure(s as f32);
            assert!(p.every <= last.every && p.group >= last.group && p.boost >= last.boost && p.elite >= last.elite && p.cap >= last.cap, "{s}");
            last = p;
        }
        // Threat 4 is where the first minutes used to be.
        assert_eq!(threat(CALM).0, 4);
        assert_eq!(pressure(CALM), late(0.0));
        assert_eq!(clock(CALM - 1.0), 0.0);
        assert!(pressure(CALM + 10.0 * 60.0).group > 1 && pressure(CALM + 10.0 * 60.0).boost > 1.5);
        // It levels off instead of running away.
        assert_eq!(pressure(1e6), Pressure { every: 8.0, group: 5, boost: 3.0, elite: 0.35, cap: 12 });
        assert!(boss_boost(1e6) <= 1.8);
    }

    #[test]
    fn places_open_in_story_order() {
        assert!(open(1, 0));
        assert!(!open(2, 0));
        assert!(open(2, 1));
        assert!(open(1, 5));
    }

    #[test]
    fn every_place_in_the_vision_is_an_island_field() {
        let d = load(include_str!("../../../../assets/data/astral.ron")).unwrap();
        assert_eq!(d.areas[0].chain, 1);
        assert!(d.areas.iter().all(|a| a.kind == Kind::Islands), "no place sends you to the old floors");
        assert_eq!(d.areas[0].prisoner.as_deref(), Some("messler"));
        assert_eq!(d.areas[0].found.as_deref(), Some("messler_found"));
        let crypt = d.areas.iter().find(|a| a.chain == 2).unwrap();
        assert_eq!(crypt.kind, Kind::Islands);
        assert_eq!(crypt.prisoner.as_deref(), Some("liora"));
        assert_eq!(crypt.found.as_deref(), Some("liora_found"));
    }

    #[test]
    fn crystals_open_the_later_places_in_order() {
        let d = load(include_str!("../../../../assets/data/astral.ron")).unwrap();
        let crystal = |chain: u8| d.areas.iter().find(|a| a.chain == chain).and_then(|a| a.crystal.clone());
        assert_eq!(crystal(1), None);
        assert_eq!(crystal(2), None);
        assert_eq!(crystal(3).as_deref(), Some("vision_crystal"));
        assert_eq!(crystal(4).as_deref(), Some("vision_crystal"));
        assert_eq!(crystal(5).as_deref(), Some("heart_crystal"));
        let mut flags = std::collections::BTreeSet::new();
        let vision = |n: &str| u32::from(n == "vision_crystal");
        // Nothing to give: no place.
        assert!(crystal_for(&d, &flags, |_| 0).is_none());
        // A vision crystal goes to place 3, then 4; never to 5.
        assert_eq!(crystal_for(&d, &flags, vision).map(|p| p.chain), Some(3));
        flags.insert(crystal_flag(3));
        assert!(crystal_given(d.areas.iter().find(|a| a.chain == 3).unwrap(), &flags));
        assert_eq!(crystal_for(&d, &flags, vision).map(|p| p.chain), Some(4));
        flags.insert(crystal_flag(4));
        assert!(crystal_for(&d, &flags, vision).is_none());
        // Only the heart crystal opens the vault.
        assert_eq!(crystal_for(&d, &flags, |n| u32::from(n == "heart_crystal")).map(|p| p.chain), Some(5));
        // Places with no crystal count as given.
        assert!(crystal_given(&d.areas[0], &std::collections::BTreeSet::new()));
    }
}

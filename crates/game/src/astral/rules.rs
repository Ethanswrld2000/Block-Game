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
}

#[derive(Deserialize, Debug, Clone)]
pub struct AstralData {
    pub areas: Vec<Place>,
}

pub fn load(text: &str) -> Result<AstralData, String> {
    ron::from_str(text).map_err(|e| format!("astral.ron: {e}"))
}

/// A place opens once the story dungeon before it is cleared.
pub fn open(chain: u8, cleared: u8) -> bool {
    chain <= cleared.saturating_add(1)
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
pub const FIRST_WAVE: f32 = 20.0;

/// Gets harder the longer you stay: waves come faster, bigger, tougher, with more elites.
pub fn pressure(seconds: f32) -> Pressure {
    let m = (seconds / 60.0).max(0.0);
    Pressure {
        every: (28.0 - 2.5 * m).max(8.0),
        group: (1 + (m / 2.5) as u32).min(5),
        boost: (1.0 + 0.1 * m).min(3.0),
        elite: (0.025 * m).min(0.35),
        cap: (4 + (m / 2.0) as usize).min(12),
    }
}

/// A boss island's boss, scaled by the time spent.
pub fn boss_boost(seconds: f32) -> f32 {
    (1.0 + 0.04 * seconds / 60.0).min(1.8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_longer_you_stay_the_harder_it_gets() {
        let mut last = pressure(0.0);
        assert_eq!(last.group, 1);
        assert_eq!(last.boost, 1.0);
        for m in 1..60 {
            let p = pressure(m as f32 * 60.0);
            assert!(p.every <= last.every && p.group >= last.group && p.boost >= last.boost && p.elite >= last.elite && p.cap >= last.cap);
            last = p;
        }
        assert!(pressure(10.0 * 60.0).group > 1 && pressure(10.0 * 60.0).boost > 1.5);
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
    fn the_vision_lists_the_gate_then_the_crypt_islands() {
        let d = load(include_str!("../../../../assets/data/astral.ron")).unwrap();
        assert_eq!(d.areas[0].chain, 1);
        assert_eq!(d.areas[0].kind, Kind::Dungeon);
        let crypt = d.areas.iter().find(|a| a.chain == 2).unwrap();
        assert_eq!(crypt.kind, Kind::Islands);
        assert_eq!(crypt.prisoner.as_deref(), Some("liora"));
        assert_eq!(crypt.found.as_deref(), Some("liora_found"));
    }
}

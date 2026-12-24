//! Fighting tires you: light cuts, heavy cuts, kicks and blows caught on your
//! blade come out of the Fatigue bar (the same bar sprinting wears down,
//! `survival::vitals`), never below `FLOOR`, like sprinting. Worn down to the
//! floor, a blow on your guard breaks it; cuts and kicks still go (being
//! locked out of swinging felt like a bug). Pure rules on `Health`, tested.

use crate::survival::health::{Health, Layer};

/// Fighting never wears Fatigue below this (sprinting stops here too).
pub const FLOOR: f32 = 55.0;

/// Fatigue each action costs.
pub const LIGHT: f32 = 2.0;
pub const HEAVY: f32 = 4.0;
pub const KICK: f32 = 3.0;
/// A cut caught on your guard (a parry costs nothing).
pub const BLOCK_HIT: f32 = 3.0;

/// Fatigue left above the floor.
fn spare(h: &Health) -> f32 {
    h.get(Layer::Fatigue) - FLOOR
}

/// Badly hurt (a layer under half): fighting costs nothing more, so a
/// cost never lands on a deeper layer.
fn free(h: &Health) -> bool {
    h.mortal().is_some()
}

/// Pay for an action: it always goes, wearing Fatigue down to the floor
/// and no further.
pub fn spend(h: &mut Health, cost: f32) {
    if !free(h) {
        h.hit(Layer::Fatigue, cost.min(spare(h).max(0.0)));
    }
}

/// A cut caught on your guard, costing `cost` (`BLOCK_HIT` on a blade; less
/// on a shield). True if the guard holds; false if you're too worn down to
/// hold it (the guard breaks and the cut lands).
pub fn block(h: &mut Health, cost: f32) -> bool {
    if free(h) {
        return true;
    }
    let holds = spare(h) >= cost;
    h.hit(Layer::Fatigue, cost.min(spare(h).max(0.0)));
    holds
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fighting_wears_fatigue_down_to_the_floor_and_no_further() {
        let mut h = Health::default();
        spend(&mut h, LIGHT);
        assert_eq!(h.get(Layer::Fatigue), 100.0 - LIGHT);
        for _ in 0..40 {
            spend(&mut h, HEAVY);
        }
        assert_eq!(h.get(Layer::Fatigue), FLOOR);
        spend(&mut h, LIGHT);
        assert_eq!(h.get(Layer::Fatigue), FLOOR);
        assert_eq!(h.get(Layer::Damage), 100.0, "never spills into another bar");
    }

    #[test]
    fn a_guard_breaks_when_too_worn_to_hold() {
        let mut h = Health::default();
        assert!(block(&mut h, BLOCK_HIT));
        h.hit(Layer::Fatigue, h.get(Layer::Fatigue) - FLOOR - 1.0);
        assert!(!block(&mut h, BLOCK_HIT));
        assert_eq!(h.get(Layer::Fatigue), FLOOR);
    }

    #[test]
    fn badly_hurt_you_still_fight_and_it_costs_nothing_more() {
        let mut h = Health::default();
        h.hit(Layer::Blood, 60.0);
        assert!(h.mortal().is_some());
        let before = h.get(Layer::Blood);
        spend(&mut h, HEAVY);
        assert!(block(&mut h, BLOCK_HIT));
        assert_eq!(h.get(Layer::Blood), before);
    }
}

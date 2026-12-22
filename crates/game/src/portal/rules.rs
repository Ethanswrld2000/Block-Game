//! Portal timing (pure): how far open a portal is, how far something rising
//! out of one has come, and how far a body being drawn into one has gone.

/// Seconds a portal takes to open, and to close.
pub const OPEN: f32 = 0.45;
pub const CLOSE: f32 = 0.4;
/// Seconds after the portal starts opening that a spawn begins to rise, and
/// how long it takes to come all the way out.
pub const RISE_FROM: f32 = 0.3;
pub const RISE: f32 = 1.3;
/// Seconds after it is out that a foe opens its eyes (and starts to fight).
pub const WAKE: f32 = 0.25;
/// Seconds after the portal starts opening that a body is pulled in, and how
/// long the pull takes.
pub const SUCK_FROM: f32 = 0.35;
pub const SUCK: f32 = 0.9;

/// How long a spawn's portal stays fully open: until the spawn is out.
pub fn spawn_hold() -> f32 {
    (RISE_FROM + RISE + 0.1 - OPEN).max(0.0)
}

/// How long a death's portal stays fully open: until the body is gone.
pub fn swallow_hold() -> f32 {
    (SUCK_FROM + SUCK + 0.05 - OPEN).max(0.0)
}

/// How far open (0..1, a touch over 1 as it snaps open) a portal is `t`
/// seconds after it started opening, holding open for `hold` seconds.
/// `None` once it has closed.
pub fn openness(t: f32, hold: f32) -> Option<f32> {
    if t < 0.0 {
        return Some(0.0);
    }
    if t < OPEN {
        return Some(back_out(t / OPEN));
    }
    let shut = t - OPEN - hold;
    if shut <= 0.0 {
        return Some(1.0);
    }
    if shut >= CLOSE {
        return None;
    }
    let k = 1.0 - shut / CLOSE;
    Some(k * k)
}

/// How far a spawn has risen out of its portal (0 = all below, 1 = out).
pub fn rise(t: f32) -> f32 {
    smooth(((t - RISE_FROM) / RISE).clamp(0.0, 1.0))
}

/// The spawn is out and awake: it may move and fight.
pub fn awake(t: f32) -> bool {
    t >= RISE_FROM + RISE + WAKE
}

/// How far a body has been drawn in (0 = where it lay, 1 = gone): slow,
/// then faster, as if the portal's pull grows.
pub fn suck(t: f32) -> f32 {
    let k = ((t - SUCK_FROM) / SUCK).clamp(0.0, 1.0);
    k * k * k
}

fn smooth(k: f32) -> f32 {
    k * k * (3.0 - 2.0 * k)
}

/// Ease out with a small overshoot (the portal snaps open).
fn back_out(k: f32) -> f32 {
    let c = 1.7;
    let k = k - 1.0;
    1.0 + k * k * ((c + 1.0) * k + c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_portal_opens_holds_and_closes() {
        let hold = 1.0;
        assert_eq!(openness(0.0, hold), Some(0.0));
        assert!(openness(OPEN * 0.8, hold).unwrap() > 0.9);
        assert_eq!(openness(OPEN + 0.5, hold), Some(1.0));
        let closing = openness(OPEN + hold + CLOSE * 0.5, hold).unwrap();
        assert!(closing > 0.0 && closing < 1.0);
        assert_eq!(openness(OPEN + hold + CLOSE + 0.01, hold), None);
    }

    #[test]
    fn spawns_rise_while_the_portal_is_open_and_wake_after() {
        assert_eq!(rise(0.0), 0.0);
        assert_eq!(rise(RISE_FROM), 0.0);
        assert!(rise(RISE_FROM + RISE * 0.5) > 0.4 && rise(RISE_FROM + RISE * 0.5) < 0.6);
        assert_eq!(rise(RISE_FROM + RISE), 1.0);
        assert!(!awake(RISE_FROM + RISE));
        assert!(awake(RISE_FROM + RISE + WAKE));
        // Still fully open the whole time it rises.
        for i in 0..=10 {
            let t = OPEN + (RISE_FROM + RISE - OPEN) * i as f32 / 10.0;
            assert_eq!(openness(t, spawn_hold()), Some(1.0));
        }
    }

    #[test]
    fn bodies_are_gone_before_the_portal_shuts() {
        let gone = SUCK_FROM + SUCK;
        assert_eq!(suck(gone), 1.0);
        assert!(suck(SUCK_FROM + SUCK * 0.5) < 0.5);
        assert_eq!(openness(gone, swallow_hold()), Some(1.0));
    }
}

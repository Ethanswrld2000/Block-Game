//! You stagger: the view is thrown back and reels, the arms fly up, and for a
//! moment you can't cut, kick or guard and walk at half pace. It comes from
//! cutting into a raised guard too often (a better shield takes fewer of your
//! hits: `hits_to_stagger`) or from anything that writes `Staggered` (the
//! gorilla's ground pound). Pure parts (`hits_to_stagger`, `Count`, `amount`,
//! `view`, `arms`) are tested.

use bevy::prelude::*;

use crate::items::Shield;
use crate::sound::PlaySound;

/// Stagger the player. `strength` 0..1: how hard (1 = the full reel, longest).
/// Deals no damage and doesn't move you (set `Player.vel` for a launch).
#[derive(Message, Debug, Clone, Copy)]
pub struct Staggered {
    pub strength: f32,
}

/// Seconds a full stagger lasts; a light one is down to 60% of this.
pub const STAGGER_TIME: f32 = 1.1;
/// Share of the stagger in which you can't fight (the rest is getting your
/// feet back).
pub const LOCK: f32 = 0.75;
/// Walking pace while locked.
pub const STAGGER_SLOW: f32 = 0.5;
/// Blocked hits of yours a sword guard (no shield) takes before you stagger.
pub const SWORD_GUARD_HITS: u32 = 4;
/// Seconds without another blocked hit before a foe's count starts over.
pub const FORGET: f32 = 3.0;
/// How hard cutting into a guard staggers you.
pub const BLOCKED_STRENGTH: f32 = 0.7;

/// How many of your blocked hits a guard takes before you stagger: a sword
/// guard `SWORD_GUARD_HITS`, a shield fewer the better it is (the less of a
/// blow's Fatigue it lets through, items.ron `shield.cost`; a finer quality
/// lowers it): iron 2, wood and hide 3.
pub fn hits_to_stagger(shield: Option<&Shield>) -> u32 {
    match shield {
        None => SWORD_GUARD_HITS,
        Some(s) => ((1.0 + s.cost * 4.0).round() as u32).clamp(1, SWORD_GUARD_HITS),
    }
}

/// A foe's tally of your hits on its guard.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Count {
    hits: u32,
    last: f32,
}

impl Count {
    /// One more of your hits blocked at `now` (seconds); true when it's the
    /// one that staggers you (the tally starts over).
    pub fn blocked(&mut self, now: f32, need: u32) -> bool {
        if now - self.last > FORGET {
            self.hits = 0;
        }
        self.hits += 1;
        self.last = now;
        if self.hits >= need.max(1) {
            self.hits = 0;
            return true;
        }
        false
    }

    /// A blow got through: the tally starts over.
    pub fn reset(&mut self) {
        self.hits = 0;
    }
}

/// Your stagger.
#[derive(Resource, Debug, Clone, Copy, Default)]
pub struct Stagger {
    /// How far through (0..1), while staggering.
    pub r: Option<f32>,
    pub strength: f32,
    /// Which way it reels (+1 / -1), turning each time.
    pub side: f32,
}

impl Stagger {
    /// Can't cut, kick or guard.
    pub fn locked(&self) -> bool {
        self.r.is_some_and(|r| r < LOCK)
    }

    /// How strongly the pose shows now, 0..1.
    pub fn amount(&self) -> f32 {
        self.r.map_or(0.0, amount) * self.strength
    }

    fn seconds(&self) -> f32 {
        STAGGER_TIME * (0.6 + 0.4 * self.strength)
    }
}

/// The pose's envelope over the stagger (0..1): snaps in, holds, eases out.
pub fn amount(r: f32) -> f32 {
    const IN: f32 = 0.1;
    let r = r.clamp(0.0, 1.0);
    if r < IN {
        let x = r / IN;
        x * (2.0 - x)
    } else {
        let x = (r - IN) / (1.0 - IN);
        let s = x * x * (3.0 - 2.0 * x);
        1.0 - s
    }
}

/// The view's offsets (pitch, yaw, roll in radians, eye drop in blocks):
/// thrown back and up, reeling side to side as you stumble, knees buckling.
pub fn view(s: &Stagger) -> (f32, f32, f32, f32) {
    let Some(r) = s.r else { return (0.0, 0.0, 0.0, 0.0) };
    let a = amount(r) * s.strength;
    let wobble = (r * std::f32::consts::TAU * 1.6).cos();
    let pitch = 0.2 * a * (0.6 + 0.4 * wobble);
    let roll = s.side * 0.13 * a * wobble;
    let yaw = s.side * 0.06 * a * (r * std::f32::consts::TAU * 1.1).sin();
    let drop = -0.14 * a * (1.0 - (r * 2.0 - 0.6).abs()).max(0.0);
    (pitch, yaw, roll, drop)
}

/// A first-person arm's offset (camera space; `side` +1 right, -1 left): flung
/// up and out by the jolt, tipped back.
pub fn arms(s: &Stagger, side: f32) -> (Vec3, Quat) {
    let a = s.amount();
    if a <= 0.0 {
        return (Vec3::ZERO, Quat::IDENTITY);
    }
    let r = s.r.unwrap_or(0.0);
    let flail = (r * std::f32::consts::TAU * 2.0 + side).sin() * 0.03;
    let pos = Vec3::new(side * (0.14 + flail), 0.12 + flail, 0.1) * a;
    let rot = Quat::from_rotation_x(0.9 * a) * Quat::from_rotation_z(side * -0.5 * a) * Quat::from_rotation_y(side * 0.3 * a);
    (pos, rot)
}

pub struct StaggerPlugin;

impl Plugin for StaggerPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<Staggered>().init_resource::<Stagger>().add_systems(crate::menu::GameUpdate, stagger.before(crate::player::PlayerSet));
    }
}

/// Starts a stagger (a stronger one cuts in; a weaker one under way is left)
/// and runs it.
fn stagger(
    time: Res<Time>,
    mut asked: MessageReader<Staggered>,
    mut st: ResMut<Stagger>,
    mut anim: ResMut<crate::interact::HandAnim>,
    mut kick: ResMut<super::feel::Kick>,
    mut sound: MessageWriter<PlaySound>,
) {
    for s in asked.read() {
        let strength = s.strength.clamp(0.0, 1.0);
        if strength <= 0.0 || st.r.is_some_and(|r| r < LOCK && st.strength >= strength) {
            continue;
        }
        st.side = if st.side > 0.0 { -1.0 } else { 1.0 };
        st.r = Some(0.0);
        st.strength = strength;
        anim.knocked();
        kick.shake(strength);
        sound.write(PlaySound::new("clash").speed(0.6).gain(1.0));
        sound.write(PlaySound::new("hit").speed(0.7).gain(0.8));
    }
    if let Some(r) = st.r {
        let r = r + time.delta_secs() / st.seconds();
        st.r = (r < 1.0).then_some(r);
        if st.locked() {
            anim.knocked();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shield(cost: f32) -> Shield {
        Shield { cost, arc: 75.0, bash: 4.0 }
    }

    #[test]
    fn better_shields_take_fewer_hits() {
        let (iron, wood, hide) = (hits_to_stagger(Some(&shield(0.35))), hits_to_stagger(Some(&shield(0.6))), hits_to_stagger(Some(&shield(0.5))));
        assert_eq!(iron, 2);
        assert_eq!(wood, 3);
        assert_eq!(hide, 3);
        assert_eq!(hits_to_stagger(None), SWORD_GUARD_HITS);
        assert!(iron < wood && wood < hits_to_stagger(None));
        // A masterwork shield never takes fewer than one.
        assert_eq!(hits_to_stagger(Some(&shield(0.01))), 1);
    }

    #[test]
    fn the_tally_staggers_on_the_last_hit_and_forgets() {
        let mut c = Count::default();
        assert!(!c.blocked(0.0, 3));
        assert!(!c.blocked(0.5, 3));
        assert!(c.blocked(1.0, 3));
        // Starts over after a stagger.
        assert!(!c.blocked(1.5, 3));
        // Too long a pause and it forgets.
        assert!(!c.blocked(1.5 + FORGET + 0.1, 3));
        assert!(!c.blocked(5.0, 3));
        c.reset();
        assert!(!c.blocked(5.2, 2));
        assert!(c.blocked(5.4, 2));
    }

    #[test]
    fn the_pose_snaps_in_and_eases_out() {
        assert_eq!(amount(0.0), 0.0);
        assert!((amount(0.1) - 1.0).abs() < 1e-5);
        assert!(amount(0.5) > 0.3 && amount(0.5) < 1.0);
        assert!(amount(1.0).abs() < 1e-5);
        let s = Stagger { r: Some(0.1), strength: 1.0, side: 1.0 };
        let (pitch, _, roll, drop) = view(&s);
        assert!(pitch > 0.1 && roll > 0.0 && drop < 0.0);
        let mirrored = view(&Stagger { side: -1.0, ..s });
        assert!(mirrored.2 < 0.0);
        assert_eq!(view(&Stagger::default()), (0.0, 0.0, 0.0, 0.0));
        let (up, _) = arms(&s, 1.0);
        assert!(up.y > 0.0 && up.x > 0.0);
        assert!(arms(&s, -1.0).0.x < 0.0);
    }

    #[test]
    fn locked_only_for_the_first_part() {
        let mut s = Stagger { r: Some(0.2), strength: 1.0, side: 1.0 };
        assert!(s.locked());
        s.r = Some(LOCK + 0.01);
        assert!(!s.locked());
        s.r = None;
        assert!(!s.locked());
    }
}

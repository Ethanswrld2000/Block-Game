//! Daily life at camp for NPCs that live by their urn (`homes`, flag `RECRUITED`).
//! By day each picks a chore every so often: tending one of the stations near its
//! urn (stands at it, thinking), sitting by a campfire, or strolling about. At night
//! it walks to its own bedroll and lies down to sleep (`Npc.asleep`; `body` lays the
//! body on its back with the eyes shut). Bedtime is staggered a little per kind.
//! Now and then one standing near you says something (bark `camp_chat`), and says
//! good night (bark `goodnight`) when it turns in while you're close.
//!
//! The guide (Bram) isn't a resident while the guide runs, so day chores and chat
//! leave him be; but once the ancestral urn is down he has his own bedroll by it and
//! goes to bed at night while you're at camp (`guide_beds_down`).

use std::collections::HashMap;

use bevy::prelude::*;

use super::dialogue::Anim;
use super::homes::{bedroll_spot, flat, urns_down, LEASH};
use super::{ground_near, Npc, NpcBook, NpcDice, Order, RECRUITED};
use crate::blocks::Blocks;
use crate::clock::WorldClock;
use crate::lines::Bark;
use crate::player::Player;
use crate::station::{Station, StationKind, UrnBook};
use crate::torches::{Fire, Torches};
use crate::world::World;

/// Bed at half past nine, up at six (game hours).
pub const BED_AT: f32 = 21.5;
pub const WAKE_AT: f32 = 6.0;
/// Each kind turns in this much later than the one before (hours, in a cycle of four).
const STAGGER: f32 = 0.25;
/// Seconds a day chore lasts.
const CHORE: (f32, f32) = (20.0, 45.0);
/// Share of chores that are just a stroll.
const STROLL: f32 = 0.3;
/// Where to stand from a station or fire (blocks).
const AT_STATION: f32 = 1.6;
const AT_FIRE: f32 = 1.8;
/// Remarks: within this many blocks of you, at most one every `CHAT_GAP` seconds
/// (from anyone), and only `CHAT_CHANCE` of the times one could.
pub const CHAT_NEAR: f32 = 6.0;
pub const CHAT_GAP: f32 = 90.0;
const CHAT_CHANCE: f32 = 0.2;
/// Says good night when turning in this close to you.
const GOODNIGHT_NEAR: f32 = 14.0;
/// There (blocks): close enough to start the chore.
pub const THERE: f32 = 0.15;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Task {
    Sleep,
    /// Working at a station (stands there, thinking).
    Tend,
    /// Sitting by a campfire.
    Warm,
}

impl Task {
    /// The held body animation once there.
    pub fn anim(self) -> Option<Anim> {
        match self {
            Task::Sleep => None,
            Task::Tend => Some(Anim::Think),
            Task::Warm => Some(Anim::Sit),
        }
    }
}

/// Where to stand (feet), which way to face, and what to do there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Chore {
    pub at: Vec3,
    pub yaw: f32,
    pub task: Task,
}

/// The guide turns in by the urn only while you're within this many blocks of it.
pub const GUIDE_CAMP: f32 = 24.0;

/// Whether the guide, following you on day one, goes to his bedroll: bedtime, and
/// you're at camp (pure).
pub fn guide_beds_down(you_from_urn: f32, bedtime: bool) -> bool {
    bedtime && you_from_urn <= GUIDE_CAMP
}

/// Whether a kind (index in npcs.ron) is in bed at this hour (pure).
pub fn asleep_at(hour: f32, kind: usize) -> bool {
    let h = (hour - (kind % 4) as f32 * STAGGER).rem_euclid(24.0);
    !(WAKE_AT..BED_AT).contains(&h)
}

/// Where a sleeper's feet go on its bedroll by the urn, and its facing: lying on
/// its back with the head on the pillow (`bedrolls` draws the roll; the pillow is
/// 0.72 from the middle). Bodies on four legs curl up on the middle (pure).
pub fn bed_spot(roll: Vec3, ang: f32, scale: f32, lies_flat: bool) -> (Vec3, f32) {
    let yaw = std::f32::consts::PI - ang;
    if !lies_flat {
        return (roll, yaw);
    }
    // The roll's own +z (the foot end), as `bedrolls` turns it.
    let foot = Quat::from_rotation_y(-ang) * Vec3::Z;
    (roll + foot * (super::HEIGHT * scale - 0.82), yaw)
}

/// Standing `away` blocks from `thing` on the side towards `urn`, facing it (pure).
pub fn spot_by(thing: Vec3, urn: Vec3, away: f32, turn: f32) -> (Vec3, f32) {
    let mut d = Vec3::new(urn.x - thing.x, 0.0, urn.z - thing.z);
    if d.length_squared() < 0.01 {
        d = Vec3::Z;
    }
    let d = Quat::from_rotation_y(turn) * d.normalize();
    let at = thing + d * away;
    (at, super::yaw_of(thing - at))
}

/// A day chore from the spots on offer, for two numbers 0..1; `None` = stroll (pure).
pub fn pick(spots: &[Chore], a: f32, b: f32) -> Option<Chore> {
    if spots.is_empty() || a < STROLL {
        return None;
    }
    spots.get(((b * spots.len() as f32) as usize).min(spots.len() - 1)).copied()
}

/// Whether one may make a remark now (pure).
pub fn may_chat(dist: f32, since: f32, roll: f32) -> bool {
    dist <= CHAT_NEAR && since >= CHAT_GAP && roll < CHAT_CHANCE
}

/// Picks chores and bedtimes for residents, and starts their poses once there.
#[allow(clippy::too_many_arguments)]
pub(super) fn plan(
    time: Res<Time>,
    mut wait: Local<f32>,
    clock: Res<WorldClock>,
    book: Res<NpcBook>,
    urn_book: Option<Res<UrnBook>>,
    stations: Query<&Station>,
    torches: Res<Torches>,
    (world, blocks, player): (Res<World>, Res<Blocks>, Res<Player>),
    mut q: Query<(Entity, &Transform, &mut Npc)>,
    mut until: Local<HashMap<Entity, f32>>,
    mut acts: Local<u32>,
    mut dice: ResMut<NpcDice>,
    mut bark: MessageWriter<Bark>,
    story: Res<crate::cutscene::Story>,
) {
    let dt = time.delta_secs();
    for t in until.values_mut() {
        *t -= dt;
    }
    *wait -= dt;
    if *wait > 0.0 {
        return;
    }
    *wait = 0.5;
    until.retain(|e, _| q.contains(*e));
    let down = urns_down(&urn_book, &stations);
    let hour = clock.hour();
    for (e, tf, mut npc) in &mut q {
        let Some(kind) = book.kinds.get(npc.kind) else { continue };
        let urn = kind.urn.as_ref().and_then(|n| down.get(n)).copied();
        // The guide walks with you on day one, but sleeps on his own bedroll by the
        // ancestral urn at night while you're at camp.
        let guide_sleeps = npc.order == Order::Follow
            && super::homes::guiding(&kind.dialogue, &story.flags)
            && urn.is_some_and(|u| guide_beds_down(flat(player.pos, u), asleep_at(hour, npc.kind)));
        let home = match (npc.flags.contains(RECRUITED), npc.order) {
            (true, Order::Wander { home }) => Some(home),
            _ if guide_sleeps => urn,
            _ => None,
        };
        let (Some(_), Some(u)) = (home, urn) else {
            npc.chore = None;
            continue;
        };
        if npc.talking || npc.cue.is_some() {
            continue;
        }
        let pos = tf.translation;
        if asleep_at(hour, npc.kind) {
            if npc.chore.is_none_or(|c| c.task != Task::Sleep) {
                let (spot, ang) = bedroll_spot(u, npc.kind);
                let Some(roll) = ground_near(&world, &blocks, Vec3::new(spot.x, u.y, spot.z)) else { continue };
                let lies_flat = !matches!(kind.looks.body, super::data::Species::Small(_));
                let (at, yaw) = bed_spot(roll, ang, kind.looks.scale, lies_flat);
                npc.chore = Some(Chore { at, yaw, task: Task::Sleep });
                if flat(pos, player.pos) < GOODNIGHT_NEAR {
                    bark.write(Bark { speaker: kind.dialogue.clone(), trigger: "goodnight".into(), at: Some(pos) });
                }
            }
        } else {
            if npc.chore.is_some_and(|c| c.task == Task::Sleep) {
                npc.chore = None;
                until.remove(&e);
            }
            if until.get(&e).is_none_or(|t| *t <= 0.0) {
                let mut spots = Vec::new();
                for s in &stations {
                    if matches!(s.kind, StationKind::Golem) || flat(s.pos, u) > LEASH - 2.0 {
                        continue;
                    }
                    let (at, yaw) = spot_by(s.pos, u, AT_STATION, dice.0.range(-0.6, 0.6));
                    if let Some(g) = ground_near(&world, &blocks, at) {
                        spots.push(Chore { at: g, yaw, task: Task::Tend });
                    }
                }
                for (p, fire) in torches.fires() {
                    let c = Vec3::new(p.x as f32 + 0.5, p.y as f32, p.z as f32 + 0.5);
                    if fire != Fire::Campfire || flat(c, u) > LEASH - 2.0 {
                        continue;
                    }
                    // Round the fire, each kind at its own place.
                    let (at, yaw) = spot_by(c, u, AT_FIRE, npc.kind as f32 * 1.3);
                    if let Some(g) = ground_near(&world, &blocks, at) {
                        spots.push(Chore { at: g, yaw, task: Task::Warm });
                    }
                }
                npc.chore = pick(&spots, dice.0.range(0.0, 1.0), dice.0.range(0.0, 1.0));
                until.insert(e, dice.0.range(CHORE.0, CHORE.1));
            }
        }
        // Once there, hold the chore's pose; on the way, stand up.
        let there = npc.chore.is_some_and(|c| flat(pos, c.at) <= THERE * 2.0);
        let want = if there { npc.chore.and_then(|c| c.task.anim()) } else { None };
        let shown = npc.act.map(|a| a.0);
        match want {
            Some(a) if shown != Some(a) => {
                *acts += 1;
                npc.act = Some((a, *acts));
            }
            None if shown.is_some_and(|a| a.held()) => {
                *acts += 1;
                npc.act = Some((Anim::Stand, *acts));
            }
            _ => {}
        }
    }
}

/// Now and then a resident standing near you says something.
#[allow(clippy::too_many_arguments)]
pub(super) fn chat(
    time: Res<Time>,
    mut wait: Local<f32>,
    mut since: Local<f32>,
    playing: Res<crate::cutscene::Playing>,
    talk: Res<super::talk::Talk>,
    book: Res<NpcBook>,
    player: Res<Player>,
    q: Query<(&Transform, &Npc)>,
    mut dice: ResMut<NpcDice>,
    mut bark: MessageWriter<Bark>,
) {
    let dt = time.delta_secs();
    *since += dt;
    *wait -= dt;
    if *wait > 0.0 {
        return;
    }
    *wait = 2.0;
    if playing.active() || talk.active() {
        return;
    }
    let near = q
        .iter()
        .filter(|(_, n)| n.flags.contains(RECRUITED) && !n.asleep && !n.talking && n.cue.is_none())
        .map(|(tf, n)| (flat(tf.translation, player.pos), tf.translation, n.kind))
        .min_by(|a, b| a.0.total_cmp(&b.0));
    let Some((dist, at, k)) = near else { return };
    let Some(kind) = book.kinds.get(k) else { return };
    if may_chat(dist, *since, dice.0.range(0.0, 1.0)) {
        bark.write(Bark { speaker: kind.dialogue.clone(), trigger: "camp_chat".into(), at: Some(at) });
        *since = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn they_sleep_at_night_and_turn_in_a_little_apart() {
        assert!(asleep_at(23.0, 0) && asleep_at(2.0, 3) && asleep_at(5.9, 0));
        assert!(!asleep_at(12.0, 0) && !asleep_at(6.5, 1) && !asleep_at(21.0, 2));
        assert!(asleep_at(21.6, 0) && !asleep_at(21.6, 3), "kinds turn in a quarter hour apart");
    }

    #[test]
    fn a_sleeper_lies_with_its_head_on_the_pillow() {
        let roll = Vec3::new(4.0, 60.0, -2.0);
        for ang in [0.0, 1.2, 3.0, 5.5] {
            let (feet, yaw) = bed_spot(roll, ang, 1.0, true);
            // `body` lays the body back so the head points along its local +z.
            let head = feet + Quat::from_rotation_y(yaw) * Quat::from_rotation_x(std::f32::consts::FRAC_PI_2) * Vec3::Y * super::super::HEIGHT;
            let pillow = roll + Quat::from_rotation_y(-ang) * Vec3::new(0.0, 0.0, -0.72);
            assert!(flat(head, pillow) < 0.15, "head at {head}, pillow at {pillow}");
        }
        assert_eq!(bed_spot(roll, 1.0, 0.5, false).0, roll, "four legs curl up on the middle");
    }

    #[test]
    fn chores_stand_by_the_thing_facing_it() {
        let urn = Vec3::new(0.0, 60.0, 0.0);
        let bench = Vec3::new(6.0, 60.0, 0.0);
        let (at, yaw) = spot_by(bench, urn, AT_STATION, 0.0);
        assert!((flat(at, bench) - AT_STATION).abs() < 1e-4 && flat(at, urn) < flat(bench, urn));
        let fwd = Quat::from_rotation_y(yaw) * Vec3::NEG_Z;
        assert!(fwd.dot((bench - at).normalize()) > 0.99, "faces it");
    }

    #[test]
    fn the_guide_goes_to_bed_only_at_night_and_at_camp() {
        assert!(guide_beds_down(5.0, true));
        assert!(!guide_beds_down(5.0, false), "not by day");
        assert!(!guide_beds_down(GUIDE_CAMP + 1.0, true), "away from camp he keeps with you");
    }

    #[test]
    fn some_chores_are_strolls() {
        let c = Chore { at: Vec3::ZERO, yaw: 0.0, task: Task::Tend };
        assert_eq!(pick(&[], 0.9, 0.5), None);
        assert_eq!(pick(&[c], 0.1, 0.5), None, "a stroll");
        assert_eq!(pick(&[c, c], 0.9, 0.999), Some(c));
    }

    #[test]
    fn remarks_are_close_and_rare() {
        assert!(may_chat(3.0, CHAT_GAP, 0.0));
        assert!(!may_chat(CHAT_NEAR + 1.0, CHAT_GAP, 0.0), "too far");
        assert!(!may_chat(3.0, 10.0, 0.0), "said something not long ago");
        assert!(!may_chat(3.0, CHAT_GAP, 0.9));
    }

    #[test]
    fn everyone_with_an_urn_has_camp_lines() {
        let kinds = super::super::data::load(include_str!("../../../../assets/data/npcs.ron")).expect("npcs.ron");
        let lines = crate::lines::load();
        for k in kinds.iter().filter(|k| k.urn.is_some()) {
            for trigger in ["camp_chat", "goodnight"] {
                assert!(lines.barks(&k.dialogue, trigger).len() >= if trigger == "camp_chat" { 2 } else { 1 }, "{} needs `{trigger}` lines", k.name);
            }
        }
    }
}

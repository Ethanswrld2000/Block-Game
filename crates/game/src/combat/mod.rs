//! Sword fighting and the foes you fight.
//!
//! - `data`: foe kinds from `assets/data/foes.ron`.
//! - `ai`: pure foe minds (tactics, giving up, taking blows).
//! - `path`: pure A* over the block grid, for chasing you round walls.
//!
//! - `stamina`: fighting wears the Fatigue bar down.
//! - `kick`: Q boots a foe back (into a wall: a slam).
//!
//! This file: your guard (hold right click with a sword), foes
//! on the NPC rig holding swords, their walking and pathing, cuts landing
//! both ways (blocked, parried or hurting), ghosts (see-through, shimmering,
//! trailing wisps), death and drops, and the dev keys: Ctrl+Shift+J (Cmd on
//! a Mac) spawns a Hollow Warden, Ctrl+Shift+H a Fen Shade.

pub mod ai;
pub mod ailment;
pub mod boss;
pub mod data;
pub mod feel;
pub mod guns;
pub mod kick;
pub mod path;
pub mod pounce;
pub mod shield;
pub mod stamina;
pub mod stagger;
mod saved;

use bevy::prelude::*;
use voxel::BlockPos;

use crate::blocks::Blocks;
use crate::camera::{FlyCamera, Menus};
use crate::creatures::brain::Rng;
use crate::hands::Held;
use crate::interact::{Aimed, Hand, HandAnim, InteractSet, Strike, Swung, Wielded};
use crate::inventory::grid::Stack;
use crate::inventory::Inventory;
use crate::items::Items;
use crate::npc::body::{self, Drive, Parts, Rig};
use crate::npc::dialogue::Mood;
use crate::npc::{yaw_of, EYES, HEIGHT};
use crate::player::{Damage, MoveMode, Player};
use crate::sound::PlaySound;
use crate::station::particles::{Burst, BurstKind};
use crate::swing::{Limbs, Swing};
use crate::world::World;
use ai::{Brain, Senses, Tactic, Took, Traits};
use data::{Elite, FoeKind, Role};

pub struct CombatPlugin;

impl Plugin for CombatPlugin {
    fn build(&self, app: &mut App) {
        let kinds = data::load(include_str!("../../../../assets/data/foes.ron")).unwrap_or_else(|e| panic!("foes.ron: {e}"));
        app.insert_resource(FoeBook { kinds })
            .insert_resource(FoeDice(Rng(0xF0E5_5EED_1234)))
            .init_resource::<Guard>()
            .add_message::<SpawnFoe>()
            .add_message::<Shoot>()
            .add_systems(crate::menu::GameUpdate, (lose_fallen, crate::lost::cull::<crate::portal::Ragdoll>))
            .add_message::<FoeSlain>()
            .add_message::<FoeLost>()
            .add_plugins((feel::FeelPlugin, kick::KickPlugin, stagger::StaggerPlugin))
            .add_systems(crate::menu::GameStartup, boss::spawn_bar)
            .add_systems(crate::menu::GameUpdate, boss::bar.after(FallSet))
            .add_systems(crate::menu::GamePostStartup, saved::load)
            .add_systems(crate::menu::GameUpdate, saved::save_now_and_then)
            .add_systems(Last, saved::save_on_exit.run_if(crate::menu::in_game))
            .add_systems(
                crate::menu::GameUpdate,
                (guard_input, aim_foes).chain().after(crate::creatures::aim).after(crate::player::PlayerSet).before(InteractSet),
            )
            .add_systems(
                crate::menu::GameUpdate,
                (spawn_key, spawn, take_swings, guns::fire, take_strikes, kick::kick, shield::bash, think, boss::attacks, mend, ail, shoot, fly_bolts, walk, animate, hold_shields, haunt, fall)
                    .chain()
                    .in_set(FallSet)
                    .after(InteractSet)
                    .after(crate::npc::NpcSet),
            );
    }
}

/// The foe systems, through `fall` (hit feel runs after them).
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct FallSet;

fn fall_set() -> FallSet {
    FallSet
}

/// How far a sword cut reaches from your eyes.
pub const SWORD_REACH: f32 = 3.0;
/// Half the width of a sword's sweep, degrees.
const SWEEP: f32 = 55.0;
/// Half the width of a foe's body.
const HALF: f32 = 0.3;
const GRAVITY: f32 = 25.0;
const HOP: f32 = 7.6;
/// How big the sword in a foe's fist is (as `avatar`'s).
const HELD_SCALE: f32 = 1.6;
/// Seconds between path searches while chasing.
const REPATH: f32 = 0.4;
/// Searches stay within this many blocks of the foe.
const PATH_RADIUS: i32 = 28;

#[derive(Resource)]
pub struct FoeBook {
    pub kinds: Vec<FoeKind>,
}

#[derive(Resource)]
struct FoeDice(Rng);

/// Your guard: a weapon raised to block (hold right click with it in hand),
/// or a shield in the left hand raised (`shield`).
#[derive(Resource, Default, Debug)]
pub struct Guard {
    pub up: bool,
    /// Seconds it has been up (a cut caught in the first moments is parried).
    pub held: f32,
    /// 0..1, eased: how far the arm has come up (for the poses).
    pub blend: f32,
    /// The shield it's raised with (else the weapon in the right hand).
    pub shield: Option<crate::items::ItemId>,
    /// The weapon in the right hand, if it has moves.
    pub blade: Option<crate::items::ItemId>,
    /// Seconds since your last parry (a rapier's riposte).
    pub since_parry: f32,
    /// A shield bash under way, 0..1.
    pub bash: Option<f32>,
}

impl Guard {
    /// What takes a blow: the shield if one is raised, else the blade.
    pub fn with(&self) -> Option<crate::items::ItemId> {
        self.shield.or(self.blade)
    }

    /// Half the arc it covers, degrees.
    pub fn arc(&self, items: &Items) -> f32 {
        self.shield.and_then(|i| items.get(i).shield).map_or(ai::GUARD_ARC, |s| s.arc)
    }

    /// Fatigue a blow caught on it costs.
    pub fn cost(&self, items: &Items) -> f32 {
        match self.with().map(|i| items.get(i)) {
            Some(it) => stamina::BLOCK_HIT * it.stamina * it.shield.map_or(1.0, |s| s.cost),
            None => stamina::BLOCK_HIT,
        }
    }
}

/// Seconds after a parry that a rapier's riposte still counts.
pub const RIPOSTE_WINDOW: f32 = 1.5;
/// How far a kill's spark jumps.
const SPARK_REACH: f32 = 6.0;


/// Put a foe of a kind in the world, feet at `at`.
#[derive(Message, Debug, Clone, Copy)]
pub struct SpawnFoe {
    pub kind: usize,
    pub at: Vec3,
    /// Scales its health and damage (deeper dungeon floors are tougher). 1 = as in foes.ron.
    pub boost: f32,
    /// Tagged on the foe entity, so whoever spawned it can tell it apart (0 = none).
    pub tag: u32,
    /// Where it keeps to, if not `at` (a foe back from a save).
    pub home: Option<Vec3>,
    /// Its health, if not full (a foe back from a save).
    pub health: Option<f32>,
    /// An elite: stronger, bigger, glowing gold, with one `Elite` trait.
    pub elite: bool,
    /// Comes in through a blue flame portal (`portal`); not for foes back from a save.
    pub portal: bool,
    /// Knows where you are from the start and comes for you (`Brain::hunt`), seen or not.
    pub hunt: bool,
}

impl SpawnFoe {
    pub fn new(kind: usize, at: Vec3) -> Self {
        Self { kind, at, boost: 1.0, tag: 0, home: None, health: None, elite: false, portal: true, hunt: false }
    }
}

/// A foe held still and out of the fight until whoever spawned it takes this
/// off (the astral cultists wait unseen for you to step onto their island).
#[derive(Component)]
pub struct Lurking;

/// Seconds between a mender's mending, how far it reaches and how much it gives.
pub const MEND_EVERY: f32 = 4.0;
pub const MEND_REACH: f32 = 8.0;
pub const MEND: f32 = 10.0;
/// A heavy (unblockable) cut of anything but a brute lands this much harder.
const HEAVY_HIT: f32 = 1.3;

/// A foe fell out of the world and was taken away (no drops, no kill).
#[derive(Message, Debug, Clone, Copy)]
pub struct FoeLost {
    pub tag: u32,
}

/// A foe fell (just before it is despawned).
#[derive(Message, Debug, Clone, Copy)]
pub struct FoeSlain {
    pub tag: u32,
    /// Where it fell (its middle).
    pub at: Vec3,
}

/// A box (in the entity's own frame, before its scale) that gunshots and
/// blows can hit: a shot that meets it first sends a `Strike` to the entity.
/// Used by the ghost ships.
#[derive(Component, Debug, Clone, Copy)]
pub struct ShotBox {
    pub min: Vec3,
    pub max: Vec3,
}

impl ShotBox {
    /// How far along a ray (`dir` as given) it meets the box, if it does.
    pub fn ray(&self, tf: &Transform, origin: Vec3, dir: Vec3) -> Option<f32> {
        let inv = tf.compute_affine().inverse();
        crate::interact::ray_box(inv.transform_point3(origin), inv.transform_vector3(dir), self.min, self.max)
    }

    /// The point of the box nearest `p`, in the world.
    pub fn nearest(&self, tf: &Transform, p: Vec3) -> Vec3 {
        let inv = tf.compute_affine().inverse();
        tf.transform_point(inv.transform_point3(p).clamp(self.min, self.max))
    }
}

/// A ranged foe (or the bone serpent) looses a bolt.
#[derive(Message, Debug, Clone, Copy)]
pub(crate) struct Shoot {
    pub from: Vec3,
    pub vel: Vec3,
    pub damage: f32,
    pub cause: crate::creatures::data::Cause,
    pub color: (f32, f32, f32),
}

/// A bolt in flight: hits you (or your raised blade) or the first wall.
#[derive(Component)]
pub struct Bolt {
    vel: Vec3,
    damage: f32,
    cause: crate::creatures::data::Cause,
    life: f32,
}

#[derive(Component, Debug)]
#[require(crate::velocity::Velocity)]
pub struct Foe {
    pub kind: usize,
    pub health: f32,
    pub brain: Brain,
    pub vel: Vec3,
    /// Where the body faces.
    pub yaw: f32,
    pub on_ground: bool,
    /// Where it started; it won't chase far from here.
    pub home: Vec3,
    want: Vec3,
    way: Vec<IVec3>,
    way_to: Option<IVec3>,
    repath: f32,
    bumped: bool,
    /// Eased 0..1: how far its blade is raised.
    guard: f32,
    /// Health and damage scale (`SpawnFoe::boost`).
    pub boost: f32,
    /// `SpawnFoe::tag`.
    pub tag: u32,
    /// 1 when hit, eases to 0: the body rocks back.
    pub flinch: f32,
    /// A blow got through and hurt it: its body flashes red, 1 fading to 0
    /// over `HURT_FLASH` seconds (not on a blocked blow).
    pub hurt: f32,
    /// Seconds since a kick sent it flying that a wall still slams it.
    pub kicked: f32,
    /// It hit a wall while kicked (`kick` deals the slam).
    pub slam: bool,
    /// Bleeding, burning, frost from your weapon's traits.
    pub ail: ailment::Ailments,
    /// An elite's trait.
    pub elite: Option<Elite>,
    /// Full health (for menders).
    pub max_health: f32,
    /// Seconds to a mender's next mending.
    pub mend: f32,
    /// In the air on a leap across a gap (`pounce`): the arc's sideways velocity.
    leap: Option<Vec3>,
    /// Seconds until it may leap again.
    leap_wait: f32,
    /// Your hits on its guard so far (`stagger`: enough and you stagger).
    pub blocks: stagger::Count,
}

impl Foe {
    /// Its traits, with an elite's haste.
    pub fn traits(&self, k: &FoeKind) -> Traits {
        Traits { haste: self.elite.map_or(1.0, |e| e.haste()), ..traits(k) }
    }

    /// How hard its blows land.
    pub fn damage(&self, k: &FoeKind) -> f32 {
        k.damage * self.boost * self.elite.map_or(1.0, |e| e.damage())
    }
}

/// A spirit's look: its own materials (made see-through and blue once its
/// body is built) and the clock that makes them shimmer.
#[derive(Component, Default)]
pub struct Ghost {
    /// Its own glow colour (foes.ron `glow`): it keeps its colours, less
    /// see-through, and glows this instead of the usual blue.
    glow: Option<(f32, f32, f32)>,
    mats: Vec<Handle<StandardMaterial>>,
    t: f32,
    wisp: f32,
}

pub(crate) fn traits(k: &FoeKind) -> Traits {
    Traits {
        style: k.style,
        reach: k.reach,
        sight: k.sight,
        forget: k.forget,
        leash: k.leash,
        swing: k.swing,
        contact: Swing::Slash.contact(),
        ranged: k.ranged.is_some(),
        role: k.role,
        haste: 1.0,
    }
}

pub(crate) fn flat(v: Vec3) -> Vec3 {
    Vec3::new(v.x, 0.0, v.z)
}

/// Is `to` within `arc` degrees either side of the flat direction `ahead`?
pub(crate) fn ahead_of(ahead: Vec3, to: Vec3, arc: f32) -> bool {
    let (a, t) = (flat(ahead).normalize_or_zero(), flat(to).normalize_or_zero());
    t == Vec3::ZERO || a.dot(t) >= arc.to_radians().cos()
}

fn solid(world: &World, blocks: &Blocks, p: BlockPos) -> bool {
    world.block(p).is_none_or(|b| blocks.registry.get(b).solid)
}

/// Raise or lower your guard: a shield in the left hand (unless the right
/// hand's right click places or eats something), else a weapon in the right.
#[allow(clippy::too_many_arguments)]
fn guard_input(
    time: Res<Time>,
    mouse: Res<ButtonInput<MouseButton>>,
    menus: Res<Menus>,
    wielded: Res<Wielded>,
    off: Res<crate::interact::OffHand>,
    items: Res<Items>,
    anim: Res<HandAnim>,
    mut guard: ResMut<Guard>,
    reeling: Res<stagger::Stagger>,
) {
    let dt = time.delta_secs();
    guard.since_parry += dt;
    let blade = wielded.0.filter(|i| items.get(*i).moves.is_some());
    let busy_right = wielded.0.is_some_and(|i| matches!(items.get(i).kind, crate::items::ItemKind::Block(_) | crate::items::ItemKind::Torch | crate::items::ItemKind::Food { .. }));
    let shield = off.0.filter(|i| items.get(*i).shield.is_some() && !busy_right);
    guard.blade = blade;
    guard.shield = shield;
    // Not mid-cut (finish the swing first; a shield comes up anyway).
    let free = shield.is_some() || anim.arm(Hand::Right).t.is_none();
    let up = (blade.is_some() || shield.is_some()) && !menus.open && mouse.pressed(MouseButton::Right) && free && !reeling.locked();
    guard.held = if up { guard.held + dt } else { 0.0 };
    guard.up = up;
    let want = if up { 1.0 } else { 0.0 };
    guard.blend += (want - guard.blend) * (dt * 16.0).min(1.0);
}

/// A foe under the crosshair nearer than any creature takes your clicks.
fn aim_foes(cam: Single<&Transform, With<FlyCamera>>, mode: Res<MoveMode>, q: Query<(Entity, &Transform), With<Foe>>, mut aimed: ResMut<Aimed>) {
    let origin = cam.translation;
    let dir = cam.forward().as_vec3();
    let reach = if *mode == MoveMode::Fly { crate::interact::FLY_REACH } else { crate::interact::REACH };
    for (e, tf) in &q {
        let half = Vec3::new(HALF, 0.0, HALF);
        if let Some(t) = crate::interact::ray_box(origin, dir, tf.translation - half, tf.translation + half + Vec3::Y * HEIGHT)
            && t <= reach
            && t < aimed.dist
        {
            *aimed = Aimed { entity: Some(e), dist: t };
        }
    }
}

/// Ctrl+Shift+J (Cmd+Shift+J) spawns a Hollow Warden a few blocks ahead,
/// Ctrl+Shift+H a Fen Shade, Ctrl+Shift+G a pack of every role (an elite among them). If you have no sword yet, one goes in your
/// pockets and on the hotbar so you can fight it.
#[allow(clippy::too_many_arguments)]
fn spawn_key(
    keys: Res<ButtonInput<KeyCode>>,
    book: Res<FoeBook>,
    player: Res<Player>,
    world: Res<World>,
    blocks: Res<Blocks>,
    items: Res<Items>,
    cam: Single<&Transform, With<FlyCamera>>,
    (mut inv, mut hotbar, mut hands): (ResMut<Inventory>, ResMut<crate::interact::Hotbar>, ResMut<crate::interact::Hands>),
    mut spawn: MessageWriter<SpawnFoe>,
) {
    let held = |a, b| keys.pressed(a) || keys.pressed(b);
    let combo = (held(KeyCode::ControlLeft, KeyCode::ControlRight) || held(KeyCode::SuperLeft, KeyCode::SuperRight)) && held(KeyCode::ShiftLeft, KeyCode::ShiftRight);
    // Ctrl+Shift+G: a mixed pack, one of each role, the grunt an elite.
    let pack: &[(&str, bool)] = match () {
        _ if combo && keys.just_pressed(KeyCode::KeyJ) => &[("hollow", false)],
        _ if combo && keys.just_pressed(KeyCode::KeyH) => &[("shade", false)],
        _ if combo && keys.just_pressed(KeyCode::KeyG) => &[("hollow", true), ("shieldbearer", false), ("sporecaster", false), ("mire_mender", false), ("mire_skitter", false), ("rot_brute", false)],
        _ => return,
    };
    let fwd = flat(cam.forward().as_vec3()).normalize_or(Vec3::NEG_Z);
    let side = Vec3::new(-fwd.z, 0.0, fwd.x);
    for (i, (name, elite)) in pack.iter().enumerate() {
        let Some(kind) = book.kinds.iter().position(|k| k.name == *name) else { continue };
        let spread = (i as f32 - (pack.len() as f32 - 1.0) / 2.0) * 1.8;
        let at = player.pos + fwd * (6.0 + (i % 2) as f32 * 2.5) + side * spread;
        let (x, z) = (at.x.floor() as i32, at.z.floor() as i32);
        let y = crate::creatures::ground_near(&world, &blocks, x, z, at.y as i32 - 8, at.y as i32 + 6, false).map_or(at.y, |y| y as f32);
        spawn.write(SpawnFoe { elite: *elite, ..SpawnFoe::new(kind, Vec3::new(x as f32 + 0.5, y, z as f32 + 0.5)) });
    }

    // A sword to test with.
    let has_sword = items.ids().any(|i| items.get(i).swing == Swing::Slash && inv.count(i) > 0);
    if !has_sword && let Some(sword) = items.id("iron_sword") {
        inv.add(&items, Stack::new(sword, 1));
        let slot = hotbar.slots.iter().position(|s| s.is_none()).unwrap_or(0);
        hotbar.slots[slot] = Some(sword);
        hands.right = Some(slot);
        hands.drawn = false;
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn(
    mut commands: Commands,
    mut msgs: MessageReader<SpawnFoe>,
    book: Res<FoeBook>,
    items: Res<Items>,
    player: Res<Player>,
    mut dice: ResMut<FoeDice>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    (world, blocks, mut portals): (Res<World>, Res<Blocks>, MessageWriter<crate::portal::OpenPortal>),
) {
    for m in msgs.read() {
        let Some(k) = book.kinds.get(m.kind) else { continue };
        let m = &SpawnFoe { at: crate::collide::fit_in(&world, &blocks, m.at, HALF, HEIGHT * k.looks.scale), ..*m };
        let yaw = yaw_of(player.pos - m.at);
        // Fresh foes rise out of a portal, eyes shut till they're out.
        let scale = k.looks.scale * if m.elite { data::ELITE_SCALE } else { 1.0 };
        let arrival = m.portal.then(|| crate::portal::arrive(&world, &blocks, m.at, HEIGHT * scale, 0.7 * scale, yaw, &mut portals));
        let at = arrival.as_ref().map_or(m.at, |a| a.0);
        let m = &SpawnFoe { at, ..*m };
        let (root, mut rig) = body::build(&mut commands, &mut meshes, &mut materials, &k.looks, m.at, yaw);
        if let Some((_, em)) = arrival {
            rig.shut = true;
            commands.entity(root).insert(em);
        }
        if let Some(weapon) = items.id(&k.weapon) {
            commands.spawn((Held::holding(weapon), Transform::from_scale(Vec3::splat(HELD_SCALE)), Visibility::default(), ChildOf(rig.hands[1])));
        }
        if let Some(off) = k.offhand.as_deref().and_then(|n| items.id(n)) {
            // A shield strapped to the forearm (`hold_shields` rolls it as the arm comes up).
            commands.spawn((
                Held::holding(off),
                ShieldArm(root),
                shield::body_strap(0.0, HELD_SCALE),
                Visibility::default(),
                ChildOf(rig.hands[0]),
            ));
        }
        let elite = m.elite.then(|| Elite::pick(dice.0.unit()));
        let max_health = k.health * m.boost * if elite.is_some() { data::ELITE_HEALTH } else { 1.0 };
        if elite.is_some() {
            commands.entity(root).insert(Transform::from_translation(m.at).with_rotation(Quat::from_rotation_y(yaw)).with_scale(Vec3::splat(data::ELITE_SCALE)));
            commands.spawn((
                PointLight { intensity: 22_000.0, range: 5.0, color: Color::srgb(1.0, 0.78, 0.3), shadow_maps_enabled: false, ..default() },
                Transform::from_xyz(0.0, 2.1, 0.0),
                ChildOf(root),
            ));
        }
        let foe = Foe {
            kind: m.kind,
            health: m.health.unwrap_or(max_health),
            brain: {
                let mut b = Brain::new(&k.style, dice.0.next());
                if m.hunt {
                    b.hunt();
                }
                b
            },
            vel: Vec3::ZERO,
            yaw,
            on_ground: false,
            home: m.home.unwrap_or(m.at),
            want: Vec3::ZERO,
            way: Vec::new(),
            way_to: None,
            repath: 0.0,
            bumped: false,
            guard: 0.0,
            boost: m.boost,
            tag: m.tag,
            flinch: 0.0,
            hurt: 0.0,
            kicked: 0.0,
            slam: false,
            ail: ailment::Ailments::default(),
            elite,
            max_health,
            mend: MEND_EVERY,
            leap: None,
            leap_wait: 0.0,
            blocks: stagger::Count::default(),
        };
        let title = match elite {
            Some(e) => format!("{} {}", e.title(), k.title),
            None => k.title.clone(),
        };
        commands.entity(root).insert((Name::new(title), foe, rig));
        if k.ghost {
            commands.entity(root).insert(Ghost { glow: k.glow, ..default() });
            // A faint glow about it (blue unless it has its own).
            let (r, g, b) = k.glow.unwrap_or((0.45, 0.7, 1.0));
            commands.spawn((
                PointLight { intensity: 18_000.0, range: 6.0, color: Color::srgb(r, g, b), shadow_maps_enabled: false, ..default() },
                Transform::from_xyz(0.0, 1.2, 0.0),
                ChildOf(root),
            ));
        }
    }
}

/// A blow of yours on a foe.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Blow {
    pub damage: f32,
    /// Breaks a raised guard (a charged move, a hammer, a guard-breaker).
    pub breaks: bool,
    /// Times the damage when it hasn't noticed you.
    pub backstab: f32,
    /// Times as far it's pushed.
    pub push: f32,
    /// Share of the damage that gets through a guard anyway (an axe).
    pub cleave: f32,
}

impl Blow {
    pub fn plain(damage: f32, breaks: bool) -> Self {
        Self { damage, breaks, backstab: ai::BACKSTAB, push: 1.0, cleave: 0.0 }
    }
}

/// The shield a foe carries in its left hand, if any.
fn foe_shield(k: &FoeKind, items: &Items) -> Option<crate::items::Shield> {
    k.offhand.as_deref().and_then(|n| items.id(n)).and_then(|i| items.get(i).shield)
}

/// What a blow on a foe does: blocked on its blade, its guard broken, or a
/// wound; one it hasn't noticed you for is a backstab. Returns the hit's
/// strength for the hit feel, what it took and the damage dealt.
#[allow(clippy::too_many_arguments)]
fn hit_foe(tf: &Transform, foe: &mut Foe, k: &FoeKind, from: Vec3, blow: &Blow, dice: &mut Rng, sound: &mut MessageWriter<PlaySound>, bursts: &mut MessageWriter<Burst>) -> (f32, Took, f32) {
    let to_you = flat(from - tf.translation);
    let facing = ahead_of(Vec3::new(-foe.yaw.sin(), 0.0, -foe.yaw.cos()), to_you, ai::GUARD_ARC);
    let chest = tf.translation + Vec3::Y * 1.3 + to_you.normalize_or_zero() * 0.4;
    let push = -to_you.normalize_or_zero() * blow.push;
    let damage = if foe.brain.aware { blow.damage } else { blow.damage * blow.backstab };
    let took = foe.brain.struck(facing, blow.breaks, &traits(k), dice);
    let (strength, dealt) = match took {
        Took::Blocked => {
            sound.write(PlaySound::new("clash").gain(0.9).at(chest));
            bursts.write(Burst::new(chest, BurstKind::Sparks, 10));
            // It holds its ground: only a guard worn through (`GuardBroken`)
            // knocks it back.
            foe.vel += push * 0.4;
            let through = damage * blow.cleave;
            foe.health -= through;
            (0.25, through)
        }
        Took::GuardBroken => {
            sound.write(PlaySound::new("clash").speed(0.8).at(chest));
            sound.write(PlaySound::new("hit").at(chest));
            bursts.write(Burst::new(chest, BurstKind::Sparks, 18));
            foe.vel += push * 5.0 + Vec3::Y * 2.5;
            foe.flinch = 1.0;
            (0.8, 0.0)
        }
        Took::Hurt => {
            foe.health -= damage;
            foe.vel += push * 5.0 + Vec3::Y * 3.0;
            foe.on_ground = false;
            foe.flinch = 1.0;
            foe.hurt = 1.0;
            let killed = foe.health <= 0.0;
            // A low thud under every hit, deeper on the killing blow.
            sound.write(PlaySound::new("hit").speed(if killed { 0.6 } else { 0.85 }).gain(0.8).at(chest));
            if k.ghost {
                sound.write(PlaySound::new("spirit").speed(1.7).gain(0.7).at(chest));
                bursts.write(Burst::new(chest, BurstKind::Wisp, if killed { 18 } else { 10 }));
            } else {
                sound.write(PlaySound::new("creature_hurt").speed(0.75).at(chest));
                bursts.write(Burst::new(chest, BurstKind::Bits, if killed { 14 } else { 6 }));
            }
            (if killed { 1.0 } else { 0.55 }, damage)
        }
    };
    (strength, took, dealt)
}

/// Radius around the point of a hammer's ground slam that it knocks down.
pub const SLAM_RADIUS: f32 = 3.0;

/// The blow a weapon's move deals: its special and traits on top.
fn weapon_blow(s: &Swung, it: Option<&crate::items::Item>, quals: &crate::quality::Qualities, since_parry: f32) -> Blow {
    use crate::items::Special;
    let mut b = Blow::plain(s.damage, s.heavy);
    let Some(it) = it else { return b };
    match it.moves.as_ref().map(|m| m.special).unwrap_or_default() {
        Special::Balanced => {}
        Special::Backstab(x) => b.backstab = x,
        Special::Cleave(x) => b.cleave = x,
        Special::KeepAway(x) => b.push = x,
        Special::Riposte(x) if since_parry < RIPOSTE_WINDOW => b.damage *= x,
        Special::Riposte(_) => {}
        Special::Wreck => b.breaks = true,
    }
    b.backstab += it.tuning.backstab;
    b.push *= 1.0 + it.tuning.knockback;
    if it.has(quals, |e| e == crate::quality::Effect::GuardBreaker) {
        b.breaks = true;
    }
    b
}

/// What a wounding blow's traits leave behind, and what it gives back.
fn after_wound(foe: &mut Foe, it: &crate::items::Item, quals: &crate::quality::Qualities, dealt: f32, health: &mut crate::survival::health::Health) {
    use crate::quality::Effect;
    for e in it.traits.iter().filter_map(|t| quals.traits.get(*t)).map(|d| d.effect) {
        match e {
            Effect::Bleed(dps) => foe.ail.bleed(dps),
            Effect::Burn(dps) => foe.ail.burn(dps),
            Effect::Frost(slow) => foe.ail.frost(slow),
            Effect::Lifesteal(share) => {
                health.heal(crate::survival::health::Layer::Damage, dealt * share);
            }
            _ => {}
        }
    }
}

/// Your weapon's moves land: every foe in the sweep in front of you (all
/// round for a spin, everything close to where a slam comes down); a
/// creature you aim at takes it as a strike.
#[allow(clippy::too_many_arguments)]
fn take_swings(
    mut swung: MessageReader<Swung>,
    (book, items, guard): (Res<FoeBook>, Res<Items>, Res<Guard>),
    aimed: Res<Aimed>,
    mut survival: ResMut<crate::survival::Survival>,
    creatures: Query<(), With<crate::creatures::Creature>>,
    mut foes: Query<(Entity, &Transform, &mut Foe)>,
    mut dice: ResMut<FoeDice>,
    mut strikes: MessageWriter<Strike>,
    mut sound: MessageWriter<PlaySound>,
    mut bursts: MessageWriter<Burst>,
    mut impact: MessageWriter<feel::Impact>,
    mut anim: ResMut<crate::interact::HandAnim>,
    (time, mut staggered): (Res<Time>, MessageWriter<stagger::Staggered>),
) {
    let quals = items.qualities();
    let now = time.elapsed_secs();
    for s in swung.read() {
        let mut reel = false;
        // Met only raised guards: your weapon bounces back off them.
        let (mut blocked, mut through) = (false, false);
        sound.write(PlaySound::new("swing").speed(if s.heavy { 0.8 } else { 1.25 }).gain(0.7));
        let it = s.weapon.map(|i| items.get(i));
        let blow = weapon_blow(s, it, quals, guard.since_parry);
        let slam = (s.style == Swing::Slam).then(|| {
            let at = s.origin + flat(s.dir).normalize_or_zero() * 1.8;
            sound.write(PlaySound::new("dig_hard").speed(0.6).gain(1.2));
            bursts.write(Burst::new(at - Vec3::Y * 1.5, BurstKind::Chips, 24));
            bursts.write(Burst::new(at - Vec3::Y * 1.4, BurstKind::Smoke, 12));
            impact.write(feel::Impact { strength: 0.9 });
            at
        });
        let mut sparks = Vec::new();
        // Foes near a warded elite take half.
        let wards: Vec<(Entity, Vec3)> = foes.iter().filter(|(_, _, f)| f.elite == Some(Elite::Warded)).map(|(e, tf, _)| (e, tf.translation)).collect();
        for (e, tf, mut foe) in &mut foes {
            let mid = tf.translation + Vec3::Y * 1.0;
            let to = mid - s.origin;
            let inside = match slam {
                Some(at) => flat(mid - at).length() <= SLAM_RADIUS + HALF && to.y.abs() < 2.5,
                None => flat(to).length() <= s.reach + HALF && to.y.abs() <= 2.2 && ahead_of(s.dir, to, s.arc),
            };
            if !inside || foe.health <= 0.0 {
                continue;
            }
            let k = &book.kinds[foe.kind];
            let warded = wards.iter().any(|(w, at)| *w != e && (*at - tf.translation).length() < data::WARD_REACH);
            let blow = Blow { damage: blow.damage * if warded { 0.5 } else { 1.0 }, ..blow };
            if warded {
                bursts.write(Burst::new(mid + Vec3::Y * 0.3, BurstKind::Sparkle, 4));
            }
            let (strength, took, dealt) = hit_foe(tf, &mut foe, k, s.origin, &blow, &mut dice.0, &mut sound, &mut bursts);
            match took {
                Took::Blocked => {
                    blocked = true;
                    reel |= foe.blocks.blocked(now, stagger::hits_to_stagger(foe_shield(k, &items).as_ref()));
                }
                _ => {
                    through = true;
                    foe.blocks.reset();
                }
            }
            if slam.is_some() {
                // Knocked off its feet.
                foe.brain.kicked(&traits(k));
                foe.vel += Vec3::Y * 4.0;
            }
            if let Some(it) = it
                && took == Took::Hurt
            {
                after_wound(&mut foe, it, quals, dealt, &mut survival.vitals.health);
                if foe.health <= 0.0
                    && let Some(d) = it.effect(quals, |e| if let crate::quality::Effect::ChainSpark(d) = e { Some(d) } else { None })
                {
                    sparks.push((e, mid, d));
                }
            }
            impact.write(feel::Impact { strength: if s.heavy { strength.max(0.7) } else { strength } });
        }
        if blocked && !through && slam.is_none() {
            anim.rebound();
        }
        // Cut into its guard once too often: you stagger.
        if reel && !through {
            staggered.write(stagger::Staggered { strength: stagger::BLOCKED_STRENGTH });
        }
        // A kill sparks to the next foe.
        for (from, at, d) in sparks {
            let next = foes
                .iter_mut()
                .filter(|(e, tf, f)| *e != from && f.health > 0.0 && (tf.translation + Vec3::Y - at).length() < SPARK_REACH)
                .min_by(|a, b| (a.1.translation - at).length().total_cmp(&(b.1.translation - at).length()));
            if let Some((_, tf, mut foe)) = next {
                foe.health -= d;
                foe.flinch = 1.0;
                foe.hurt = 1.0;
                let to = tf.translation + Vec3::Y * 1.2;
                for i in 0..6 {
                    bursts.write(Burst::new(at.lerp(to, i as f32 / 5.0), BurstKind::Sparks, 3));
                }
                sound.write(PlaySound::new("clash").speed(1.6).at(to));
            }
        }
        if let Some(e) = aimed.entity
            && creatures.contains(e)
            && aimed.dist <= s.reach
        {
            strikes.write(Strike { entity: e, damage: s.damage, dir: flat(s.dir).normalize_or_zero(), yours: true });
        }
    }
}

/// Blows from anything but a sword (an axe, a fist) on the foe you aim at.
#[allow(clippy::too_many_arguments)]
fn take_strikes(
    mut strikes: MessageReader<Strike>,
    book: Res<FoeBook>,
    cam: Single<&Transform, With<FlyCamera>>,
    mut foes: Query<(Entity, &Transform, &mut Foe)>,
    mut dice: ResMut<FoeDice>,
    mut sound: MessageWriter<PlaySound>,
    mut bursts: MessageWriter<Burst>,
    mut impact: MessageWriter<feel::Impact>,
    (time, items, mut staggered): (Res<Time>, Res<Items>, MessageWriter<stagger::Staggered>),
) {
    for s in strikes.read() {
        let Ok((_, tf, mut foe)) = foes.get_mut(s.entity) else { continue };
        let k = &book.kinds[foe.kind];
        let (strength, took, _) = hit_foe(tf, &mut foe, k, cam.translation, &Blow::plain(s.damage, false), &mut dice.0, &mut sound, &mut bursts);
        if s.yours {
            impact.write(feel::Impact { strength });
            if took != Took::Blocked {
                foe.blocks.reset();
            } else if foe.blocks.blocked(time.elapsed_secs(), stagger::hits_to_stagger(foe_shield(k, &items).as_ref())) {
                staggered.write(stagger::Staggered { strength: stagger::BLOCKED_STRENGTH });
            }
        }
    }
}

/// Foe minds: notice you, pick tactics, find a way to you, swing; their
/// cuts land on you or on your blade.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn think(
    time: Res<Time>,
    book: Res<FoeBook>,
    player: Res<Player>,
    mode: Res<MoveMode>,
    mut survival: ResMut<crate::survival::Survival>,
    (world, blocks): (Res<World>, Res<Blocks>),
    (cam, anim, mut guard, items): (Single<&Transform, With<FlyCamera>>, Res<HandAnim>, ResMut<Guard>, Res<Items>),
    mut slow: MessageWriter<feel::SlowMo>,
    mut dice: ResMut<FoeDice>,
    mut foes: Query<(Entity, &Transform, &mut Foe), (Without<crate::portal::Emerging>, Without<Lurking>)>,
    mut hits: MessageWriter<Damage>,
    mut sound: MessageWriter<PlaySound>,
    mut bursts: MessageWriter<Burst>,
    mut shots: MessageWriter<Shoot>,
) {
    let dt = time.delta_secs().min(0.05);
    if dt <= 0.0 {
        return;
    }
    // Nobody fights a flying or dead player.
    let fightable = *mode == MoveMode::Walk && survival.dead_for.is_none() && player.ready;
    let eye = cam.translation;
    let ahead = cam.forward().as_vec3();
    // Your cut under way, before it lands: foes in its path see it coming.
    let arm = anim.arm(Hand::Right);
    let winding = arm.striking() && arm.t.is_some_and(|t| t < arm.style.contact());
    let (guard_arc, guard_cost) = (guard.arc(&items), guard.cost(&items));
    let guard_item = guard.with().map(|i| items.get(i));
    let pressing = foes.iter().filter(|(_, _, f)| f.brain.tactic.pressing()).count();
    let spots: Vec<(Entity, Vec3)> = foes.iter().map(|(e, tf, _)| (e, tf.translation)).collect();
    let fighting: Vec<(Entity, Vec3)> = foes.iter().filter(|(_, _, f)| f.brain.aware).map(|(e, tf, _)| (e, tf.translation)).collect();

    // Shooters and menders (for shield bearers to stand before).
    let shooters: Vec<Vec3> = foes.iter().filter(|(_, _, f)| matches!(book.kinds[f.kind].role, Role::Archer | Role::Support) && f.brain.aware).map(|(_, tf, _)| tf.translation).collect();
    let behind = player.pos - flat(ahead).normalize_or_zero() * 2.6;
    for (e, tf, mut foe) in &mut foes {
        let k = &book.kinds[foe.kind];
        let t = foe.traits(k);
        let pos = tf.translation;
        let to = player.pos - pos;
        let dist = if fightable { flat(to).length() } else { f32::MAX };
        let eyes = pos + Vec3::Y * EYES;
        let sees = fightable && dist < k.sight && to.y.abs() < 8.0 && {
            let d = eye - eyes;
            voxel::raycast::raycast(eyes.to_array(), d.normalize_or_zero().to_array(), d.length(), |p| solid(&world, &blocks, p)).is_none()
        };
        let threatened = winding && flat(pos - player.pos).length() < SWORD_REACH + 0.8 && ahead_of(ahead, pos - player.pos, SWEEP);
        let senses = Senses {
            dist,
            sees,
            from_home: flat(pos - foe.home).length(),
            health: foe.health / k.health,
            threatened,
            you_guard: guard.up,
            pressing: pressing - foe.brain.tactic.pressing() as usize,
        };
        let lands = foe.brain.step(&senses, &t, &mut dice.0, dt);

        // A shooter looses its bolt at your chest instead of cutting (unless it also cuts and you're close).
        let melee_reach = k.close.unwrap_or(k.reach);
        if lands
            && let Some(r) = k.ranged.filter(|_| k.close.is_none_or(|c| dist > c))
        {
            if fightable && sees {
                let from = pos + Vec3::Y * 1.45;
                let target = player.pos + Vec3::Y * 1.1;
                let vel = (target - from).normalize_or_zero() * r.speed;
                shots.write(Shoot { from, vel, damage: foe.damage(k), cause: k.cause, color: r.color });
                sound.write(PlaySound::new("knife").speed(0.7).at(from));
            }
        } else if lands
            && fightable
            && dist <= melee_reach + 0.35
            && to.y.abs() < 2.0
            && ahead_of(Vec3::new(-foe.yaw.sin(), 0.0, -foe.yaw.cos()), to, 60.0)
        {
            // A parry costs nothing and slows the world for a moment; a plain
            // block costs stamina, and with too little left the guard breaks.
            // A heavy cut goes through any guard.
            let heavy = foe.brain.heavy;
            let parried = guard.up && guard.held < ai::PARRY_WINDOW && !heavy;
            if guard.up && !heavy && ahead_of(ahead, -to, guard_arc) && (parried || stamina::block(&mut survival.vitals.health, guard_cost)) {
                foe.brain.blocked(parried);
                foe.vel += -flat(to).normalize_or_zero() * if parried { 6.0 } else { 3.0 };
                let shield = guard.shield.is_some();
                sound.write(PlaySound::new("clash").speed(match (parried, shield) {
                    (true, _) => 1.2,
                    (false, true) => 0.7,
                    (false, false) => 1.0,
                }));
                bursts.write(Burst::new(pos + to * 0.5 + Vec3::Y * 1.4, if shield && !parried { BurstKind::Chips } else { BurstKind::Sparks }, if parried { 22 } else { 10 }));
                if parried {
                    slow.write(feel::SlowMo);
                    guard.since_parry = 0.0;
                    // Relic traits on what parried it.
                    if let Some(it) = guard_item {
                        let quals = items.qualities();
                        if it.has(quals, |e| e == crate::quality::Effect::ParryRefill) {
                            survival.vitals.health.heal(crate::survival::health::Layer::Fatigue, 100.0);
                        }
                        if let Some(x) = it.effect(quals, |e| if let crate::quality::Effect::Riposte(x) = e { Some(x) } else { None }) {
                            foe.health -= k.damage * foe.boost * x;
                            foe.flinch = 1.0;
                            foe.hurt = 1.0;
                        }
                    }
                }
            } else {
                let hard = if heavy && k.role != Role::Brute { HEAVY_HIT } else { 1.0 };
                hits.write(Damage { amount: foe.damage(k) * hard, cause: k.cause.into() });
                sound.write(PlaySound::new("hit").speed(if heavy { 0.7 } else { 1.0 }));
                if heavy && guard.up {
                    // Your guard was smashed aside.
                    sound.write(PlaySound::new("clash").speed(0.6));
                }
            }
        }

        // Where to go for this tactic.
        let toward = flat(to).normalize_or_zero();
        let tactic = foe.brain.tactic;
        foe.want = match tactic {
            // A skirmisher circles round to your back.
            Tactic::Circle if k.role == Role::Skirmisher && dist < 9.0 => follow(&mut foe, &world, &blocks, pos, behind, k.run, dt),
            // A shield bearer stands between you and the shooters.
            Tactic::Circle | Tactic::Guard | Tactic::Approach
                if k.role == Role::Shield
                    && let Some(near) = shooters.iter().filter(|s| flat(**s - pos).length() < 12.0).min_by(|a, b| flat(**a - pos).length().total_cmp(&flat(**b - pos).length())) =>
            {
                let spot = *near + flat(player.pos - *near).normalize_or_zero() * 2.2;
                if flat(spot - pos).length() < 0.5 { Vec3::ZERO } else { follow(&mut foe, &world, &blocks, pos, spot, k.walk, dt) }
            }
            Tactic::Idle | Tactic::Stagger | Tactic::Recover => Vec3::ZERO,
            Tactic::Return => {
                let home = foe.home;
                follow(&mut foe, &world, &blocks, pos, home, k.walk, dt)
            }
            Tactic::Approach => follow(&mut foe, &world, &blocks, pos, player.pos, k.run, dt),
            Tactic::Press if dist < 2.5 => toward * k.run * 0.8,
            Tactic::Press => follow(&mut foe, &world, &blocks, pos, player.pos, k.run * 0.9, dt),
            Tactic::Circle => {
                if foe.bumped {
                    foe.brain.strafe = -foe.brain.strafe;
                }
                let side = Vec3::new(-toward.z, 0.0, toward.x) * foe.brain.strafe;
                // Each keeps its own ring, so a group doesn't bunch on one.
                let ring = ai::CIRCLE_AT + (e.to_bits() % 3) as f32 * 0.9;
                let close = toward * ((dist - ring) * 0.8).clamp(-1.0, 1.0);
                (side + close).normalize_or_zero() * k.walk
            }
            Tactic::Guard => toward * ((dist - 2.0) * 0.6).clamp(-0.6, 0.6),
            Tactic::Backoff => -toward * k.walk * 1.1,
            // A step in behind the cut, then planted.
            Tactic::Attack if !t.ranged && (0.2..t.contact).contains(&foe.brain.swing) => toward * k.run * 0.55,
            Tactic::Attack => Vec3::ZERO,
        };
        // In a fight, spread out round you (not while a cut is under way).
        if foe.brain.aware && tactic != Tactic::Attack {
            let others: Vec<Vec3> = fighting.iter().filter(|(o, _)| *o != e).map(|(_, at)| *at).collect();
            let step = ai::spread(pos, toward, &others, foe.brain.strafe) * k.walk * 0.8;
            foe.want += step;
        }
        // A hunter that leaps: a gap between it and you is cleared in one
        // bound, landing just short of you (`pounce`).
        let solid_at = |x, y, z| solid(&world, &blocks, BlockPos::new(x, y, z));
        foe.leap_wait = (foe.leap_wait - dt).max(0.0);
        if let Some(range) = k.leap
            && foe.on_ground
            && foe.leap.is_none()
            && foe.leap_wait <= 0.0
            && sees
            && foe.brain.aware
            && matches!(tactic, Tactic::Approach | Tactic::Press | Tactic::Circle)
            && (pounce::MIN..range).contains(&dist)
            && to.y < pounce::RISE
            && pounce::gap_between(solid_at, pos, player.pos)
        {
            let land = pounce::landing(pos, player.pos);
            if pounce::ground_at(solid_at, land) || pounce::ground_at(solid_at, player.pos) {
                let v = pounce::bound(pos, land, k.run * 1.8, GRAVITY);
                foe.vel = v;
                foe.leap = Some(Vec3::new(v.x, 0.0, v.z));
                foe.yaw = yaw_of(to);
                sound.write(PlaySound::new("growl_0").speed(1.4).at(pos));
            }
        }
        if let Some(v) = foe.leap {
            foe.want = v;
        }
        // Don't crowd into each other.
        for (other, at) in &spots {
            let d = flat(pos - *at);
            let l = d.length();
            if *other != e && l < 1.1 && l > 1e-3 {
                foe.want += d / l * (1.1 - l) * 3.0;
            }
        }
        // Face you while fighting (committed once a cut is under way);
        // otherwise face where it goes.
        let committed = tactic == Tactic::Attack && foe.brain.swing > 0.35;
        if foe.brain.aware && dist < f32::MAX && !committed {
            foe.yaw = yaw_of(to);
        } else if !foe.brain.aware && foe.want.length_squared() > 0.05 {
            foe.yaw = yaw_of(foe.want);
        }
        foe.guard += ((tactic == Tactic::Guard) as u8 as f32 - foe.guard) * (dt * 14.0).min(1.0);
    }
}

/// The wanted velocity to walk towards `goal` along a found way.
fn follow(foe: &mut Foe, world: &World, blocks: &Blocks, pos: Vec3, goal: Vec3, speed: f32, dt: f32) -> Vec3 {
    let cell = |p: Vec3| IVec3::new(p.x.floor() as i32, (p.y + 0.01).floor() as i32, p.z.floor() as i32);
    let (here, there) = (cell(pos), cell(goal));
    foe.repath -= dt;
    let moved = foe.way_to.is_none_or(|w| (w - there).abs().max_element() > 1);
    if foe.repath <= 0.0 || moved || foe.way.is_empty() {
        foe.way = path::find(|x, y, z| solid(world, blocks, BlockPos::new(x, y, z)), here, there, PATH_RADIUS);
        foe.way_to = Some(there);
        foe.repath = REPATH;
    }
    // Drop waypoints already reached.
    while let Some(next) = foe.way.first() {
        let c = Vec3::new(next.x as f32 + 0.5, next.y as f32, next.z as f32 + 0.5);
        if flat(c - pos).length() < 0.4 && (c.y - pos.y).abs() < 1.2 {
            foe.way.remove(0);
        } else {
            break;
        }
    }
    let aim = foe.way.first().map_or(goal, |n| Vec3::new(n.x as f32 + 0.5, n.y as f32, n.z as f32 + 0.5));
    let d = flat(aim - pos);
    if d.length() < 0.15 { Vec3::ZERO } else { d.normalize() * speed }
}

/// Walking: eases to the wanted velocity, gravity, hops up one-block steps.
fn walk(time: Res<Time>, world: Res<World>, blocks: Res<Blocks>, mut q: Query<(&mut Transform, &mut Foe), Without<crate::portal::Emerging>>) {
    let dt = time.delta_secs().min(0.05);
    if dt <= 0.0 {
        return;
    }
    for (mut tf, mut foe) in &mut q {
        if world.block(BlockPos::from_world(tf.translation.to_array())).is_none() {
            continue;
        }
        foe.kicked = (foe.kicked - dt).max(0.0);
        let staggered = foe.brain.tactic == Tactic::Stagger;
        let blend = if foe.on_ground && !staggered { (8.0 * dt).min(1.0) } else { (1.5 * dt).min(1.0) };
        let want = if let Some(v) = foe.leap { v } else { foe.want * foe.ail.pace() };
        foe.vel.x += (want.x - foe.vel.x) * blend;
        foe.vel.z += (want.z - foe.vel.z) * blend;
        foe.vel.y = (foe.vel.y - GRAVITY * dt).max(-40.0);
        let mut pos = tf.translation;
        let mut bumped = false;
        let mut edge = false;
        // Walking (not knocked about) it won't step off a drop of more than
        // `path::MAX_DROP` blocks.
        let careful = foe.on_ground && !staggered && foe.kicked <= 0.0;
        let solid_at = |x: i32, y: i32, z: i32| solid(&world, &blocks, BlockPos::new(x, y, z));
        let feet = |p: Vec3| IVec3::new(p.x.floor() as i32, (p.y + 0.01).floor() as i32, p.z.floor() as i32);
        // Blocks stop it by their real shape (`collide`).
        let cells = crate::collide::world_boxes(&world, &blocks);
        for axis in [0usize, 2] {
            let mut next = pos;
            next[axis] += foe.vel[axis] * dt;
            if careful && feet(next) != feet(pos) && path::sheer(&solid_at, feet(next)) && !path::sheer(&solid_at, feet(pos)) {
                edge = true;
                foe.vel[axis] = 0.0;
            } else if crate::collide::slide(&cells, &mut pos, HALF, HEIGHT, axis, foe.vel[axis] * dt) {
                // A low ledge (a dug layer's edge) is walked up; anything higher stops it.
                match crate::collide::step_up(&cells, next, HALF, HEIGHT, crate::creatures::STEP_UP).filter(|_| foe.on_ground && foe.kicked <= 0.0) {
                    Some(y) => pos = Vec3::new(next.x, y, next.z),
                    None => {
                        bumped = true;
                        // Kicked into a wall: `kick` deals the slam.
                        if foe.kicked > 0.0 && foe.vel[axis].abs() > 4.0 {
                            foe.slam = true;
                        }
                        foe.vel[axis] = 0.0;
                    }
                }
            }
        }
        foe.on_ground = false;
        if crate::collide::slide(&cells, &mut pos, HALF, HEIGHT, 1, foe.vel.y * dt) {
            if foe.vel.y < 0.0 {
                foe.on_ground = true;
            }
            foe.vel.y = 0.0;
        }
        if foe.on_ground && foe.leap.take().is_some() {
            foe.leap_wait = pounce::WAIT;
        }
        if bumped && foe.on_ground && want.length_squared() > 0.01 {
            foe.vel.y = HOP;
        }
        // An edge turns a circler round like a wall, but it doesn't hop.
        foe.bumped = bumped || edge;
        tf.translation = pos;
    }
}

/// A foe's shield (on its left fist), and the foe's body it belongs to.
#[derive(Component)]
pub struct ShieldArm(Entity);

/// Foes' shields follow their guard: strapped to the forearm, face out at
/// the side, rolled to the front as the arm comes up (`shield::body_strap`).
fn hold_shields(foes: Query<&Foe>, mut shields: Query<(&ShieldArm, &mut Transform)>) {
    for (arm, mut tf) in &mut shields {
        let Ok(foe) = foes.get(arm.0) else { continue };
        *tf = shield::body_strap(foe.guard, HELD_SCALE);
    }
}

/// Seconds a hurt foe's red flash takes to fade.
pub const HURT_FLASH: f32 = 0.3;

/// Bodies: walking, facing, and the sword arm (held ready, raised to
/// block, or cutting on the same keys as yours).
fn animate(real: Res<Time<Real>>, game: Res<Time>, book: Res<FoeBook>, cam: Single<&GlobalTransform, With<FlyCamera>>, mut foes: Query<(&mut Transform, &mut Foe, &mut Rig)>, mut parts: Parts) {
    let dt = real.delta_secs().min(0.05);
    let gdt = game.delta_secs().min(0.05);
    let eye = cam.translation();
    for (mut tf, mut foe, mut rig) in &mut foes {
        foe.flinch = (foe.flinch - gdt * 5.0).max(0.0);
        // Real time, so the flash still shows through a hit's slow-down.
        foe.hurt = (foe.hurt - dt / HURT_FLASH).max(0.0);
        rig.flash = foe.hurt;
        let k = &book.kinds[foe.kind];
        let d = eye - (tf.translation + Vec3::Y * EYES);
        let focus = foe.brain.aware.then(|| [crate::npc::motion::wrap(yaw_of(d) - rig.facing()), d.y.atan2(Vec2::new(d.x, d.z).length())]);
        let tactic = foe.brain.tactic;
        // Its cuts on the same keys as yours; a heavy one hauled up overhead.
        let cut = if foe.brain.heavy { Swing::Heavy } else { Swing::Slash };
        let guard_pose = if k.role == Role::Shield { Limbs::shield() } else { Limbs::foe_guard() };
        let arms = if tactic == Tactic::Attack { cut.limbs(foe.brain.swing.min(1.0)) } else { Limbs::hold().lerp(guard_pose, foe.guard) };
        let mut sway = match tactic {
            Tactic::Stagger => [-0.28, 0.08],
            _ => [0.0; 2],
        };
        sway[0] -= 0.45 * foe.flinch;
        // Staggered: rocked back hard, arms flung wide.
        if tactic == Tactic::Stagger {
            sway[0] -= 0.12;
        }
        let drive = Drive {
            yaw: foe.yaw,
            turn: 0.14,
            speed: Vec2::new(foe.vel.x, foe.vel.z).length(),
            walk: k.walk,
            game_dt: gdt,
            focus,
            gesture: 0.0,
            mood: if foe.brain.aware { Mood::Angry } else { Mood::Neutral },
            mouth: (0.0, 0.85),
            speaking: 0.0,
            arms: Some(arms),
            sway,
            act: None,
            kick: None,
            // Four-legged hunters swipe with a paw instead.
            swipe: (rig.quad() && tactic == Tactic::Attack).then_some(foe.brain.swing.min(1.0)),
            // Guarding: set low on its feet, the sword side leading (the
            // shield side behind a shield).
            brace: (foe.guard, if k.role == Role::Shield { 0 } else { 1 }),
        };
        body::drive(&mut tf, &mut rig, &mut parts, dt, &drive);
    }
}

/// Ghosts: their body goes see-through and blue once built, then shimmers
/// (each part's glow and see-through-ness ripple out of step) and trails
/// wisps that drift up and fade.
#[allow(clippy::too_many_arguments)]
fn haunt(
    time: Res<Time>,
    mut ghosts: Query<(Entity, &Transform, &mut Ghost, Option<&Foe>)>,
    children: Query<&Children>,
    held: Query<(), With<Held>>,
    mesh_mats: Query<&MeshMaterial3d<StandardMaterial>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut bursts: MessageWriter<Burst>,
    mut seed: Local<u32>,
) {
    let dt = time.delta_secs();
    if *seed == 0 {
        *seed = 0x51ad_e5ed;
    }
    let mut rnd = || {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 17;
        *seed ^= *seed << 5;
        (*seed >> 8) as f32 / (1u32 << 24) as f32
    };
    for (root, tf, mut g, foe) in &mut ghosts {
        let red = foe.map_or(0.0, |f| f.hurt);
        if g.mats.is_empty() {
            // Its own body's materials (not the sword's, which is shared).
            let mut stack = vec![root];
            while let Some(e) = stack.pop() {
                if let Ok(m) = mesh_mats.get(e) {
                    g.mats.push(m.0.clone());
                }
                if let Ok(c) = children.get(e) {
                    stack.extend(c.iter().filter(|c| !held.contains(*c)));
                }
            }
            for h in &g.mats {
                if let Some(mut m) = materials.get_mut(h) {
                    let c = m.base_color.to_srgba();
                    m.base_color = if g.glow.is_some() { c.with_alpha(0.7).into() } else { Color::srgba(c.red * 0.6 + 0.25, c.green * 0.6 + 0.35, c.blue * 0.5 + 0.5, 0.4) };
                    m.alpha_mode = AlphaMode::Blend;
                }
            }
        }
        g.t += dt;
        for (i, h) in g.mats.iter().enumerate() {
            let p = i as f32 * 1.7;
            let ripple = 0.13 * (g.t * 3.6 + p).sin() + 0.05 * (g.t * 11.0 + p * 2.3).sin();
            let (alpha, shine) = match g.glow {
                // Its own colours: more solid, a softer glow of its own.
                Some((r, gr, b)) => ((0.68 + ripple).clamp(0.45, 0.85), LinearRgba::from(Color::srgb(r, gr, b)) * 0.3),
                None => ((0.3 + ripple).clamp(0.12, 0.6), LinearRgba::rgb(0.25, 0.6, 1.6)),
            };
            let glow = 0.5 + 0.45 * ((g.t * 2.2 + p * 0.6).sin() * 0.5 + 0.5);
            if let Some(mut m) = materials.get_mut(h) {
                m.base_color.set_alpha(alpha);
                // A hurt ghost flashes red like any foe.
                m.emissive = (shine * glow).mix(&LinearRgba::rgb(1.6, 0.08, 0.05), red);
            }
        }
        g.wisp -= dt;
        while g.wisp <= 0.0 {
            g.wisp += 0.07;
            let at = tf.translation + Vec3::new(rnd() * 0.6 - 0.3, rnd() * 1.8, rnd() * 0.6 - 0.3);
            bursts.write(Burst::new(at, BurstKind::Wisp, 1));
        }
    }
}

/// Foes that fall: drops, a toast, XP, and a last puff (ghosts burst into wisps).
#[allow(clippy::too_many_arguments)]
fn fall(
    mut commands: Commands,
    book: Res<FoeBook>,
    items: Res<Items>,
    q: Query<(Entity, &Transform, &Foe)>,
    mut dice: ResMut<FoeDice>,
    mut spill: MessageWriter<crate::inventory::Spill>,
    mut toast: MessageWriter<crate::notice::Notice>,
    (mut gain, prog): (MessageWriter<crate::progress::GainXp>, Res<crate::progress::xp::Progression>),
    mut bursts: MessageWriter<Burst>,
    mut slain: MessageWriter<FoeSlain>,
    player: Res<Player>,
) {
    for (e, tf, foe) in &q {
        if foe.health > 0.0 {
            continue;
        }
        let k = &book.kinds[foe.kind];
        let at = tf.translation + Vec3::Y;
        slain.write(FoeSlain { tag: foe.tag, at });
        for (name, n, p) in &k.drops {
            if let Some(item) = items.id(name)
                && (*p >= 1.0 || dice.0.unit() < *p)
            {
                spill.write(crate::inventory::Spill { stack: Stack::new(item, *n), at });
            }
        }
        // Elites drop better things.
        if foe.elite.is_some() {
            for (name, n, _) in k.drops.iter().take(2) {
                if let Some(item) = items.id(name) {
                    spill.write(crate::inventory::Spill { stack: Stack::new(item, *n), at });
                }
            }
        }
        bursts.write(Burst::new(at, if k.ghost { BurstKind::Wisp } else { BurstKind::Smoke }, if k.ghost { 40 } else { 8 }));
        toast.write(crate::notice::Notice::info(format!("{} slain", k.title)));
        gain.write(crate::progress::GainXp { xp: foe.max_health * prog.xp.kill, why: String::new() });
        // Ghosts burst away; bodies go limp and fall (a ragdoll), then a
        // portal takes them (`portal`).
        if k.ghost {
            commands.entity(e).despawn();
        } else {
            let push = flat(foe.vel);
            let away = flat(tf.translation - player.pos);
            let dir = if push.length() > 0.5 { push } else { away };
            let size = tf.scale.y;
            let seed = e.to_bits() ^ tf.translation.x.to_bits() as u64;
            let fall = crate::portal::ragdoll::Fall::new(tf.translation, foe.vel, dir, foe.yaw, HEIGHT * size, 0.14 * size, seed);
            commands.entity(e).remove::<(Foe, crate::portal::Emerging)>().insert(crate::portal::Ragdoll::new(fall, tf.scale, Vec::new()));
        }
    }
}

/// Foes that fall out of the world are gone (no drops: they'd only fall
/// after them). A boss of the astral plane can be woken again
/// (`astral::rewake`, from `FoeLost`).
fn lose_fallen(mut commands: Commands, q: Query<(Entity, &Transform, &Foe)>, mut lost: MessageWriter<FoeLost>) {
    for (e, tf, foe) in &q {
        if crate::lost::is_lost(tf.translation) {
            commands.entity(e).despawn();
            lost.write(FoeLost { tag: foe.tag });
        }
    }
}

/// Menders mend: every `MEND_EVERY` seconds, the foes near one (not itself)
/// get some health back, with a green glitter.
fn mend(time: Res<Time>, book: Res<FoeBook>, mut foes: Query<(Entity, &Transform, &mut Foe)>, mut bursts: MessageWriter<Burst>, mut sound: MessageWriter<PlaySound>) {
    let dt = time.delta_secs().min(0.05);
    let mut casts = Vec::new();
    for (e, tf, mut foe) in &mut foes {
        if book.kinds[foe.kind].role != Role::Support || !foe.brain.aware || foe.brain.tactic == Tactic::Stagger {
            continue;
        }
        foe.mend -= dt;
        if foe.mend <= 0.0 {
            foe.mend = MEND_EVERY;
            casts.push((e, tf.translation));
        }
    }
    for (from, at) in casts {
        let mut any = false;
        for (e, tf, mut foe) in &mut foes {
            if e != from && (tf.translation - at).length() < MEND_REACH && foe.health < foe.max_health {
                foe.health = (foe.health + MEND).min(foe.max_health);
                bursts.write(Burst::new(tf.translation + Vec3::Y * 1.2, BurstKind::Sparkle, 8));
                any = true;
            }
        }
        if any {
            bursts.write(Burst::new(at + Vec3::Y * 1.8, BurstKind::Sparkle, 12));
            sound.write(PlaySound::new("spell_on").speed(1.2).gain(0.6).at(at));
        }
    }
}

/// Bleeding, burning and frost wear on: damage over time, and a sign of
/// each (drops of blood, sparks and smoke, a glitter of frost).
fn ail(time: Res<Time>, mut foes: Query<(&Transform, &mut Foe)>, mut bursts: MessageWriter<Burst>, mut tick: Local<f32>) {
    let dt = time.delta_secs().min(0.05);
    *tick -= dt;
    let show = *tick <= 0.0;
    if show {
        *tick = 0.25;
    }
    for (tf, mut foe) in &mut foes {
        if foe.ail == ailment::Ailments::default() {
            continue;
        }
        foe.health -= foe.ail.tick(dt);
        if show {
            let at = tf.translation + Vec3::Y * 1.2;
            if foe.ail.bleeding() {
                bursts.write(Burst::new(at, BurstKind::Bits, 2));
            }
            if foe.ail.burning() {
                bursts.write(Burst::new(at, BurstKind::Sparks, 3));
                bursts.write(Burst::new(at + Vec3::Y * 0.5, BurstKind::Smoke, 1));
            }
            if foe.ail.frozen() {
                bursts.write(Burst::new(at, BurstKind::Sparkle, 2));
            }
        }
    }
}

/// Bolts loosed this frame become glowing darts.
fn shoot(mut commands: Commands, mut shots: MessageReader<Shoot>, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<StandardMaterial>>) {
    for s in shots.read() {
        let (r, g, b) = s.color;
        let mat = materials.add(StandardMaterial { base_color: Color::srgb(r, g, b), emissive: LinearRgba::rgb(r * 3.0, g * 3.0, b * 3.0), ..default() });
        let mesh = meshes.add(Cuboid::new(0.12, 0.12, 0.45));
        commands.spawn((
            Bolt { vel: s.vel, damage: s.damage, cause: s.cause, life: 4.0 },
            Mesh3d(mesh),
            MeshMaterial3d(mat),
            Transform::from_translation(s.from).looking_to(s.vel.normalize_or(Vec3::Z), Vec3::Y),
            bevy::light::NotShadowCaster,
            Visibility::default(),
            // It lights the walls it flies past.
            children![PointLight { color: Color::srgb(r, g, b), intensity: 12_000.0, range: 5.0, shadow_maps_enabled: false, ..default() }],
        ));
    }
}

/// Bolts fly straight; they stop in walls, on your raised blade, or in you.
#[allow(clippy::too_many_arguments)]
fn fly_bolts(
    mut commands: Commands,
    time: Res<Time>,
    (world, blocks): (Res<World>, Res<Blocks>),
    player: Res<Player>,
    cam: Single<&Transform, (With<FlyCamera>, Without<Bolt>)>,
    (guard, items): (Res<Guard>, Res<Items>),
    mut bolts: Query<(Entity, &mut Transform, &mut Bolt)>,
    mut hits: MessageWriter<Damage>,
    mut sound: MessageWriter<PlaySound>,
    mut bursts: MessageWriter<Burst>,
) {
    let dt = time.delta_secs().min(0.05);
    for (e, mut tf, mut b) in &mut bolts {
        b.life -= dt;
        let next = tf.translation + b.vel * dt;
        let body = player.pos + Vec3::Y * 0.9;
        let d = next - body;
        if Vec2::new(d.x, d.z).length() < 0.45 && d.y.abs() < 1.0 {
            let ahead = cam.forward().as_vec3();
            if guard.up && ahead_of(ahead, -b.vel, guard.arc(&items)) {
                sound.write(PlaySound::new("clash").speed(1.3));
                bursts.write(Burst::new(next, BurstKind::Sparks, 8));
            } else {
                hits.write(Damage { amount: b.damage, cause: b.cause.into() });
                sound.write(PlaySound::new("hit"));
            }
            commands.entity(e).despawn();
            continue;
        }
        if b.life <= 0.0 || solid(&world, &blocks, BlockPos::from_world(next.to_array())) {
            bursts.write(Burst::new(tf.translation, BurstKind::Smoke, 6));
            commands.entity(e).despawn();
            continue;
        }
        tf.translation = next;
    }
}

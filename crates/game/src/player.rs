//! The player on foot: gravity, jumping, collision with blocks, sprinting,
//! crouching and swimming, plus how the camera rides on top (a weighty
//! head-bob, a dip when you land) and fall damage.
//!
//! F switches between walking and the free-flying camera. The player's state
//! lives in `Player`, separate from the camera, so a server can run the same
//! movement later.

use std::f32::consts::PI;

use bevy::prelude::*;
use voxel::BlockPos;

use crate::blocks::Blocks;
use crate::camera::FlyCamera;
use crate::world::World;

pub const HALF_WIDTH: f32 = 0.3;
pub const HEIGHT: f32 = 1.8;
pub const CROUCH_HEIGHT: f32 = 1.5;
pub const EYE: f32 = 1.62;
pub const CROUCH_EYE: f32 = 1.27;
const GRAVITY: f32 = 30.0;
const JUMP_SPEED: f32 = 9.2;
/// Jumping while swimming against a wall heaves you up out of the water (onto a bank or a low pillar).
const CLIMB_OUT: f32 = 10.5;
const WALK: f32 = 4.4;
const SPRINT: f32 = 6.8;
const CROUCH: f32 = 1.8;
/// Wind (blocks per second) below which it doesn't push you at all.
const WIND_PUSH_FROM: f32 = 10.0;
/// Push in blocks per second for each block per second of wind over `WIND_PUSH_FROM`, at a gust's peak.
const WIND_PUSH: f32 = 0.03;
const SWIM: f32 = 2.6;
/// Speed lost wading through water up to the knee-high top of a full block (by depth).
const WADE_DRAG: f32 = 0.4;
/// Speed lost walking through snow a full block deep (by depth); snow slows a lot.
const SNOW_DRAG: f32 = 0.6;
const MAX_FALL: f32 = 60.0;
/// Landing faster than this hurts (about a 3.5 block drop).
pub const SAFE_LANDING: f32 = 14.0;

pub struct PlayerPlugin;

impl Plugin for PlayerPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(MoveMode::Walk)
            .init_resource::<Player>()
            .init_resource::<Body>()
            .init_resource::<Lift>()
            .add_message::<Damage>()
            .add_systems(
                crate::menu::GameUpdate,
                (
                    toggle_mode,
                    walk.run_if(resource_equals(MoveMode::Walk)).run_if(crate::airship::not_aboard).run_if(crate::rope::not_holding).run_if(crate::boat::not_rowing),
                    ride_camera.run_if(resource_equals(MoveMode::Walk)),
                    follow_fly_camera.run_if(resource_equals(MoveMode::Fly)),
                )
                    .chain()
                    .in_set(PlayerSet)
                    .after(crate::camera::look)
                    .after(crate::camera::fly),
            );
    }
}

/// Movement and camera placement; other systems that need this frame's
/// camera run after it.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct PlayerSet;

#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveMode {
    Walk,
    Fly,
}

/// Something hurt the player in one blow. `survival` decides which health
/// bar it lands on from the cause.
#[derive(Message, Debug, Clone, Copy)]
pub struct Damage {
    pub amount: f32,
    pub cause: DamageCause,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DamageCause {
    /// A short fall: bruises.
    Fall,
    /// A fall from higher than `HEAVY_FALL` blocks: straight to Injuries.
    HeavyFall,
    /// The cold touch of a spirit: wears down Fatigue.
    Chill,
    /// Stabs and arrows: start at Blood and bleed.
    Piercing,
    /// Clubs, fists, falling rocks.
    Blunt,
}

/// A fall from higher than this many blocks goes straight to Injuries.
pub const HEAVY_FALL: f32 = 12.0;

/// How the body's state changes movement, set by `survival` each frame.
#[derive(Resource, Debug, Clone, Copy)]
pub struct Body {
    /// Multiplies walking, running and swimming speed.
    pub speed: f32,
    /// Multiplies fall damage (heavy loads land harder).
    pub fall: f32,
    /// 0..1: lack of air makes the view sway.
    pub dizzy: f32,
    /// 0..1: cold makes the view shiver (`survival::shiver`).
    pub shiver: f32,
    /// No moving at all (dead, or asleep).
    pub frozen: bool,
    /// The Levitation spell: no gravity; Space rises, Ctrl/C sinks.
    pub levitate: bool,
    /// Falling gently (focus ran out while levitating).
    pub feather: bool,
    /// Multiplies jump speed (skills).
    pub jump: f32,
}

/// Something lifting you gently (blocks a second up; 0 = nothing): an astral
/// plane's blue flame (`astral::flames`). Its owner sets it every frame.
#[derive(Resource, Default, Debug, Clone, Copy)]
pub struct Lift(pub f32);

impl Default for Body {
    fn default() -> Self {
        Self { speed: 1.0, fall: 1.0, dizzy: 0.0, shiver: 0.0, frozen: false, levitate: false, feather: false, jump: 1.0 }
    }
}

/// How deep the feet are in water or snow, 0..1 of a block each.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Wading {
    pub water: f32,
    pub snow: f32,
}

impl Wading {
    /// What the feet cell holds: a puddle or snow layer by its level, a water block as a full block.
    pub fn of(def: &voxel::BlockDef, is_water: bool) -> Self {
        let depth = def.level as f32 / 8.0;
        match def.shape {
            _ if is_water => Self { water: 1.0, snow: 0.0 },
            voxel::Shape::Layer if def.translucent => Self { water: depth, snow: 0.0 },
            voxel::Shape::Layer if def.name.starts_with("snow_layer") => Self { water: 0.0, snow: depth },
            _ => Self::default(),
        }
    }

    /// Multiplies walking speed: deeper is slower, snow more than water.
    pub fn drag(self) -> f32 {
        (1.0 - WADE_DRAG * self.water - SNOW_DRAG * self.snow).max(0.3)
    }
}

#[derive(Resource, Debug, Clone)]
pub struct Player {
    /// Centre of the feet.
    pub pos: Vec3,
    pub vel: Vec3,
    pub on_ground: bool,
    pub in_water: bool,
    pub head_in_water: bool,
    /// What the feet stand in when not swimming (puddles, shallow water, snow).
    pub wading: Wading,
    pub crouching: bool,
    pub sprinting: bool,
    /// Eye height, eased between standing and crouching.
    pub eye: f32,
    /// Footstep cycle (radians) and how strongly the head bobs (0..1.5).
    pub bob_phase: f32,
    pub bob: f32,
    /// Landing dip: camera offset (blocks) and its speed, a damped spring.
    pub dip: f32,
    dip_vel: f32,
    /// The world under the player has loaded at least once.
    pub ready: bool,
    pub last_damage: Option<Damage>,
}

impl Default for Player {
    fn default() -> Self {
        Self {
            pos: Vec3::new(0.0, 40.0, 0.0),
            vel: Vec3::ZERO,
            on_ground: false,
            in_water: false,
            head_in_water: false,
            wading: Wading::default(),
            crouching: false,
            sprinting: false,
            eye: EYE,
            bob_phase: 0.0,
            bob: 0.0,
            dip: 0.0,
            dip_vel: 0.0,
            ready: false,
            last_damage: None,
        }
    }
}

impl Player {
    pub fn height(&self) -> f32 {
        if self.crouching { CROUCH_HEIGHT } else { HEIGHT }
    }

    /// Does the player's box overlap this block?
    pub fn overlaps(&self, b: BlockPos) -> bool {
        let (min, max) = (self.pos - Vec3::new(HALF_WIDTH, 0.0, HALF_WIDTH), self.pos + Vec3::new(HALF_WIDTH, self.height(), HALF_WIDTH));
        let (bx, by, bz) = (b.x as f32, b.y as f32, b.z as f32);
        min.x < bx + 1.0 && max.x > bx && min.y < by + 1.0 && max.y > by && min.z < bz + 1.0 && max.z > bz
    }
}

fn toggle_mode(keys: Res<ButtonInput<KeyCode>>, mut mode: ResMut<MoveMode>, mut player: ResMut<Player>) {
    if keys.just_pressed(crate::controls::key(crate::controls::Action::Fly)) {
        *mode = match *mode {
            MoveMode::Walk => MoveMode::Fly,
            MoveMode::Fly => MoveMode::Walk,
        };
        player.vel = Vec3::ZERO;
        info!("movement: {:?}", *mode);
    }
}

/// What the world is like at a block, for movement.
#[derive(Clone, Copy, PartialEq)]
enum Cell {
    Open,
    Water,
    Solid,
    /// Not loaded yet: treated as solid so nobody falls out of the world.
    Unknown,
}

fn cell(world: &World, blocks: &Blocks, p: BlockPos, water: Option<voxel::BlockId>) -> Cell {
    match world.block(p) {
        None => Cell::Unknown,
        Some(b) if Some(b) == water || is_liquid(blocks.registry.get(b)) => Cell::Water,
        Some(b) if blocks.registry.get(b).solid => Cell::Solid,
        Some(_) => Cell::Open,
    }
}

/// A full block of water of any kind (`water`, the Flooded Crypt's `foul_water`): see-through, not solid, a cube.
pub fn is_liquid(def: &voxel::BlockDef) -> bool {
    def.translucent && !def.solid && def.shape == voxel::Shape::Cube
}

/// Blocks overlapped by a box.
pub(crate) fn blocks_in(min: Vec3, max: Vec3) -> impl Iterator<Item = BlockPos> {
    let (a, b) = (min.floor().as_ivec3(), (max - Vec3::splat(1e-4)).floor().as_ivec3());
    (a.y..=b.y).flat_map(move |y| (a.z..=b.z).flat_map(move |z| (a.x..=b.x).map(move |x| BlockPos::new(x, y, z))))
}

/// How high you stand on a block, 0..1 of its cell; `None` = you pass through it.
/// Solid blocks are whole; dug-down soil (`dirt_layer_6`, `sand_layer_2`, ...) is
/// as high as its level. Snow layers, puddles, oil and plates stay walk-through.
pub fn stand_height(def: &voxel::BlockDef) -> Option<f32> {
    if def.solid {
        return Some(1.0);
    }
    let firm_layer = def.shape == voxel::Shape::Layer
        && !def.translucent
        && def.hardness > 0.0
        && !def.name.starts_with("snow_layer");
    firm_layer.then(|| def.level as f32 / 8.0)
}

/// Does the player's box (feet at `pos`) overlap any block, by its real shape (`collide`)?
fn hits(world: &World, blocks: &Blocks, pos: Vec3, height: f32) -> bool {
    crate::collide::hits_body(&crate::collide::world_boxes(world, blocks), pos, HALF_WIDTH, height)
}

/// Highest ledge (in blocks) you walk up without jumping: a dug-down layer's edge.
const STEP_UP: f32 = 0.5;

/// Move along one axis, stopping flush against blocks. Returns true if blocked.
pub(crate) fn move_axis(world: &World, blocks: &Blocks, p: &mut Player, axis: usize, amount: f32) -> bool {
    let height = p.height();
    crate::collide::slide(&crate::collide::world_boxes(world, blocks), &mut p.pos, HALF_WIDTH, height, axis, amount)
}

#[allow(clippy::too_many_arguments)]
/// How much what you stand in holds you back (brush, `slows` in blocks.ron): the slowest of the cells.
fn brush(world: &World, blocks: &Blocks, cells: [BlockPos; 2]) -> f32 {
    cells.iter().filter_map(|c| world.block(*c)).map(|b| blocks.registry.get(b).slows).fold(1.0, f32::min)
}

/// Speed kept while you swing a weapon (or it bounces back off a guard):
/// cuts have weight.
pub const ATTACK_SLOW: f32 = 0.5;

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn walk(
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    world: Res<World>,
    blocks: Res<Blocks>,
    cam: Query<&FlyCamera>,
    body: Res<Body>,
    (wind, menus, anim, lift, reeling): (Res<crate::wind::Wind>, Res<crate::camera::Menus>, Res<crate::interact::HandAnim>, Res<Lift>, Res<crate::combat::stagger::Stagger>),
    tide: Res<crate::astral::sea::Tide>,
    mut player: ResMut<Player>,
    mut damage: MessageWriter<Damage>,
) {
    let Ok(look) = cam.single() else { return };
    if body.frozen || menus.still {
        player.vel = Vec3::ZERO;
        player.sprinting = false;
        return;
    }
    let p = &mut *player;
    let water = blocks.registry.id("water");
    let feet = BlockPos::from_world(p.pos.to_array());
    // Wait until the ground under the player has loaded.
    if !p.ready {
        let below = BlockPos::new(feet.x, feet.y - 1, feet.z);
        if world.block(below).is_none() || world.block(feet).is_none() {
            return;
        }
        p.ready = true;
        // Just arrived (start, respawn, a load): never inside a block, partial ones included.
        p.pos = crate::collide::fit_in(&world, &blocks, p.pos, HALF_WIDTH, HEIGHT);
    }
    let dt = time.delta_secs().min(0.1);

    // Where the body is.
    let mid = BlockPos::from_world((p.pos + Vec3::Y * 0.4).to_array());
    let head = BlockPos::from_world((p.pos + Vec3::Y * p.eye).to_array());
    // The Flooded Crypt's tide is water too, wherever it's over open cells.
    let wet = |at: BlockPos, y: f32| match cell(&world, &blocks, at, water) {
        Cell::Water => true,
        Cell::Open => tide.water_at(Vec3::new(p.pos.x, y, p.pos.z)),
        _ => false,
    };
    p.in_water = wet(mid, p.pos.y + 0.4);
    p.head_in_water = wet(head, p.pos.y + p.eye);
    p.wading = match world.block(feet) {
        Some(b) if !p.in_water => Wading::of(blocks.registry.get(b), Some(b) == water),
        _ => Wading::default(),
    };

    // Crouch (and stand back up only if there's room).
    let crouch = crate::controls::key(crate::controls::Action::Crouch);
    // C crouches too while Ctrl is the crouch key.
    let want_crouch = keys.pressed(crouch) || (crouch == KeyCode::ControlLeft && keys.pressed(KeyCode::KeyC));
    if want_crouch {
        p.crouching = true;
    } else if p.crouching && !hits(&world, &blocks, p.pos, HEIGHT) {
        p.crouching = false;
    }
    let target_eye = if p.crouching { CROUCH_EYE } else { EYE };
    p.eye += (target_eye - p.eye) * (1.0 - (-dt * 14.0).exp());

    // Wanted direction on the ground plane.
    let (sy, cy) = look.yaw.sin_cos();
    let forward = Vec3::new(-sy, 0.0, -cy);
    let right = Vec3::new(cy, 0.0, -sy);
    let mut wish = Vec3::ZERO;
    if keys.pressed(crate::controls::key(crate::controls::Action::Forward)) { wish += forward; }
    if keys.pressed(crate::controls::key(crate::controls::Action::Back)) { wish -= forward; }
    if keys.pressed(crate::controls::key(crate::controls::Action::Right)) { wish += right; }
    if keys.pressed(crate::controls::key(crate::controls::Action::Left)) { wish -= right; }
    let wish = wish.normalize_or_zero();
    // Stepping into a cut (`HandAnim::lunge`): carried forward, on the ground.
    let lunging = anim.lunge.0 > 0.0 && p.on_ground && !p.in_water;
    p.sprinting = keys.pressed(crate::controls::key(crate::controls::Action::Sprint)) && keys.pressed(crate::controls::key(crate::controls::Action::Forward)) && !p.crouching;
    let speed = if p.in_water {
        SWIM
    } else if p.crouching {
        CROUCH
    } else if p.sprinting {
        SPRINT
    } else {
        WALK
    } * body.speed
        * if anim.attacking() && !lunging { ATTACK_SLOW } else { 1.0 }
        * if reeling.locked() { crate::combat::stagger::STAGGER_SLOW } else { 1.0 }
        * brush(&world, &blocks, [feet, mid])
        * p.wading.drag();
    // Quick to start and stop on the ground; little control in the air.
    let accel = if p.on_ground { 45.0 } else if p.in_water { 12.0 } else { 9.0 };
    let horiz = Vec2::new(p.vel.x, p.vel.z);
    // Strong wind nudges you when nothing overhead shelters you: a little in a
    // steady wind, more while a gust blows (`wind::gust_shape`).
    let gust = (wind.speed - WIND_PUSH_FROM).max(0.0) * WIND_PUSH * (0.25 + 0.75 * wind.gust);
    let sheltered = gust == 0.0
        || p.in_water
        || (2..26).any(|dy| matches!(cell(&world, &blocks, BlockPos::new(feet.x, feet.y + dy, feet.z), water), Cell::Solid | Cell::Unknown));
    let push = if sheltered { Vec2::ZERO } else { wind.dir() * gust };
    let target = Vec2::new(wish.x, wish.z) * speed + push;
    let new = horiz.move_towards(target, accel * dt);
    // The step into a cut sets the pace outright (forwards, keeping any sideways step).
    let new = if lunging { Vec2::new(forward.x, forward.z) * anim.lunge.1 + Vec2::new(wish.x, wish.z) * speed * ATTACK_SLOW * 0.5 } else { new };
    p.vel.x = new.x;
    p.vel.z = new.y;

    // Vertical.
    let jump = keys.pressed(crate::controls::key(crate::controls::Action::Jump));
    if p.in_water {
        // Float, sink slowly, swim up with Space.
        p.vel.y -= GRAVITY * 0.25 * dt;
        p.vel.y *= 1.0 - (dt * 3.0).min(1.0);
        if jump {
            p.vel.y = p.vel.y.max(3.8);
        }
    } else if lift.0 > 0.0 {
        // Borne up slowly, whatever the keys say.
        p.vel.y += (lift.0 - p.vel.y) * (dt * 2.5).min(1.0);
    } else if body.levitate {
        let up = if jump {
            crate::progress::LEVITATE_UP
        } else if want_crouch {
            -crate::progress::LEVITATE_DOWN
        } else {
            0.0
        };
        p.vel.y += (up - p.vel.y) * (dt * 4.0).min(1.0);
    } else {
        let max_fall = if body.feather { 5.0 } else { MAX_FALL };
        p.vel.y = (p.vel.y - GRAVITY * dt).max(-max_fall);
        if jump && p.on_ground {
            p.vel.y = JUMP_SPEED * body.jump;
        }
    }

    // Move in small steps so a fast fall can't pass through a block.
    let travel = p.vel * dt;
    let steps = (travel.abs().max_element() / 0.4).ceil().max(1.0) as usize;
    let was_on_ground = p.on_ground;
    let fall_speed = -p.vel.y;
    p.on_ground = false;
    for _ in 0..steps {
        let step = travel / steps as f32;
        if move_axis(&world, &blocks, p, 1, step.y) {
            if step.y < 0.0 {
                p.on_ground = true;
            }
            p.vel.y = 0.0;
        }
        for axis in [0, 2] {
            let before = p.pos;
            if move_axis(&world, &blocks, p, axis, step[axis]) {
                // A low ledge (the edge of dug-down soil): walk up onto it.
                let mut ahead = before;
                ahead[axis] += step[axis];
                match crate::collide::step_up(&crate::collide::world_boxes(&world, &blocks), ahead, HALF_WIDTH, p.height(), STEP_UP).filter(|_| was_on_ground && !p.in_water) {
                    Some(y) => p.pos = Vec3::new(ahead.x, y, ahead.z),
                    None => p.vel[axis] = 0.0,
                }
                if p.in_water && jump {
                    p.vel.y = p.vel.y.max(CLIMB_OUT);
                }
            }
            // Crouching on solid ground: don't step off an edge.
            if p.crouching && was_on_ground && !p.in_water {
                let below = p.pos - Vec3::Y * 0.1;
                if !hits(&world, &blocks, below, 0.05) {
                    p.pos = before;
                    p.vel[axis] = 0.0;
                }
            }
        }
    }
    // The world's ceiling: nothing can rise past it (levitation included).
    let top = worldgen::WORLD_CEILING as f32 - p.height();
    if p.pos.y > top {
        p.pos.y = top;
        p.vel.y = p.vel.y.min(0.0);
    }

    // Fell off the island into the void: that's the end.
    let floor = worldgen::WORLD_FLOOR as f32;
    if p.pos.y < floor {
        p.pos.y = floor;
        p.vel = Vec3::ZERO;
        damage.write(Damage { amount: 1000.0, cause: DamageCause::HeavyFall });
    }

    // Still standing on something?
    if !p.on_ground && p.vel.y <= 0.0 && hits(&world, &blocks, p.pos - Vec3::Y * 0.02, 0.01) {
        p.on_ground = true;
    }

    // Landing: dip the camera, and hurt on a long fall (water breaks the fall).
    if p.on_ground && !was_on_ground && fall_speed > 3.0 {
        p.dip_vel -= fall_speed * 0.045;
        if fall_speed > SAFE_LANDING && !p.in_water {
            // v^2 = 2 g h
            let height = fall_speed * fall_speed / (2.0 * GRAVITY);
            let cause = if height > HEAVY_FALL { DamageCause::HeavyFall } else { DamageCause::Fall };
            let d = Damage { amount: (fall_speed - SAFE_LANDING) * 1.6 * body.fall, cause };
            p.last_damage = Some(d);
            damage.write(d);
            info!("fall damage {:.1} (landed at {:.1} blocks/s)", d.amount, fall_speed);
        }
    }

    // Head-bob: a footfall every ~1.7 blocks, sharper and heavier when sprinting.
    let ground_speed = Vec2::new(p.vel.x, p.vel.z).length();
    let target_bob = if p.on_ground { (ground_speed / WALK).min(1.5) } else { 0.0 };
    p.bob += (target_bob - p.bob) * (1.0 - (-dt * 8.0).exp());
    p.bob_phase = (p.bob_phase + dt * ground_speed / 1.7 * PI) % (PI * 4.0);
    // Landing dip spring.
    let acc = -140.0 * p.dip - 15.0 * p.dip_vel;
    p.dip_vel += acc * dt;
    p.dip = (p.dip + p.dip_vel * dt).clamp(-0.6, 0.2);
}

/// Put the camera at the player's eyes, with bob, sway and landing dip.
fn ride_camera(time: Res<Time>, player: Res<Player>, body: Res<Body>, kick: Option<Res<crate::combat::feel::Kick>>, reeling: Option<Res<crate::combat::stagger::Stagger>>, mut cam: Query<(&mut Transform, &FlyCamera)>) {
    let Ok((mut tf, look)) = cam.single_mut() else { return };
    let p = &*player;
    let (s, b) = (p.bob_phase.sin(), p.bob);
    // Down on each footfall (|sin|), side to side once per two steps.
    let bob_y = -(s.abs()) * 0.075 * b;
    let sway = (p.bob_phase * 0.5).sin() * 0.04 * b;
    // Short of air: a slow drunken lean.
    let t = time.elapsed_secs();
    let dizzy_roll = (t * 0.9).sin() * 0.09 * body.dizzy;
    let dizzy_yaw = (t * 0.6).sin() * 0.05 * body.dizzy;
    let (kick_pitch, kick_roll, kick_yaw) = kick.map_or((0.0, 0.0, 0.0), |k| (k.pitch + k.jolt.x, k.roll, k.yaw + k.jolt.y));
    // Staggered: thrown back, reeling, knees buckling.
    let (reel_pitch, reel_yaw, reel_roll, reel_drop) = reeling.map_or((0.0, 0.0, 0.0, 0.0), |s| crate::combat::stagger::view(&s));
    let (kick_pitch, kick_roll, kick_yaw) = (kick_pitch + reel_pitch, kick_roll + reel_roll, kick_yaw + reel_yaw);
    // Cold: quick trembling.
    let (shiver_pitch, shiver_yaw, shiver_roll) = crate::survival::shiver::offset(t, body.shiver);
    let kick_pitch = kick_pitch + shiver_pitch;
    let dizzy_yaw = dizzy_yaw + shiver_yaw + kick_yaw;
    let roll = (p.bob_phase * 0.5).sin() * 0.012 * b + dizzy_roll + kick_roll + shiver_roll;
    // Landing nods the view down with the dip, then it springs back.
    let land_nod = p.dip * 0.15;
    let rotation = Quat::from_euler(EulerRot::YXZ, look.yaw + dizzy_yaw, look.pitch + s.abs() * 0.006 * b + kick_pitch + land_nod, roll);
    let right = rotation * Vec3::X;
    tf.translation = p.pos + Vec3::Y * (p.eye + bob_y + p.dip + reel_drop) + Vec3::new(right.x, 0.0, right.z) * sway;
    tf.rotation = rotation;
}

/// In free-fly mode the player's body goes where the camera goes.
fn follow_fly_camera(mut player: ResMut<Player>, cam: Query<&Transform, With<FlyCamera>>) {
    if let Ok(tf) = cam.single() {
        player.pos = tf.translation - Vec3::Y * player.eye;
        player.on_ground = false;
        player.bob = 0.0;
        player.dip = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wading_and_snow_slow_you_by_depth() {
        let tiles = voxel::TileSheet::from_ron(include_str!("../../../assets/textures/blocks.ron")).unwrap();
        let reg = voxel::BlockRegistry::from_ron(include_str!("../../../assets/data/blocks.ron"), &tiles).unwrap();
        let of = |n: &str| Wading::of(reg.get(reg.expect(n)), n == "water");
        assert_eq!(of("air").drag(), 1.0);
        assert_eq!(of("tall_grass").drag(), 1.0);
        assert!(of("puddle_2").drag() > of("puddle_6").drag(), "deeper water is slower");
        assert!(of("puddle_6").drag() > of("water").drag());
        assert!(of("snow_layer_2").drag() > of("snow_layer_6+fern").drag(), "deeper snow is slower");
        assert!(of("snow_layer_4").drag() < of("puddle_4").drag(), "snow slows more than water");
        assert!(of("snow_layer_7").drag() >= 0.3);
    }

    #[test]
    fn dug_soil_is_as_high_as_its_level() {
        let tiles = voxel::TileSheet::from_ron(include_str!("../../../assets/textures/blocks.ron")).unwrap();
        let reg = voxel::BlockRegistry::from_ron(include_str!("../../../assets/data/blocks.ron"), &tiles).unwrap();
        let h = |n: &str| stand_height(reg.get(reg.expect(n)));
        assert_eq!(h("dirt"), Some(1.0));
        assert_eq!(h("dirt_layer_6"), Some(0.75));
        assert_eq!(h("dirt_layer_4"), Some(0.5));
        assert_eq!(h("dirt_layer_2"), Some(0.25));
        assert_eq!(h("sand_layer_2"), Some(0.25));
        assert_eq!(h("air"), None);
        assert_eq!(h("snow_layer_4"), None, "snow is waded through");
        assert_eq!(h("puddle_4"), None);
        assert_eq!(h("pressure_plate"), None);
        assert_eq!(h("tall_grass"), None);
    }

    #[test]
    fn box_overlap() {
        let p = Player { pos: Vec3::new(0.5, 10.0, 0.5), ..default() };
        assert!(p.overlaps(BlockPos::new(0, 10, 0)));
        assert!(p.overlaps(BlockPos::new(0, 11, 0)));
        assert!(!p.overlaps(BlockPos::new(0, 12, 0)));
        assert!(!p.overlaps(BlockPos::new(0, 9, 0)));
        assert!(!p.overlaps(BlockPos::new(1, 10, 0)));
    }

    #[test]
    fn box_covers_the_right_blocks() {
        let n = blocks_in(Vec3::new(0.2, 0.0, 0.2), Vec3::new(0.8, 1.8, 0.8)).count();
        assert_eq!(n, 2);
        let n = blocks_in(Vec3::new(-0.3, 0.0, -0.3), Vec3::new(0.3, 1.8, 0.3)).count();
        assert_eq!(n, 8);
    }

    #[test]
    fn safe_landing_is_a_few_blocks() {
        // v^2 = 2 g h
        let h = SAFE_LANDING * SAFE_LANDING / (2.0 * GRAVITY);
        assert!((3.0..4.5).contains(&h), "{h}");
        let jump = JUMP_SPEED * JUMP_SPEED / (2.0 * GRAVITY);
        assert!((1.1..1.6).contains(&jump), "jump {jump}");
    }
}

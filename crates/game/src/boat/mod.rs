//! Boats: a rowboat you make at the Carpentry Station (items.ron `boat`,
//! numbers in machines.ron `boat`), handled like the airship. Hold it and
//! right click open water: it is set down there, bow the way you look. Right
//! click it (or E looking at it) to sit at the oars: W / S row ahead and
//! astern, A / D turn, the mouse still looks around; E steps off onto the
//! nearest dry ground (or over the side into the water). It stays on the
//! water (`sail`, pure, shared with the ghost ships) and rides the level as it
//! rises and falls. Crouch and right click it with an empty hand (not aboard)
//! to take it back as the `boat` item. Saved to `boats.ron`.

pub mod sail;

use bevy::input::keyboard::KeyCode;
use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};
use serde::{Deserialize, Serialize};
use voxel::BlockPos;

use crate::airship::MachineBook;
use crate::blocks::Blocks;
use crate::camera::{FlyCamera, Menus};
use crate::interact::{ray_box, Target, Wielded, REACH};
use crate::inventory::Inventory;
use crate::items::{ItemKind, Items};
use crate::notice::Notice;
use crate::player::{Body, MoveMode, Player};
use crate::save::SaveDir;
use crate::world::World;
use sail::{Helm, Hull, Vessel};

/// The rowboat's footprint on the water.
pub const HULL: Hull = Hull { half: Vec2::new(0.75, 1.9) };
/// How deep the hull sits under the water line, and how high its sides stand over it.
const DRAFT: f32 = 0.4;
const FREEBOARD: f32 = 0.35;
/// Where you sit (feet, boat frame): on the stern thwart, low in the hull.
const SEAT: Vec3 = Vec3::new(0.0, -0.3, 0.7);
/// How high over a water block its surface shows.
pub const SURFACE: f32 = 0.9;

pub struct BoatPlugin;

impl Plugin for BoatPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Boats>()
            .init_resource::<BoatAim>()
            .init_resource::<RaisedWater>()
            .add_systems(crate::menu::GameUpdate, (raise_with_tide, sync_raised).chain().before(row))
            .add_systems(crate::menu::GameStartup, (water_table, load_boats))
            .add_systems(crate::menu::GameUpdate, row.after(crate::camera::look).before(crate::player::PlayerSet))
            .add_systems(
                crate::menu::GameUpdate,
                (aim, board, set_down, pick_up, save_boats).chain().after(crate::player::PlayerSet).before(crate::interact::InteractSet),
            )
            .add_systems(crate::menu::GameUpdate, draw_boats.after(row))
            .add_systems(Last, save_on_exit.run_if(crate::menu::in_game));
    }
}

/// Which blocks are open water a hull floats on: full blocks named `water`
/// or ending in `_water` (the Flooded Crypt's poisoned water too).
#[derive(Resource, Default)]
pub struct Water {
    table: Vec<bool>,
    /// `RaisedWater` this frame.
    raised: Option<f32>,
}

impl Water {
    pub fn is(&self, b: voxel::BlockId) -> bool {
        self.table.get(b.0 as usize).copied().unwrap_or(false)
    }
}

/// Is this block water a boat floats on?
pub fn is_water_block(d: &voxel::BlockDef) -> bool {
    (d.name == "water" || d.name.ends_with("_water")) && !d.solid && d.shape == voxel::Shape::Cube
}

/// Water raised over the blocks without being blocks (the Flooded Crypt's
/// tide): the world height of its top now, if any. Hulls over water blocks
/// float up on it. Whoever raises the water keeps this up to date.
#[derive(Resource, Default, Debug, Clone, Copy)]
pub struct RaisedWater(pub Option<f32>);

/// How far over the water blocks raised water may stand and still lift a hull.
const RAISED_MOST: f32 = 6.0;

fn water_table(mut commands: Commands, blocks: Res<Blocks>) {
    commands.insert_resource(Water { table: blocks.registry.iter().map(|(_, d)| is_water_block(d)).collect(), raised: None });
}

/// The Flooded Crypt's tide is raised water: hulls ride up on it.
fn raise_with_tide(tide: Res<crate::astral::sea::Tide>, mut raised: ResMut<RaisedWater>) {
    if raised.0 != tide.level {
        raised.0 = tide.level;
    }
}

fn sync_raised(raised: Res<RaisedWater>, water: Option<ResMut<Water>>) {
    if let Some(mut w) = water
        && w.raised != raised.0
    {
        w.raised = raised.0;
    }
}

/// The top of the water in a column near a height (within a couple of
/// blocks up and three down), if it's open water there: a water block with
/// something neither water nor solid over it. Unloaded ground has none.
pub fn surface<'a>(world: &'a World, blocks: &'a Blocks, water: &'a Water) -> impl Fn(i32, i32, f32) -> Option<f32> + 'a {
    let raised = water.raised;
    move |x, z, near| {
        let top = near.floor() as i32 + 2;
        // Riding raised water, the blocks' top may be that much further down.
        let deep = if raised.is_some() { 5 + RAISED_MOST as i32 } else { 5 };
        for y in (top - deep..=top).rev() {
            let b = world.block(BlockPos::new(x, y, z))?;
            if water.is(b) {
                let above = world.block(BlockPos::new(x, y + 1, z))?;
                let open = !water.is(above) && !blocks.registry.get(above).solid;
                let s = y as f32 + SURFACE;
                let top = match raised {
                    Some(r) if r > s && r - s <= RAISED_MOST => r,
                    _ => s,
                };
                return open.then_some(top);
            }
            if blocks.registry.get(b).solid {
                return None;
            }
        }
        None
    }
}

/// Every boat in the world, and the one you sit in.
#[derive(Resource, Debug, Default)]
pub struct Boats {
    pub boats: Vec<Vessel>,
    pub aboard: Option<usize>,
    /// How far through its stroke each boat's oars are (radians).
    stroke: Vec<f32>,
}

/// Walking is off while you're at the oars (`player::walk`).
pub fn not_rowing(boats: Option<Res<Boats>>) -> bool {
    boats.is_none_or(|b| b.aboard.is_none())
}

/// The boat in front of you within reach, and how far its box is.
#[derive(Resource, Debug, Default)]
pub struct BoatAim(pub Option<(usize, f32)>);

#[derive(Debug, Default, Serialize, Deserialize)]
struct Saved {
    boats: Vec<((f32, f32, f32), f32)>,
    #[serde(default)]
    aboard: Option<usize>,
}

fn load_boats(mut commands: Commands, dir: Res<SaveDir>) {
    let mut boats = Boats::default();
    if !crate::save::screenshot_run()
        && let Ok(text) = std::fs::read_to_string(dir.file("boats.ron"))
    {
        match ron::from_str::<Saved>(&text) {
            Ok(s) => {
                boats.boats = s.boats.iter().map(|(p, yaw)| Vessel::new(Vec3::new(p.0, p.1, p.2), *yaw)).collect();
                boats.aboard = s.aboard.filter(|i| *i < boats.boats.len());
            }
            Err(e) => warn!("boats.ron: {e}"),
        }
    }
    commands.insert_resource(boats);
}

fn store(dir: &SaveDir, boats: &Boats) {
    let saved = Saved { boats: boats.boats.iter().map(|b| ((b.pos.x, b.pos.y, b.pos.z), b.yaw)).collect(), aboard: boats.aboard };
    match ron::ser::to_string_pretty(&saved, ron::ser::PrettyConfig::default()) {
        Ok(text) => {
            if let Err(e) = std::fs::write(dir.file("boats.ron"), text) {
                warn!("saving boats.ron: {e}");
            }
        }
        Err(e) => warn!("boats.ron: {e}"),
    }
}

/// Saved when a boat is set down, picked up or boarded, and every few seconds while you row.
fn save_boats(time: Res<Time>, dir: Res<SaveDir>, boats: Res<Boats>, mut wait: Local<f32>, mut last: Local<(usize, Option<usize>)>) {
    if crate::save::screenshot_run() || boats.is_added() {
        return;
    }
    *wait -= time.delta_secs();
    let key = (boats.boats.len(), boats.aboard);
    if key != *last || (boats.aboard.is_some() && *wait <= 0.0) {
        *last = key;
        *wait = 5.0;
        store(&dir, &boats);
    }
}

fn save_on_exit(mut exit: MessageReader<AppExit>, dir: Res<SaveDir>, boats: Res<Boats>) {
    if exit.read().next().is_some() && !crate::save::screenshot_run() {
        store(&dir, &boats);
    }
}

/// Row the boat you sit in and keep you on its seat; boats nobody rows drift
/// to a stop but still ride the water's level.
#[allow(clippy::too_many_arguments)]
fn row(
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    (menus, body, mode): (Res<Menus>, Res<Body>, Res<MoveMode>),
    book: Option<Res<MachineBook>>,
    (world, blocks, water): (Res<World>, Res<Blocks>, Option<Res<Water>>),
    mut boats: ResMut<Boats>,
    mut player: ResMut<Player>,
    mut cam: Single<&mut FlyCamera>,
) {
    let (Some(book), Some(water)) = (book, water) else { return };
    if *mode == MoveMode::Fly {
        boats.aboard = None;
    }
    let dt = time.delta_secs().min(0.1);
    let surface = surface(&world, &blocks, &water);
    let aboard = boats.aboard;
    let n = boats.boats.len();
    boats.stroke.resize(n, 0.0);
    for i in 0..n {
        let mut h = Helm::default();
        if aboard == Some(i) && !menus.open && !menus.still && !body.frozen {
            let axis = |plus: bool, minus: bool| (plus as i32 - minus as i32) as f32;
            use crate::controls::{key, Action};
            h.ahead = axis(keys.pressed(key(Action::Forward)), keys.pressed(key(Action::Back)));
            h.turn = axis(keys.pressed(key(Action::Left)), keys.pressed(key(Action::Right)));
        }
        let b = &mut boats.boats[i];
        let before = b.yaw;
        sail::step(b, h, &book.0.boat, HULL, dt, &surface);
        let (yaw, pull) = (b.yaw - before, h.ahead.abs().max(h.turn.abs() * 0.6));
        boats.stroke[i] = (boats.stroke[i] + pull * 5.0 * dt) % std::f32::consts::TAU;
        if aboard == Some(i) {
            // You turn with the boat.
            cam.yaw += yaw;
            let b = boats.boats[i];
            let p = &mut *player;
            p.pos = b.to_world(SEAT);
            p.vel = Vec3::ZERO;
            p.on_ground = true;
            p.in_water = false;
            p.head_in_water = false;
            p.crouching = true;
            p.sprinting = false;
            p.bob = 0.0;
            p.ready = true;
        }
    }
}

/// Which boat the view points at, within reach.
fn aim(cam: Single<&Transform, With<FlyCamera>>, boats: Res<Boats>, mut aimed: ResMut<BoatAim>) {
    aimed.0 = None;
    if boats.aboard.is_some() {
        return;
    }
    let (o, d) = (cam.translation, cam.forward().as_vec3());
    aimed.0 = boats
        .boats
        .iter()
        .enumerate()
        .filter_map(|(i, b)| {
            let inv = b.rotation().inverse();
            let (lo, ld) = (inv * (o - b.pos), inv * d);
            let half = Vec3::new(HULL.half.x, 0.0, HULL.half.y);
            ray_box(lo, ld, Vec3::new(-half.x, -DRAFT, -half.z), Vec3::new(half.x, FREEBOARD, half.z)).filter(|t| *t <= REACH).map(|t| (i, t))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1));
}

/// Where you land stepping out of a boat: the nearest dry spot beside it with
/// room to stand (ground under, two open blocks over), else in the water over
/// its side.
fn landing(world: &World, blocks: &Blocks, water: &Water, b: Vessel) -> Vec3 {
    let solid = |x: i32, y: i32, z: i32| world.block(BlockPos::new(x, y, z)).is_none_or(|id| blocks.registry.get(id).solid);
    let wet = |x: i32, y: i32, z: i32| world.block(BlockPos::new(x, y, z)).is_some_and(|id| water.is(id));
    let base = b.pos.y.floor() as i32;
    let mut best: Option<(f32, Vec3)> = None;
    for dx in -4..=4 {
        for dz in -4..=4 {
            let (x, z) = (b.pos.x.floor() as i32 + dx, b.pos.z.floor() as i32 + dz);
            for y in base - 1..=base + 2 {
                if solid(x, y - 1, z) && !solid(x, y, z) && !solid(x, y + 1, z) && !wet(x, y, z) {
                    let at = Vec3::new(x as f32 + 0.5, y as f32, z as f32 + 0.5);
                    let d = at.distance(b.pos);
                    if best.is_none_or(|(bd, _)| d < bd) {
                        best = Some((d, at));
                    }
                }
            }
        }
    }
    best.map_or(b.to_world(Vec3::new(HULL.half.x + 0.7, -0.5, 0.0)), |(_, at)| at)
}

/// Right click a boat (or E looking at it) to sit at its oars; E steps off.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn board(
    mouse: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    cursor: Single<&CursorOptions, With<PrimaryWindow>>,
    (menus, body): (Res<Menus>, Res<Body>),
    (aimed, target, cam, wielded): (Res<BoatAim>, Res<Target>, Single<&Transform, With<FlyCamera>>, Res<Wielded>),
    (world, blocks, water): (Res<World>, Res<Blocks>, Option<Res<Water>>),
    mut mode: ResMut<MoveMode>,
    mut boats: ResMut<Boats>,
    mut player: ResMut<Player>,
    mut toast: MessageWriter<Notice>,
) {
    if cursor.grab_mode == CursorGrabMode::None || menus.open || body.frozen {
        return;
    }
    let use_key = crate::controls::key(crate::controls::Action::Use);
    if let Some(i) = boats.aboard {
        if keys.just_pressed(use_key) {
            boats.aboard = None;
            if let Some(w) = water {
                player.pos = landing(&world, &blocks, &w, boats.boats[i]);
            }
            player.vel = Vec3::ZERO;
            player.on_ground = false;
            player.crouching = false;
            toast.write(Notice::info("You step out of the boat"));
        }
        return;
    }
    let Some((i, dist)) = aimed.0 else { return };
    // A block nearer than the boat takes the click.
    let block_dist = target.hit.and_then(|h| {
        let min = Vec3::new(h.block.x as f32, h.block.y as f32, h.block.z as f32);
        ray_box(cam.translation, cam.forward().as_vec3(), min, min + Vec3::ONE)
    });
    if block_dist.is_some_and(|b| b < dist) || (player.crouching && wielded.0.is_none()) {
        return;
    }
    if mouse.just_pressed(MouseButton::Right) || keys.just_pressed(use_key) {
        *mode = MoveMode::Walk;
        boats.aboard = Some(i);
        toast.write(Notice::info("W / S to row, A / D to turn, E to step out"));
    }
}

/// Right click open water with a boat in hand: set it down there.
#[allow(clippy::too_many_arguments)]
fn set_down(
    mouse: Res<ButtonInput<MouseButton>>,
    cursor: Single<&CursorOptions, With<PrimaryWindow>>,
    menus: Res<Menus>,
    (wielded, items, aimed): (Res<Wielded>, Res<Items>, Res<BoatAim>),
    cam: Single<(&Transform, &FlyCamera)>,
    (world, blocks, water): (Res<World>, Res<Blocks>, Option<Res<Water>>),
    mut inv: ResMut<Inventory>,
    mut boats: ResMut<Boats>,
    mut toast: MessageWriter<Notice>,
) {
    if !mouse.just_pressed(MouseButton::Right) || cursor.grab_mode == CursorGrabMode::None || menus.open || boats.aboard.is_some() || aimed.0.is_some() {
        return;
    }
    let (Some(item), Some(water)) = (wielded.0, water) else { return };
    let ItemKind::Machine(machine) = &items.get(item).kind else { return };
    if machine != "boat" {
        return;
    }
    let (tf, fly) = *cam;
    // The first water or solid block you look at.
    let hit = voxel::raycast::raycast(tf.translation.to_array(), tf.forward().as_vec3().to_array(), REACH + 2.0, |p: BlockPos| {
        world.block(p).is_some_and(|b| water.is(b) || blocks.registry.get(b).solid)
    });
    let surface = surface(&world, &blocks, &water);
    let spot = hit.filter(|h| world.block(h.block).is_some_and(|b| water.is(b))).and_then(|h| {
        surface(h.block.x, h.block.z, h.block.y as f32 + 0.5).map(|s| Vec3::new(h.block.x as f32 + 0.5, s, h.block.z as f32 + 0.5))
    });
    let Some(at) = spot else {
        toast.write(Notice::info("Set the boat down on open water"));
        return;
    };
    if !sail::afloat(at, fly.yaw, HULL, &surface) {
        toast.write(Notice::info("Not enough open water here for the boat"));
        return;
    }
    if !inv.take(item, 1) {
        return;
    }
    boats.boats.push(Vessel::new(at, fly.yaw));
    toast.write(Notice::info("Boat set down. Right click it to row"));
}

/// Crouch and right click a boat with an empty hand: back into your pockets.
#[allow(clippy::too_many_arguments)]
fn pick_up(
    mouse: Res<ButtonInput<MouseButton>>,
    cursor: Single<&CursorOptions, With<PrimaryWindow>>,
    menus: Res<Menus>,
    (aimed, wielded, items): (Res<BoatAim>, Res<Wielded>, Res<Items>),
    player: Res<Player>,
    mut inv: ResMut<Inventory>,
    mut boats: ResMut<Boats>,
    mut toast: MessageWriter<Notice>,
) {
    if !mouse.just_pressed(MouseButton::Right) || cursor.grab_mode == CursorGrabMode::None || menus.open || !player.crouching || wielded.0.is_some() || boats.aboard.is_some() {
        return;
    }
    let (Some((i, _)), Some(item)) = (aimed.0, items.id("boat")) else { return };
    if inv.add(&items, crate::inventory::grid::Stack::new(item, 1)).is_some() {
        toast.write(Notice::info("No room in your pockets for the boat"));
        return;
    }
    boats.boats.remove(i);
    if i < boats.stroke.len() {
        boats.stroke.remove(i);
    }
    toast.write(Notice::info("You haul the boat out and take it with you"));
}

/// A boat's model; its index in `Boats.boats`.
#[derive(Component)]
struct BoatModel(usize);

/// An oar (-1 port, +1 starboard), swept by the stroke.
#[derive(Component)]
struct Oar(f32);

/// Where each oar's lock sits on the gunwale (boat frame, starboard side).
const OARLOCK: Vec3 = Vec3::new(0.72, 0.3, 0.1);

fn draw_boats(
    mut commands: Commands,
    boats: Res<Boats>,
    mut models: Query<(Entity, &BoatModel, &mut Transform), Without<Oar>>,
    mut oars: Query<(&ChildOf, &Oar, &mut Transform), Without<BoatModel>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    if models.iter().count() != boats.boats.len() {
        for (e, ..) in &models {
            commands.entity(e).despawn();
        }
        for (i, b) in boats.boats.iter().enumerate() {
            let e = build_model(&mut commands, &mut meshes, &mut materials, Transform::from_translation(b.pos).with_rotation(b.rotation()));
            commands.entity(e).insert(BoatModel(i));
        }
        return;
    }
    for (e, m, mut tf) in &mut models {
        let Some(b) = boats.boats.get(m.0) else { continue };
        *tf = Transform::from_translation(b.pos).with_rotation(b.rotation());
        let stroke = boats.stroke.get(m.0).copied().unwrap_or(0.0);
        for (parent, oar, mut otf) in &mut oars {
            if parent.parent() == e {
                *otf = oar_pose(oar.0, stroke);
            }
        }
    }
}

/// An oar at a point of its stroke: swept fore and aft, the blade dipping on the pull.
fn oar_pose(side: f32, stroke: f32) -> Transform {
    let sweep = 0.45 * stroke.sin();
    let dip = 0.18 + 0.12 * stroke.cos();
    Transform::from_translation(Vec3::new(OARLOCK.x * side, OARLOCK.y, OARLOCK.z)).with_rotation(Quat::from_rotation_y(sweep * side) * Quat::from_rotation_z(-dip * side))
}

/// One box of a model: size, middle, material.
pub type Part = (Vec3, Vec3, Handle<StandardMaterial>);

/// The rowboat's boxes in its own frame (bow toward -z, water line at y 0),
/// and the oars' wood. Also filmed for the boat item (`item_3d`).
pub fn model_boxes(materials: &mut Assets<StandardMaterial>) -> (Vec<Part>, Handle<StandardMaterial>) {
    let mut mat = |r: f32, g: f32, b: f32| materials.add(StandardMaterial { base_color: Color::srgb(r, g, b), perceptual_roughness: 0.92, ..default() });
    let wood = mat(0.52, 0.37, 0.22);
    let dark = mat(0.36, 0.25, 0.15);
    let inside = mat(0.6, 0.45, 0.29);
    let (x, z) = (HULL.half.x, HULL.half.y);
    let (bottom, top) = (-DRAFT, FREEBOARD);
    let h = top - bottom;
    #[rustfmt::skip]
    let parts = vec![
        // Bottom boards and the keel under them.
        (Vec3::new(x * 2.0 - 0.3, 0.08, z * 2.0 - 0.5), Vec3::new(0.0, bottom + 0.04, 0.1), inside.clone()),
        (Vec3::new(0.14, 0.1, z * 2.0 - 0.2), Vec3::new(0.0, bottom - 0.03, 0.0), dark.clone()),
        // Sides, narrowing to the bow.
        (Vec3::new(0.1, h, z * 1.5), Vec3::new(x - 0.05, bottom + h / 2.0, 0.35), wood.clone()),
        (Vec3::new(0.1, h, z * 1.5), Vec3::new(-x + 0.05, bottom + h / 2.0, 0.35), wood.clone()),
        (Vec3::new(0.1, h, z * 0.7), Vec3::new(x * 0.55, bottom + h / 2.0, -z * 0.72), wood.clone()),
        (Vec3::new(0.1, h, z * 0.7), Vec3::new(-x * 0.55, bottom + h / 2.0, -z * 0.72), wood.clone()),
        // Bow post and transom at the stern.
        (Vec3::new(0.5, h + 0.1, 0.18), Vec3::new(0.0, bottom + h / 2.0 + 0.05, -z + 0.05), dark.clone()),
        (Vec3::new(x * 2.0, h, 0.1), Vec3::new(0.0, bottom + h / 2.0, z - 0.05), wood.clone()),
        // Gunwale caps.
        (Vec3::new(0.14, 0.06, z * 1.5), Vec3::new(x - 0.05, top, 0.35), dark.clone()),
        (Vec3::new(0.14, 0.06, z * 1.5), Vec3::new(-x + 0.05, top, 0.35), dark.clone()),
        // Two thwarts to sit on.
        (Vec3::new(x * 2.0 - 0.2, 0.07, 0.3), Vec3::new(0.0, SEAT.y + 0.05, SEAT.z), dark.clone()),
        (Vec3::new(x * 2.0 - 0.25, 0.07, 0.3), Vec3::new(0.0, SEAT.y + 0.05, -0.7), dark.clone()),
    ];
    (parts, wood)
}

/// An oar's boxes, from its lock outward (+x): loom and blade.
pub const OAR_BOXES: [(Vec3, Vec3); 2] = [(Vec3::new(1.7, 0.06, 0.06), Vec3::new(0.35, 0.0, 0.0)), (Vec3::new(0.5, 0.03, 0.2), Vec3::new(1.2, 0.0, 0.0))];

fn build_model(commands: &mut Commands, meshes: &mut Assets<Mesh>, materials: &mut Assets<StandardMaterial>, tf: Transform) -> Entity {
    let (parts, wood) = model_boxes(materials);
    let oar_meshes = OAR_BOXES.map(|(s, at)| (meshes.add(Cuboid::new(s.x, s.y, s.z)), at));
    commands
        .spawn((tf, Visibility::default()))
        .with_children(|c| {
            for (size, at, m) in parts {
                c.spawn((Mesh3d(meshes.add(Cuboid::new(size.x, size.y, size.z))), MeshMaterial3d(m), Transform::from_translation(at)));
            }
            for side in [-1.0f32, 1.0] {
                c.spawn((Oar(side), oar_pose(side, 0.0), Visibility::default())).with_children(|o| {
                    for (mesh, at) in &oar_meshes {
                        o.spawn((Mesh3d(mesh.clone()), MeshMaterial3d(wood.clone()), Transform::from_translation(*at * Vec3::new(side, 1.0, 1.0))));
                    }
                });
            }
        })
        .id()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_seat_is_inside_the_hull_and_the_oars_reach_the_water() {
        assert!(SEAT.x.abs() < HULL.half.x && SEAT.z.abs() < HULL.half.y && SEAT.y > -DRAFT);
        // The blade's far end, at the middle of the stroke, is below the water line.
        for side in [-1.0f32, 1.0] {
            let tip = oar_pose(side, 0.0).transform_point(Vec3::new(1.45 * side, 0.0, 0.0));
            assert!(tip.y < 0.0 && tip.x * side > HULL.half.x, "{tip}");
        }
    }
}

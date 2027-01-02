//! Items lying in the world: what didn't fit when you mined, what you threw
//! away. They fall to the ground, turn slowly, and jump into your pockets
//! when you walk over them with room to spare. They vanish after ten minutes
//! lying there; until then they are saved to `ground_items.ron` (every 30 s
//! and on exit) with how long they have lain.

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use super::grid::Stack;
use super::Inventory;
use crate::blocks::Blocks;
use crate::item_art::ItemArt;
use crate::items::{ItemKind, Items};
use crate::player::{MoveMode, Player};
use crate::save::{read_ron, screenshot_run, write_ron, SaveDir};
use crate::world::World;

const PICKUP_RANGE: f32 = 1.6;
const LIFETIME: f32 = 600.0;

pub struct WorldItemsPlugin;

impl Plugin for WorldItemsPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<Spill>()
            .add_message::<PickedUp>()
            .add_systems(crate::menu::GamePostStartup, load)
            .add_systems(crate::menu::GameUpdate, (spawn_spills, fall_and_spin, pick_up, save_now_and_then).chain())
            .add_systems(crate::menu::GameUpdate, crate::lost::cull::<WorldItem>)
            .add_systems(Last, save_on_exit.run_if(crate::menu::in_game));
    }
}

/// Put a stack on the ground (or in the air, to fall) at a point.
#[derive(Message, Debug, Clone, Copy)]
pub struct Spill {
    pub stack: Stack,
    pub at: Vec3,
}

/// Something from the ground went into your pockets (`pickups` shows it).
#[derive(Message, Debug, Clone, Copy)]
pub struct PickedUp {
    pub item: crate::items::ItemId,
    pub count: u16,
}

/// Items back from the save, spawned with `spawn_spills` along with the spills.
#[derive(Resource, Default)]
struct Restored(Vec<(Stack, Vec3, f32)>);

const FILE: &str = "ground_items.ron";

/// One stack on the ground as saved.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct SavedItem {
    /// Item name in items.ron.
    item: String,
    count: u16,
    at: [f32; 3],
    /// Seconds it has lain there.
    age: f32,
}

fn load(mut commands: Commands, dir: Res<SaveDir>, items: Res<Items>) {
    if screenshot_run() {
        return;
    }
    let list: Vec<SavedItem> = read_ron(&dir, FILE).unwrap_or_default();
    let restored = list
        .into_iter()
        .filter_map(|s| match items.id(&s.item) {
            Some(id) => Some((Stack::new(id, s.count), Vec3::from_array(s.at), s.age)),
            None => {
                warn!("{FILE}: no item `{}`", s.item);
                None
            }
        })
        .collect();
    commands.insert_resource(Restored(restored));
}

fn store(dir: &SaveDir, items: &Items, q: &Query<(&WorldItem, &Transform)>) {
    let list: Vec<SavedItem> =
        q.iter().map(|(wi, tf)| SavedItem { item: items.get(wi.stack.item).name.clone(), count: wi.stack.count, at: tf.translation.to_array(), age: wi.age }).collect();
    write_ron(dir, FILE, &list);
}

fn save_now_and_then(time: Res<Time<Real>>, mut since: Local<f32>, dir: Res<SaveDir>, items: Res<Items>, q: Query<(&WorldItem, &Transform)>) {
    *since += time.delta_secs();
    if *since < 30.0 || screenshot_run() {
        return;
    }
    *since = 0.0;
    store(&dir, &items, &q);
}

fn save_on_exit(mut exit: MessageReader<AppExit>, dir: Res<SaveDir>, items: Res<Items>, q: Query<(&WorldItem, &Transform)>) {
    if exit.read().next().is_some() && !screenshot_run() {
        store(&dir, &items, &q);
    }
}

#[derive(Component)]
struct WorldItem {
    stack: Stack,
    vel: f32,
    age: f32,
}

#[allow(clippy::too_many_arguments)]
fn spawn_spills(
    mut commands: Commands,
    mut spills: MessageReader<Spill>,
    restored: Option<ResMut<Restored>>,
    items: Res<Items>,
    blocks: Res<Blocks>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    art: Option<Res<ItemArt>>,
    models: Option<Res<crate::item_3d::ItemModels>>,
    potions: Res<crate::progress::Potions>,
    mut cube: Local<Option<Handle<Mesh>>>,
    mut grey: Local<Option<Handle<StandardMaterial>>>,
    mut block_cubes: Local<std::collections::HashMap<voxel::BlockId, Handle<Mesh>>>,
) {
    let back = restored.map(|mut r| std::mem::take(&mut r.0)).unwrap_or_default();
    let fresh = spills.read().map(|s| (s.stack, s.at, 0.0));
    for (stack, at, age) in back.into_iter().chain(fresh) {
        let s = Spill { stack, at };
        let item = items.get(s.stack.item);
        let mut e = commands.spawn((WorldItem { stack: s.stack, vel: 0.0, age }, Transform::from_translation(s.at), NotShadowCaster));
        match (&item.kind, &blocks.material) {
            // A block looks like a small copy of itself, every face textured.
            (ItemKind::Block(b), Some(voxel_mat)) => {
                let mesh = block_cubes.entry(*b).or_insert_with(|| meshes.add(crate::hands::block_mesh(blocks.registry.get(*b), DROP_SIZE))).clone();
                e.insert((Mesh3d(mesh), MeshMaterial3d(voxel_mat.clone())));
            }
            // A draught: its bottle standing on the ground (`potion`).
            _ if let Some(color) = crate::potion::color_of(&potions, &items, s.stack.item) => {
                let k = 1.3;
                let up = crate::potion::BODY.y * k / 2.0 - DROP_SIZE / 2.0;
                e.insert(Visibility::default()).with_children(|c| {
                    crate::potion::spawn_bottle(c, color, Transform::from_xyz(0.0, up, 0.0).with_scale(Vec3::splat(k)), None, &mut meshes, &mut materials);
                });
            }
            // A station, urn or machine: a small copy of the thing, standing on its foot.
            _ if let Some(model) = models.as_ref().and_then(|m| m.get(s.stack.item)) => {
                let k = model.fit(DROP_SIZE * 1.8);
                e.insert(Visibility::default()).with_children(|c| {
                    c.spawn((Transform::from_xyz(0.0, model.size().y * k / 2.0 - DROP_SIZE / 2.0, 0.0), Visibility::default())).with_children(|c| model.spawn(c, k, ()));
                });
            }
            // Anything else is its sprite, made solid, standing up.
            _ => match (art.as_ref().and_then(|a| a.model(s.stack.item)), art.as_ref().and_then(|a| a.size(s.stack.item))) {
                (Some((mesh, mat)), Some(size)) => {
                    let k = (DROP_SIZE * 1.6 / size.max_element() as f32).min(0.016);
                    e.with_child((Mesh3d(mesh), MeshMaterial3d(mat), Transform::from_scale(Vec3::splat(k)), NotShadowCaster));
                    e.insert(Visibility::default());
                }
                _ => {
                    let mesh = cube.get_or_insert_with(|| meshes.add(Cuboid::new(DROP_SIZE, DROP_SIZE, DROP_SIZE))).clone();
                    let mat = grey.get_or_insert_with(|| materials.add(Color::srgb(0.5, 0.45, 0.38))).clone();
                    e.insert((Mesh3d(mesh), MeshMaterial3d(mat)));
                }
            },
        }
        // A torch on the ground still burns: a dimmer light than one in hand.
        if matches!(item.kind, ItemKind::Torch) {
            e.insert(Visibility::default()).with_child((
                PointLight { intensity: crate::torches::TORCH_LUMENS * 0.35, range: crate::torches::TORCH_RANGE * 0.6, color: crate::torches::TORCH_COLOR, shadow_maps_enabled: false, ..default() },
                crate::torches::Flicker { base: crate::torches::TORCH_LUMENS * 0.35, seed: at.x + at.z },
                Transform::from_xyz(0.0, 0.3, 0.0),
            ));
        }
    }
}

/// Edge of a dropped item's cube, in blocks.
const DROP_SIZE: f32 = 0.28;

fn fall_and_spin(
    mut commands: Commands,
    time: Res<Time>,
    world: Res<World>,
    blocks: Res<Blocks>,
    mut q: Query<(Entity, &mut WorldItem, &mut Transform)>,
) {
    let dt = time.delta_secs().min(0.1);
    for (e, mut wi, mut tf) in &mut q {
        wi.age += dt;
        if wi.age > LIFETIME {
            commands.entity(e).despawn();
            continue;
        }
        tf.rotate_y(dt * 1.2);
        // Falls onto whatever is under it by its real shape (`collide`): the top
        // of a table, a chair's seat, a dug-down layer. Unloaded ground counts as
        // solid. Its box hangs `DROP_LIFT` under the middle (the old resting height).
        let cells = crate::collide::world_boxes(&world, &blocks);
        let mut feet = tf.translation - Vec3::Y * DROP_LIFT;
        let half = DROP_SIZE / 2.0;
        let body = crate::collide::Aabb::body(feet, half, DROP_SIZE);
        if let Some(top) = crate::collide::top_inside(&cells, body) {
            // A block put down over it: out on top.
            feet.y = top + 1e-3;
            wi.vel = 0.0;
        } else {
            wi.vel = (wi.vel - 20.0 * dt).max(-30.0);
            if crate::collide::slide(&cells, &mut feet, half, DROP_SIZE, 1, wi.vel * dt) {
                wi.vel = 0.0;
            }
        }
        tf.translation.y = feet.y + DROP_LIFT;
    }
    // Each item has its own box: ones that overlap ease apart side by side,
    // never pushed into a wall (they may tip off an edge and fall).
    let at: Vec<(Entity, Vec3)> = q.iter().map(|(e, _, tf)| (e, tf.translation)).collect();
    let pushes = spread(&at.iter().map(|(_, p)| *p).collect::<Vec<_>>(), ROOM);
    let cells = crate::collide::world_boxes(&world, &blocks);
    let most = SPREAD_SPEED * dt;
    for ((e, _), push) in at.iter().zip(pushes) {
        if push == Vec3::ZERO {
            continue;
        }
        let Ok((_, _, mut tf)) = q.get_mut(*e) else { continue };
        let push = push.clamp_length_max(most);
        let mut feet = tf.translation - Vec3::Y * DROP_LIFT;
        for axis in [0, 2] {
            crate::collide::slide(&cells, &mut feet, DROP_SIZE / 2.0, DROP_SIZE, axis, push[axis]);
        }
        tf.translation = feet + Vec3::Y * DROP_LIFT;
    }
}

/// How far apart dropped items keep their middles (a spinning cube's width, about).
const ROOM: f32 = DROP_SIZE * 1.3;
/// Fastest two overlapping items slide apart, blocks a second.
const SPREAD_SPEED: f32 = 1.5;

/// Pure: how far each item (middle at `at[i]`) should move sideways so none
/// overlaps another: each of an overlapping pair takes half the overlap, away
/// from the other. Only items level with each other (less than `room` apart in
/// height) push; items dropped on the very same spot part in turns round a circle.
pub fn spread(at: &[Vec3], room: f32) -> Vec<Vec3> {
    let mut out = vec![Vec3::ZERO; at.len()];
    for i in 0..at.len() {
        for j in i + 1..at.len() {
            let d = at[j] - at[i];
            if d.y.abs() >= room || d.x.abs() >= room || d.z.abs() >= room {
                continue;
            }
            let flat = Vec3::new(d.x, 0.0, d.z);
            let gap = flat.length();
            if gap >= room {
                continue;
            }
            let dir = if gap > 1e-4 {
                flat / gap
            } else {
                let a = (i * 7 + j * 13) as f32 * 2.399_963;
                Vec3::new(a.cos(), 0.0, a.sin())
            };
            let half = dir * (room - gap) / 2.0;
            out[i] -= half;
            out[j] += half;
        }
    }
    out
}

/// How far a dropped item's middle sits above what it rests on.
const DROP_LIFT: f32 = 0.15;

#[allow(clippy::too_many_arguments)]
fn pick_up(
    mut commands: Commands,
    mode: Res<MoveMode>,
    player: Res<Player>,
    items: Res<Items>,
    mut inv: ResMut<Inventory>,
    mut q: Query<(Entity, &mut WorldItem, &Transform)>,
    mut picked: MessageWriter<PickedUp>,
    mut sound: MessageWriter<crate::sound::PlaySound>,
) {
    if *mode != MoveMode::Walk || !player.ready {
        return;
    }
    let body = player.pos + Vec3::Y * 0.9;
    let mut popped = false;
    for (e, mut wi, tf) in &mut q {
        // A moment's grace so things you throw don't jump straight back.
        if wi.age < 1.5 || tf.translation.distance(body) > PICKUP_RANGE {
            continue;
        }
        // Only mark the inventory changed if something actually went in.
        let left = inv.bypass_change_detection().add(&items, wi.stack);
        if left != Some(wi.stack) {
            inv.set_changed();
            let went = wi.stack.count - left.map_or(0, |l| l.count);
            picked.write(PickedUp { item: wi.stack.item, count: went });
            // One soft pop a frame, its pitch a little different per item.
            if !popped {
                popped = true;
                sound.write(crate::sound::PlaySound::new("pickup").speed(0.95 + (wi.stack.item.0 % 7) as f32 * 0.02).gain(0.7));
            }
        }
        match left {
            None => commands.entity(e).despawn(),
            Some(left) => wi.stack = left,
        }
    }
}

#[cfg(test)]
mod spread_tests {
    use super::*;

    #[test]
    fn overlapping_items_push_apart_evenly() {
        let p = spread(&[Vec3::ZERO, Vec3::new(0.1, 0.0, 0.0)], 0.4);
        assert!((p[0].x + 0.15).abs() < 1e-4 && (p[1].x - 0.15).abs() < 1e-4, "{p:?}");
        assert_eq!(p[0].y, 0.0);
    }

    #[test]
    fn items_on_the_same_spot_still_part() {
        let p = spread(&[Vec3::ONE, Vec3::ONE, Vec3::ONE], 0.4);
        assert!(p.iter().all(|v| v.length() > 0.05), "{p:?}");
        assert!((p[0] - p[1]).length() > 0.05 && (p[1] - p[2]).length() > 0.05);
    }

    #[test]
    fn items_apart_or_at_other_heights_stay() {
        let p = spread(&[Vec3::ZERO, Vec3::new(0.5, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0)], 0.4);
        assert!(p.iter().all(|v| *v == Vec3::ZERO));
    }

    #[test]
    fn a_pile_settles_with_no_two_overlapping() {
        let mut at = vec![Vec3::ZERO; 8];
        for _ in 0..200 {
            let p = spread(&at, ROOM);
            for (a, d) in at.iter_mut().zip(p) {
                *a += d.clamp_length_max(0.05);
            }
        }
        for i in 0..at.len() {
            for j in i + 1..at.len() {
                assert!((at[i] - at[j]).length() > ROOM * 0.95, "{i} and {j} still overlap");
            }
        }
    }
}

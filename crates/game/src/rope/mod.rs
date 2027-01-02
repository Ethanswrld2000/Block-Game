//! Ropes and hanging vines: `shape: rope` blocks (blocks.ron `rope`,
//! `hanging_vine`). Each column of them, hanging from the block above it, is
//! one `Strand` entity drawn as a single swinging strand (crossed quads with
//! the block's tile, so a vine is a rope with another look).
//!
//! Press Use (E) near a strand to take hold, lean with WASD the way you want
//! to swing (relative to where you look) to build up the swing, and Use or
//! Jump lets go with the speed you have. The pendulum is `swing` (pure);
//! anything else that swings (a creature) takes hold with `nearest`, steps
//! its own `swing::Swing` with its own `Feel`, and calls `Strand::hold`
//! each frame so the strand is drawn with it.

pub mod swing;

use std::collections::{HashMap, HashSet};

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use voxel::{BlockId, BlockPos};

use crate::blocks::Blocks;
use crate::camera::{FlyCamera, Menus};
use crate::player::{Body, MoveMode, Player};
use crate::world::{ShapeEvent, World};
use swing::{Feel, Swing};

/// How far from a strand your hands can be to take hold, blocks.
pub const REACH: f32 = 1.0;
/// Hands above the feet while hanging (arms up over the head).
pub const HANG: f32 = 1.95;
/// Width of the strand's crossed quads (the tile's strand is drawn in its middle).
const WIDTH: f32 = 0.5;
/// Never hold on nearer the anchor than this.
const MIN_GRIP: f32 = 0.6;

pub struct RopePlugin;

impl Plugin for RopePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Ropes>()
            .init_resource::<Hold>()
            .add_systems(
                crate::menu::GameUpdate,
                (
                    sync_strands.before(crate::player::PlayerSet),
                    ride.run_if(resource_equals(MoveMode::Walk)).run_if(crate::airship::not_aboard).run_if(crate::boat::not_rowing).in_set(crate::player::PlayerSet).after(crate::camera::look).before(crate::player::walk),
                    draw_strands.after(crate::player::PlayerSet),
                ),
            );
    }
}

/// Every rope cell loaded, and the strand drawn for each column.
#[derive(Resource, Default)]
pub struct Ropes {
    cells: HashMap<BlockPos, BlockId>,
    /// Top cell -> (strand, lowest cell's y).
    strands: HashMap<BlockPos, (Entity, i32)>,
    dirty: HashSet<BlockPos>,
    looks: HashMap<BlockId, Handle<StandardMaterial>>,
}

/// One hanging column of rope (or vine) blocks.
#[derive(Component, Debug, Clone)]
pub struct Strand {
    /// Its highest cell.
    #[allow(dead_code)] // for creatures that swing
    pub top: BlockPos,
    /// Where it's tied: the middle of the top cell's ceiling.
    pub anchor: Vec3,
    /// Blocks long.
    pub length: f32,
    /// Rope or vine (what it looks like).
    #[allow(dead_code)] // for creatures that swing
    pub block: BlockId,
    /// Its own swing when nobody holds it (the tip), easing back to rest.
    sway: Swing,
    /// Held this frame at this grip (set by whoever holds it).
    held: Option<Vec3>,
    last_tip: Vec3,
}

impl Strand {
    /// Unit vector down the strand as it hangs now.
    pub fn dir(&self) -> Vec3 {
        self.sway.dir()
    }

    /// Someone holds the strand at `grip` this frame; it's drawn through it.
    pub fn hold(&mut self, grip: Vec3) {
        self.held = Some(grip);
    }
}

/// Where something can take hold of a strand.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Grab {
    pub strand: Entity,
    pub anchor: Vec3,
    /// From the anchor to the grip, blocks.
    pub length: f32,
    /// Distance from `point` to the strand.
    pub distance: f32,
}

/// The nearest strand within `reach` of `point` (hands), and how far down it
/// to hold on.
pub fn nearest<'a>(strands: impl IntoIterator<Item = (Entity, &'a Strand)>, point: Vec3, reach: f32) -> Option<Grab> {
    strands
        .into_iter()
        .filter_map(|(e, s)| {
            let (length, distance) = closest_on(s.anchor, s.dir(), s.length, point);
            (distance <= reach).then_some(Grab { strand: e, anchor: s.anchor, length, distance })
        })
        .min_by(|a, b| a.distance.total_cmp(&b.distance))
}

/// How far down a strand (`anchor`, `dir`, `length`) the point nearest `p`
/// is (at least `MIN_GRIP`), and how far `p` is from it.
pub fn closest_on(anchor: Vec3, dir: Vec3, length: f32, p: Vec3) -> (f32, f32) {
    let t = (p - anchor).dot(dir).clamp(MIN_GRIP.min(length), length);
    (t, (anchor + dir * t).distance(p))
}

/// The player hanging on a strand.
#[derive(Resource, Default, Debug)]
pub struct Hold(pub Option<Holding>);

#[derive(Debug, Clone, Copy)]
pub struct Holding {
    pub strand: Entity,
    pub swing: Swing,
}

/// Run condition: the player isn't on a rope (so `player::walk` moves them).
pub fn not_holding(hold: Res<Hold>) -> bool {
    hold.0.is_none()
}

fn sync_strands(
    mut commands: Commands,
    mut world: ResMut<World>,
    blocks: Res<Blocks>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut ropes: ResMut<Ropes>,
) {
    let r = &mut *ropes;
    for e in std::mem::take(&mut world.rope_events) {
        match e {
            ShapeEvent::Added(p, b) => {
                r.cells.insert(p, b);
                r.dirty.insert(p);
            }
            ShapeEvent::Removed(p) => {
                r.cells.remove(&p);
                r.dirty.insert(p);
            }
        }
    }
    // Cells in chunks that unloaded.
    let gone: Vec<BlockPos> = r.cells.keys().filter(|p| !world.is_loaded(p.chunk())).copied().collect();
    for p in gone {
        r.cells.remove(&p);
        r.dirty.insert(p);
    }
    if r.dirty.is_empty() {
        return;
    }
    // A material per kind, from its tile, once blocks.png has loaded.
    let missing: HashSet<BlockId> = r.cells.values().filter(|b| !r.looks.contains_key(b)).copied().collect();
    if !missing.is_empty() {
        let Some(sheet) = images.get(&blocks.sheet).cloned() else { return };
        for b in missing {
            let Some(img) = tile_image(&sheet, blocks.registry.get(b).textures[0], blocks.tiles.tile_size) else { continue };
            let mat = StandardMaterial {
                base_color_texture: Some(images.add(img)),
                alpha_mode: AlphaMode::Mask(0.5),
                cull_mode: None,
                double_sided: true,
                perceptual_roughness: 0.95,
                ..default()
            };
            r.looks.insert(b, materials.add(mat));
        }
    }

    let dirty: Vec<BlockPos> = r.dirty.drain().collect();
    for p in dirty {
        // Strands touching the changed cell go; whatever's left is drawn again.
        let stale: Vec<BlockPos> = r
            .strands
            .iter()
            .filter(|(top, (_, bottom))| top.x == p.x && top.z == p.z && top.y + 1 >= p.y && *bottom - 1 <= p.y)
            .map(|(t, _)| *t)
            .collect();
        for t in stale {
            if let Some((e, _)) = r.strands.remove(&t) {
                commands.entity(e).despawn();
            }
        }
        for y in [p.y + 1, p.y, p.y - 1] {
            let q = BlockPos::new(p.x, y, p.z);
            let Some(&b) = r.cells.get(&q) else { continue };
            let covered = r.strands.iter().any(|(t, (_, bottom))| t.x == q.x && t.z == q.z && t.y >= q.y && *bottom <= q.y);
            if covered {
                continue;
            }
            let Some(mat) = r.looks.get(&b).cloned() else { continue };
            let mut top = q;
            while r.cells.contains_key(&BlockPos::new(top.x, top.y + 1, top.z)) {
                top.y += 1;
            }
            let mut bottom = q.y;
            while r.cells.contains_key(&BlockPos::new(q.x, bottom - 1, q.z)) {
                bottom -= 1;
            }
            let length = (top.y - bottom + 1) as f32;
            let anchor = Vec3::new(top.x as f32 + 0.5, top.y as f32 + 1.0, top.z as f32 + 0.5);
            let tip = anchor - Vec3::Y * length;
            let strand = Strand { top, anchor, length, block: b, sway: Swing::new(anchor, length, tip, Vec3::ZERO), held: None, last_tip: tip };
            let e = commands
                .spawn((strand, Mesh3d(meshes.add(strand_mesh(top.y - bottom + 1))), MeshMaterial3d(mat), Transform::from_translation(anchor), Visibility::default()))
                .id();
            r.strands.insert(top, (e, bottom));
        }
    }
}

/// Cut tile `index` out of the block sheet.
fn tile_image(sheet: &Image, index: u32, t: u32) -> Option<Image> {
    let rgba = sheet.clone().try_into_dynamic().ok()?.to_rgba8();
    let cols = rgba.width() / t;
    let (x0, y0) = ((index % cols) * t, (index / cols) * t);
    let tile = image::imageops::crop_imm(&rgba, x0, y0, t, t).to_image();
    Some(Image::new(
        bevy::render::render_resource::Extent3d { width: t, height: t, depth_or_array_layers: 1 },
        bevy::render::render_resource::TextureDimension::D2,
        tile.into_raw(),
        bevy::render::render_resource::TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    ))
}

/// `blocks` segments hanging down local -Y from the origin, each two crossed
/// quads with the whole tile on them.
fn strand_mesh(blocks: i32) -> Mesh {
    let (mut pos, mut normal, mut uv, mut idx) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let h = WIDTH * 0.5;
    for i in 0..blocks {
        let (top, low) = (-(i as f32), -(i as f32) - 1.0);
        for (side, n) in [(Vec3::X * h, Vec3::Z), (Vec3::Z * h, Vec3::X)] {
            let base = pos.len() as u32;
            for (p, v) in [(-side + Vec3::Y * top, [0.0, 0.0]), (side + Vec3::Y * top, [1.0, 0.0]), (side + Vec3::Y * low, [1.0, 1.0]), (-side + Vec3::Y * low, [0.0, 1.0])] {
                pos.push(p.to_array());
                normal.push(n.to_array());
                uv.push(v);
            }
            idx.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
        }
    }
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normal)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uv)
        .with_inserted_indices(Indices::U32(idx))
}

/// Point each strand along whoever holds it, or let it swing back to rest.
fn draw_strands(time: Res<Time>, mut q: Query<(&mut Strand, &mut Transform)>) {
    let dt = time.delta_secs();
    for (mut s, mut tf) in &mut q {
        let s = &mut *s;
        if let Some(grip) = s.held.take() {
            let dir = (grip - s.anchor).try_normalize().unwrap_or(Vec3::NEG_Y);
            let tip = s.anchor + dir * s.length;
            // Keep the tip's speed so it swings on when let go.
            let vel = if dt > 0.0 { (tip - s.last_tip) / dt } else { Vec3::ZERO };
            s.sway = Swing::new(s.anchor, s.length, tip, vel);
        } else if dt > 0.0 {
            s.sway.step(dt, Vec3::ZERO, &Feel::LOOSE);
        }
        s.last_tip = s.sway.grip;
        tf.translation = s.anchor;
        tf.rotation = Quat::from_rotation_arc(Vec3::NEG_Y, s.sway.dir());
    }
}

/// The player takes hold, swings and lets go.
#[allow(clippy::too_many_arguments)]
fn ride(
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    cam: Query<&FlyCamera>,
    world: Res<World>,
    blocks: Res<Blocks>,
    (menus, body): (Res<Menus>, Res<Body>),
    mut hold: ResMut<Hold>,
    mut player: ResMut<Player>,
    mut strands: Query<(Entity, &mut Strand)>,
) {
    use crate::controls::{key, Action};
    let grab = keys.just_pressed(key(Action::Use));
    let p = &mut *player;
    let Some(h) = hold.0.as_mut() else {
        if !grab || menus.open || menus.still || body.frozen || !p.ready {
            return;
        }
        let hands = p.pos + Vec3::Y * HANG;
        if let Some(g) = nearest(strands.iter(), hands, REACH) {
            hold.0 = Some(Holding { strand: g.strand, swing: Swing::new(g.anchor, g.length, hands, p.vel) });
            p.on_ground = false;
            p.crouching = false;
            p.sprinting = false;
        }
        return;
    };
    let Ok((_, mut strand)) = strands.get_mut(h.strand) else {
        // The rope was cut or unloaded: fall.
        hold.0 = None;
        return;
    };
    let feel = Feel::PLAYER;
    if grab || keys.just_pressed(key(Action::Jump)) || body.frozen || menus.still {
        p.vel = h.swing.release(&feel);
        hold.0 = None;
        return;
    }
    let dt = time.delta_secs().min(0.1);
    let Ok(look) = cam.single() else { return };
    // Lean the way you want to swing, relative to where you look.
    let (sy, cy) = look.yaw.sin_cos();
    let (forward, right) = (Vec3::new(-sy, 0.0, -cy), Vec3::new(cy, 0.0, -sy));
    let mut push = Vec3::ZERO;
    for (action, d) in [(Action::Forward, forward), (Action::Back, -forward), (Action::Right, right), (Action::Left, -right)] {
        if keys.pressed(key(action)) && !menus.open {
            push += d;
        }
    }
    h.swing.step(dt, push.normalize_or_zero(), &feel);
    // Follow the grip, stopped by blocks on the way.
    let travel = h.swing.grip - Vec3::Y * HANG - p.pos;
    let steps = (travel.abs().max_element() / 0.4).ceil().max(1.0) as usize;
    for _ in 0..steps {
        for axis in [1, 0, 2] {
            crate::player::move_axis(&world, &blocks, p, axis, travel[axis] / steps as f32);
        }
    }
    h.swing.set_grip(p.pos + Vec3::Y * HANG, &feel);
    p.vel = h.swing.vel;
    p.on_ground = false;
    strand.hold(h.swing.grip);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grip_is_the_nearest_point_down_the_strand() {
        let (t, d) = closest_on(Vec3::new(0.0, 10.0, 0.0), Vec3::NEG_Y, 6.0, Vec3::new(0.5, 7.0, 0.0));
        assert!((t - 3.0).abs() < 1e-5 && (d - 0.5).abs() < 1e-5);
        // Below the end: the tip, further away.
        let (t, d) = closest_on(Vec3::new(0.0, 10.0, 0.0), Vec3::NEG_Y, 6.0, Vec3::new(0.0, 2.0, 0.0));
        assert!((t - 6.0).abs() < 1e-5 && (d - 2.0).abs() < 1e-5);
    }

    #[test]
    fn strand_mesh_has_two_quads_a_block() {
        let m = strand_mesh(3);
        assert_eq!(m.count_vertices(), 3 * 2 * 4);
    }
}


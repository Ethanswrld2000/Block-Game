//! Turning mesher quads into Bevy meshes: one opaque mesh, one translucent
//! (water, ice) mesh and one mesh of plants and other small details (crossed
//! quads, vines, twigs, pebbles) per chunk.
//!
//! UV_1.y carries two things for the shader: the season tint strength (0, 0.5
//! or 1) plus `2 * k`, where `k / SWAY_STEPS` is how far the vertex sways in
//! the wind (`voxel_vertex.wesl` splits them apart again).
//!
//! The vertex colour carries the baked light (`voxel::light`): red = sky
//! light, green = block (torch) light, both 0..1. `voxel.wesl` turns them
//! into brightness.

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use voxel::light::Light;
use voxel::{BlockRegistry, PaddedChunk, Quad};

/// The meshes for one chunk. Either may be missing if nothing of that kind is visible.
#[derive(Default)]
pub struct ChunkMeshes {
    pub opaque: Option<Mesh>,
    pub translucent: Option<Mesh>,
    /// Grass, reeds and the like: drawn with the opaque material, but cast no shadow.
    pub plants: Option<Mesh>,
    /// The chunk's light at half resolution (`voxel::light::Light::coarse`), for lighting NPCs.
    pub light: Option<Vec<u8>>,
}

impl ChunkMeshes {
    pub fn is_empty(&self) -> bool {
        self.opaque.is_none() && self.translucent.is_none() && self.plants.is_none()
    }
}

#[derive(Default)]
struct Buffers {
    pos: Vec<[f32; 3]>,
    nor: Vec<[f32; 3]>,
    uv: Vec<[f32; 2]>,
    layer: Vec<[f32; 2]>,
    light: Vec<[f32; 4]>,
    idx: Vec<u32>,
}

impl Buffers {
    fn into_mesh(self) -> Option<Mesh> {
        (!self.idx.is_empty()).then(|| {
            Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
                .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.pos)
                .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, self.nor)
                .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, self.uv)
                .with_inserted_attribute(Mesh::ATTRIBUTE_UV_1, self.layer)
                .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, self.light)
                .with_inserted_indices(Indices::U32(self.idx))
        })
    }
}

/// Sway levels packed into UV_1.y (see the module docs).
pub const SWAY_STEPS: f32 = 8.0;
/// How far leaves sway, against a plant's tip (1).
const LEAF_SWAY: f32 = 0.25;

/// UV_1.y for a season tint and a sway amount (0..1).
pub fn pack_tint_sway(tint: f32, sway: f32) -> f32 {
    tint + 2.0 * (sway.clamp(0.0, 1.0) * SWAY_STEPS).round()
}

/// The inverse of [`pack_tint_sway`], as the shader does it.
#[cfg(test)]
pub fn unpack_tint_sway(packed: f32) -> (f32, f32) {
    let k = (packed * 0.5 + 0.001).floor();
    (packed - 2.0 * k, k / SWAY_STEPS)
}

/// Vertex colour for light in quarter levels (sky, block), as the mesher gives it.
fn light_color(l: [u8; 2]) -> [f32; 4] {
    let full = (voxel::light::MAX * 4) as f32;
    [l[0] as f32 / full, l[1] as f32 / full, 0.0, 1.0]
}

/// Vertex colour for a whole cell's light (plants, details, furniture).
fn cell_color(light: &Light, x: usize, y: usize, z: usize) -> [f32; 4] {
    let (s, b) = light.padded(x, y, z);
    light_color([s * 4, b * 4])
}

/// Mesh a padded chunk. Position, normal, UV (0..size, repeated per block in
/// the shader), UV_1.x = texture layer plus corner shading (see [`pack_layer`]),
/// UV_1.y = season tint and sway (see [`pack_tint_sway`]), colour = light.
pub fn build(chunk: &PaddedChunk, light: &Light, registry: &BlockRegistry, opaque: &[bool]) -> ChunkMeshes {
    let quads = voxel::mesher::mesh_lit(chunk, opaque, Some(light));
    let (mut solid, mut clear) = (Buffers::default(), Buffers::default());
    for q in &quads {
        // Torches and other shaped blocks are drawn as their own models.
        if registry.get(q.block).shape != voxel::Shape::Cube {
            continue;
        }
        let b = if registry.get(q.block).translucent { &mut clear } else { &mut solid };
        push_quad(q, registry, b);
    }
    let mut plants = Buffers::default();
    push_plants(chunk, light, registry, &mut plants, &mut clear);
    ChunkMeshes { opaque: solid.into_mesh(), translucent: clear.into_mesh(), plants: plants.into_mesh(), light: Some(light.coarse()) }
}

/// A loose set of cube blocks (a felled tree on its way down) as one mesh,
/// with `cells` given relative to the mesh origin. Faces between two blocks
/// of the set are left out where the near one hides them; lit by full sky.
pub fn loose(cells: &[([i32; 3], voxel::BlockId)], registry: &BlockRegistry) -> Option<Mesh> {
    let at: std::collections::HashMap<[i32; 3], voxel::BlockId> = cells.iter().copied().collect();
    let sky = voxel::light::MAX * 4;
    let mut b = Buffers::default();
    for &(c, block) in cells {
        if registry.get(block).shape != voxel::Shape::Cube {
            continue;
        }
        for face in voxel::Face::ALL {
            let n = face.normal();
            if at.get(&[c[0] + n[0], c[1] + n[1], c[2] + n[2]]).is_some_and(|&o| o == block || registry.get(o).opaque) {
                continue;
            }
            let start = b.pos.len();
            let q = Quad { face, block, origin: [0, 0, 0], size_u: 1, size_v: 1, ao: [0; 4], light: [[sky, 0]; 4] };
            push_quad(&q, registry, &mut b);
            for p in &mut b.pos[start..] {
                for k in 0..3 {
                    p[k] += c[k] as f32;
                }
            }
        }
    }
    b.into_mesh()
}

/// Two crossed quads per plant block, each drawn from both sides. Normals
/// point up so a tuft is lit like the ground it stands on. The top edge sways.
/// Snow layers go in with the details; puddles go in `clear` with the water.
fn push_plants(chunk: &PaddedChunk, light: &Light, registry: &BlockRegistry, b: &mut Buffers, clear: &mut Buffers) {
    let n = voxel::CHUNK_SIZE;
    for y in 1..=n {
        for z in 1..=n {
            for x in 1..=n {
                let id = chunk.get(x, y, z);
                if id.is_air() {
                    continue;
                }
                let def = registry.get(id);
                let cell = [(x - 1) as f32, (y - 1) as f32, (z - 1) as f32];
                let lit = cell_color(light, x, y, z);
                let before = b.pos.len();
                // Whatever this cell adds is lit by the cell's own light.
                let fill = |b: &mut Buffers| b.light.resize(b.pos.len().max(before), lit);
                match def.shape {
                    voxel::Shape::Plant => {}
                    voxel::Shape::Vine | voxel::Shape::Twig | voxel::Shape::Pebble => {
                        push_detail(def, cell, [x as u32, y as u32, z as u32], b);
                        fill(b);
                        continue;
                    }
                    voxel::Shape::Model => {
                        let solid = |dx: i32, dz: i32| {
                            let n = chunk.get((x as i32 + dx) as usize, y, (z as i32 + dz) as usize);
                            !n.is_air() && registry.get(n).is_wall()
                        };
                        let walls = Walls { east: solid(1, 0), west: solid(-1, 0), south: solid(0, 1), north: solid(0, -1) };
                        if let Some(voxel::Model::Notch { side, depth }) = def.model {
                            push_notch(def, cell, side, depth, b);
                        } else if let Some(voxel::Model::Chips { face, depth }) = def.model {
                            push_chips(def, registry, cell, face, depth, b);
                        } else if let Some(voxel::Model::Barrel) = def.model {
                            // Staves on the sides, the lid's tile on top and bottom.
                            for (lo, hi) in model_boxes(voxel::Model::Barrel, walls) {
                                push_box_with(b, cell, lo, hi, 0.0, |f| def.textures[f as usize] as f32);
                            }
                        } else if let Some(m) = def.model {
                            for (lo, hi) in model_boxes(m, walls) {
                                push_box(b, cell, lo, hi, def.textures[voxel::Face::PosX as usize] as f32, 0.0);
                            }
                        }
                        fill(b);
                        continue;
                    }
                    voxel::Shape::Layer => {
                        let near = |dx: i32, dy: i32, dz: i32| {
                            let n = chunk.get((x as i32 + dx) as usize, (y as i32 + dy) as usize, (z as i32 + dz) as usize);
                            let nd = registry.get(n);
                            // Hidden by an opaque block or an as-high layer of the same kind.
                            nd.opaque || (nd.shape == voxel::Shape::Layer && nd.translucent == def.translucent && nd.level >= def.level)
                        };
                        let out = if def.translucent { &mut *clear } else { &mut *b };
                        let start = out.pos.len();
                        push_layer(def, cell, near, out);
                        out.light.resize(out.pos.len().max(start), lit);
                        // A plant or pebble standing in the snow pokes out of it.
                        if let Some(d) = def.inside.filter(|_| def.level < 8) {
                            let inner = registry.get(d);
                            let key = [x as u32, y as u32, z as u32];
                            let start = b.pos.len();
                            if inner.shape == voxel::Shape::Plant { push_plant(inner, key, b) } else { push_detail(inner, cell, key, b) }
                            b.light.resize(b.pos.len().max(start), lit);
                        }
                        continue;
                    }
                    _ => continue,
                }
                push_plant(def, [x as u32, y as u32, z as u32], b);
                fill(b);
            }
        }
    }
}

/// Two crossed quads for a plant in the cell at padded position `x, y, z`.
fn push_plant(def: &voxel::BlockDef, [x, y, z]: [u32; 3], b: &mut Buffers) {
    let tex = def.textures[voxel::Face::PosY as usize] as f32;
    let tint = if def.foliage { 1.0 } else { 0.0 };
    // A little jitter so a field of grass isn't a grid.
    let h = x.wrapping_mul(73_856_093) ^ y.wrapping_mul(19_349_663) ^ z.wrapping_mul(83_492_791);
    let jx = ((h & 0xFF) as f32 / 255.0 - 0.5) * 0.3;
    let jz = (((h >> 8) & 0xFF) as f32 / 255.0 - 0.5) * 0.3;
    let tall = 0.85 + ((h >> 16) & 0xFF) as f32 / 255.0 * 0.25;
    let (cx, cy, cz) = ((x - 1) as f32 + 0.5 + jx, (y - 1) as f32, (z - 1) as f32 + 0.5 + jz);
    let r = 0.45;
    for (dx, dz) in [(r, r), (r, -r)] {
        let a = [cx - dx, cy, cz - dz];
        let c = [cx + dx, cy, cz + dz];
        // Bottom left, bottom right, top right, top left.
        let corners = [a, c, [c[0], cy + tall, c[2]], [a[0], cy + tall, a[2]]];
        let uvs = [[0.0, 0.999], [0.999, 0.999], [0.999, 0.0], [0.0, 0.0]];
        let sway = [0.0, 0.0, 1.0, 1.0];
        let start = b.pos.len() as u32;
        for i in 0..4 {
            b.pos.push(corners[i]);
            b.nor.push([0.0, 1.0, 0.0]);
            b.uv.push(uvs[i]);
            b.layer.push([pack_layer(tex, 0), pack_tint_sway(tint, sway[i])]);
        }
        b.idx.extend_from_slice(&[start, start + 1, start + 2, start, start + 2, start + 3]);
        b.idx.extend_from_slice(&[start, start + 2, start + 1, start, start + 3, start + 2]);
    }
}

/// A vine panel, a twig or a pebble in the cell whose low corner is `cell`.
/// `key` varies the placement a little from block to block.
/// A small random number (-0.5..0.5) per cell, picked by `shift` bits of its hash.
fn jitter(key: [u32; 3]) -> impl Fn(u32) -> f32 {
    let h = key[0].wrapping_mul(73_856_093) ^ key[1].wrapping_mul(19_349_663) ^ key[2].wrapping_mul(83_492_791);
    move |shift: u32| ((h >> shift) & 0xFF) as f32 / 255.0 - 0.5
}

/// A twig's stick (`lo`, `hi` within the cell): from the wall it's attached to
/// towards the middle of the cell, a little above or below half height.
fn twig_box(def: &voxel::BlockDef, key: [u32; 3]) -> [[f32; 3]; 2] {
    let jit = jitter(key);
    let off = def.attach.map_or([0, 0, 0], |a| a.offset());
    let t = 0.13;
    let len = 0.5 + jit(0) * 0.1;
    let y = 0.45 + jit(8) * 0.3;
    let along = 0.5 + jit(16) * 0.4;
    let (mut lo, mut hi) = ([0.0; 3], [0.0; 3]);
    lo[1] = y;
    hi[1] = y + t;
    for axis in [0, 2] {
        if off[axis] != 0 {
            // From the attached wall inwards.
            let (a, z) = if off[axis] > 0 { (1.0 - len, 1.0) } else { (0.0, len) };
            lo[axis] = a;
            hi[axis] = z;
        } else {
            lo[axis] = along - t / 2.0;
            hi[axis] = along + t / 2.0;
        }
    }
    [lo, hi]
}

/// A pebble's stone (`lo`, `hi` within the cell), lying on the block below.
fn pebble_box(key: [u32; 3]) -> [[f32; 3]; 2] {
    let jit = jitter(key);
    let (w, d, hgt) = (0.26 + jit(0) * 0.08, 0.2 + jit(8) * 0.08, 0.1 + jit(24) * 0.04);
    let (cx, cz) = (0.5 + jit(16) * 0.4, 0.5 + jit(20) * 0.4);
    [[cx - w / 2.0, 0.0, cz - d / 2.0], [cx + w / 2.0, hgt, cz + d / 2.0]]
}

/// The part of block `def` at `pos` you can aim at and that the outline
/// follows (`lo`, `hi` within the cell): a twig or pebble as drawn, a layer
/// as high as it is (with anything poking out of it). `None` = the whole cell.
pub fn hit_box(registry: &BlockRegistry, def: &voxel::BlockDef, pos: voxel::BlockPos) -> Option<[[f32; 3]; 2]> {
    let n = voxel::CHUNK_SIZE as i32;
    // The same key the mesher uses: the cell in its padded chunk.
    let key = [pos.x.rem_euclid(n) as u32 + 1, pos.y.rem_euclid(n) as u32 + 1, pos.z.rem_euclid(n) as u32 + 1];
    match def.shape {
        voxel::Shape::Twig => Some(twig_box(def, key)),
        voxel::Shape::Pebble => Some(pebble_box(key)),
        voxel::Shape::Layer if def.level < 8 => {
            let mut b = [[0.0; 3], [1.0, def.level as f32 / 8.0, 1.0]];
            if let Some(inner) = def.inside.map(|d| registry.get(d)).filter(|d| d.shape != voxel::Shape::Plant)
                && let Some([lo, hi]) = hit_box(registry, inner, pos)
            {
                for i in 0..3 {
                    b[0][i] = b[0][i].min(lo[i]);
                    b[1][i] = b[1][i].max(hi[i]);
                }
            }
            Some(b)
        }
        _ => None,
    }
}

fn push_detail(def: &voxel::BlockDef, cell: [f32; 3], key: [u32; 3], b: &mut Buffers) {
    let tint = if def.foliage { 1.0 } else { 0.0 };
    let side_tex = def.textures[voxel::Face::PosX as usize] as f32;
    let top_tex = def.textures[voxel::Face::PosY as usize] as f32;
    let off = def.attach.map_or([0, 0, 0], |a| a.offset());
    match def.shape {
        voxel::Shape::Vine => {
            // A panel just off the wall it clings to, seen from both sides; the
            // lower edge sways a little.
            let gap = 0.04;
            let (axis, toward) = if off[0] != 0 { (0, off[0]) } else { (2, off[2]) };
            let plane = if toward > 0 { 1.0 - gap } else { gap };
            let other = if axis == 0 { 2 } else { 0 };
            let corner = |u: f32, v: f32| {
                let mut c = cell;
                c[axis] += plane;
                c[other] += u;
                c[1] += v;
                c
            };
            let corners = [corner(0.0, 0.0), corner(1.0, 0.0), corner(1.0, 1.0), corner(0.0, 1.0)];
            let mut normal = [0.0; 3];
            normal[axis] = -(toward as f32);
            let uvs = [[0.0, 0.999], [0.999, 0.999], [0.999, 0.0], [0.0, 0.0]];
            let sway = [0.5, 0.5, 0.0, 0.0];
            let start = b.pos.len() as u32;
            for i in 0..4 {
                b.pos.push(corners[i]);
                b.nor.push(normal);
                b.uv.push(uvs[i]);
                b.layer.push([pack_layer(top_tex, 0), pack_tint_sway(tint, sway[i])]);
            }
            b.idx.extend_from_slice(&[start, start + 1, start + 2, start, start + 2, start + 3]);
            b.idx.extend_from_slice(&[start, start + 2, start + 1, start, start + 3, start + 2]);
        }
        voxel::Shape::Twig => {
            let [lo, hi] = twig_box(def, key);
            push_box(b, cell, lo, hi, side_tex, tint);
        }
        voxel::Shape::Pebble => {
            let [lo, hi] = pebble_box(key);
            push_box(b, cell, lo, hi, top_tex, tint);
        }
        _ => {}
    }
}

/// Which sides of a cell have a wall block beside them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Walls {
    pub east: bool,
    pub west: bool,
    pub south: bool,
    pub north: bool,
}

/// The boxes (`lo`, `hi` within the cell, 0..1) a piece of furniture is made of.
/// A door spans the gap between walls on two opposite sides (east-west if
/// those are there, else north-south); open, it lies against its hinge side.
/// A chair's back goes against a wall beside it (north if none).
pub fn model_boxes(m: voxel::Model, walls: Walls) -> Vec<([f32; 3], [f32; 3])> {
    use voxel::Model;
    let leg = |x: f32, z: f32, top: f32| ([x, 0.0, z], [x + 0.12, top, z + 0.12]);
    let t = 0.14;
    // A door across x (thin in z) unless walls stand north and south only.
    let across_x = (walls.east || walls.west) || !(walls.north || walls.south);
    match m {
        Model::Table => vec![([0.0, 0.84, 0.0], [1.0, 0.98, 1.0]), leg(0.06, 0.06, 0.84), leg(0.82, 0.06, 0.84), leg(0.06, 0.82, 0.84), leg(0.82, 0.82, 0.84)],
        Model::Chair => {
            let mut v = vec![([0.14, 0.46, 0.14], [0.86, 0.56, 0.86]), leg(0.16, 0.16, 0.46), leg(0.72, 0.16, 0.46), leg(0.16, 0.72, 0.46), leg(0.72, 0.72, 0.46)];
            let back = if walls.north {
                ([0.14, 0.56, 0.14], [0.86, 1.0, 0.24])
            } else if walls.east {
                ([0.76, 0.56, 0.14], [0.86, 1.0, 0.86])
            } else if walls.south {
                ([0.14, 0.56, 0.76], [0.86, 1.0, 0.86])
            } else if walls.west {
                ([0.14, 0.56, 0.14], [0.24, 1.0, 0.86])
            } else {
                ([0.14, 0.56, 0.14], [0.86, 1.0, 0.24])
            };
            v.push(back);
            v
        }
        Model::Door if across_x => vec![([0.0, 0.0, 0.5 - t / 2.0], [1.0, 1.0, 0.5 + t / 2.0])],
        Model::Door => vec![([0.5 - t / 2.0, 0.0, 0.0], [0.5 + t / 2.0, 1.0, 1.0])],
        // Swung open on the west (or north) edge, standing along the other axis.
        Model::DoorOpen if across_x => vec![([0.0, 0.0, 0.0], [t, 1.0, 1.0])],
        Model::DoorOpen => vec![([0.0, 0.0, 0.0], [1.0, 1.0, t])],
        Model::ChestOpen => chest_body(),
        Model::Chest => {
            let mut v = chest_body();
            v.push(CHEST_LID);
            v
        }
        // Two upright boxes crossed, so it reads round from every side.
        Model::Barrel => vec![([0.1875, 0.0, 0.0625], [0.8125, 0.9375, 0.9375]), ([0.0625, 0.0, 0.1875], [0.9375, 0.9375, 0.8125])],
        // Links turned alternately, a little apart.
        Model::Notch { side, depth } => notch_boxes(side, depth),
        Model::Chips { face, depth } => chip_boxes(face, depth, [0; 3], false).into_iter().map(|(lo, hi, _)| (lo, hi)).collect(),
        Model::Chain => (0..4)
            .map(|k| {
                let y = k as f32 * 0.25;
                if k % 2 == 0 { ([0.47, y, 0.42], [0.53, y + 0.25, 0.58]) } else { ([0.42, y, 0.47], [0.58, y + 0.25, 0.53]) }
            })
            .collect(),
    }
}

/// A standing log with a stepped wedge chopped into `side`, `depth` eighths
/// deep: slabs one eighth thick from that face inward, each missing a band
/// around the middle that narrows (two eighths a step) to nothing at the
/// bottom of the cut, so it reads as a voxel triangle.
pub fn notch_boxes(side: voxel::Side, depth: u8) -> Vec<([f32; 3], [f32; 3])> {
    let depth = depth.min(7) as i32;
    let off = side.offset();
    let axis = if off[0] != 0 { 0 } else { 2 };
    let positive = off[axis] > 0;
    // Half the height of the cut (in eighths) at `k` eighths in from the face.
    let half = |k: i32| if k < depth { ((depth - k + 1) / 2).min(3) } else { 0 };
    let mut boxes = Vec::new();
    let mut k0 = 0;
    while k0 < 8 {
        let h = half(k0);
        let mut k1 = k0 + 1;
        while k1 < 8 && half(k1) == h {
            k1 += 1;
        }
        let (a0, a1) = if positive { (1.0 - k1 as f32 / 8.0, 1.0 - k0 as f32 / 8.0) } else { (k0 as f32 / 8.0, k1 as f32 / 8.0) };
        let mut piece = |y0: i32, y1: i32| {
            let (mut lo, mut hi) = ([0.0, y0 as f32 / 8.0, 0.0], [1.0, y1 as f32 / 8.0, 1.0]);
            lo[axis] = a0;
            hi[axis] = a1;
            boxes.push((lo, hi));
        };
        if h == 0 {
            piece(0, 8);
        } else {
            piece(0, 4 - h);
            piece(4 + h, 8);
        }
        k0 = k1;
    }
    boxes
}

/// A stone or ore block with chunks chipped out of `face`, `depth` stages in,
/// at `pos` (its place in the chunk picks the pattern; `voxel::chips`): what's
/// left as boxes, and whether each is an ore chunk.
pub fn chip_boxes(face: voxel::Face, depth: u8, pos: [i32; 3], ore: bool) -> Vec<([f32; 3], [f32; 3], bool)> {
    let seed = voxel::chips::seed(pos);
    let ore = if ore { voxel::chips::ore_cells(seed) } else { Vec::new() };
    voxel::chips::boxes(&voxel::chips::chip(face, depth, seed, &ore), &ore)
}

/// Chipped stone or ore: the block's own tile on stone, and for ore blocks
/// the plain tile of its rock (`rock`, default stone) round the ore chunks, which keep the ore tile.
fn push_chips(def: &voxel::BlockDef, registry: &BlockRegistry, cell: [f32; 3], face: voxel::Face, depth: u8, b: &mut Buffers) {
    let ore = def.material == "ore";
    let stone = def.rock.or_else(|| registry.id("stone")).map(|s| registry.get(s).textures);
    let pos = cell.map(|v| v as i32);
    for (lo, hi, is_ore) in chip_boxes(face, depth, pos, ore) {
        let tiles = if ore && !is_ore { stone.unwrap_or(def.textures) } else { def.textures };
        push_box_with(b, cell, lo, hi, 0.0, |f| tiles[f as usize] as f32);
    }
}

/// A notched log: bark on the outside of the cell, fresh wood (the end-grain
/// tile) on every face the cut opened up.
fn push_notch(def: &voxel::BlockDef, cell: [f32; 3], side: voxel::Side, depth: u8, b: &mut Buffers) {
    let bark = def.textures[voxel::Face::PosX as usize] as f32;
    let wood = def.textures[voxel::Face::PosY as usize] as f32;
    for (lo, hi) in notch_boxes(side, depth) {
        push_box_with(b, cell, lo, hi, 0.0, |face| {
            let axis = face.axis();
            let at = if face.is_positive() { hi[axis] } else { lo[axis] };
            let outside = at <= 0.0 || at >= 1.0;
            if outside && axis != 1 { bark } else { wood }
        });
    }
}

/// The chest's lid (`lo`, `hi` in the cell): `chest_lid` swings a copy of it.
pub const CHEST_LID: ([f32; 3], [f32; 3]) = ([0.06, 0.62, 0.06], [0.94, 0.8, 0.94]);

/// The chest's box: a floor and four walls, open on top.
fn chest_body() -> Vec<([f32; 3], [f32; 3])> {
    let (lo, hi, w, top) = (0.08, 0.92, 0.08, 0.62);
    vec![
        ([lo, 0.0, lo], [hi, 0.1, hi]),
        ([lo, 0.0, lo], [hi, top, lo + w]),
        ([lo, 0.0, hi - w], [hi, top, hi]),
        ([lo, 0.0, lo + w], [lo + w, top, hi - w]),
        ([hi - w, 0.0, lo + w], [hi, top, hi - w]),
    ]
}

/// A few boxes (`lo`, `hi` from 0 to 1, around a cell whose low corner is the
/// origin) as one mesh for the voxel material, textured with `tile` and lit
/// by `light` (sky, torch levels 0..=15).
pub fn boxes_mesh(boxes: &[([f32; 3], [f32; 3])], tile: u32, light: (u8, u8)) -> Option<Mesh> {
    let mut b = Buffers::default();
    for (lo, hi) in boxes {
        push_box(&mut b, [0.0; 3], *lo, *hi, tile as f32, 0.0);
    }
    let lit = light_color([light.0 * 4, light.1 * 4]);
    b.light.resize(b.pos.len(), lit);
    b.into_mesh()
}

/// A flat water surface `size` blocks square from the origin, facing up (the tide
/// over the Flooded Crypt's sea, `astral::sea`), textured with `tile` in full sky light.
/// Texture coordinates run one tile per block, so moving it by whole blocks keeps them in place.
pub fn sheet_mesh(size: f32, tile: u32) -> Mesh {
    let mut b = Buffers::default();
    for [x, z] in [[0.0, 0.0], [size, 0.0], [size, size], [0.0, size]] {
        b.pos.push([x, 0.0, z]);
        b.nor.push([0.0, 1.0, 0.0]);
        b.uv.push([x, z]);
        b.layer.push([pack_layer(tile as f32, 0), pack_tint_sway(0.0, 0.0)]);
        b.light.push(light_color([voxel::light::MAX * 4, 0]));
    }
    b.idx.extend_from_slice(&[0, 2, 1, 0, 3, 2]);
    b.into_mesh().expect("a quad")
}

/// A snow layer or puddle: its top at `level` eighths (water a little lower,
/// like a real waterline) and the sides that `hidden` doesn't cover.
fn push_layer(def: &voxel::BlockDef, cell: [f32; 3], hidden: impl Fn(i32, i32, i32) -> bool, b: &mut Buffers) {
    let mut h = def.level as f32 / 8.0;
    if def.translucent {
        h -= 0.06;
    }
    let mut one = Buffers::default();
    push_box_with(&mut one, cell, [0.0; 3], [1.0, h, 1.0], 0.0, |f| def.textures[f as usize] as f32);
    // Grass-topped layers: the season tints the top like a grass block's, and
    // the sides show the top of their tile, so the grass edge sits at the layer's top.
    if def.foliage {
        let top = voxel::Face::ALL.iter().position(|f| *f == voxel::Face::PosY).unwrap_or(0);
        for l in &mut one.layer[top * 4..top * 4 + 4] {
            l[1] = pack_tint_sway(0.5, 0.0);
        }
    }
    for (i, face) in voxel::Face::ALL.into_iter().enumerate() {
        if face.axis() != 1 {
            for uv in &mut one.uv[i * 4..i * 4 + 4] {
                uv[1] = (uv[1] - (1.0 - h)).max(0.0);
            }
        }
    }
    // push_box writes the faces in `Face::ALL` order, four corners and six indices each.
    for (i, face) in voxel::Face::ALL.into_iter().enumerate() {
        let n = face.normal();
        let show = match face {
            voxel::Face::NegY => false,
            voxel::Face::PosY => def.level < 8 || !hidden(0, 1, 0),
            _ => !hidden(n[0], n[1], n[2]),
        };
        if !show {
            continue;
        }
        let start = b.pos.len() as u32;
        b.pos.extend_from_slice(&one.pos[i * 4..i * 4 + 4]);
        b.nor.extend_from_slice(&one.nor[i * 4..i * 4 + 4]);
        b.uv.extend_from_slice(&one.uv[i * 4..i * 4 + 4]);
        b.layer.extend_from_slice(&one.layer[i * 4..i * 4 + 4]);
        b.idx.extend(one.idx[i * 6..i * 6 + 6].iter().map(|k| k - i as u32 * 4 + start));
    }
}

/// A small box inside a cell (`lo`/`hi` from 0 to 1), textured with the part of
/// the tile under each face so it looks carved from the block.
fn push_box(b: &mut Buffers, cell: [f32; 3], lo: [f32; 3], hi: [f32; 3], tex: f32, tint: f32) {
    push_box_with(b, cell, lo, hi, tint, |_| tex);
}

/// [`push_box`] with a texture layer picked per face.
fn push_box_with(b: &mut Buffers, cell: [f32; 3], lo: [f32; 3], hi: [f32; 3], tint: f32, tex_of: impl Fn(voxel::Face) -> f32) {
    for face in voxel::Face::ALL {
        let tex = tex_of(face);
        let axis = face.axis();
        let (ua, va) = face.plane_axes();
        let at = if face.is_positive() { hi[axis] } else { lo[axis] };
        let corner = |u: f32, v: f32| {
            let mut c = [0.0; 3];
            c[axis] = at;
            c[ua] = u;
            c[va] = v;
            c
        };
        let local = [corner(lo[ua], lo[va]), corner(hi[ua], lo[va]), corner(hi[ua], hi[va]), corner(lo[ua], hi[va])];
        let normal = face.normal().map(|v| v as f32);
        let start = b.pos.len() as u32;
        for c in local {
            b.pos.push([cell[0] + c[0], cell[1] + c[1], cell[2] + c[2]]);
            b.nor.push(normal);
            // Sample the tile where this face sits, laid out like terrain faces
            // (`push_quad`): on the sides u runs along the ground and v down from
            // the top, so the tile stands upright on x faces too.
            let (u, v) = match axis {
                0 => (c[2], 1.0 - c[1]),
                1 => (c[0], c[2]),
                _ => (c[0], 1.0 - c[1]),
            };
            b.uv.push([u.clamp(0.0, 0.999), v.clamp(0.0, 0.999)]);
            b.layer.push([pack_layer(tex, 0), pack_tint_sway(tint, 0.0)]);
        }
        // Wind counter-clockwise seen from outside: u x v points along +X, -Y
        // and +Z for the three plane layouts, so flip where the face is the other way.
        if face.is_positive() == (axis != 1) {
            b.idx.extend_from_slice(&[start, start + 1, start + 2, start, start + 2, start + 3]);
        } else {
            b.idx.extend_from_slice(&[start, start + 2, start + 1, start, start + 3, start + 2]);
        }
    }
}

/// UV_1.x carries the texture layer in its whole part and the corner shading
/// (0 open .. 1 deep crease) in its fraction, so shading costs no extra vertex
/// data. The layer is the same on all four corners, so `floor` in the shader
/// gets it back exactly; the 0.05 keeps interpolation from dipping below it.
pub fn pack_layer(layer: f32, ao: u8) -> f32 {
    layer + 0.05 + 0.9 * (ao as f32 / 3.0)
}

fn push_quad(q: &Quad, registry: &BlockRegistry, b: &mut Buffers) {
    let axis = q.face.axis();
    let (ua, va) = q.face.plane_axes();
    let mut base = [q.origin[0] as f32, q.origin[1] as f32, q.origin[2] as f32];
    if q.face.is_positive() {
        base[axis] += 1.0;
    }
    let (su, sv) = (q.size_u as f32, q.size_v as f32);
    let corner = |du: f32, dv: f32| {
        let mut c = base;
        c[ua] += du;
        c[va] += dv;
        c
    };
    let def = registry.get(q.block);
    // Water surfaces sit a little lower than a full block, like a real waterline.
    let lower_top = def.translucent && !def.solid && q.face == voxel::Face::PosY;
    let corners = [corner(0.0, 0.0), corner(su, 0.0), corner(su, sv), corner(0.0, sv)];
    let normal = q.face.normal().map(|v| v as f32);
    let tex = def.textures[q.face as usize] as f32;
    // UV_1.y: how strongly the season tints this face (see `foliage` in
    // blocks.ron): fully for leaves, half for the top of grass and moss.
    let foliage = match (def.foliage, def.opaque) {
        (true, false) => 1.0,
        (true, true) if q.face == voxel::Face::PosY => 0.5,
        _ => 0.0,
    };
    // Corner shading in `corners` order; none on water and ice.
    let ao = if def.translucent { [0; 4] } else { [q.ao[0], q.ao[1], q.ao[3], q.ao[2]] };
    let lit = [q.light[0], q.light[1], q.light[3], q.light[2]];
    // Leaves (see-through foliage) rustle a little.
    let sway = if def.foliage && !def.opaque { LEAF_SWAY } else { 0.0 };
    // Tile v runs along y on x and z faces and along z on y faces; turn the
    // tile where that isn't the grain (and the face isn't a cut end).
    let v_axis = if axis == 1 { 2 } else { 1 };
    let grain = def.axis.index();
    let grain_turns = axis != grain && v_axis != grain;
    let start = b.pos.len() as u32;
    for (i, mut c) in corners.into_iter().enumerate() {
        if lower_top {
            c[1] -= 0.12;
        }
        b.pos.push(c);
        b.nor.push(normal);
        // Texture coordinates from position: upright on walls, and continuous
        // across a merged quad so `fract` tiles it once per block.
        let uv = match axis {
            0 => [c[2], -c[1]],
            1 => [c[0], c[2]],
            _ => [c[0], -c[1]],
        };
        // A lying log turns its bark so the grain runs along the log.
        b.uv.push(if grain_turns { [uv[1], uv[0]] } else { uv });
        b.layer.push([pack_layer(tex, ao[i]), pack_tint_sway(foliage, sway)]);
        b.light.push(light_color(lit[i]));
    }
    // u x v points along +axis for x and z faces, and along -axis for y faces.
    let flip = (axis == 1) == q.face.is_positive();
    // Split along the diagonal that keeps a dark corner in its own triangle,
    // so shading doesn't smear across the face.
    let other = ao[0] as u32 + ao[2] as u32 > ao[1] as u32 + ao[3] as u32;
    let s = start;
    b.idx.extend_from_slice(&match (flip, other) {
        (false, false) => [s, s + 1, s + 2, s, s + 2, s + 3],
        (true, false) => [s, s + 2, s + 1, s, s + 3, s + 2],
        (false, true) => [s, s + 1, s + 3, s + 1, s + 2, s + 3],
        (true, true) => [s, s + 3, s + 1, s + 1, s + 3, s + 2],
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wedge_grows_into_the_side_it_was_cut_from() {
        let filled = |boxes: &[([f32; 3], [f32; 3])], p: [f32; 3]| boxes.iter().any(|(lo, hi)| (0..3).all(|k| lo[k] < p[k] && p[k] < hi[k]));
        let volume = |boxes: &[([f32; 3], [f32; 3])]| boxes.iter().map(|(lo, hi)| (0..3).map(|k| hi[k] - lo[k]).product::<f32>()).sum::<f32>();
        let mut last = 1.0 + 1e-4;
        for depth in 1..=voxel::NOTCH_STAGES {
            let boxes = notch_boxes(voxel::Side::East, depth);
            assert!(boxes.iter().all(|(lo, hi)| (0..3).all(|k| 0.0 <= lo[k] && lo[k] < hi[k] && hi[k] <= 1.0)));
            let v = volume(&boxes);
            assert!(v < last, "deeper takes more out ({depth})");
            last = v;
            // Open at the middle of the east face, solid at the back and at the face's top and bottom.
            assert!(!filled(&boxes, [0.99, 0.5, 0.5]));
            assert!(filled(&boxes, [0.01, 0.5, 0.5]));
            assert!(filled(&boxes, [0.99, 0.05, 0.5]) && filled(&boxes, [0.99, 0.95, 0.5]));
            // The cut reaches `depth` eighths in, and no further.
            let d = depth as f32 / 8.0;
            assert!(!filled(&boxes, [1.0 - d + 0.01, 0.5, 0.5]));
            assert!(filled(&boxes, [1.0 - d - 0.01, 0.5, 0.5]));
        }
        // On the west side it opens at x = 0; north (-z) at z = 0.
        assert!(!filled(&notch_boxes(voxel::Side::West, 4), [0.01, 0.5, 0.5]));
        assert!(!filled(&notch_boxes(voxel::Side::North, 4), [0.5, 0.5, 0.01]));
        assert!(filled(&notch_boxes(voxel::Side::North, 4), [0.5, 0.5, 0.99]));
    }

    #[test]
    fn doors_span_the_gap_between_walls_and_swing_against_the_hinge() {
        let ew = Walls { east: true, west: true, ..Walls::default() };
        let ns = Walls { north: true, south: true, ..Walls::default() };
        let door = |w| model_boxes(voxel::Model::Door, w)[0];
        // Between east and west walls: wide in x, thin in z.
        let (lo, hi) = door(ew);
        assert!(hi[0] - lo[0] > 0.9 && hi[2] - lo[2] < 0.2);
        let (lo, hi) = door(ns);
        assert!(hi[2] - lo[2] > 0.9 && hi[0] - lo[0] < 0.2);
        // Open, it turns the other way.
        let (lo, hi) = model_boxes(voxel::Model::DoorOpen, ew)[0];
        assert!(hi[2] - lo[2] > 0.9 && hi[0] - lo[0] < 0.2);
        for m in [voxel::Model::Chair, voxel::Model::Table, voxel::Model::Door, voxel::Model::DoorOpen, voxel::Model::Chest, voxel::Model::ChestOpen, voxel::Model::Chain, voxel::Model::Barrel] {
            for (lo, hi) in model_boxes(m, ew) {
                assert!((0..3).all(|k| 0.0 <= lo[k] && lo[k] < hi[k] && hi[k] <= 1.0), "{m:?}");
            }
        }
    }

    #[test]
    fn tint_and_sway_pack_and_unpack() {
        for tint in [0.0, 0.5, 1.0] {
            for k in 0..=SWAY_STEPS as u32 {
                let sway = k as f32 / SWAY_STEPS;
                let (t, s) = unpack_tint_sway(pack_tint_sway(tint, sway));
                assert!((t - tint).abs() < 1e-4 && (s - sway).abs() < 1e-4, "{tint} {sway} -> {t} {s}");
            }
        }
        assert_eq!(pack_tint_sway(0.5, 0.0), 0.5);
    }

    #[test]
    fn lying_logs_turn_their_bark_along_the_grain() {
        let tiles = voxel::TileSheet::from_ron(include_str!("../../../assets/textures/blocks.ron")).unwrap();
        let reg = BlockRegistry::from_ron(include_str!("../../../assets/data/blocks.ron"), &tiles).unwrap();
        // How far the tile's v changes along each world axis over one face.
        let v_along = |name: &str, face: voxel::Face| {
            let mut b = Buffers::default();
            let q = Quad { face, block: reg.expect(name), origin: [1, 1, 1], size_u: 1, size_v: 1, ao: [0; 4], light: [[0, 0]; 4] };
            push_quad(&q, &reg, &mut b);
            let mut d = [0.0f32; 3];
            for i in 1..4 {
                for k in 0..3 {
                    let dp = b.pos[i][k] - b.pos[0][k];
                    if dp.abs() > 0.5 {
                        d[k] = d[k].max((b.uv[i][1] - b.uv[0][1]).abs() / dp.abs());
                    }
                }
            }
            d
        };
        use voxel::Face::*;
        // Standing: v runs up the sides.
        assert_eq!(v_along("log", PosX)[1], 1.0);
        // Lying along x: v runs along x on the top and the sides.
        assert_eq!(v_along("log_x", PosY)[0], 1.0);
        assert_eq!(v_along("log_x", NegZ)[0], 1.0);
        // Lying along z: v runs along z on the top and the sides.
        assert_eq!(v_along("log_z", PosY)[2], 1.0);
        assert_eq!(v_along("log_z", PosX)[2], 1.0);
    }

    #[test]
    fn box_sides_stand_upright() {
        // A half-high box: on every side face v runs straight down from the
        // top (v 0 at the top edge), and u along the ground.
        let mut b = Buffers::default();
        push_box(&mut b, [0.0; 3], [0.0; 3], [1.0, 0.5, 1.0], 1.0, 0.0);
        for (i, face) in voxel::Face::ALL.into_iter().enumerate() {
            if face.axis() == 1 {
                continue;
            }
            for k in i * 4..i * 4 + 4 {
                let [_, y, _] = b.pos[k];
                let [_, v] = b.uv[k];
                assert!((v - (1.0 - y).min(0.999)).abs() < 1e-5, "{face:?}: v {v} at y {y}");
            }
        }
    }

    #[test]
    fn box_faces_point_outward() {
        let mut b = Buffers::default();
        push_box(&mut b, [3.0, 4.0, 5.0], [0.2, 0.0, 0.3], [0.6, 0.1, 0.5], 1.0, 0.0);
        assert_eq!(b.idx.len(), 36);
        for tri in b.idx.chunks(3) {
            let [a, c, d] = [tri[0], tri[1], tri[2]].map(|i| Vec3::from(b.pos[i as usize]));
            let n = (c - a).cross(d - a).normalize();
            let want = Vec3::from(b.nor[tri[0] as usize]);
            assert!(n.dot(want) > 0.99, "triangle normal {n} vs face normal {want}");
        }
    }
}

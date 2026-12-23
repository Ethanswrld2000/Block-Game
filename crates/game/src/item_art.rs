//! Item pictures, from three sprite sheets in `assets/textures/icons/`:
//! `items.png` (food, materials, clothes, bags, torches), `weapons.png`
//! (tools and weapons) and `blocks.png` (blocks, drawn as little cubes). Each
//! has a `.ron` listing where every item's sprite sits; sprites are
//! `CELL` (20) pixels per inventory cell, so a 2x3 item is 40 x 60.
//! `tools/gen_item_art.py` draws placeholders for items without one.
//!
//! The inventory and hotbar draw the sprite at 2x. In 3D (held in your
//! hand, lying on the ground) each opaque pixel becomes a little slab, so
//! repainting a sprite also changes the model; tools and weapons get real
//! thickness per part from `item_model` (`icons/models.ron`).

use std::collections::HashMap;

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use serde::Deserialize;

use crate::items::{ItemId, ItemKind, Items};

/// Sprite pixels per inventory cell.
pub const CELL: u32 = 20;

/// Which sheet an item's sprite is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sheet {
    Items,
    Weapons,
    Blocks,
}

impl Sheet {
    pub const ALL: [Sheet; 3] = [Sheet::Items, Sheet::Weapons, Sheet::Blocks];

    pub fn of(kind: &ItemKind) -> Sheet {
        match kind {
            ItemKind::Tool { .. } => Sheet::Weapons,
            ItemKind::Block(_) => Sheet::Blocks,
            _ => Sheet::Items,
        }
    }

    fn ron(self) -> &'static str {
        match self {
            Sheet::Items => include_str!("../../../assets/textures/icons/items.ron"),
            Sheet::Weapons => include_str!("../../../assets/textures/icons/weapons.ron"),
            Sheet::Blocks => include_str!("../../../assets/textures/icons/blocks.ron"),
        }
    }

    fn path(self) -> &'static str {
        match self {
            Sheet::Items => "textures/icons/items.png",
            Sheet::Weapons => "textures/icons/weapons.png",
            Sheet::Blocks => "textures/icons/blocks.png",
        }
    }
}

#[derive(Deserialize)]
struct SheetSpec {
    #[allow(dead_code)]
    cell: u32,
    sprites: HashMap<String, (u32, u32, u32, u32)>,
}

/// Where each item's sprite is: the sheet, and its rectangle in pixels.
pub fn layout(items: &Items) -> Vec<Option<(Sheet, URect)>> {
    let specs: Vec<(Sheet, SheetSpec)> =
        Sheet::ALL.iter().map(|&s| (s, ron::from_str(s.ron()).unwrap_or_else(|e| panic!("{}: {e}", s.path())))).collect();
    items
        .ids()
        .map(|id| {
            let item = items.get(id);
            let sheet = Sheet::of(&item.kind);
            let spec = &specs.iter().find(|(s, _)| *s == sheet)?.1;
            let (x, y, w, h) = *spec.sprites.get(&item.name)?;
            Some((sheet, URect::new(x, y, x + w, y + h)))
        })
        .collect()
}

pub struct ItemArtPlugin;

impl Plugin for ItemArtPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(crate::menu::GameStartup, setup).add_systems(crate::menu::GameUpdate, build_models);
    }
}

/// The sheets, where each sprite is, and (once the sheets have loaded) a 3D
/// model made from each sprite.
#[derive(Resource)]
pub struct ItemArt {
    sheets: [Handle<Image>; 3],
    sprites: Vec<Option<(Sheet, URect)>>,
    models: Vec<Option<Handle<Mesh>>>,
    materials: [Handle<StandardMaterial>; 3],
    /// The models are built.
    pub ready: bool,
    /// Pictures filmed from items' 3D models (`item_3d`), used in place of their sprites.
    icons: Vec<Option<Handle<Image>>>,
    /// Better versions of an item use the plain one's sprite.
    items: Items,
}

impl ItemArt {
    /// Where an item's sprite is kept: its plain version's slot.
    fn slot(&self, id: ItemId) -> usize {
        self.items.get(id).base.0 as usize
    }

    fn sheet(&self, s: Sheet) -> usize {
        Sheet::ALL.iter().position(|&x| x == s).unwrap()
    }

    /// The sprite's size in sheet pixels.
    pub fn size(&self, id: ItemId) -> Option<UVec2> {
        self.sprites.get(self.slot(id)).copied().flatten().map(|(_, r)| r.size())
    }

    /// The item's picture as a UI image: its filmed 3D model if it has one, else its sprite.
    pub fn image(&self, id: ItemId) -> Option<ImageNode> {
        if let Some(icon) = self.icons.get(self.slot(id)).cloned().flatten() {
            return Some(ImageNode::new(icon));
        }
        let (sheet, r) = self.sprites.get(self.slot(id)).copied().flatten()?;
        Some(ImageNode { image: self.sheets[self.sheet(sheet)].clone(), rect: Some(r.as_rect()), ..default() })
    }

    /// Use a filmed picture of the item's 3D model as its icon.
    pub fn set_icon(&mut self, id: ItemId, image: Handle<Image>) {
        let slot = self.slot(id);
        if self.icons.len() <= slot {
            self.icons.resize(slot + 1, None);
        }
        self.icons[slot] = Some(image);
    }

    /// The sprite's average colour (its opaque pixels), once the sheet has loaded.
    pub fn average_color(&self, id: ItemId, images: &Assets<Image>) -> Option<Color> {
        let (sheet, r) = self.sprites.get(self.slot(id)).copied().flatten()?;
        let img = images.get(&self.sheets[self.sheet(sheet)])?;
        let (mut sum, mut n) = (Vec3::ZERO, 0.0);
        for y in r.min.y..r.max.y {
            for x in r.min.x..r.max.x {
                if let Ok(c) = img.get_color_at(x, y)
                    && c.alpha() > 0.5
                {
                    let s = c.to_srgba();
                    sum += Vec3::new(s.red, s.green, s.blue);
                    n += 1.0;
                }
            }
        }
        (n > 0.0).then(|| {
            let a = sum / n;
            Color::srgb(a.x, a.y, a.z)
        })
    }

    /// The 3D model made from the sprite, one unit per pixel, centred, the
    /// sprite's up along +Y and its face towards +Z.
    pub fn model(&self, id: ItemId) -> Option<(Handle<Mesh>, Handle<StandardMaterial>)> {
        let mesh = self.models.get(self.slot(id)).cloned().flatten()?;
        let (sheet, _) = self.sprites[self.slot(id)]?;
        Some((mesh, self.materials[self.sheet(sheet)].clone()))
    }
}

fn setup(mut commands: Commands, assets: Res<AssetServer>, items: Res<Items>, mut materials: ResMut<Assets<StandardMaterial>>) {
    let sprites = layout(&items);
    for id in items.ids() {
        let item = items.get(id);
        match sprites[id.0 as usize] {
            None => warn!("item '{}' has no sprite; run tools/gen_item_art.py", item.name),
            Some((_, r)) if r.size() != UVec2::new(item.size.0 as u32, item.size.1 as u32) * CELL => {
                warn!("item '{}' takes {}x{} cells, so its sprite should be {}x{} px", item.name, item.size.0, item.size.1, item.size.0 as u32 * CELL, item.size.1 as u32 * CELL)
            }
            _ => {}
        }
    }
    let sheets = Sheet::ALL.map(|s| assets.load(s.path()));
    let materials = sheets.clone().map(|image| {
        materials.add(StandardMaterial { base_color_texture: Some(image), perceptual_roughness: 0.9, reflectance: 0.2, ..default() })
    });
    let models = vec![None; sprites.len()];
    commands.insert_resource(ItemArt { sheets, sprites, models, materials, ready: false, icons: Vec::new(), items: items.clone() });
}

fn build_models(art: Option<ResMut<ItemArt>>, images: Res<Assets<Image>>, mut meshes: ResMut<Assets<Mesh>>) {
    let Some(mut art) = art else { return };
    if art.ready {
        return;
    }
    let Some(sheets) = art.sheets.iter().map(|h| images.get(h)).collect::<Option<Vec<_>>>() else { return };
    let forms = crate::item_model::forms();
    let models = art
        .sprites
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let (sheet, r) = (*s)?;
            let item = art.items.get(ItemId(i as u16));
            let shield = item.shield.is_some();
            let img = sheets[Sheet::ALL.iter().position(|&x| x == sheet).unwrap()];
            let size = img.size();
            let solid = |x: i32, y: i32| {
                x >= 0
                    && y >= 0
                    && (x as u32) < r.width()
                    && (y as u32) < r.height()
                    && img.get_color_at(r.min.x + x as u32, r.min.y + y as u32).is_ok_and(|c| c.alpha() > 0.5)
            };
            // A shield is a real round shield with its picture on the face;
            // tools and weapons in models.ron are shaped in 3D.
            if shield {
                return Some(meshes.add(shield_mesh(r, size)));
            }
            if let Some(form) = forms.get(&item.name) {
                let depth = |x: i32, y: i32| if solid(x, y) { form.thickness(x as u32, y as u32) } else { 0.0 };
                let dark = |x: i32, y: i32| {
                    solid(x, y)
                        && img.get_color_at(r.min.x + x as u32, r.min.y + y as u32).is_ok_and(|c| {
                            let s = c.to_srgba();
                            s.red.max(s.green).max(s.blue) < crate::item_model::DARK
                        })
                };
                return Some(meshes.add(crate::item_model::build(r, size, depth, dark).mesh()));
            }
            Some(meshes.add(extrude(r, size, solid)))
        })
        .collect();
    art.models = models;
    art.ready = true;
}

/// Thickness of a sprite's model, in pixels.
const DEPTH: f32 = 1.5;

/// A sprite turned into a model: the front and back faces of each row of
/// opaque pixels, and a side wherever an opaque pixel meets an empty one.
/// One unit per pixel, centred on the sprite.
pub fn extrude(r: URect, sheet: UVec2, solid: impl Fn(i32, i32) -> bool) -> Mesh {
    let (w, h) = (r.width() as i32, r.height() as i32);
    let (sw, sh) = (sheet.x as f32, sheet.y as f32);
    let (mut pos, mut nor, mut uv, mut idx) = (Vec::<[f32; 3]>::new(), Vec::<[f32; 3]>::new(), Vec::<[f32; 2]>::new(), Vec::<u32>::new());
    // Sprite pixel (x, y) (y down) to model space (y up), centred.
    let at = |x: f32, y: f32, z: f32| [x - w as f32 / 2.0, h as f32 / 2.0 - y, z];
    let tex = |x: f32, y: f32| [(r.min.x as f32 + x) / sw, (r.min.y as f32 + y) / sh];
    let mut quad = |corners: [[f32; 3]; 4], uvs: [[f32; 2]; 4], n: [f32; 3]| {
        let start = pos.len() as u32;
        pos.extend(corners);
        uv.extend(uvs);
        nor.extend([n; 4]);
        idx.extend([start, start + 1, start + 2, start, start + 2, start + 3]);
    };
    let z = DEPTH / 2.0;
    for y in 0..h {
        let mut x = 0;
        while x < w {
            if !solid(x, y) {
                x += 1;
                continue;
            }
            let x0 = x;
            while x < w && solid(x, y) {
                x += 1;
            }
            let (a, b, yf) = (x0 as f32, x as f32, y as f32);
            let uvs = [tex(a, yf + 1.0), tex(b, yf + 1.0), tex(b, yf), tex(a, yf)];
            // Front (counter-clockwise seen from +Z) and back.
            quad([at(a, yf + 1.0, z), at(b, yf + 1.0, z), at(b, yf, z), at(a, yf, z)], uvs, [0.0, 0.0, 1.0]);
            quad([at(b, yf + 1.0, -z), at(a, yf + 1.0, -z), at(a, yf, -z), at(b, yf, -z)], [uvs[1], uvs[0], uvs[3], uvs[2]], [0.0, 0.0, -1.0]);
        }
    }
    for y in 0..h {
        for x in 0..w {
            if !solid(x, y) {
                continue;
            }
            let (xf, yf) = (x as f32, y as f32);
            let c = tex(xf + 0.5, yf + 0.5);
            let uvs = [c; 4];
            if !solid(x - 1, y) {
                quad([at(xf, yf + 1.0, -z), at(xf, yf + 1.0, z), at(xf, yf, z), at(xf, yf, -z)], uvs, [-1.0, 0.0, 0.0]);
            }
            if !solid(x + 1, y) {
                quad([at(xf + 1.0, yf + 1.0, z), at(xf + 1.0, yf + 1.0, -z), at(xf + 1.0, yf, -z), at(xf + 1.0, yf, z)], uvs, [1.0, 0.0, 0.0]);
            }
            if !solid(x, y - 1) {
                quad([at(xf, yf, z), at(xf + 1.0, yf, z), at(xf + 1.0, yf, -z), at(xf, yf, -z)], uvs, [0.0, 1.0, 0.0]);
            }
            if !solid(x, y + 1) {
                quad([at(xf, yf + 1.0, -z), at(xf + 1.0, yf + 1.0, -z), at(xf + 1.0, yf + 1.0, z), at(xf, yf + 1.0, z)], uvs, [0.0, -1.0, 0.0]);
            }
        }
    }
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD | RenderAssetUsages::MAIN_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, nor)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uv)
        .with_inserted_indices(Indices::U32(idx))
}

/// A shield's model from its round sprite, one unit per pixel, centred, its
/// face (the sprite) towards +Z: a disc bowed outward, the picture mapped
/// straight onto the front and the inside, a raised boss in the middle, a
/// rim round the edge, and a grip bar across the back.
pub fn shield_mesh(r: URect, sheet: UVec2) -> Mesh {
    const RINGS: usize = 12;
    const SEGMENTS: usize = 40;
    /// Thickness of the boards, how far the middle bows out, and the boss.
    const THICK: f32 = 1.6;
    const BOW: f32 = 3.0;
    const BOSS: (f32, f32) = (4.0, 2.2);
    let (w, h) = (r.width() as f32, r.height() as f32);
    let radius = w.min(h) / 2.0 - 0.3;
    let (sw, sh) = (sheet.x as f32, sheet.y as f32);
    // Model (x, y) to the sprite pixel under it (y down), kept inside the sprite.
    let tex = |x: f32, y: f32| [(r.min.x as f32 + (w / 2.0 + x).clamp(0.5, w - 0.5)) / sw, (r.min.y as f32 + (h / 2.0 - y).clamp(0.5, h - 0.5)) / sh];
    let bow = |d: f32| BOW * (1.0 - (d / radius).powi(2));
    let boss = |d: f32| BOSS.1 * (1.0 - (d / BOSS.0).powi(2)).max(0.0).sqrt();
    let front = |d: f32| THICK / 2.0 + bow(d) + boss(d);
    let back = |d: f32| -THICK / 2.0 + bow(d);
    let (mut pos, mut uv, mut idx) = (Vec::<[f32; 3]>::new(), Vec::<[f32; 2]>::new(), Vec::<u32>::new());
    // Rings packed closer near the boss so it stays round.
    let ring = |i: usize| {
        let t = i as f32 / RINGS as f32;
        radius * t.powf(1.3)
    };
    let dir = |j: usize| {
        let a = j as f32 / SEGMENTS as f32 * std::f32::consts::TAU;
        Vec2::new(a.cos(), a.sin())
    };
    // A surface of revolution: rings x segments, `z(d)`; `out` faces it to +Z.
    let surface = |pos: &mut Vec<[f32; 3]>, uv: &mut Vec<[f32; 2]>, idx: &mut Vec<u32>, z: &dyn Fn(f32) -> f32, out: bool| {
        let start = pos.len() as u32;
        for i in 0..=RINGS {
            for j in 0..=SEGMENTS {
                let p = dir(j) * ring(i);
                pos.push([p.x, p.y, z(ring(i))]);
                uv.push(tex(p.x, p.y));
            }
        }
        let row = (SEGMENTS + 1) as u32;
        for i in 0..RINGS as u32 {
            for j in 0..SEGMENTS as u32 {
                let (a, b, c, d) = (start + i * row + j, start + i * row + j + 1, start + (i + 1) * row + j + 1, start + (i + 1) * row + j);
                if out {
                    idx.extend([a, d, c, a, c, b]);
                } else {
                    idx.extend([a, b, c, a, c, d]);
                }
            }
        }
    };
    surface(&mut pos, &mut uv, &mut idx, &front, true);
    surface(&mut pos, &mut uv, &mut idx, &back, false);
    // The rim: a band round the edge, coloured from the sprite's own edge.
    let start = pos.len() as u32;
    for j in 0..=SEGMENTS {
        let p = dir(j) * radius;
        let edge = dir(j) * (radius - 1.5);
        pos.push([p.x, p.y, front(radius)]);
        pos.push([p.x, p.y, back(radius)]);
        uv.extend([tex(edge.x, edge.y); 2]);
    }
    for j in 0..SEGMENTS as u32 {
        let (a, b, c, d) = (start + j * 2, start + j * 2 + 1, start + j * 2 + 3, start + j * 2 + 2);
        idx.extend([a, b, c, a, c, d]);
    }
    // The grip: a bar across the back, from the rim's colour.
    let grip_uv = {
        let e = dir(SEGMENTS / 4) * (radius - 1.5);
        tex(e.x, e.y)
    };
    let z0 = back(0.0);
    let (gx, gy, gz) = (6.0, 1.4, 2.4);
    let corners = |x: f32, y: f32, z: f32| [x, y, z];
    let boxes = [
        // The bar, and the two posts holding it off the boards.
        (Vec3::new(-gx, -gy, z0 - gz), Vec3::new(gx, gy, z0 - gz + 1.2)),
        (Vec3::new(-gx, -gy, z0 - gz + 1.2), Vec3::new(-gx + 1.5, gy, z0 + 0.3)),
        (Vec3::new(gx - 1.5, -gy, z0 - gz + 1.2), Vec3::new(gx, gy, z0 + 0.3)),
    ];
    for (lo, hi) in boxes {
        let v = [
            corners(lo.x, lo.y, lo.z), corners(hi.x, lo.y, lo.z), corners(hi.x, hi.y, lo.z), corners(lo.x, hi.y, lo.z),
            corners(lo.x, lo.y, hi.z), corners(hi.x, lo.y, hi.z), corners(hi.x, hi.y, hi.z), corners(lo.x, hi.y, hi.z),
        ];
        // Each face its own four corners (flat shading), counter-clockwise from outside.
        for f in [[4, 5, 6, 7], [1, 0, 3, 2], [5, 1, 2, 6], [0, 4, 7, 3], [7, 6, 2, 3], [0, 1, 5, 4]] {
            let s0 = pos.len() as u32;
            pos.extend(f.map(|k| v[k]));
            uv.extend([grip_uv; 4]);
            idx.extend([s0, s0 + 1, s0 + 2, s0, s0 + 2, s0 + 3]);
        }
    }
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD | RenderAssetUsages::MAIN_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uv)
        .with_inserted_indices(Indices::U32(idx))
        .with_computed_smooth_normals()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_item_has_a_sprite_of_its_size() {
        let (_, items) = crate::items::tests::load();
        let sprites = layout(&items);
        for id in items.ids() {
            let item = items.get(id);
            let (_, r) = sprites[id.0 as usize].unwrap_or_else(|| panic!("{} has no sprite (run tools/gen_item_art.py)", item.name));
            assert_eq!(r.size(), UVec2::new(item.size.0 as u32 * CELL, item.size.1 as u32 * CELL), "{}: sprite size", item.name);
        }
    }

    #[test]
    fn sprites_sit_inside_their_sheets() {
        for sheet in Sheet::ALL {
            let spec: SheetSpec = ron::from_str(sheet.ron()).unwrap();
            let png = std::fs::read(format!("{}/../../assets/{}", env!("CARGO_MANIFEST_DIR"), sheet.path())).unwrap();
            // Width and height from the PNG header.
            let (w, h) = (u32::from_be_bytes(png[16..20].try_into().unwrap()), u32::from_be_bytes(png[20..24].try_into().unwrap()));
            for (name, (x, y, sw, sh)) in spec.sprites {
                assert!(x + sw <= w && y + sh <= h, "{name} runs off {}", sheet.path());
            }
        }
    }

    #[test]
    fn a_square_extrudes_to_a_box() {
        let m = extrude(URect::new(0, 0, 2, 2), UVec2::new(2, 2), |x, y| (0..2).contains(&x) && (0..2).contains(&y));
        // Two rows front and back, plus 8 side quads round the edge.
        assert_eq!(m.count_vertices(), (4 + 8) * 4);
    }
}

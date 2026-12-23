//! Real 3D models for tools and weapons. Each is built from the item's sprite:
//! every opaque pixel becomes a little column as thick as
//! `assets/textures/icons/models.ron` says for that part (handles square,
//! blades thinning to their edge, sockets and hammer heads blocky), so the
//! models stay blocky like the world, and repainting a sprite repaints the
//! model. The faces show the sprite; the sides take the colour just inside the
//! sprite's dark outline, so a handle's sides are wood, not black.
//!
//! Same frame as `item_art::extrude`: one unit per pixel, centred on the
//! sprite, its up along +Y and its face towards +Z.

use std::collections::HashMap;

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use serde::Deserialize;

/// The side of a part a wedge thins towards.
#[derive(Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Up,
    Down,
}

/// Which way a ridge runs across its part: `X` = thin at left and right.
#[derive(Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    X,
    Y,
}

/// How thick a part is, in sprite pixels.
#[derive(Deserialize, Debug, Clone, Copy, PartialEq)]
pub enum Shape {
    Box(f32),
    Wedge { thick: f32, thin: f32, toward: Side },
    Ridge { thick: f32, thin: f32, across: Axis },
}

impl Shape {
    /// Thickness at pixel (x, y) of a part `w` x `h` pixels (x, y inside it).
    pub fn thickness(self, x: u32, y: u32, w: u32, h: u32) -> f32 {
        // Where the pixel's middle sits across the part, 0..1.
        let fx = (x as f32 + 0.5) / w as f32;
        let fy = (y as f32 + 0.5) / h as f32;
        match self {
            Shape::Box(d) => d,
            Shape::Wedge { thick, thin, toward } => {
                let t = match toward {
                    Side::Left => 1.0 - fx,
                    Side::Right => fx,
                    Side::Up => 1.0 - fy,
                    Side::Down => fy,
                };
                thick + (thin - thick) * t
            }
            Shape::Ridge { thick, thin, across } => {
                let f = match across {
                    Axis::X => fx,
                    Axis::Y => fy,
                };
                thin + (thick - thin) * (1.0 - (2.0 * f - 1.0).abs())
            }
        }
    }
}

/// One part of a model: a rectangle of the sprite and its shape.
#[derive(Deserialize, Debug, Clone, PartialEq)]
pub struct Part {
    /// (x, y, width, height) in pixels inside the sprite.
    pub at: (u32, u32, u32, u32),
    pub shape: Shape,
}

/// How thick each pixel of one item's sprite is.
#[derive(Deserialize, Debug, Clone, PartialEq)]
pub struct Form {
    /// Pixels no part covers.
    pub depth: f32,
    #[serde(default)]
    pub parts: Vec<Part>,
}

impl Form {
    /// Thickness of pixel (x, y), in whole pixels, at least 1.
    pub fn thickness(&self, x: u32, y: u32) -> f32 {
        let mut d = self.depth;
        for p in &self.parts {
            let (px, py, w, h) = p.at;
            if (px..px + w).contains(&x) && (py..py + h).contains(&y) {
                d = p.shape.thickness(x - px, y - py, w, h);
            }
        }
        d.round().max(1.0)
    }
}

/// Outline pixels: no colour channel this bright (sRGB).
pub const DARK: f32 = 0.4;

/// Every item's form, by item name.
pub fn forms() -> HashMap<String, Form> {
    ron::from_str(include_str!("../../../assets/textures/icons/models.ron")).unwrap_or_else(|e| panic!("textures/icons/models.ron: {e}"))
}

/// The model's corners, normals, texture places and triangles.
#[derive(Default)]
pub struct Geometry {
    pub pos: Vec<[f32; 3]>,
    pub nor: Vec<[f32; 3]>,
    pub uv: Vec<[f32; 2]>,
    pub idx: Vec<u32>,
}

impl Geometry {
    fn quad(&mut self, corners: [[f32; 3]; 4], uvs: [[f32; 2]; 4], n: [f32; 3]) {
        let start = self.pos.len() as u32;
        self.pos.extend(corners);
        self.uv.extend(uvs);
        self.nor.extend([n; 4]);
        self.idx.extend([start, start + 1, start + 2, start, start + 2, start + 3]);
    }

    pub fn mesh(self) -> Mesh {
        Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD | RenderAssetUsages::MAIN_WORLD)
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.pos)
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, self.nor)
            .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, self.uv)
            .with_inserted_indices(Indices::U32(self.idx))
    }
}

/// The model of the sprite at `r` on a sheet `sheet` pixels big.
/// `depth(x, y)` is a pixel's thickness (0 = empty, outside the sprite too);
/// `dark(x, y)` says it is outline-dark, so sides take the colour inside it.
pub fn build(r: URect, sheet: UVec2, depth: impl Fn(i32, i32) -> f32, dark: impl Fn(i32, i32) -> bool) -> Geometry {
    let (w, h) = (r.width() as i32, r.height() as i32);
    let (sw, sh) = (sheet.x as f32, sheet.y as f32);
    let at = |x: f32, y: f32, z: f32| [x - w as f32 / 2.0, h as f32 / 2.0 - y, z];
    let tex = |x: f32, y: f32| [(r.min.x as f32 + x) / sw, (r.min.y as f32 + y) / sh];
    let mut g = Geometry::default();
    // Front and back: runs of pixels of the same thickness.
    for y in 0..h {
        let mut x = 0;
        while x < w {
            let d = depth(x, y);
            if d <= 0.0 {
                x += 1;
                continue;
            }
            let x0 = x;
            while x < w && depth(x, y) == d {
                x += 1;
            }
            let (a, b, yf, z) = (x0 as f32, x as f32, y as f32, d / 2.0);
            let uvs = [tex(a, yf + 1.0), tex(b, yf + 1.0), tex(b, yf), tex(a, yf)];
            g.quad([at(a, yf + 1.0, z), at(b, yf + 1.0, z), at(b, yf, z), at(a, yf, z)], uvs, [0.0, 0.0, 1.0]);
            g.quad([at(b, yf + 1.0, -z), at(a, yf + 1.0, -z), at(a, yf, -z), at(b, yf, -z)], [uvs[1], uvs[0], uvs[3], uvs[2]], [0.0, 0.0, -1.0]);
        }
    }
    // Sides: wherever a pixel stands thicker than the one beside it, a wall
    // front and back over the difference (one wall right through at an edge).
    for y in 0..h {
        for x in 0..w {
            let d = depth(x, y);
            if d <= 0.0 {
                continue;
            }
            let (xf, yf) = (x as f32, y as f32);
            for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                let n = depth(x + dx, y + dy);
                if n >= d {
                    continue;
                }
                // The colour: this pixel's, or (if it's outline) the first
                // lighter one inward from it.
                let (mut cx, mut cy) = (x, y);
                for step in 1..=2 {
                    if !dark(cx, cy) {
                        break;
                    }
                    let (ix, iy) = (x - dx * step, y - dy * step);
                    if depth(ix, iy) <= 0.0 {
                        break;
                    }
                    (cx, cy) = (ix, iy);
                }
                let c = [tex(cx as f32 + 0.5, cy as f32 + 0.5); 4];
                let spans: &[(f32, f32)] = if n <= 0.0 { &[(-d / 2.0, d / 2.0)] } else { &[(n / 2.0, d / 2.0), (-d / 2.0, -n / 2.0)] };
                for &(z0, z1) in spans {
                    match (dx, dy) {
                        (-1, 0) => g.quad([at(xf, yf + 1.0, z0), at(xf, yf + 1.0, z1), at(xf, yf, z1), at(xf, yf, z0)], c, [-1.0, 0.0, 0.0]),
                        (1, 0) => g.quad(
                            [at(xf + 1.0, yf + 1.0, z1), at(xf + 1.0, yf + 1.0, z0), at(xf + 1.0, yf, z0), at(xf + 1.0, yf, z1)],
                            c,
                            [1.0, 0.0, 0.0],
                        ),
                        (0, -1) => g.quad([at(xf, yf, z1), at(xf + 1.0, yf, z1), at(xf + 1.0, yf, z0), at(xf, yf, z0)], c, [0.0, 1.0, 0.0]),
                        _ => g.quad(
                            [at(xf, yf + 1.0, z0), at(xf + 1.0, yf + 1.0, z0), at(xf + 1.0, yf + 1.0, z1), at(xf, yf + 1.0, z1)],
                            c,
                            [0.0, -1.0, 0.0],
                        ),
                    }
                }
            }
        }
    }
    g
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_forms_load_and_name_real_tools() {
        let (_, items) = crate::items::tests::load();
        for (name, form) in forms() {
            let id = items.id(&name).unwrap_or_else(|| panic!("models.ron: no item '{name}'"));
            let r = crate::item_art::layout(&items)[id.0 as usize].unwrap_or_else(|| panic!("{name} has no sprite")).1;
            for p in &form.parts {
                let (x, y, w, h) = p.at;
                assert!(x + w <= r.width() && y + h <= r.height(), "models.ron: a part of {name} runs off its sprite");
            }
        }
    }

    #[test]
    fn wedges_thin_toward_their_edge_and_ridges_at_both_sides() {
        let wedge = Shape::Wedge { thick: 6.0, thin: 2.0, toward: Side::Right };
        assert!(wedge.thickness(0, 0, 10, 1) > wedge.thickness(9, 0, 10, 1));
        let ridge = Shape::Ridge { thick: 3.0, thin: 1.0, across: Axis::X };
        let (edge, mid) = (ridge.thickness(0, 0, 9, 1), ridge.thickness(4, 0, 9, 1));
        assert!(mid > edge && (ridge.thickness(8, 0, 9, 1) - edge).abs() < 1e-5);
    }

    #[test]
    fn a_step_in_thickness_gets_walls_front_and_back() {
        // Two pixels side by side, 4 and 2 thick.
        let depth = |x: i32, y: i32| match (x, y) {
            (0, 0) => 4.0,
            (1, 0) => 2.0,
            _ => 0.0,
        };
        let g = build(URect::new(0, 0, 2, 1), UVec2::new(2, 1), depth, |_, _| false);
        // 2 runs x front/back, the left pixel's 3 outer walls and 2 step walls,
        // the right pixel's 3 outer walls.
        assert_eq!(g.pos.len(), (4 + 3 + 2 + 3) * 4);
        // Nothing sticks out past the thickest part.
        assert!(g.pos.iter().all(|p| p[2].abs() <= 2.0));
    }
}

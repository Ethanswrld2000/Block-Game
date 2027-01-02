//! Fur for box models, by shell texturing (the way Viva Piñata, Shadow of the
//! Colossus and many games since draw short fur): each furred box is drawn
//! several times, each copy ("shell") a little bigger than the last. Every
//! shell has the same grid of strands across its faces; a strand of a given
//! length shows on the shells below its tip and is cut away (`discard`) on
//! the ones above, so the stack of thin slices reads as hair. Roots are darker
//! than tips (hair shades itself), outer shells droop a little and sway in
//! whole pixels, so it keeps the game's pixel look.
//!
//! The strands sit on a grid of `density` per block, in the box's own size
//! (`shell_mesh` puts UVs in blocks), so hairs are the same size on every box.
//! Only the innermost shell casts a shadow.
//!
//! Use: a `FurStyle` (from a data file), `Coat::new` for its shell materials in
//! one colour, then `Coat::spawn_box` for each furred box. `Coat::set_color` tints
//! every shell (hurt flashes). `shader`: `assets/shaders/fur.wesl`.
//! First user: the great jungle gorilla (`game::gorilla`).

use std::collections::HashMap;

use bevy::asset::RenderAssetUsages;
use bevy::light::NotShadowCaster;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::AsBindGroup;
use bevy::shader::ShaderRef;
use serde::Deserialize;

pub type FurMaterial = ExtendedMaterial<StandardMaterial, FurExtension>;

#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
pub struct FurExtension {
    /// x: this shell's height (0 root .. 1 the longest tips), y: strands per block,
    /// z: clumping (0 every strand its own length .. 1 strands in clumps of 3x3), w: seed.
    #[uniform(100)]
    pub shape: Vec4,
    /// x: how dark the roots are (0..1), y: how light the tips are, z: sway in pixels at the tips, w: time.
    #[uniform(101)]
    pub shade: Vec4,
}

impl MaterialExtension for FurExtension {
    fn fragment_shader() -> ShaderRef {
        "shaders/fur.wesl".into()
    }
}

/// How a coat of fur looks (in a creature's data file).
#[derive(Deserialize, Debug, Clone, Copy, PartialEq)]
pub struct FurStyle {
    /// Longest strands, in blocks.
    pub length: f32,
    /// Shells drawn over the base (more = smoother, costs a draw each).
    pub layers: u32,
    /// Strands per block along each face.
    pub density: f32,
    /// How far the tips hang down, as a share of `length`.
    pub droop: f32,
    pub root: f32,
    pub tip: f32,
    pub clump: f32,
    /// Pixels the tips sway.
    pub sway: f32,
}

pub struct FurPlugin;

impl Plugin for FurPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(MaterialPlugin::<FurMaterial>::default()).init_resource::<ShellMeshes>().add_systems(Update, tick);
    }
}

/// Shell meshes by box size, lift and droop (shared by every coat).
#[derive(Resource, Default)]
pub struct ShellMeshes(HashMap<[u32; 5], Handle<Mesh>>);

/// One coat's shell materials, innermost first (index 0 is the solid base).
#[derive(Clone, Debug)]
pub struct Coat {
    pub style: FurStyle,
    pub shells: Vec<Handle<FurMaterial>>,
}

/// How high shell `i` of `n` sits (0 base .. 1 tips).
pub fn shell_height(i: u32, n: u32) -> f32 {
    if n == 0 { 0.0 } else { i as f32 / n as f32 }
}

impl Coat {
    pub fn new(style: FurStyle, color: Color, seed: f32, materials: &mut Assets<FurMaterial>) -> Self {
        let shells = (0..=style.layers)
            .map(|i| {
                materials.add(FurMaterial {
                    base: StandardMaterial { base_color: color, perceptual_roughness: 0.95, reflectance: 0.2, ..default() },
                    extension: FurExtension { shape: Vec4::new(shell_height(i, style.layers), style.density, style.clump, seed), shade: Vec4::new(style.root, style.tip, style.sway, 0.0) },
                })
            })
            .collect();
        Self { style, shells }
    }

    /// Tint every shell.
    pub fn set_color(&self, color: Color, materials: &mut Assets<FurMaterial>) {
        for h in &self.shells {
            if let Some(mut m) = materials.get_mut(h) {
                m.base.base_color = color;
            }
        }
    }

    /// A furred box of `size` (blocks) centred at `at` under `parent`: the base and its shells.
    /// `length` scales this box's strands (1 = the style's length).
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_box(&self, commands: &mut Commands, meshes: &mut Assets<Mesh>, cache: &mut ShellMeshes, parent: Entity, at: Vec3, size: Vec3, length: f32) -> Entity {
        let holder = commands.spawn((Transform::from_translation(at), Visibility::Inherited)).id();
        commands.entity(parent).add_child(holder);
        let n = self.style.layers;
        for (i, mat) in self.shells.iter().enumerate() {
            let h = shell_height(i as u32, n);
            let lift = h * self.style.length * length;
            let droop = h * h * self.style.droop * self.style.length * length;
            let key = [size.x.to_bits(), size.y.to_bits(), size.z.to_bits(), lift.to_bits(), droop.to_bits()];
            let mesh = cache.0.entry(key).or_insert_with(|| meshes.add(shell_mesh(size, lift, droop))).clone();
            let mut e = commands.spawn((Mesh3d(mesh), MeshMaterial3d(mat.clone()), Transform::default()));
            if i > 0 {
                e.insert(NotShadowCaster);
            }
            let e = e.id();
            commands.entity(holder).add_child(e);
        }
        holder
    }
}

/// Keep every shell's clock running (the sway).
fn tick(time: Res<Time>, mut materials: ResMut<Assets<FurMaterial>>) {
    let t = time.elapsed_secs_wrapped();
    for (_, m) in materials.iter_mut() {
        m.extension.shade.w = t;
    }
}

/// The parts of a shell box: positions, normals and UVs per face (UVs in
/// blocks, the same on every shell so strands line up), and the indices.
/// Positions, normals, UVs and indices of a shell box.
pub type ShellParts = (Vec<[f32; 3]>, Vec<[f32; 3]>, Vec<[f32; 2]>, Vec<u32>);

pub fn shell_parts(size: Vec3, lift: f32, droop: f32) -> ShellParts {
    let h = size / 2.0;
    let out = h + Vec3::splat(lift);
    let shift = Vec3::new(0.0, -droop, 0.0);
    let mut pos = Vec::with_capacity(24);
    let mut nor = Vec::with_capacity(24);
    let mut uv = Vec::with_capacity(24);
    let mut idx = Vec::with_capacity(36);
    // Each face: its normal and the two in-face axes (u right, v down as seen from outside).
    let faces: [(Vec3, Vec3, Vec3); 6] = [
        (Vec3::X, Vec3::NEG_Z, Vec3::NEG_Y),
        (Vec3::NEG_X, Vec3::Z, Vec3::NEG_Y),
        (Vec3::Y, Vec3::X, Vec3::Z),
        (Vec3::NEG_Y, Vec3::X, Vec3::NEG_Z),
        (Vec3::Z, Vec3::X, Vec3::NEG_Y),
        (Vec3::NEG_Z, Vec3::NEG_X, Vec3::NEG_Y),
    ];
    for (n, u, v) in faces {
        let base = pos.len() as u32;
        for (a, b) in [(-1.0f32, -1.0f32), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            let corner = n + u * a + v * b;
            pos.push((corner * out + shift).to_array());
            nor.push(n.to_array());
            // UVs from the base box, in blocks, so every shell's strands match.
            let c = corner * h;
            uv.push([c.dot(u) + 64.0, c.dot(v) + 64.0]);
        }
        idx.extend([base, base + 2, base + 1, base, base + 3, base + 2]);
    }
    (pos, nor, uv, idx)
}

pub fn shell_mesh(size: Vec3, lift: f32, droop: f32) -> Mesh {
    let (pos, nor, uv, idx) = shell_parts(size, lift, droop);
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, nor)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uv)
        .with_inserted_indices(Indices::U32(idx))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shells_grow_outwards_and_keep_their_strands_in_place() {
        let size = Vec3::new(1.0, 2.0, 0.5);
        let (p0, _, uv0, i0) = shell_parts(size, 0.0, 0.0);
        let (p1, _, uv1, _) = shell_parts(size, 0.1, 0.0);
        assert_eq!(uv0, uv1, "the same strands on every shell");
        assert_eq!(i0.len(), 36);
        let max = |p: &[[f32; 3]]| p.iter().fold(Vec3::splat(f32::MIN), |m, q| m.max(Vec3::from_array(*q)));
        assert!((max(&p0) - size / 2.0).length() < 1e-5);
        assert!((max(&p1) - (size / 2.0 + Vec3::splat(0.1))).length() < 1e-5);
    }

    #[test]
    fn faces_wind_outwards() {
        let (p, n, _, idx) = shell_parts(Vec3::ONE, 0.0, 0.0);
        for t in idx.chunks(3) {
            let [a, b, c] = [t[0], t[1], t[2]].map(|i| Vec3::from_array(p[i as usize]));
            let face = (b - a).cross(c - a);
            assert!(face.dot(Vec3::from_array(n[t[0] as usize])) > 0.0, "counter-clockwise from outside");
        }
    }

    #[test]
    fn droop_pulls_outer_shells_down() {
        let (p, _, _, _) = shell_parts(Vec3::ONE, 0.1, 0.05);
        let min_y = p.iter().map(|q| q[1]).fold(f32::MAX, f32::min);
        assert!((min_y - (-0.5 - 0.1 - 0.05)).abs() < 1e-5);
    }

    #[test]
    fn heights_run_from_base_to_tips() {
        assert_eq!(shell_height(0, 8), 0.0);
        assert_eq!(shell_height(8, 8), 1.0);
    }
}

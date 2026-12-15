//! Swing trails: a pale swipe left in the air behind your weapon's blade
//! while a cut is under way, fading out behind it. In first person it is drawn
//! in the camera's own space (so turning doesn't smear it), in third person
//! behind your body's sword. The ribbon is built from the blade's last few
//! positions (`ribbon`, pure, tested).

use std::collections::VecDeque;

use bevy::asset::RenderAssetUsages;
use bevy::light::NotShadowCaster;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;

use crate::camera::FlyCamera;
use crate::hands::{BodyHand, Held, HandRoot};
use crate::interact::{Hand, HandAnim, Wielded};
use crate::item_art::ItemArt;

/// Seconds a point of the trail lasts.
pub const LIFE: f32 = 0.14;
/// Share of the sprite's height, from the tip down, the trail covers.
const BLADE: f32 = 0.6;
/// The trail's colour at its freshest (linear, added to what's behind).
const COLOR: [f32; 3] = [0.55, 0.6, 0.7];

pub struct SwingTrailPlugin;

impl Plugin for SwingTrailPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(crate::menu::GamePostStartup, setup)
            .add_systems(crate::menu::GameUpdate, follow_blades.after(crate::hands::HandsSet));
    }
}

/// One trail: the blade's tip and base, oldest first, with when they were
/// taken (seconds), in its parent's space (the camera's for `view`, the
/// world's otherwise).
#[derive(Component, Default)]
struct Trail {
    view: bool,
    points: VecDeque<(f32, Vec3, Vec3)>,
}

fn setup(mut commands: Commands, cam: Query<Entity, With<FlyCamera>>, mut materials: ResMut<Assets<StandardMaterial>>) {
    let mat = materials.add(StandardMaterial {
        base_color: Color::WHITE,
        unlit: true,
        alpha_mode: AlphaMode::Add,
        fog_enabled: false,
        double_sided: true,
        cull_mode: None,
        ..default()
    });
    let Ok(cam) = cam.single() else { return };
    for view in [true, false] {
        let mut e = commands.spawn((Trail { view, ..default() }, MeshMaterial3d(mat.clone()), Transform::default(), Visibility::Hidden, NotShadowCaster));
        if view {
            e.insert(ChildOf(cam));
        }
    }
}

/// A ribbon from the blade's positions (oldest first), each `(age 0..1, tip,
/// base)`: two triangles between each pair, bright at the tip and fresh end,
/// fading to nothing at the base and the old end. `None` with under two.
pub fn ribbon(points: &[(f32, Vec3, Vec3)]) -> Option<Mesh> {
    if points.len() < 2 {
        return None;
    }
    let (mut pos, mut col, mut idx) = (Vec::new(), Vec::new(), Vec::new());
    for (age, tip, base) in points {
        let fresh = (1.0 - age.clamp(0.0, 1.0)).powi(2);
        let c = COLOR.map(|v| v * fresh);
        pos.extend([tip.to_array(), base.to_array()]);
        col.extend([[c[0], c[1], c[2], 1.0], [0.0, 0.0, 0.0, 1.0]]);
    }
    for i in 0..points.len() as u32 - 1 {
        let (a, b) = (i * 2, i * 2 + 2);
        idx.extend([a, a + 1, b, b, a + 1, b + 1]);
    }
    let normals = vec![[0.0, 1.0, 0.0]; pos.len()];
    Some(
        Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
            .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, col)
            .with_inserted_indices(Indices::U32(idx)),
    )
}

/// While a cut is under way, take where the blade is (first-person arm and
/// body), age the points and rebuild the ribbons.
#[allow(clippy::too_many_arguments)]
fn follow_blades(
    mut commands: Commands,
    time: Res<Time<Real>>,
    anim: Res<HandAnim>,
    wielded: Res<Wielded>,
    art: Option<Res<ItemArt>>,
    cam: Single<&GlobalTransform, With<FlyCamera>>,
    held: Query<(&Held, &ChildOf, &Children, Has<BodyHand>)>,
    roots: Query<&HandRoot>,
    models: Query<&GlobalTransform, With<Mesh3d>>,
    seen: Query<&InheritedVisibility>,
    mut trails: Query<(Entity, &mut Trail, &mut Visibility)>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    let now = time.elapsed_secs();
    let size = wielded.0.and_then(|i| art.as_ref().and_then(|a| a.size(i))).map(|s| s.as_vec2());
    let cutting = anim.right.striking();
    let to_view = cam.affine().inverse();
    for (e, mut trail, mut vis) in &mut trails {
        // Where the blade is now, if a cut is under way and that arm shows.
        let blade = size.filter(|_| cutting).and_then(|size| {
            let (_, _, children, _) = held.iter().find(|(h, parent, _, body)| {
                h.hand() == Hand::Right && h.fixed().is_none() && if trail.view { roots.get(parent.parent()).is_ok() } else { *body }
            })?;
            let model = children.iter().find_map(|c| models.get(c).ok().filter(|_| seen.get(c).is_ok_and(|v| v.get())))?;
            let top = size.y / 2.0;
            let (tip, base) = (model.transform_point(Vec3::Y * top), model.transform_point(Vec3::Y * (top - size.y * BLADE)));
            Some(if trail.view { (to_view.transform_point3(tip), to_view.transform_point3(base)) } else { (tip, base) })
        });
        if let Some((tip, base)) = blade {
            trail.points.push_back((now, tip, base));
        }
        while trail.points.front().is_some_and(|p| now - p.0 > LIFE) {
            trail.points.pop_front();
        }
        let points: Vec<_> = trail.points.iter().map(|(t, a, b)| ((now - t) / LIFE, *a, *b)).collect();
        match ribbon(&points) {
            Some(mesh) => {
                commands.entity(e).insert(Mesh3d(meshes.add(mesh)));
                vis.set_if_neq(Visibility::Inherited);
            }
            None => {
                vis.set_if_neq(Visibility::Hidden);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ribbon_fades_to_the_base_and_the_old_end() {
        assert!(ribbon(&[(0.0, Vec3::Y, Vec3::ZERO)]).is_none());
        let pts = [(0.9, Vec3::new(0.0, 1.0, 0.0), Vec3::ZERO), (0.0, Vec3::new(1.0, 1.0, 0.0), Vec3::X)];
        let mesh = ribbon(&pts).unwrap();
        let Some(bevy::mesh::VertexAttributeValues::Float32x4(col)) = mesh.attribute(Mesh::ATTRIBUTE_COLOR) else { panic!() };
        assert_eq!(col.len(), 4);
        // Fresh tip brightest, old tip dim, bases dark.
        assert!(col[2][0] > col[0][0] && col[0][0] > 0.0);
        assert_eq!(col[1][0], 0.0);
        assert_eq!(col[3][0], 0.0);
        assert_eq!(mesh.indices().unwrap().len(), 6);
    }
}

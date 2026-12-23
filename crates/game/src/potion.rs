//! Draughts are real glass bottles: in your hand (first and third person) and
//! dropped on the ground, a small flask with a cork and the draught's colour
//! inside (potions.ron `color`). The liquid's surface stays level with the
//! world and sloshes when the bottle is moved or turned (`slosh`, pure). Drinking
//! one brings it up to your mouth and tips it back while it drains
//! (`drink_pose`, used by `hands::pose_hands`).
//!
//! `BLOCKGAME_DRINK=light_draught[:0.6]` puts two in your left hand for
//! screenshots, and holds the drink that far through.

use bevy::asset::RenderAssetUsages;
use bevy::light::NotShadowCaster;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;

use crate::interact::{Hand, HandAnim};
use crate::items::{ItemId, Items};
use crate::progress::Potions;

pub struct PotionPlugin;

impl Plugin for PotionPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(crate::menu::GameUpdate, (hold_for_screenshot, slosh_liquids));
    }
}

/// The bottle, in its own frame: the body's middle is the origin, the neck points up +y.
pub const BODY: Vec3 = Vec3::new(0.12, 0.13, 0.12);
const SHOULDER: Vec3 = Vec3::new(0.085, 0.025, 0.085);
const NECK: Vec3 = Vec3::new(0.042, 0.065, 0.042);
const LIP: Vec3 = Vec3::new(0.056, 0.014, 0.056);
const CORK: Vec3 = Vec3::new(0.034, 0.04, 0.034);
/// The glass is this much thicker than the liquid on each side.
const WALL: f32 = 0.006;

/// The liquid inside a bottle: a mesh rebuilt each frame from where its
/// surface is.
#[derive(Component)]
pub struct Liquid {
    mesh: Handle<Mesh>,
    surface: slosh::Surface,
    /// How full, 0..1.
    pub fill: f32,
    /// The first-person hand holding it (it drains as you drink).
    hand: Option<Hand>,
    last: Option<Vec3>,
    vel: Vec3,
    acc: Vec3,
    /// What the mesh was last built for.
    built: Option<(Vec3, f32)>,
}

/// The draught's liquid colour, if the item is a draught.
pub fn color_of(potions: &Potions, items: &Items, id: ItemId) -> Option<Color> {
    let name = &items.get(items.get(id).base).name;
    potions.0.get(name).map(|p| p.color.map_or(Color::srgb(0.6, 0.3, 0.8), |(r, g, b)| Color::srgb(r, g, b)))
}

/// Whether the item is a draught.
pub fn is_potion(potions: &Potions, items: &Items, id: ItemId) -> bool {
    potions.0.contains_key(&items.get(items.get(id).base).name)
}

/// Spawn a bottle under `c`, its body's middle at `at`, scaled by `scale`.
/// `hand` is the first-person hand holding it (its liquid drains while you drink).
pub fn spawn_bottle(
    c: &mut ChildSpawnerCommands,
    color: Color,
    at: Transform,
    hand: Option<Hand>,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
) {
    let glass = materials.add(StandardMaterial {
        base_color: Color::srgba(0.86, 0.95, 1.0, 0.22),
        perceptual_roughness: 0.05,
        reflectance: 0.7,
        alpha_mode: AlphaMode::Blend,
        ..default()
    });
    let lin = color.to_linear();
    let brew = materials.add(StandardMaterial {
        base_color: color,
        emissive: LinearRgba::rgb(lin.red * 0.7, lin.green * 0.7, lin.blue * 0.7),
        perceptual_roughness: 0.2,
        ..default()
    });
    let cork = materials.add(StandardMaterial { base_color: Color::srgb(0.55, 0.38, 0.22), perceptual_roughness: 0.95, ..default() });
    let half = liquid_half();
    let mesh = meshes.add(liquid_mesh(half, Vec3::Y, 1.0));
    let mut cube = |size: Vec3| meshes.add(Cuboid::new(size.x, size.y, size.z));
    let shoulder_y = BODY.y / 2.0 + SHOULDER.y / 2.0;
    let neck_y = BODY.y / 2.0 + SHOULDER.y + NECK.y / 2.0;
    let lip_y = BODY.y / 2.0 + SHOULDER.y + NECK.y - LIP.y / 2.0;
    let cork_y = BODY.y / 2.0 + SHOULDER.y + NECK.y + CORK.y / 2.0 - 0.012;
    let parts = [
        (cube(BODY + Vec3::splat(WALL)), glass.clone(), 0.0),
        (cube(SHOULDER), glass.clone(), shoulder_y),
        (cube(NECK), glass.clone(), neck_y),
        (cube(LIP), glass.clone(), lip_y),
        (cube(CORK), cork, cork_y),
    ];
    c.spawn((at, Visibility::default())).with_children(|b| {
        b.spawn((
            Liquid { mesh: mesh.clone(), surface: slosh::Surface::default(), fill: FULL, hand, last: None, vel: Vec3::ZERO, acc: Vec3::ZERO, built: None },
            Mesh3d(mesh),
            MeshMaterial3d(brew),
            Transform::default(),
            NotShadowCaster,
        ));
        for (mesh, mat, y) in parts {
            b.spawn((Mesh3d(mesh), MeshMaterial3d(mat), Transform::from_xyz(0.0, y, 0.0), NotShadowCaster));
        }
    });
}

/// How full a fresh bottle is.
const FULL: f32 = 0.78;

fn liquid_half() -> Vec3 {
    BODY / 2.0 - Vec3::splat(0.004)
}

/// The liquid's mesh: the body's box cut off by its surface (`up`, in the
/// bottle's frame), holding `fill` of the box.
fn liquid_mesh(half: Vec3, up: Vec3, fill: f32) -> Mesh {
    let tris = slosh::liquid(half, up, fill);
    let mut pos = Vec::with_capacity(tris.len() * 3);
    let mut nor = Vec::with_capacity(tris.len() * 3);
    for t in &tris {
        let n = (t[1] - t[0]).cross(t[2] - t[0]).normalize_or_zero();
        for p in t {
            pos.push(p.to_array());
            nor.push(n.to_array());
        }
    }
    // Never quite empty: a tiny triangle under the floor keeps the mesh valid.
    if pos.is_empty() {
        let y = -half.y;
        pos = vec![[0.0, y, 0.0], [0.001, y, 0.0], [0.0, y, 0.001]];
        nor = vec![[0.0, 1.0, 0.0]; 3];
    }
    let n = pos.len() as u32;
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, nor)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, vec![[0.0f32, 0.0]; n as usize])
        .with_inserted_indices(Indices::U32((0..n).collect()))
}

/// How hard moving the bottle about throws the liquid (1 = as in life).
const SHOVE: f32 = 1.0;
/// The most acceleration felt, so a snap of the mouse or a teleport doesn't fling it.
const MOST_ACC: f32 = 14.0;

/// Move each bottle's liquid: level with the world, sloshing as the bottle moves,
/// draining while it's drunk.
fn slosh_liquids(
    time: Res<Time<Real>>,
    anim: Res<HandAnim>,
    mut liquids: Query<(&mut Liquid, &GlobalTransform)>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    let dt = time.delta_secs().clamp(1e-4, 0.1);
    for (mut l, gt) in &mut liquids {
        let (_, rot, at) = gt.to_scale_rotation_translation();
        let vel = l.last.map_or(Vec3::ZERO, |was| (at - was) / dt);
        let raw = ((vel - l.vel) / dt).clamp_length_max(MOST_ACC);
        // A first frame (or a jump in place) has no speed to go by.
        let raw = if l.last.is_none() || (at - l.last.unwrap_or(at)).length() > 2.0 { Vec3::ZERO } else { raw };
        l.acc = l.acc.lerp(raw, 1.0 - (-dt / 0.03).exp());
        l.vel = vel;
        l.last = Some(at);
        // The surface faces away from what it feels as gravity.
        let felt = Vec3::new(0.0, -9.81, 0.0) - l.acc * SHOVE;
        let want = rot.inverse() * -felt.normalize_or(Vec3::NEG_Y);
        l.surface.step(want, dt);
        let fill = match l.hand {
            Some(h) if anim.eat_hand == h && anim.eat > 0.0 => FULL * drained(anim.eat),
            _ => FULL,
        };
        l.fill = fill;
        let up = l.surface.up;
        if l.built.is_some_and(|(u, f)| u.angle_between(up) < 0.004 && (f - fill).abs() < 0.004) {
            continue;
        }
        l.built = Some((up, fill));
        if let Some(mut mesh) = meshes.get_mut(&l.mesh) {
            *mesh = liquid_mesh(liquid_half(), up, fill);
        }
    }
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How much of the draught is left, `d` of the way through drinking it.
pub fn drained(d: f32) -> f32 {
    1.0 - 0.9 * smooth(0.45, 0.97, d)
}

/// The drinking hand, `d` (0..1) of the way through: raised to the mouth,
/// tipped back while you swallow. Added to the fist's resting place, and its turn.
/// `side` is +1 for the right hand, -1 for the left.
pub fn drink_pose(d: f32, side: f32) -> (Vec3, Quat) {
    let raise = smooth(0.0, 0.3, d);
    let tip = smooth(0.18, 0.7, d);
    let gulp = if tip > 0.95 { (d * 34.0).sin() * 0.006 } else { 0.0 };
    let to_mouth = Vec3::new(-side * 0.24, 0.16 + 0.05 * tip + gulp, 0.2 + 0.03 * tip) * raise;
    let turn = Quat::from_rotation_z(side * 0.3 * raise) * Quat::from_rotation_x(1.85 * tip);
    (to_mouth, turn)
}

/// `BLOCKGAME_DRINK=name[:t]`: the draught to hold, and how far through drinking it to hold still.
fn screenshot_drink() -> Option<(String, Option<f32>)> {
    let v = std::env::var("BLOCKGAME_DRINK").ok()?;
    let mut it = v.splitn(2, ':');
    let name = it.next()?.trim().to_string();
    Some((name, it.next().and_then(|t| t.trim().parse().ok())))
}

/// For screenshots: how far through drinking to hold the hand.
pub fn frozen_drink() -> Option<f32> {
    static AT: std::sync::OnceLock<Option<f32>> = std::sync::OnceLock::new();
    *AT.get_or_init(|| screenshot_drink().and_then(|(_, t)| t))
}

fn hold_for_screenshot(items: Res<Items>, mut inv: ResMut<crate::inventory::Inventory>, mut done: Local<bool>) {
    if *done {
        return;
    }
    *done = true;
    let Some((name, _)) = screenshot_drink() else { return };
    match items.id(&name) {
        Some(id) => inv.left = Some(crate::inventory::grid::Stack::new(id, 2)),
        None => warn!("BLOCKGAME_DRINK: no item '{name}'"),
    }
}

/// The liquid's shape and motion, without Bevy's world.
pub mod slosh {
    use bevy::math::Vec3;

    /// Which way the liquid's surface faces (in the bottle's frame), and how fast it's turning.
    #[derive(Debug, Clone, Copy)]
    pub struct Surface {
        pub up: Vec3,
        vel: Vec3,
    }

    impl Default for Surface {
        fn default() -> Self {
            Self { up: Vec3::Y, vel: Vec3::ZERO }
        }
    }

    /// How stiffly the surface swings back to level, and how slowly it settles
    /// (light damping, so it rocks a few times).
    const STIFF: f32 = 110.0;
    const DAMP: f32 = 2.4;
    /// The furthest it rocks past the way it should face, radians.
    const MOST_ROCK: f32 = 0.7;

    impl Surface {
        /// Swing towards facing `want` (unit, bottle frame) over `dt` seconds.
        pub fn step(&mut self, want: Vec3, dt: f32) {
            let steps = (dt / (1.0 / 240.0)).ceil().clamp(1.0, 32.0) as usize;
            let h = dt / steps as f32;
            for _ in 0..steps {
                let a = (want - self.up) * STIFF - self.vel * DAMP;
                self.vel += a * h;
                self.up = (self.up + self.vel * h).normalize_or(want);
                self.vel -= self.up * self.vel.dot(self.up);
            }
            // Never far from where it should face.
            let off = self.up.angle_between(want);
            if off > MOST_ROCK {
                let axis = want.cross(self.up).normalize_or(Vec3::X);
                self.up = bevy::math::Quat::from_axis_angle(axis, MOST_ROCK) * want;
            }
        }
    }

    type Tri = [Vec3; 3];

    /// The part of the box (half size `half`, round the origin) under the
    /// plane `p . up = level`, as outward-facing triangles.
    pub fn clip(half: Vec3, up: Vec3, level: f32) -> Vec<Tri> {
        let h = half;
        // Each face's corners, counter-clockwise seen from outside.
        let faces: [[Vec3; 4]; 6] = [
            [Vec3::new(h.x, -h.y, -h.z), Vec3::new(h.x, h.y, -h.z), Vec3::new(h.x, h.y, h.z), Vec3::new(h.x, -h.y, h.z)],
            [Vec3::new(-h.x, -h.y, h.z), Vec3::new(-h.x, h.y, h.z), Vec3::new(-h.x, h.y, -h.z), Vec3::new(-h.x, -h.y, -h.z)],
            [Vec3::new(-h.x, h.y, -h.z), Vec3::new(-h.x, h.y, h.z), Vec3::new(h.x, h.y, h.z), Vec3::new(h.x, h.y, -h.z)],
            [Vec3::new(-h.x, -h.y, h.z), Vec3::new(-h.x, -h.y, -h.z), Vec3::new(h.x, -h.y, -h.z), Vec3::new(h.x, -h.y, h.z)],
            [Vec3::new(-h.x, -h.y, h.z), Vec3::new(h.x, -h.y, h.z), Vec3::new(h.x, h.y, h.z), Vec3::new(-h.x, h.y, h.z)],
            [Vec3::new(h.x, -h.y, -h.z), Vec3::new(-h.x, -h.y, -h.z), Vec3::new(-h.x, h.y, -h.z), Vec3::new(h.x, h.y, -h.z)],
        ];
        let below = |p: Vec3| p.dot(up) - level;
        let mut tris = Vec::new();
        let mut cut: Vec<Vec3> = Vec::new();
        for f in faces {
            let mut poly: Vec<Vec3> = Vec::new();
            for i in 0..4 {
                let (a, b) = (f[i], f[(i + 1) % 4]);
                let (da, db) = (below(a), below(b));
                if da <= 0.0 {
                    poly.push(a);
                }
                if (da <= 0.0) != (db <= 0.0) {
                    let p = a + (b - a) * (da / (da - db));
                    poly.push(p);
                    cut.push(p);
                }
            }
            for i in 1..poly.len().saturating_sub(1) {
                tris.push([poly[0], poly[i], poly[i + 1]]);
            }
        }
        // The surface: the cut points round their middle, facing `up`.
        if cut.len() >= 3 {
            let mid = cut.iter().copied().sum::<Vec3>() / cut.len() as f32;
            let a = up.any_orthonormal_vector();
            let b = up.cross(a);
            cut.sort_by(|p, q| {
                let (p, q) = (*p - mid, *q - mid);
                p.dot(b).atan2(p.dot(a)).total_cmp(&q.dot(b).atan2(q.dot(a)))
            });
            cut.dedup_by(|p, q| p.distance(*q) < 1e-6);
            for i in 1..cut.len().saturating_sub(1) {
                tris.push([cut[0], cut[i], cut[i + 1]]);
            }
        }
        tris
    }

    /// The volume inside outward-facing triangles.
    pub fn volume(tris: &[Tri]) -> f32 {
        tris.iter().map(|t| t[0].dot(t[1].cross(t[2]))).sum::<f32>() / 6.0
    }

    /// The liquid filling `fill` of the box, its surface facing `up`.
    pub fn liquid(half: Vec3, up: Vec3, fill: f32) -> Vec<Tri> {
        let up = up.normalize_or(Vec3::Y);
        let fill = fill.clamp(0.0, 1.0);
        if fill <= 1e-3 {
            return Vec::new();
        }
        let reach = up.abs().dot(half);
        let want = fill * 8.0 * half.x * half.y * half.z;
        let (mut lo, mut hi) = (-reach, reach);
        for _ in 0..22 {
            let mid = (lo + hi) / 2.0;
            if volume(&clip(half, up, mid)) < want {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        clip(half, up, (lo + hi) / 2.0)
    }
}

#[cfg(test)]
mod tests {
    use super::slosh::*;
    use super::*;

    const H: Vec3 = Vec3::new(0.06, 0.065, 0.06);

    #[test]
    fn the_liquid_keeps_its_volume_however_the_bottle_tips() {
        let full = 8.0 * H.x * H.y * H.z;
        for up in [Vec3::Y, Vec3::new(0.3, 1.0, 0.0), Vec3::new(1.0, 0.2, -0.4), Vec3::new(0.2, -1.0, 0.1), Vec3::NEG_Y] {
            for fill in [0.2, 0.5, 0.78] {
                let v = volume(&liquid(H, up, fill));
                assert!((v / full - fill).abs() < 0.01, "{up} {fill}: {}", v / full);
            }
        }
    }

    #[test]
    fn level_liquid_lies_flat_at_its_height() {
        let tris = liquid(H, Vec3::Y, 0.5);
        let top = tris.iter().flatten().map(|p| p.y).fold(f32::MIN, f32::max);
        assert!(top.abs() < 1e-3, "half full comes up to the middle: {top}");
        // Upside down, it lies in the neck end (+y).
        let tris = liquid(H, Vec3::NEG_Y, 0.3);
        assert!(tris.iter().flatten().all(|p| p.y > H.y * 0.39), "it runs to the top");
    }

    #[test]
    fn a_shove_rocks_the_surface_and_it_settles() {
        let mut s = Surface::default();
        let tipped = Vec3::new(0.4, 1.0, 0.0).normalize();
        s.step(tipped, 0.05);
        let mut most: f32 = 0.0;
        for _ in 0..30 {
            s.step(Vec3::Y, 1.0 / 60.0);
            most = most.max(s.up.x.abs());
        }
        assert!(most > 0.05, "it sloshes");
        for _ in 0..600 {
            s.step(Vec3::Y, 1.0 / 60.0);
        }
        assert!(s.up.angle_between(Vec3::Y) < 0.01, "and settles");
    }

    #[test]
    fn drinking_raises_tips_and_drains() {
        assert_eq!(drained(0.0), 1.0);
        assert!(drained(1.0) < 0.15);
        let (rest, turn) = drink_pose(0.0, 1.0);
        assert!(rest.length() < 1e-4 && turn.angle_between(Quat::IDENTITY) < 1e-4);
        let (up, turn) = drink_pose(0.9, 1.0);
        assert!(up.y > 0.15 && up.x < 0.0, "up to the mouth, towards the middle");
        assert!(turn.angle_between(Quat::IDENTITY) > 1.5, "tipped back");
    }
}

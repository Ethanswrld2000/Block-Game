//! Items that are real 3D things rather than flat sprites: the stations
//! (`ItemKind::Station`), carried urns and the airship. Each gets its model
//! (the same boxes it has when set down in the world), and once at the start
//! that model is filmed into a picture used as its inventory icon
//! (`ItemArt::image` hands it out in place of the sprite). In your hands it is
//! carried in front of you with both hands (`hands`); dropped, it lies on the
//! ground as a small copy of itself (`world_items`).

use bevy::asset::RenderAssetUsages;
use bevy::camera::visibility::RenderLayers;
use bevy::camera::{RenderTarget, ScalingMode};
use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat, TextureUsages};

use crate::item_art::ItemArt;
use crate::items::{ItemId, ItemKind, Items};
use crate::station::models::{self, Mat};
use crate::station::skin::{self, StationArt};
use crate::station::{StationKind, UrnBook};

pub struct Item3dPlugin;

impl Plugin for Item3dPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(crate::menu::GameUpdate, (build_models, film_icons, finish_icons).chain());
    }
}

/// One box of an item's model, in the model's own frame.
#[derive(Clone)]
pub struct ModelPart {
    pub mesh: Handle<Mesh>,
    pub material: Handle<StandardMaterial>,
    pub transform: Transform,
}

/// An item's model and the box it fills.
#[derive(Clone)]
pub struct ItemModel {
    pub parts: Vec<ModelPart>,
    pub min: Vec3,
    pub max: Vec3,
}

impl ItemModel {
    pub fn size(&self) -> Vec3 {
        self.max - self.min
    }

    pub fn center(&self) -> Vec3 {
        (self.min + self.max) / 2.0
    }

    /// Scale that makes its longest side `length`.
    pub fn fit(&self, length: f32) -> f32 {
        length / self.size().max_element().max(1e-3)
    }

    /// Spawn its boxes under `c`, centred on the parent and scaled to `scale`.
    pub fn spawn(&self, c: &mut ChildSpawnerCommands, scale: f32, extra: impl Bundle + Clone) {
        let shift = -self.center();
        for p in &self.parts {
            let mut tf = p.transform;
            tf.translation = (tf.translation + shift) * scale;
            tf.scale *= scale;
            c.spawn((Mesh3d(p.mesh.clone()), MeshMaterial3d(p.material.clone()), tf, NotShadowCaster, extra.clone()));
        }
    }
}

/// Every item's model, if it has one (by its plain version).
#[derive(Resource)]
pub struct ItemModels {
    models: Vec<Option<ItemModel>>,
    items: Items,
}

impl ItemModels {
    pub fn get(&self, id: ItemId) -> Option<&ItemModel> {
        self.models.get(self.items.get(id).base.0 as usize)?.as_ref()
    }

    pub fn has(&self, id: ItemId) -> bool {
        self.get(id).is_some()
    }
}

/// The colour of the urn clay for station items (only urns and their marks use it).
const STATION_CLAY: (f32, f32, f32) = (0.62, 0.38, 0.26);

/// Build every model once the station textures and urn list have loaded.
fn build_models(
    mut commands: Commands,
    existing: Option<Res<ItemModels>>,
    items: Res<Items>,
    book: Option<Res<UrnBook>>,
    art: Option<Res<StationArt>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    if existing.is_some() {
        return;
    }
    let (Some(book), Some(art)) = (book, art) else { return };
    if !art.ready() {
        return;
    }
    let none = |_: &str| false;
    let mut box_meshes: Vec<(Vec3, Handle<Mesh>)> = Vec::new();
    let mut box_mesh = |meshes: &mut Assets<Mesh>, size: Vec3| {
        if let Some((_, m)) = box_meshes.iter().find(|(s, _)| *s == size) {
            return m.clone();
        }
        let m = meshes.add(skin::box_mesh(size));
        box_meshes.push((size, m.clone()));
        m
    };
    let mut station = |meshes: &mut Assets<Mesh>, materials: &mut Assets<StandardMaterial>, kind: StationKind, clay: (f32, f32, f32)| {
        let mut mats: Vec<(Mat, Handle<StandardMaterial>)> = Vec::new();
        let mut parts = Vec::new();
        let mut add = |p: models::Part, root: Transform, meshes: &mut Assets<Mesh>, materials: &mut Assets<StandardMaterial>| {
            let material = match mats.iter().find(|(m, _)| *m == p.mat) {
                Some((_, h)) => h.clone(),
                None => {
                    let h = materials.add(skin::material(p.mat, clay, Some(&art)));
                    mats.push((p.mat, h.clone()));
                    h
                }
            };
            let tf = root * Transform::from_translation(p.at).with_rotation(Quat::from_rotation_z(p.tilt));
            parts.push((ModelPart { mesh: box_mesh(meshes, p.size), material, transform: tf }, p.size));
        };
        for p in models::parts(kind, &none, 0) {
            add(p, Transform::IDENTITY, meshes, materials);
        }
        // The bench's tool lies where it rests.
        if let Some(tool) = models::tool(kind) {
            let root = Transform::from_translation(tool.rest).with_rotation(tool.rest_turn);
            for p in tool.parts {
                add(p, root, meshes, materials);
            }
        }
        parts
    };
    let mut models = Vec::new();
    for id in items.ids() {
        let item = items.get(id);
        let parts: Vec<(ModelPart, Vec3)> = match &item.kind {
            ItemKind::Station(name) => match StationKind::from_name(name) {
                Some(kind) => station(&mut meshes, &mut materials, kind, STATION_CLAY),
                None => Vec::new(),
            },
            ItemKind::Machine(name) if name == "airship" => {
                let (boxes, wood) = crate::airship::model_boxes(&mut materials);
                let blades = crate::airship::PROPELLER_BLADES.map(|b| (b, crate::airship::PROPELLER_AT, wood.clone()));
                // Side on, bow to the left.
                let turn = Transform::from_rotation(Quat::from_rotation_y(-std::f32::consts::FRAC_PI_2));
                boxes
                    .into_iter()
                    .chain(blades)
                    .map(|(size, at, material)| {
                        let mesh = meshes.add(Cuboid::new(size.x, size.y, size.z));
                        (ModelPart { mesh, material, transform: turn * Transform::from_translation(at) }, size)
                    })
                    .collect()
            }
            ItemKind::Machine(name) if name == "boat" => {
                let (boxes, wood) = crate::boat::model_boxes(&mut materials);
                // Side on, bow to the left, both oars shipped along the hull.
                let turn = Transform::from_rotation(Quat::from_rotation_y(-std::f32::consts::FRAC_PI_2));
                let oars = [-1.0f32, 1.0].map(|side| (Vec3::new(0.06, 0.06, 2.6), Vec3::new(0.5 * side, 0.4, 0.2), wood.clone()));
                boxes
                    .into_iter()
                    .chain(oars)
                    .map(|(size, at, material)| {
                        let mesh = meshes.add(Cuboid::new(size.x, size.y, size.z));
                        (ModelPart { mesh, material, transform: turn * Transform::from_translation(at) }, size)
                    })
                    .collect()
            }
            _ => match book.0.urn_of_item(&item.name) {
                Some(def) => station(&mut meshes, &mut materials, StationKind::Urn, def.color),
                None => Vec::new(),
            },
        };
        if parts.is_empty() {
            models.push(None);
            continue;
        }
        // The box round every corner of every part.
        let (mut min, mut max) = (Vec3::MAX, Vec3::MIN);
        for (p, size) in &parts {
            for i in 0..8 {
                let corner = Vec3::new(if i & 1 == 0 { -0.5 } else { 0.5 }, if i & 2 == 0 { -0.5 } else { 0.5 }, if i & 4 == 0 { -0.5 } else { 0.5 }) * *size;
                let w = p.transform.transform_point(corner);
                min = min.min(w);
                max = max.max(w);
            }
        }
        models.push(Some(ItemModel { parts: parts.into_iter().map(|(p, _)| p).collect(), min, max }));
    }
    commands.insert_resource(ItemModels { models, items: items.clone() });
}

/// The render layer the icons are filmed on.
const ICON_LAYER: usize = 6;
/// Where the icon models stand, far from everything, one `ICON_GAP` apart.
const ICON_STAGE: Vec3 = Vec3::new(0.0, -4000.0, 0.0);
const ICON_GAP: f32 = 60.0;
/// Seconds the icon cameras keep filming (shaders may still be compiling at first).
const FILM_SECONDS: f32 = 4.0;
/// Icon pixels per sprite pixel (sprites are drawn at 2x in the inventory).
const ICON_SCALE: u32 = 2;

/// The icon cameras, models and lights while they film.
#[derive(Component)]
struct IconStage;

/// When filming started.
#[derive(Resource)]
struct Filming(f32);

/// Film every model into a picture the size its sprite is drawn at.
#[allow(clippy::too_many_arguments)]
fn film_icons(
    mut commands: Commands,
    models: Option<Res<ItemModels>>,
    art: Option<ResMut<ItemArt>>,
    items: Res<Items>,
    time: Res<Time<Real>>,
    filming: Option<Res<Filming>>,
    mut images: ResMut<Assets<Image>>,
    mut done: Local<bool>,
) {
    if *done || filming.is_some() {
        return;
    }
    let (Some(models), Some(mut art)) = (models, art) else { return };
    *done = true;
    let layer = RenderLayers::layer(ICON_LAYER);
    // The view: from the front, a little to the right and above.
    let view = Quat::from_rotation_y(0.6) * Quat::from_rotation_x(-0.5);
    let mut n = 0;
    for id in items.ids() {
        if items.get(id).base != id {
            continue;
        }
        let (Some(model), Some(size)) = (models.get(id), art.size(id)) else { continue };
        let px = size * ICON_SCALE;
        let mut image = Image::new_fill(
            Extent3d { width: px.x, height: px.y, depth_or_array_layers: 1 },
            TextureDimension::D2,
            &[0, 0, 0, 0],
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::default(),
        );
        image.texture_descriptor.usage = TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST | TextureUsages::RENDER_ATTACHMENT;
        let handle = images.add(image);
        let at = ICON_STAGE + Vec3::X * ICON_GAP * n as f32;
        n += 1;
        commands.spawn((IconStage, Transform::from_translation(at), Visibility::default(), layer.clone())).with_children(|c| model.spawn(c, 1.0, layer.clone()));
        // Fit the model's box, as the camera sees it, into the picture.
        let half = model.size() / 2.0;
        let (mut lo, mut hi) = (Vec2::MAX, Vec2::MIN);
        for i in 0..8 {
            let corner = Vec3::new(if i & 1 == 0 { -half.x } else { half.x }, if i & 2 == 0 { -half.y } else { half.y }, if i & 4 == 0 { -half.z } else { half.z });
            let local = view.inverse() * corner;
            lo = lo.min(local.truncate());
            hi = hi.max(local.truncate());
        }
        let span = (hi - lo) * 1.12;
        let aspect = px.x as f32 / px.y as f32;
        let (w, h) = if span.x / span.y > aspect { (span.x, span.x / aspect) } else { (span.y * aspect, span.y) };
        let mid = (lo + hi) / 2.0;
        let eye = at + view * Vec3::new(mid.x, mid.y, 40.0);
        commands.spawn((
            IconStage,
            Camera3d::default(),
            Camera { order: -10 - n as isize, clear_color: ClearColorConfig::Custom(Color::NONE), ..default() },
            RenderTarget::Image(handle.clone().into()),
            Projection::Orthographic(OrthographicProjection { scaling_mode: ScalingMode::Fixed { width: w, height: h }, ..OrthographicProjection::default_3d() }),
            Transform::from_translation(eye).with_rotation(view),
            AmbientLight { color: Color::srgb(0.8, 0.82, 0.9), brightness: 700.0, ..default() },
            layer.clone(),
        ));
        art.set_icon(id, handle);
    }
    // A warm key light from the upper left, a cool fill from the right.
    commands.spawn((
        IconStage,
        DirectionalLight { illuminance: 9000.0, color: Color::srgb(1.0, 0.95, 0.86), shadow_maps_enabled: false, ..default() },
        Transform::from_xyz(-1.0, 2.5, 1.5).looking_at(Vec3::ZERO, Vec3::Y),
        layer.clone(),
    ));
    commands.spawn((
        IconStage,
        DirectionalLight { illuminance: 2200.0, color: Color::srgb(0.65, 0.75, 1.0), shadow_maps_enabled: false, ..default() },
        Transform::from_xyz(2.0, 0.5, 0.5).looking_at(Vec3::ZERO, Vec3::Y),
        layer,
    ));
    commands.insert_resource(Filming(time.elapsed_secs()));
}

/// Once filmed, the cameras and models go; the pictures stay.
fn finish_icons(mut commands: Commands, filming: Option<Res<Filming>>, time: Res<Time<Real>>, stage: Query<Entity, With<IconStage>>) {
    let Some(filming) = filming else { return };
    if time.elapsed_secs() - filming.0 < FILM_SECONDS || stage.is_empty() {
        return;
    }
    for e in &stage {
        commands.entity(e).despawn();
    }
}

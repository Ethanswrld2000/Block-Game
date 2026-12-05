//! Bram's map as a real sheet lying on the map table. The island picture
//! (`island::paint`, shown only where you've been) is the sheet's texture, with the
//! X's, waypoints and you drawn on it. Right click the table (`OpenIslandMap`) and you
//! bend over it: the wheel zooms in and out towards the cursor, dragging moves over
//! the sheet, a click adds a waypoint (on an X: marks that dungeon), right click
//! removes one, Space marks where you stand, Esc or M straightens up.
//! `BLOCKGAME_MAP=island` bends over the nearest table for screenshots
//! (`BLOCKGAME_MAPZOOM=0.3` sets how high above the sheet, in blocks).

use std::sync::Arc;

use bevy::asset::RenderAssetUsages;
use bevy::input::mouse::{AccumulatedMouseScroll, MouseScrollUnit};
use bevy::light::NotShadowCaster;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::tasks::{futures::check_ready, AsyncComputeTaskPool};
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};
use worldgen::WorldGen;

use super::{island, ExploredMap, Icon, MapView, OpenIslandMap, Waypoint, Waypoints};
use crate::camera::{FlyCamera, Menus};
use crate::player::Player;
use crate::station::{Station, StationKind, StationModels};
use crate::theme::{colors, sizes, text, Theme};
use crate::world::Generator;

/// The sheet: side (blocks) and height of its face above the table's foot.
pub const SHEET: f32 = 0.8;
pub const SHEET_Y: f32 = 0.868;
/// How high above the sheet you look from (blocks): closest, furthest, at first.
const NEAR: f32 = 0.1;
const FAR: f32 = 1.3;
const START: f32 = 0.95;
/// The eye sits this far south of the point looked at, per block of height (a slight lean).
const LEAN: f32 = 0.3;
/// Zoom per wheel line.
const ZOOM_STEP: f32 = 0.85;
/// Pixels the cursor may move between press and release and still count as a click.
const CLICK_SLOP: f32 = 4.0;
/// A click within this many map pixels of an X marks that dungeon.
const CROSS_PICK: f32 = 6.0;
/// Arms of an X and size of the other marks, in map pixels.
const CROSS_ARM: i32 = 4;

pub struct TablePlugin;

impl Plugin for TablePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<TableView>()
            .add_systems(crate::menu::GameStartup, setup)
            .add_systems(
                crate::menu::GameUpdate,
                (open_table, sheet_art, lay_sheets, table_input, table_camera, table_labels)
                    .chain()
                    .after(super::compass)
                    .after(crate::player::PlayerSet)
                    .before(crate::interact::InteractSet),
            );
    }
}

/// Bent over a map table, or not.
#[derive(Resource, Default)]
pub struct TableView {
    /// The middle of the sheet you're looking at (world), while you're at it.
    sheet: Option<Vec3>,
    /// 0 = your own eyes, 1 = over the sheet.
    pub blend: f32,
    /// How high above the sheet, and the point looked at relative to its middle (x, z).
    height: f32,
    pan: Vec2,
    /// Where the camera is now (eased towards `want`).
    view: Option<Transform>,
    press: Option<Vec2>,
    last: Option<Vec2>,
    dragged: bool,
}

impl TableView {
    pub fn open(&self) -> bool {
        self.sheet.is_some()
    }
}

/// Where the camera looks from to see point `at` from `height` above it, north up.
fn look_from(at: Vec3, height: f32) -> Transform {
    Transform::from_translation(at + Vec3::new(0.0, height, height * LEAN)).looking_at(at, Vec3::NEG_Z)
}

/// Where a ray meets the sheet's face, as 0..1 across and down the map (north up).
fn on_sheet(sheet: Vec3, origin: Vec3, dir: Vec3) -> Option<Vec2> {
    if dir.y.abs() < 1e-4 {
        return None;
    }
    let t = (sheet.y - origin.y) / dir.y;
    if t <= 0.0 {
        return None;
    }
    let p = origin + dir * t;
    let uv = Vec2::new(p.x - sheet.x, p.z - sheet.z) / SHEET + Vec2::splat(0.5);
    (uv.cmpge(Vec2::ZERO).all() && uv.cmple(Vec2::ONE).all()).then_some(uv)
}

/// The picture on every sheet, its material and the flat quad it's drawn on.
#[derive(Resource)]
struct SheetArt {
    image: Handle<Image>,
    material: Handle<StandardMaterial>,
    mesh: Handle<Mesh>,
    /// What the picture shows: explored version, story dungeons shown, your map pixel.
    shown: Option<(u32, usize, IVec2)>,
}

/// A station's models that already carry the sheet.
#[derive(Component)]
struct Sheeted;

#[derive(Component)]
pub struct TableUi;
#[derive(Component)]
struct TableLabels;
/// A name written by a point on the sheet (world).
#[derive(Component)]
struct TableLabel(Vec3);

fn sheet_mesh() -> Mesh {
    let h = SHEET / 2.0;
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, vec![[-h, 0.0, -h], [h, 0.0, -h], [h, 0.0, h], [-h, 0.0, h]])
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0, 1.0, 0.0]; 4])
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]])
        .with_inserted_indices(Indices::U32(vec![0, 2, 1, 0, 3, 2]))
}

fn setup(
    mut commands: Commands,
    theme: Res<Theme>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    let size = Extent3d { width: island::PIXELS, height: island::PIXELS, depth_or_array_layers: 1 };
    let image = images.add(Image::new_fill(size, TextureDimension::D2, &island::BLANK, TextureFormat::Rgba8UnormSrgb, RenderAssetUsages::default()));
    let material = materials.add(StandardMaterial { base_color_texture: Some(image.clone()), perceptual_roughness: 1.0, reflectance: 0.05, ..default() });
    commands.insert_resource(SheetArt { image, material, mesh: meshes.add(sheet_mesh()), shown: None });
    commands
        .spawn((
            Node { position_type: PositionType::Absolute, width: Val::Percent(100.0), height: Val::Percent(100.0), ..default() },
            Visibility::Hidden,
            GlobalZIndex(30),
            TableUi,
        ))
        .with_children(|root| {
            root.spawn((Node { position_type: PositionType::Absolute, width: Val::Percent(100.0), height: Val::Percent(100.0), ..default() }, TableLabels));
            root.spawn(Node { position_type: PositionType::Absolute, top: Val::Px(18.0), width: Val::Percent(100.0), justify_content: JustifyContent::Center, ..default() })
                .with_children(|t| {
                    t.spawn((theme.bold(sizes::TITLE), Text::new("Bram's Map"), TextColor(colors::HEADING)));
                });
            root.spawn(Node {
                position_type: PositionType::Absolute,
                bottom: Val::Px(16.0),
                width: Val::Percent(100.0),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                row_gap: Val::Px(4.0),
                ..default()
            })
            .with_children(|b| {
                b.spawn(text("It fills in as you explore. Red X: a dungeon you've been shown", sizes::SMALL, colors::MUTED));
                b.spawn(text(
                    "Wheel: zoom   Drag: move   Click: add waypoint   Right click: remove   Space: mark where you stand   Esc: step back",
                    sizes::SMALL,
                    colors::MUTED,
                ));
            });
        });
}

/// `OpenIslandMap` (the table, or a story beat) bends you over the nearest map table.
#[allow(clippy::too_many_arguments)]
fn open_table(
    mut open: MessageReader<OpenIslandMap>,
    keys: Res<ButtonInput<KeyCode>>,
    mut view: ResMut<TableView>,
    mut menus: ResMut<Menus>,
    mut cursor: Single<&mut CursorOptions, With<PrimaryWindow>>,
    stations: Query<&Station>,
    player: Res<Player>,
    mut auto: Local<Option<bool>>,
) {
    let tables = || stations.iter().filter(|s| s.kind == StationKind::MapTable);
    if let Some(sheet) = view.sheet {
        let gone = !tables().any(|s| (s.pos + Vec3::Y * SHEET_Y).distance(sheet) < 0.01);
        if gone || keys.just_pressed(KeyCode::Escape) || keys.just_pressed(crate::controls::key(crate::controls::Action::Map)) {
            view.sheet = None;
            view.press = None;
            menus.open = false;
            menus.still = false;
            cursor.grab_mode = CursorGrabMode::Locked;
            cursor.visible = false;
        }
        open.clear();
        return;
    }
    // `BLOCKGAME_MAP=island`: once a table stands.
    let screenshot = auto.get_or_insert_with(|| std::env::var("BLOCKGAME_MAP").is_ok_and(|v| v == "island"));
    let asked = open.read().count() > 0 || (*screenshot && tables().next().is_some());
    if !asked || menus.open {
        return;
    }
    *screenshot = false;
    let Some(table) = tables().min_by(|a, b| a.pos.distance(player.pos).total_cmp(&b.pos.distance(player.pos))) else { return };
    let height = std::env::var("BLOCKGAME_MAPZOOM").ok().and_then(|v| v.parse().ok()).unwrap_or(START);
    view.sheet = Some(table.pos + Vec3::Y * SHEET_Y);
    view.height = f32::clamp(height, NEAR, FAR);
    view.pan = Vec2::ZERO;
    view.press = None;
    menus.open = true;
    menus.still = true;
    cursor.grab_mode = CursorGrabMode::None;
    cursor.visible = true;
}

/// Paint the island once, then redraw the sheet's picture when what it shows changes.
#[allow(clippy::too_many_arguments)]
fn sheet_art(
    mut map: ResMut<MapView>,
    mut art: ResMut<SheetArt>,
    mut images: ResMut<Assets<Image>>,
    generator: Option<Res<Generator>>,
    explored: Res<ExploredMap>,
    waypoints: Res<Waypoints>,
    story: Res<crate::cutscene::Story>,
    player: Res<Player>,
    stations: Query<&Station>,
) {
    if !stations.iter().any(|s| s.kind == StationKind::MapTable) {
        return;
    }
    let Some(generator) = generator else { return };
    let (cx, cz) = generator.0.island_center();
    let center = Vec2::new(cx as f32, cz as f32);
    if let Some(task) = map.island_task.as_mut()
        && let Some((base, crosses)) = check_ready(task)
    {
        map.island_task = None;
        map.island_base = Some(base);
        map.crosses = crosses;
        art.shown = None;
    }
    if map.island_base.is_none() && map.island_task.is_none() {
        let g: Arc<WorldGen> = generator.0.clone();
        map.island_task = Some(AsyncComputeTaskPool::get().spawn(async move { (island::paint(&g, center), island::crosses(&g, center)) }));
    }
    let Some(base) = &map.island_base else { return };
    let revealed = island::revealed(&story.flags);
    let you = island::to_pixel(center, Vec2::new(player.pos.x, player.pos.z)).floor().as_ivec2();
    let shown = (explored.0.version, revealed.len(), you);
    if art.shown == Some(shown) && !waypoints.is_changed() {
        return;
    }
    art.shown = Some(shown);
    let mut data = island::reveal(base, &explored.0, center);
    for w in &waypoints.list {
        let c = w.icon.color().to_srgba();
        let rgba = [(c.red * 255.0) as u8, (c.green * 255.0) as u8, (c.blue * 255.0) as u8, 255];
        island::stamp_dot(&mut data, island::to_pixel(center, Vec2::new(w.pos[0], w.pos[2])), 2.0, rgba);
    }
    for c in map.crosses.iter().filter(|c| island::shows(c, &revealed)) {
        island::stamp_cross(&mut data, island::to_pixel(center, c.at), CROSS_ARM);
    }
    island::stamp_dot(&mut data, you.as_vec2() + Vec2::splat(0.5), 2.5, [250, 245, 230, 255]);
    if let Some(mut image) = images.get_mut(&art.image) {
        image.data = Some(data);
    }
}

/// Station models still without a sheet.
type Bare<'w, 's> = Query<'w, 's, (Entity, &'static Station), (With<StationModels>, Without<Sheeted>)>;

/// Lay the sheet on every map table (north up whichever way the table stands).
fn lay_sheets(mut commands: Commands, art: Res<SheetArt>, tables: Bare) {
    for (e, st) in &tables {
        if st.kind != StationKind::MapTable {
            continue;
        }
        commands.entity(e).insert(Sheeted).with_children(|c| {
            c.spawn((
                Mesh3d(art.mesh.clone()),
                MeshMaterial3d(art.material.clone()),
                Transform::from_xyz(0.0, SHEET_Y, 0.0).with_rotation(st.rotation().inverse()),
                NotShadowCaster,
            ));
        });
    }
}

/// Wheel, drag and clicks over the sheet.
#[allow(clippy::too_many_arguments)]
fn table_input(
    mut view: ResMut<TableView>,
    mouse: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    scroll: Res<AccumulatedMouseScroll>,
    window: Single<&Window, With<PrimaryWindow>>,
    camera: Single<(&Camera, &Projection), With<FlyCamera>>,
    (map, player, generator): (Res<MapView>, Res<Player>, Option<Res<Generator>>),
    mut waypoints: ResMut<Waypoints>,
    story: Res<crate::cutscene::Story>,
) {
    let Some(sheet) = view.sheet else { return };
    if view.blend < 0.5 {
        return;
    }
    if keys.just_pressed(KeyCode::Space) {
        waypoints.add(player.pos);
    }
    let Some(cursor) = window.cursor_position() else {
        view.press = None;
        return;
    };
    let (cam, proj) = *camera;
    let target = sheet + Vec3::new(view.pan.x, 0.0, view.pan.y);
    let eye = look_from(target, view.height);
    let hit = |eye: &Transform| cam.viewport_to_world(&GlobalTransform::from(*eye), cursor).ok().and_then(|r| on_sheet(sheet, r.origin, r.direction.as_vec3()));
    // Zoom towards the point under the cursor.
    let lines = match scroll.unit {
        MouseScrollUnit::Line => scroll.delta.y,
        MouseScrollUnit::Pixel => scroll.delta.y / 40.0,
    };
    if lines != 0.0 {
        let height = (view.height * ZOOM_STEP.powf(lines)).clamp(NEAR, FAR);
        let k = height / view.height;
        if let Some(uv) = hit(&eye) {
            let p = (uv - Vec2::splat(0.5)) * SHEET;
            view.pan = p + (view.pan - p) * k;
        }
        view.height = height;
    }
    // Drag to move over the sheet.
    if mouse.just_pressed(MouseButton::Left) {
        view.press = Some(cursor);
        view.last = Some(cursor);
        view.dragged = false;
    }
    if mouse.pressed(MouseButton::Left)
        && let (Some(press), Some(last)) = (view.press, view.last)
    {
        if cursor.distance(press) > CLICK_SLOP {
            view.dragged = true;
        }
        if view.dragged {
            let fov = if let Projection::Perspective(p) = proj { p.fov } else { 1.2 };
            let per_px = 2.0 * view.height * (1.0 + LEAN * LEAN).sqrt() * (fov / 2.0).tan() / window.height().max(1.0);
            view.pan -= (cursor - last) * per_px;
        }
        view.last = Some(cursor);
    }
    view.pan = view.pan.clamp(Vec2::splat(-SHEET / 2.0), Vec2::splat(SHEET / 2.0));
    let clicked = mouse.just_released(MouseButton::Left) && view.press.is_some() && !view.dragged;
    if mouse.just_released(MouseButton::Left) {
        view.press = None;
    }
    let right = mouse.just_pressed(MouseButton::Right);
    if !clicked && !right {
        return;
    }
    let Some(generator) = generator else { return };
    let Some(uv) = hit(&eye) else { return };
    let (cx, cz) = generator.0.island_center();
    let at = super::from_map(Vec2::new(cx as f32, cz as f32), island::SPAN, uv);
    let ground = |p: Vec2| generator.0.column(p.x as i32, p.y as i32).height as f32 + 1.0;
    let reach = island::STEP as f32 * CROSS_PICK;
    if right {
        if let Some(i) = waypoints.nearest(at, reach) {
            waypoints.list.remove(i);
        }
        return;
    }
    // A click on an X marks that dungeon (once).
    let revealed = island::revealed(&story.flags);
    if let Some(c) = map.crosses.iter().filter(|c| island::shows(c, &revealed) && c.at.distance(at) <= reach).min_by(|a, b| a.at.distance(at).total_cmp(&b.at.distance(at))) {
        if !waypoints.list.iter().any(|w| w.icon == Icon::Dungeon && Vec2::new(w.pos[0], w.pos[2]).distance(c.at) < 8.0) {
            waypoints.list.push(Waypoint { name: c.name.clone(), pos: [c.at.x, ground(c.at), c.at.y], icon: Icon::Dungeon });
        }
        return;
    }
    waypoints.add(Vec3::new(at.x, ground(at), at.y));
}

/// Glide the camera from your eyes down over the sheet and back.
fn table_camera(time: Res<Time>, mut view: ResMut<TableView>, mut cam: Single<&mut Transform, With<FlyCamera>>) {
    let dt = time.delta_secs().min(0.1);
    let want = if view.open() { 1.0 } else { 0.0 };
    let blend = if (view.blend - want).abs() < 1e-3 { want } else { view.blend + (want - view.blend) * (1.0 - (-dt * 6.0).exp()) };
    view.blend = blend;
    if blend <= 0.0 {
        view.view = None;
        return;
    }
    if let Some(sheet) = view.sheet {
        let goal = look_from(sheet + Vec3::new(view.pan.x, 0.0, view.pan.y), view.height);
        let f = 1.0 - (-dt * 14.0).exp();
        view.view = Some(view.view.map_or(goal, |v| Transform::from_translation(v.translation.lerp(goal.translation, f)).with_rotation(v.rotation.slerp(goal.rotation, f))));
    }
    let Some(v) = view.view else { return };
    let k = blend * blend * (3.0 - 2.0 * blend);
    cam.translation = cam.translation.lerp(v.translation, k);
    cam.rotation = cam.rotation.slerp(v.rotation, k);
}

/// The names of the dungeons shown, written beside their X's, and the help lines.
#[allow(clippy::too_many_arguments)]
fn table_labels(
    mut commands: Commands,
    view: Res<TableView>,
    map: Res<MapView>,
    story: Res<crate::cutscene::Story>,
    generator: Option<Res<Generator>>,
    mut ui: Single<&mut Visibility, With<TableUi>>,
    holder: Single<Entity, With<TableLabels>>,
    mut labels: Query<(&TableLabel, &mut Node)>,
    camera: Single<(&Camera, &Transform), With<FlyCamera>>,
    mut shown: Local<Option<(usize, usize)>>,
) {
    let want = if view.open() && view.blend > 0.9 { Visibility::Inherited } else { Visibility::Hidden };
    if **ui != want {
        **ui = want;
    }
    let (Some(sheet), Some(generator)) = (view.sheet, generator) else { return };
    let (cx, cz) = generator.0.island_center();
    let center = Vec2::new(cx as f32, cz as f32);
    let revealed = island::revealed(&story.flags);
    let key = (revealed.len(), map.crosses.len());
    if *shown != Some(key) {
        *shown = Some(key);
        commands.entity(*holder).despawn_related::<Children>();
        commands.entity(*holder).with_children(|h| {
            for c in map.crosses.iter().filter(|c| island::shows(c, &revealed)) {
                let uv = super::on_map(center, island::SPAN, c.at);
                let at = sheet + Vec3::new((uv.x - 0.5) * SHEET, 0.0, (uv.y - 0.5) * SHEET);
                h.spawn((Node { position_type: PositionType::Absolute, ..default() }, text(c.name.clone(), sizes::SMALL, colors::TEXT), TableLabel(at)));
            }
        });
        return;
    }
    let (cam, tf) = *camera;
    let gt = GlobalTransform::from(*tf);
    for (label, mut node) in &mut labels {
        if let Ok(p) = cam.world_to_viewport(&gt, label.0) {
            node.left = Val::Px(p.x + 12.0);
            node.top = Val::Px(p.y - 10.0);
        }
    }
}

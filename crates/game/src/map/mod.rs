//! The map (M) and waypoints.
//!
//! M opens a top-down map of the land round you: 2048 blocks across, painted
//! from the world generator (`paint`, pure, run on the `AsyncComputeTaskPool`)
//! in each biome's colour, lighter on high ground, blue where there is water
//! and dark over the void. It is painted again when you open it more than a
//! quarter of its width away from where it was last painted. Your place is the
//! red mark; waypoints are the gold ones.
//!
//! On the map: click to put a waypoint there, Space marks where you stand,
//! right click a waypoint to take it away. On Bram's map, clicking a dungeon's X
//! marks that dungeon. Out in the world a compass bar along the top of the screen
//! (`compass`) shows the way you face (N, NE, E...) and an icon for every marker in
//! front of you with its distance: your waypoints (gold pins), dungeons (red X) and
//! the guide's marks (cyan).
//! Waypoints are saved to `waypoints.ron`. `BLOCKGAME_MAP=1` opens the map for screenshots.
//!
//! Down a dungeon the map shows the floor you're on instead, only as far as
//! you've explored it (`delve::chart`).
//!
//! Bram's map (`island`, opened from the map table with `OpenIslandMap`) shows the
//! whole island instead, only where you've been (`ExploredMap`, filled in round you
//! as you go and saved to `explored.ron`), with a red X on every dungeon entrance.

pub mod island;

use std::sync::Arc;

use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::tasks::{futures::check_ready, AsyncComputeTaskPool, Task};
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};
use serde::{Deserialize, Serialize};
use worldgen::{Land, WorldGen};

use crate::camera::{FlyCamera, Menus};
use crate::player::Player;
use crate::save::{read_ron, screenshot_run, write_ron, SaveDir};
use crate::theme::{colors, sizes, text, Theme};
use crate::world::Generator;

/// Pixels across the map picture, and blocks per pixel.
pub const PIXELS: u32 = 256;
pub const STEP: i32 = 8;
/// Blocks across the map.
pub const SPAN: f32 = (PIXELS as i32 * STEP) as f32;
/// How big the map is drawn on screen, % of the window's height.
const SHOWN: f32 = 72.0;
/// The compass bar shows this far either side of where you look (degrees).
pub const COMPASS_ANGLE: f32 = 90.0;
/// The compass bar's width (% of the window) and height (px).
const COMPASS_WIDTH: f32 = 50.0;
const COMPASS_HEIGHT: f32 = 30.0;
/// A click on Bram's map within this many map pixels of a dungeon's X marks the dungeon.
const CROSS_PICK: f32 = 6.0;
const FILE: &str = "waypoints.ron";
const EXPLORED_FILE: &str = "explored.ron";
/// How often the explored map fills in round you (seconds).
const EXPLORE_EVERY: f32 = 0.5;

pub struct MapPlugin;

impl Plugin for MapPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Waypoints>()
            .init_resource::<MapView>()
            .init_resource::<ExploredMap>()
            .add_message::<OpenIslandMap>()
            .add_systems(crate::menu::GameStartup, spawn_ui)
            .add_systems(crate::menu::GamePostStartup, load)
            .add_systems(crate::menu::GameUpdate, (show_gate, open_close, paint_map, place_marks, click_map, compass).chain().after(crate::player::PlayerSet))
            .add_systems(crate::menu::GameUpdate, (save_now_and_then, explore))
            .add_systems(Last, save_on_exit.run_if(crate::menu::in_game));
    }
}

/// Open Bram's map of the whole island (the map table sends it).
#[derive(Message, Debug, Clone, Copy)]
pub struct OpenIslandMap;

/// Where you've been on the island, for Bram's map.
#[derive(Resource, Debug, Clone, Default)]
pub struct ExploredMap(pub island::Explored);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Waypoint {
    pub name: String,
    pub pos: [f32; 3],
    #[serde(default)]
    pub icon: Icon,
}

/// What a marker looks like on the map and the compass bar.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Icon {
    /// One you put down (gold).
    #[default]
    Pin,
    /// A dungeon entrance (red X).
    Dungeon,
    /// Where the getting-started guide points (cyan).
    Guide,
    /// A region goal's destination (green).
    Region,
}

impl Icon {
    pub fn color(self) -> Color {
        match self {
            Icon::Pin => Color::srgb(1.0, 0.82, 0.25),
            Icon::Dungeon => Color::srgb(0.95, 0.18, 0.12),
            Icon::Guide => Color::srgb(0.45, 0.9, 1.0),
            Icon::Region => Color::srgb(0.55, 0.95, 0.5),
        }
    }
}

#[derive(Resource, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Waypoints {
    pub list: Vec<Waypoint>,
    /// Numbers the next waypoint's name.
    pub next: u32,
    /// Where the guide points (nearest sticks, stones...): not saved, worked out again.
    #[serde(skip)]
    pub guide: Vec<Waypoint>,
}

impl Waypoints {
    pub fn add(&mut self, pos: Vec3) {
        self.next += 1;
        self.list.push(Waypoint { name: format!("Waypoint {}", self.next), pos: pos.to_array(), icon: Icon::Pin });
    }

    /// The waypoint nearest `at` (flat), within `reach` blocks.
    pub fn nearest(&self, at: Vec2, reach: f32) -> Option<usize> {
        self.list
            .iter()
            .enumerate()
            .map(|(i, w)| (i, Vec2::new(w.pos[0], w.pos[2]).distance(at)))
            .filter(|(_, d)| *d <= reach)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }
}

/// One map pixel's colour (RGBA) for a column of the world.
pub fn pixel(g: &WorldGen, x: i32, z: i32) -> [u8; 4] {
    let c = g.column(x, z);
    if c.land == Land::Void {
        return [16, 18, 26, 255];
    }
    if c.water > c.height {
        let depth = ((c.water - c.height) as f32 / 24.0).clamp(0.0, 1.0);
        return [(40.0 - 20.0 * depth) as u8, (90.0 - 40.0 * depth) as u8, (150.0 - 30.0 * depth) as u8, 255];
    }
    let b = g.biomes.get(c.biome);
    let shade = (0.75 + c.height as f32 / 300.0).clamp(0.45, 1.35);
    let ch = |k: usize| (b.fog[k] * 255.0 * shade).clamp(0.0, 255.0) as u8;
    [ch(0), ch(1), ch(2), 255]
}

/// The map picture round (`cx`, `cz`): `PIXELS` x `PIXELS`, north (-z) up, RGBA.
pub fn paint(g: &WorldGen, cx: i32, cz: i32) -> Vec<u8> {
    let half = PIXELS as i32 * STEP / 2;
    let mut out = Vec::with_capacity((PIXELS * PIXELS * 4) as usize);
    for py in 0..PIXELS as i32 {
        for px in 0..PIXELS as i32 {
            out.extend_from_slice(&pixel(g, cx - half + px * STEP + STEP / 2, cz - half + py * STEP + STEP / 2));
        }
    }
    out
}

/// Where a world point falls on a map `span` blocks across, 0..1 across and down (outside = off the map).
pub fn on_map(center: Vec2, span: f32, at: Vec2) -> Vec2 {
    (at - center) / span + Vec2::splat(0.5)
}

/// The world point under a spot on the map (0..1 across and down).
pub fn from_map(center: Vec2, span: f32, uv: Vec2) -> Vec2 {
    center + (uv - Vec2::splat(0.5)) * span
}

/// Angle (degrees, + to the right) of `to` from where you look, `yaw` as `FlyCamera.yaw`.
pub fn bearing(from: Vec3, yaw: f32, to: Vec3) -> f32 {
    heading(yaw, Vec2::new(to.x - from.x, to.z - from.z))
}

/// Where a point of the compass falls on the bar, 0..1 across (`None` = out of view).
pub fn on_compass(angle: f32) -> Option<f32> {
    (angle.abs() <= COMPASS_ANGLE).then(|| 0.5 + angle / COMPASS_ANGLE * 0.5)
}

/// The compass points: name and direction (x, z; north is -z).
pub const POINTS: [(&str, Vec2); 8] = [
    ("N", Vec2::new(0.0, -1.0)),
    ("NE", Vec2::new(1.0, -1.0)),
    ("E", Vec2::new(1.0, 0.0)),
    ("SE", Vec2::new(1.0, 1.0)),
    ("S", Vec2::new(0.0, 1.0)),
    ("SW", Vec2::new(-1.0, 1.0)),
    ("W", Vec2::new(-1.0, 0.0)),
    ("NW", Vec2::new(-1.0, -1.0)),
];

/// Angle (degrees, + to the right) of direction `d` (x, z) from where you look.
pub fn heading(yaw: f32, d: Vec2) -> f32 {
    let fwd = Vec2::new(-yaw.sin(), -yaw.cos());
    let right = Vec2::new(-fwd.y, fwd.x);
    right.dot(d).atan2(fwd.dot(d)).to_degrees()
}

#[derive(Resource, Default)]
struct MapView {
    open: bool,
    /// The centre of the painted picture (x, z), if any.
    center: Option<Vec2>,
    image: Option<Handle<Image>>,
    task: Option<Task<(Vec2, Vec<u8>)>>,
    /// Showing a dungeon floor: the chart's version, the picture's low corner (x, z) and side.
    dungeon: Option<(u32, IVec2, u32)>,
    /// Showing Bram's map of the whole island (opened at the map table).
    island: bool,
    /// The whole island painted (`island::paint`) and its dungeons, once per game.
    island_base: Option<Vec<u8>>,
    island_task: Option<Task<(Vec<u8>, Vec<island::Cross>)>>,
    crosses: Vec<island::Cross>,
    /// The explored version the island picture shows.
    island_shown: Option<u32>,
}

impl MapView {
    /// Blocks across the picture shown.
    fn span(&self) -> f32 {
        if self.island { island::SPAN } else { SPAN }
    }
}

#[derive(Component)]
struct MapUi;
#[derive(Component)]
struct MapPicture;
#[derive(Component)]
struct MapMarks;
#[derive(Component)]
struct MapNote;
#[derive(Component)]
struct MapTitle;
#[derive(Component)]
struct Strip;

/// The column beside the map where `journey` lists the region goals.
#[derive(Component)]
pub struct GoalsSlot;

fn spawn_ui(mut commands: Commands, theme: Res<Theme>) {
    commands
        .spawn((
            Node { position_type: PositionType::Absolute, width: Val::Percent(100.0), height: Val::Percent(100.0), justify_content: JustifyContent::Center, align_items: AlignItems::Center, ..default() },
            Visibility::Hidden,
            GlobalZIndex(30),
            MapUi,
        ))
        .with_children(|root| {
            root.spawn((Node { flex_direction: FlexDirection::Column, align_items: AlignItems::Center, padding: UiRect::axes(Val::Px(20.0), Val::Px(16.0)), row_gap: Val::Px(10.0), ..default() }, theme.skin("panel")))
                .with_children(|p| {
                    p.spawn((theme.bold(sizes::TITLE), Text::new("Map"), TextColor(colors::HEADING), MapTitle));
                    p.spawn(Node { flex_direction: FlexDirection::Row, column_gap: Val::Px(18.0), ..default() }).with_children(|row| {
                        row.spawn((Node { width: Val::Vh(SHOWN), height: Val::Vh(SHOWN), ..default() }, BackgroundColor(Color::srgb(0.06, 0.07, 0.1)), MapPicture)).with_children(|m| {
                            m.spawn((Node { position_type: PositionType::Absolute, width: Val::Percent(100.0), height: Val::Percent(100.0), ..default() }, MapMarks));
                        });
                        row.spawn((Node { flex_direction: FlexDirection::Column, width: Val::Px(300.0), row_gap: Val::Px(4.0), ..default() }, GoalsSlot));
                    });
                    p.spawn((text("", sizes::SMALL, colors::MUTED), MapNote));
                    p.spawn(text("Click: add waypoint   Space: mark where you stand   Right click: remove   M or Esc: close", sizes::SMALL, colors::MUTED));
                });
        });
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            top: Val::Px(crate::weather_dial::DIAL_SPACE),
            left: Val::Percent((100.0 - COMPASS_WIDTH) / 2.0),
            width: Val::Percent(COMPASS_WIDTH),
            height: Val::Px(COMPASS_HEIGHT),
            border: UiRect::all(Val::Px(2.0)),
            ..default()
        },
        BackgroundColor(Color::srgba(0.05, 0.05, 0.06, 0.55)),
        BorderColor::all(Color::srgba(0.85, 0.75, 0.5, 0.6)),
        Strip,
    ));
}

#[allow(clippy::too_many_arguments)]
fn open_close(
    keys: Res<ButtonInput<KeyCode>>,
    mut view: ResMut<MapView>,
    mut menus: ResMut<Menus>,
    mut ui: Single<&mut Visibility, With<MapUi>>,
    mut title: Single<&mut Text, With<MapTitle>>,
    mut cursor: Single<&mut CursorOptions, With<PrimaryWindow>>,
    mut table: MessageReader<OpenIslandMap>,
    mut forced: Local<bool>,
) {
    // `BLOCKGAME_MAP=1` opens the map, `=island` Bram's map (screenshots).
    let auto = if *forced { None } else { std::env::var("BLOCKGAME_MAP").ok() };
    *forced = true;
    let at_table = table.read().count() > 0 || auto.as_deref() == Some("island");
    let toggle = auto.is_some() || keys.just_pressed(KeyCode::KeyM);
    if view.open && (toggle || keys.just_pressed(KeyCode::Escape)) {
        view.open = false;
        menus.open = false;
        cursor.grab_mode = CursorGrabMode::Locked;
        cursor.visible = false;
    } else if !view.open && (toggle || at_table) && !menus.open {
        view.open = true;
        menus.open = true;
        cursor.grab_mode = CursorGrabMode::None;
        cursor.visible = true;
        if view.island != at_table {
            // The other picture: paint again.
            view.island = at_table;
            view.center = None;
            view.island_shown = None;
        }
        title.0 = if at_table { "Bram's Map".into() } else { "Map".into() };
    }
    let want = if view.open { Visibility::Inherited } else { Visibility::Hidden };
    if **ui != want {
        **ui = want;
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_map(
    mut commands: Commands,
    mut view: ResMut<MapView>,
    generator: Option<Res<Generator>>,
    player: Res<Player>,
    mut images: ResMut<Assets<Image>>,
    picture: Single<Entity, With<MapPicture>>,
    (below, chart): (Res<crate::delve::Below>, Res<crate::delve::chart::Chart>),
    explored: Res<ExploredMap>,
) {
    // Down a dungeon: the charted floor.
    if let Some(floor) = below.floor.as_ref().filter(|_| crate::delve::in_dungeon(player.pos)) {
        view.center = None;
        if view.open && view.dungeon.is_none_or(|d| d.0 != chart.version) {
            let (data, lo, side) = crate::delve::chart::paint(floor, &chart.seen);
            let image = Image::new(Extent3d { width: side, height: side, depth_or_array_layers: 1 }, TextureDimension::D2, data, TextureFormat::Rgba8UnormSrgb, RenderAssetUsages::RENDER_WORLD);
            let handle = images.add(image);
            if let Some(old) = view.image.replace(handle.clone()) {
                images.remove(&old);
            }
            commands.entity(*picture).insert(ImageNode::new(handle));
            view.dungeon = Some((chart.version, lo, side));
        }
        return;
    }
    if view.dungeon.take().is_some() {
        view.center = None;
        view.island_shown = None;
    }
    if view.island {
        if let Some(task) = view.island_task.as_mut()
            && let Some((base, crosses)) = check_ready(task)
        {
            view.island_task = None;
            view.island_base = Some(base);
            view.crosses = crosses;
            view.island_shown = None;
        }
        let Some(generator) = generator else { return };
        let (cx, cz) = generator.0.island_center();
        let center = Vec2::new(cx as f32, cz as f32);
        if view.island_base.is_none() && view.island_task.is_none() {
            let g: Arc<WorldGen> = generator.0.clone();
            view.island_task = Some(AsyncComputeTaskPool::get().spawn(async move { (island::paint(&g, center), island::crosses(&g, center)) }));
        }
        if view.open
            && view.island_shown != Some(explored.0.version)
            && let Some(base) = &view.island_base
        {
            let data = island::reveal(base, &explored.0, center);
            let image = Image::new(Extent3d { width: island::PIXELS, height: island::PIXELS, depth_or_array_layers: 1 }, TextureDimension::D2, data, TextureFormat::Rgba8UnormSrgb, RenderAssetUsages::RENDER_WORLD);
            let handle = images.add(image);
            if let Some(old) = view.image.replace(handle.clone()) {
                images.remove(&old);
            }
            commands.entity(*picture).insert(ImageNode::new(handle));
            view.center = Some(center);
            view.island_shown = Some(explored.0.version);
        }
        return;
    }
    if let Some(task) = view.task.as_mut() {
        if let Some((center, data)) = check_ready(task) {
            view.task = None;
            view.center = Some(center);
            let image = Image::new(Extent3d { width: PIXELS, height: PIXELS, depth_or_array_layers: 1 }, TextureDimension::D2, data, TextureFormat::Rgba8UnormSrgb, RenderAssetUsages::RENDER_WORLD);
            let handle = images.add(image);
            if let Some(old) = view.image.replace(handle.clone()) {
                images.remove(&old);
            }
            commands.entity(*picture).insert(ImageNode::new(handle));
        }
        return;
    }
    let Some(generator) = generator else { return };
    let here = Vec2::new(player.pos.x, player.pos.z);
    let stale = view.center.is_none_or(|c| c.distance(here) > SPAN / 4.0);
    if view.open && stale {
        let g: Arc<WorldGen> = generator.0.clone();
        let center = (here / STEP as f32).round() * STEP as f32;
        view.task = Some(AsyncComputeTaskPool::get().spawn(async move { (center, paint(&g, center.x as i32, center.y as i32)) }));
    }
}

/// A mark on the map, at `uv` (0..1).
fn mark(uv: Vec2, color: Color, size: f32) -> impl Bundle {
    (
        Node {
            position_type: PositionType::Absolute,
            left: Val::Percent(uv.x * 100.0),
            top: Val::Percent(uv.y * 100.0),
            margin: UiRect { left: Val::Px(-size / 2.0), top: Val::Px(-size / 2.0), ..default() },
            width: Val::Px(size),
            height: Val::Px(size),
            border: UiRect::all(Val::Px(2.0)),
            ..default()
        },
        BackgroundColor(color),
        BorderColor::all(Color::BLACK),
    )
}

#[allow(clippy::too_many_arguments)]
fn place_marks(
    mut commands: Commands,
    view: Res<MapView>,
    waypoints: Res<Waypoints>,
    player: Res<Player>,
    marks: Single<Entity, With<MapMarks>>,
    mut note: Single<&mut Text, With<MapNote>>,
    story: Res<crate::cutscene::Story>,
    mut last: Local<Option<(Vec2, Vec2, usize)>>,
) {
    if !view.open {
        return;
    }
    let here = Vec2::new(player.pos.x, player.pos.z);
    if let Some((version, lo, side)) = view.dungeon {
        let key = ((here).floor(), Vec2::new(lo.x as f32, lo.y as f32), version as usize);
        if *last == Some(key) {
            return;
        }
        *last = Some(key);
        note.0 = "Down a dungeon: only what you've explored of this floor".into();
        commands.entity(*marks).despawn_related::<Children>();
        let uv = (here - lo.as_vec2()) / side as f32;
        commands.entity(*marks).with_children(|m| {
            m.spawn(mark(uv.clamp(Vec2::ZERO, Vec2::ONE), Color::srgb(0.95, 0.2, 0.15), 10.0));
        });
        return;
    }
    let Some(center) = view.center else {
        note.0 = "Drawing the map...".into();
        return;
    };
    let span = view.span();
    // Redraw when you move a pixel, the map changes or the waypoints do.
    let revealed = island::revealed(&story.flags);
    let key = ((here / STEP as f32).floor(), center, waypoints.list.len() + (view.crosses.len() + revealed.len() * 1000) * usize::from(view.island));
    if *last == Some(key) && !waypoints.is_changed() {
        return;
    }
    *last = Some(key);
    note.0 = if view.island {
        "Bram's map fills in as you explore. Red X: a dungeon he knows of".into()
    } else {
        format!("You are at {:.0}, {:.0}, {:.0}", player.pos.x, player.pos.y, player.pos.z)
    };
    commands.entity(*marks).despawn_related::<Children>();
    commands.entity(*marks).with_children(|m| {
        if view.island {
            for c in view.crosses.iter().filter(|c| island::shows(c, &revealed)) {
                let uv = on_map(center, span, c.at);
                if uv.cmplt(Vec2::ZERO).any() || uv.cmpgt(Vec2::ONE).any() {
                    continue;
                }
                m.spawn((
                    Node { position_type: PositionType::Absolute, left: Val::Percent(uv.x * 100.0), top: Val::Percent(uv.y * 100.0), margin: UiRect { left: Val::Px(-7.0), top: Val::Px(-13.0), ..default() }, ..default() },
                    text("X", sizes::BODY, Color::srgb(0.9, 0.12, 0.1)),
                ));
                {
                    m.spawn((
                        Node { position_type: PositionType::Absolute, left: Val::Percent(uv.x * 100.0), top: Val::Percent(uv.y * 100.0), margin: UiRect { left: Val::Px(9.0), top: Val::Px(-9.0), ..default() }, ..default() },
                        text(c.name.clone(), sizes::SMALL, colors::TEXT),
                    ));
                }
            }
        }
        for w in &waypoints.list {
            let uv = on_map(center, span, Vec2::new(w.pos[0], w.pos[2]));
            if uv.cmplt(Vec2::ZERO).any() || uv.cmpgt(Vec2::ONE).any() {
                continue;
            }
            m.spawn(mark(uv, w.icon.color(), 12.0));
            m.spawn((
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Percent(uv.x * 100.0),
                    top: Val::Percent(uv.y * 100.0),
                    margin: UiRect { left: Val::Px(9.0), top: Val::Px(-9.0), ..default() },
                    ..default()
                },
                text(w.name.clone(), sizes::SMALL, colors::TEXT),
            ));
        }
        m.spawn(mark(on_map(center, span, here).clamp(Vec2::ZERO, Vec2::ONE), Color::srgb(0.95, 0.2, 0.15), 14.0));
    });
}

#[allow(clippy::too_many_arguments)]
fn click_map(
    view: Res<MapView>,
    mouse: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    window: Single<&Window, With<PrimaryWindow>>,
    picture: Single<(&ComputedNode, &UiGlobalTransform), With<MapPicture>>,
    player: Res<Player>,
    generator: Option<Res<Generator>>,
    mut waypoints: ResMut<Waypoints>,
    story: Res<crate::cutscene::Story>,
) {
    if !view.open || view.dungeon.is_some() {
        return;
    }
    if keys.just_pressed(KeyCode::Space) {
        waypoints.add(player.pos);
    }
    let Some(center) = view.center else { return };
    let (node, tf) = *picture;
    let k = node.inverse_scale_factor();
    let rect = Rect::from_center_size(tf.translation * k, node.size() * k);
    let Some(cursor) = window.cursor_position().filter(|c| rect.contains(*c)) else { return };
    let span = view.span();
    let at = from_map(center, span, (cursor - rect.min) / rect.size());
    if mouse.just_pressed(MouseButton::Left) {
        let y = generator.as_ref().map_or(player.pos.y, |g| g.0.column(at.x as i32, at.y as i32).height as f32 + 1.0);
        // On Bram's map, a click on an X marks that dungeon (once).
        let reach = span / island::PIXELS as f32 * CROSS_PICK;
        if let Some(c) = view.crosses.iter().filter(|_| view.island).filter(|c| island::shows(c, &island::revealed(&story.flags))).filter(|c| c.at.distance(at) <= reach).min_by(|a, b| a.at.distance(at).total_cmp(&b.at.distance(at))) {
            if !waypoints.list.iter().any(|w| w.icon == Icon::Dungeon && Vec2::new(w.pos[0], w.pos[2]).distance(c.at) < 2.0) {
                let y = generator.as_ref().map_or(y, |g| g.0.column(c.at.x as i32, c.at.y as i32).height as f32 + 1.0);
                waypoints.list.push(Waypoint { name: c.name.clone(), pos: [c.at.x, y, c.at.y], icon: Icon::Dungeon });
            }
            return;
        }
        waypoints.add(Vec3::new(at.x, y, at.y));
    } else if mouse.just_pressed(MouseButton::Right)
        && let Some(i) = waypoints.nearest(at, span / PIXELS as f32 * 8.0)
    {
        waypoints.list.remove(i);
    }
}

/// Set by Bram's map cutscene (`G_maptable`): mark the Rotting Gate and open his map.
pub const SHOW_GATE: &str = "bram_map";
/// Set once that's done.
const GATE_SHOWN: &str = "bram_map_marked";

/// After Bram shows you his map table: a dungeon marker on the Rotting Gate, and his map open.
/// Likewise after Messler's (`M_maptable`, flag `map_reveal:2`): a marker on the next story dungeon.
fn show_gate(
    mut story: ResMut<crate::cutscene::Story>,
    playing: Res<crate::cutscene::Playing>,
    places: Res<crate::cutscene::Places>,
    generator: Option<Res<Generator>>,
    mut waypoints: ResMut<Waypoints>,
    mut open: MessageWriter<OpenIslandMap>,
) {
    if playing.active() {
        return;
    }
    let mut mark = |name: String, at: Vec3, waypoints: &mut Waypoints| {
        if !waypoints.list.iter().any(|w| w.icon == Icon::Dungeon && Vec2::new(w.pos[0] - at.x, w.pos[2] - at.z).length() < 8.0) {
            waypoints.list.push(Waypoint { name, pos: at.to_array(), icon: Icon::Dungeon });
        }
        open.write(OpenIslandMap);
    };
    if story.flags.contains(SHOW_GATE) && !story.flags.contains(GATE_SHOWN) {
        let Some(gate) = places.0.get("gate").copied() else { return };
        story.flags.insert(GATE_SHOWN.to_string());
        mark("The Rotting Gate".into(), gate, &mut waypoints);
    }
    let Some(g) = generator else { return };
    for n in island::revealed(&story.flags) {
        let done = format!("map_marked:{n}");
        if n == 1 || story.flags.contains(&done) {
            continue;
        }
        story.flags.insert(done);
        if let Some(d) = g.0.chain_dungeon(n) {
            mark(d.name.clone(), Vec3::from_array(d.outside), &mut waypoints);
        }
    }
}

/// An icon on the compass bar or the map.
fn icon_node(icon: Icon, size: f32) -> impl Bundle {
    let round = if icon == Icon::Guide { BorderRadius::MAX } else { BorderRadius::ZERO };
    let turn = if icon == Icon::Pin { UiTransform::from_rotation(Rot2::degrees(45.0)) } else { UiTransform::default() };
    (
        Node { width: Val::Px(size), height: Val::Px(size), border: UiRect::all(Val::Px(2.0)), border_radius: round, ..default() },
        BackgroundColor(icon.color()),
        BorderColor::all(Color::BLACK),
        turn,
    )
}

/// The compass bar along the top of the screen: the points of the compass, and every
/// marker in front of you (waypoints, dungeons, the guide's marks) with its distance.
#[allow(clippy::too_many_arguments)]
fn compass(
    mut commands: Commands,
    time: Res<Time<Real>>,
    mut wait: Local<f32>,
    waypoints: Res<Waypoints>,
    view: Res<MapView>,
    menus: Res<Menus>,
    player: Res<Player>,
    cam: Single<&FlyCamera>,
    root: Single<(Entity, &mut Visibility), With<Strip>>,
) {
    let (root, mut vis) = root.into_inner();
    let want = if menus.open || view.open || !player.ready { Visibility::Hidden } else { Visibility::Inherited };
    if *vis != want {
        *vis = want;
    }
    *wait -= time.delta_secs();
    if want == Visibility::Hidden || *wait > 0.0 {
        return;
    }
    // Twenty times a second is smooth enough and keeps text layout cheap.
    *wait = 0.05;
    commands.entity(root).despawn_related::<Children>();
    let at = |x: f32, w: f32| Node { position_type: PositionType::Absolute, left: Val::Percent(x * 100.0), width: Val::Px(w), margin: UiRect::left(Val::Px(-w / 2.0)), flex_direction: FlexDirection::Column, align_items: AlignItems::Center, ..default() };
    commands.entity(root).with_children(|s| {
        // Ticks every 15 degrees, the compass points over them.
        for i in 0..24 {
            let a = i as f32 * 15.0f32.to_radians();
            let Some(x) = on_compass(heading(cam.yaw, Vec2::new(a.sin(), -a.cos()))) else { continue };
            let mut n = at(x, 2.0);
            n.top = Val::Px(if i % 3 == 0 { 18.0 } else { 20.0 });
            n.height = Val::Px(if i % 3 == 0 { 8.0 } else { 6.0 });
            s.spawn((n, BackgroundColor(Color::srgba(0.85, 0.8, 0.65, 0.6))));
        }
        for (name, d) in POINTS {
            let Some(x) = on_compass(heading(cam.yaw, d)) else { continue };
            let (size, color) = if name.len() == 1 { (sizes::BODY, if name == "N" { colors::BAD } else { colors::TEXT }) } else { (sizes::TINY, colors::MUTED) };
            let mut n = at(x, 40.0);
            n.top = Val::Px(-2.0);
            s.spawn((n, children![text(name, size, color)]));
        }
        // Markers: yours, then the guide's.
        for w in waypoints.list.iter().chain(&waypoints.guide) {
            let to = Vec3::from_array(w.pos);
            let Some(x) = on_compass(bearing(player.pos, cam.yaw, to)) else { continue };
            let d = Vec2::new(to.x - player.pos.x, to.z - player.pos.z).length();
            let mut n = at(x, 160.0);
            n.top = Val::Px(6.0);
            n.row_gap = Val::Px(8.0);
            s.spawn(n).with_children(|m| {
                m.spawn(icon_node(w.icon, 12.0));
                m.spawn(text(format!("{} {:.0}m", w.name, d), sizes::TINY, colors::TEXT));
            });
        }
        // Where you look.
        let mut n = at(0.5, 2.0);
        n.top = Val::Px(-6.0);
        n.height = Val::Px(8.0);
        s.spawn((n, BackgroundColor(colors::GOLD)));
    });
}

fn load(dir: Res<SaveDir>, mut waypoints: ResMut<Waypoints>, mut explored: ResMut<ExploredMap>) {
    if screenshot_run() {
        return;
    }
    if let Some(w) = read_ron(&dir, FILE) {
        *waypoints = w;
    }
    if let Some(e) = read_ron(&dir, EXPLORED_FILE) {
        explored.0 = e;
    }
}

/// Fills Bram's map in round you as you go (not down a dungeon).
fn explore(time: Res<Time>, mut wait: Local<f32>, player: Res<Player>, generator: Option<Res<Generator>>, mut explored: ResMut<ExploredMap>) {
    *wait -= time.delta_secs();
    if *wait > 0.0 || !player.ready || crate::delve::in_dungeon(player.pos) {
        return;
    }
    *wait = EXPLORE_EVERY;
    let Some(generator) = generator else { return };
    let (cx, cz) = generator.0.island_center();
    let center = Vec2::new(cx as f32, cz as f32);
    let here = Vec2::new(player.pos.x, player.pos.z);
    // Only take it mutably when something new is seen.
    let mut probe = explored.0.clone();
    if probe.mark_around(center, here) {
        explored.0 = probe;
    }
}

fn save_now_and_then(time: Res<Time<Real>>, mut since: Local<f32>, dir: Res<SaveDir>, waypoints: Res<Waypoints>, explored: Res<ExploredMap>) {
    *since += time.delta_secs();
    if *since < 30.0 || screenshot_run() {
        return;
    }
    *since = 0.0;
    write_ron(&dir, FILE, &*waypoints);
    write_ron(&dir, EXPLORED_FILE, &explored.0);
}

fn save_on_exit(mut exit: MessageReader<AppExit>, dir: Res<SaveDir>, waypoints: Res<Waypoints>, explored: Res<ExploredMap>) {
    if exit.read().next().is_some() && !screenshot_run() {
        write_ron(&dir, FILE, &*waypoints);
        write_ron(&dir, EXPLORED_FILE, &explored.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_points_go_there_and_back() {
        let c = Vec2::new(100.0, -40.0);
        assert_eq!(on_map(c, SPAN, c), Vec2::splat(0.5));
        let p = Vec2::new(-300.0, 500.0);
        assert!(from_map(c, SPAN, on_map(c, SPAN, p)).distance(p) < 0.01);
        assert!(from_map(c, island::SPAN, on_map(c, island::SPAN, p)).distance(p) < 0.01);
        // North (-z) is up.
        assert!(on_map(c, SPAN, c + Vec2::new(0.0, -100.0)).y < 0.5);
    }

    #[test]
    fn bearings_are_left_and_right_of_where_you_look() {
        // Yaw 0 looks along -z.
        assert!(bearing(Vec3::ZERO, 0.0, Vec3::new(0.0, 0.0, -10.0)).abs() < 0.01);
        assert!(bearing(Vec3::ZERO, 0.0, Vec3::new(10.0, 0.0, -10.0)) > 0.0);
        assert!(bearing(Vec3::ZERO, 0.0, Vec3::new(-10.0, 0.0, -10.0)) < 0.0);
    }

    #[test]
    fn the_compass_bar_shows_what_is_ahead() {
        // Looking north (yaw 0): N in the middle, E to the right, W to the left, S out of view.
        let at = |d: Vec2| on_compass(heading(0.0, d));
        assert_eq!(at(POINTS[0].1), Some(0.5));
        assert!(at(Vec2::new(1.0, -1.0)).unwrap() > 0.7);
        assert!(at(Vec2::new(-1.0, -1.0)).unwrap() < 0.3);
        assert_eq!(at(Vec2::new(0.0, 1.0)), None, "behind you");
        assert_eq!(at(Vec2::new(1.0, 0.0)), Some(1.0), "east at the right edge");
    }

    #[test]
    fn old_waypoints_load_as_pins() {
        let w: Waypoints = ron::from_str("(list: [(name: \"Camp\", pos: (1.0, 2.0, 3.0))], next: 1)").unwrap();
        assert_eq!(w.list[0].icon, Icon::Pin);
    }

    #[test]
    fn waypoints_are_numbered_and_found() {
        let mut w = Waypoints::default();
        w.add(Vec3::new(10.0, 0.0, 10.0));
        w.add(Vec3::new(500.0, 0.0, 0.0));
        assert_eq!(w.list[1].name, "Waypoint 2");
        assert_eq!(w.nearest(Vec2::new(12.0, 9.0), 16.0), Some(0));
        assert_eq!(w.nearest(Vec2::new(200.0, 0.0), 16.0), None);
        let text = ron::to_string(&w).unwrap();
        assert_eq!(ron::from_str::<Waypoints>(&text).unwrap(), w);
    }
}

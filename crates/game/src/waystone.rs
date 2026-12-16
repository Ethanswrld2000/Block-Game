//! Waystones: a teleport stone you make at the iron anvil and set down anywhere.
//! Every waystone you set down is remembered (`Waystones`, saved to `waystones.ron`),
//! with the island it stands on. Right click one (`UseWaystone` from `interact`) and a
//! list of the others opens; pick one and you step out on top of it.

use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};
use serde::{Deserialize, Serialize};
use voxel::BlockPos;
use worldgen::{Land, WorldGen};

use crate::blocks::Blocks;
use crate::camera::{FlyCamera, Menus};
use crate::interact::{Mined, Placed};
use crate::player::Player;
use crate::save::{read_ron, screenshot_run, write_ron, SaveDir};
use crate::sound::PlaySound;
use crate::station::particles::{Burst, BurstKind};
use crate::notice::Notice;
use crate::theme::{colors, sizes, Theme};
use crate::world::Generator;

const FILE: &str = "waystones.ron";
/// The block (and item) name.
pub const BLOCK: &str = "waystone";

/// Right click on a waystone.
#[derive(Message, Debug, Clone, Copy)]
pub struct UseWaystone(pub BlockPos);

/// One waystone set down in the world.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Stone {
    pub pos: [i32; 3],
    /// Which island it stands on, named when it was set down.
    pub island: String,
}

/// Every waystone set down, in the order they were.
#[derive(Resource, Debug, Default, Clone, Serialize, Deserialize)]
pub struct Waystones(pub Vec<Stone>);

impl Waystones {
    /// The other stones, nearest first.
    pub fn others(&self, from: [i32; 3]) -> Vec<&Stone> {
        let mut list: Vec<&Stone> = self.0.iter().filter(|s| s.pos != from).collect();
        list.sort_by_key(|s| dist2(s.pos, from));
        list
    }

    fn add(&mut self, stone: Stone) {
        if !self.0.iter().any(|s| s.pos == stone.pos) {
            self.0.push(stone);
        }
    }

    fn remove(&mut self, pos: [i32; 3]) -> bool {
        let before = self.0.len();
        self.0.retain(|s| s.pos != pos);
        self.0.len() != before
    }
}

fn dist2(a: [i32; 3], b: [i32; 3]) -> i64 {
    (0..3).map(|i| (a[i] as i64 - b[i] as i64).pow(2)).sum()
}

/// "840 blocks NE" from `from` to `to` (north is -z).
pub fn bearing(from: [i32; 3], to: [i32; 3]) -> String {
    let (dx, dz) = ((to[0] - from[0]) as f32, (to[2] - from[2]) as f32);
    let d = (dx * dx + dz * dz).sqrt();
    if d < 1.0 {
        return "right here".into();
    }
    const POINTS: [&str; 8] = ["E", "SE", "S", "SW", "W", "NW", "N", "NE"];
    let i = ((dz.atan2(dx).to_degrees() + 360.0 + 22.5) / 45.0) as usize % 8;
    format!("{:.0} blocks {}", d, POINTS[i])
}

/// Where you stand after stepping through to a stone: on top of it.
pub fn arrival(pos: [i32; 3]) -> Vec3 {
    Vec3::new(pos[0] as f32 + 0.5, pos[1] as f32 + 1.0, pos[2] as f32 + 0.5)
}

/// The island a block stands on.
pub fn island_name(g: &WorldGen, p: [i32; 3]) -> &'static str {
    let [x, y, z] = p;
    if let Some((bottom, _)) = g.island_span(x, z)
        && y >= bottom - 2
    {
        let aunt = g.aunt_island().is_some_and(|a| {
            let (dx, dz) = ((x - a.center[0]) as f32, (z - a.center[2]) as f32);
            (dx * dx + dz * dz).sqrt() <= a.radius + 6.0
        });
        return if aunt { "Aunt's island" } else { "Sky island" };
    }
    match g.column(x, z).land {
        Land::Main => "Main island",
        Land::Outer => "Outer island",
        Land::Void => "Open sky",
    }
}

pub struct WaystonePlugin;

impl Plugin for WaystonePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Waystones>()
            .init_resource::<Open>()
            .add_message::<UseWaystone>()
            .add_systems(crate::menu::GamePostStartup, (load, spawn_ui))
            .add_systems(crate::menu::GameUpdate, (note, open, click).chain().after(crate::interact::InteractSet));
    }
}

/// The stone whose list is open.
#[derive(Resource, Default)]
struct Open(Option<[i32; 3]>);

#[derive(Component)]
struct Root;
#[derive(Component)]
struct List;
#[derive(Component)]
struct Here;
#[derive(Component, Clone, Copy)]
enum Choice {
    Go([i32; 3]),
    Close,
}

fn load(dir: Res<SaveDir>, mut stones: ResMut<Waystones>) {
    if !screenshot_run() {
        *stones = read_ron(&dir, FILE).unwrap_or_default();
    }
}

fn store(dir: &SaveDir, stones: &Waystones) {
    if !screenshot_run() {
        write_ron(dir, FILE, stones);
    }
}

/// Stones set down join the list; stones broken leave it.
fn note(
    mut placed: MessageReader<Placed>,
    mut mined: MessageReader<Mined>,
    blocks: Res<Blocks>,
    generator: Option<Res<Generator>>,
    dir: Res<SaveDir>,
    mut stones: ResMut<Waystones>,
) {
    let id = blocks.registry.id(BLOCK);
    let mut changed = false;
    for p in placed.read() {
        if Some(p.block) == id {
            let pos = [p.pos.x, p.pos.y, p.pos.z];
            let island = generator.as_ref().map_or("Unknown", |g| island_name(&g.0, pos)).to_string();
            stones.add(Stone { pos, island });
            changed = true;
        }
    }
    for m in mined.read() {
        changed |= stones.remove([m.pos.x, m.pos.y, m.pos.z]);
    }
    if changed {
        store(&dir, &stones);
    }
}

fn spawn_ui(mut commands: Commands, theme: Res<Theme>) {
    commands
        .spawn((
            Root,
            Node {
                position_type: PositionType::Absolute,
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            BackgroundColor(Color::srgba(0.0, 0.0, 0.02, 0.6)),
            GlobalZIndex(25),
            Visibility::Hidden,
        ))
        .with_children(|root| {
            root.spawn((
                Node {
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    row_gap: Val::Px(8.0),
                    padding: UiRect::axes(Val::Px(32.0), Val::Px(24.0)),
                    max_height: Val::Percent(85.0),
                    ..default()
                },
                theme.skin("panel"),
            ))
            .with_children(|p| {
                p.spawn((theme.bold(sizes::TITLE), Text::new("Waystone"), TextColor(colors::HEADING)));
                p.spawn((Here, crate::theme::text("", sizes::BODY, colors::MUTED)));
                p.spawn((Node { width: Val::Px(420.0), height: Val::Px(8.0), margin: UiRect::vertical(Val::Px(4.0)), ..default() }, theme.skin("divider")));
                p.spawn((List, Node { flex_direction: FlexDirection::Column, row_gap: Val::Px(8.0), overflow: Overflow::clip_y(), ..default() }));
                p.spawn(button(&theme, Choice::Close, "Close", ""));
            });
        });
}

fn button(theme: &Theme, kind: Choice, label: &str, note: &str) -> impl Bundle {
    (
        kind,
        Node {
            width: Val::Px(420.0),
            min_height: Val::Px(44.0),
            flex_direction: FlexDirection::Column,
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            padding: UiRect::vertical(Val::Px(4.0)),
            ..default()
        },
        theme.skin("button"),
        children![crate::theme::text(label.to_string(), sizes::LABEL, colors::TEXT), crate::theme::text(note.to_string(), sizes::SMALL, colors::MUTED)],
    )
}

/// Right click on a stone: fill the list and show it.
#[allow(clippy::too_many_arguments)]
fn open(
    mut commands: Commands,
    mut used: MessageReader<UseWaystone>,
    mut stones: ResMut<Waystones>,
    generator: Option<Res<Generator>>,
    theme: Res<Theme>,
    mut is_open: ResMut<Open>,
    mut menus: ResMut<Menus>,
    list: Single<Entity, With<List>>,
    mut here: Single<&mut Text, With<Here>>,
    mut root: Single<&mut Visibility, With<Root>>,
) {
    let Some(UseWaystone(p)) = used.read().last().copied() else { return };
    if menus.open {
        return;
    }
    let at = [p.x, p.y, p.z];
    // A stone set down before it was remembered (or by a cutscene) joins now.
    if !stones.0.iter().any(|s| s.pos == at) {
        let island = generator.as_ref().map_or("Unknown", |g| island_name(&g.0, at)).to_string();
        stones.add(Stone { pos: at, island });
    }
    let island = stones.0.iter().find(|s| s.pos == at).map_or(String::new(), |s| s.island.clone());
    here.0 = format!("This stone: {island}");
    commands.entity(*list).despawn_related::<Children>();
    let others: Vec<Stone> = stones.others(at).into_iter().cloned().collect();
    commands.entity(*list).with_children(|l| {
        if others.is_empty() {
            l.spawn(crate::theme::text("No other waystone is set down yet.\nTake one to another island and set it down there.", sizes::BODY, colors::TEXT));
        }
        for s in &others {
            l.spawn(button(&theme, Choice::Go(s.pos), &s.island, &bearing(at, s.pos)));
        }
    });
    is_open.0 = Some(at);
    menus.open = true;
    **root = Visibility::Inherited;
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn click(
    mouse: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    window: Single<&Window, With<PrimaryWindow>>,
    theme: Res<Theme>,
    mut buttons: Query<(&Choice, &ComputedNode, &UiGlobalTransform, &InheritedVisibility, &mut ImageNode)>,
    mut is_open: ResMut<Open>,
    mut menus: ResMut<Menus>,
    mut root: Single<&mut Visibility, With<Root>>,
    mut cursor: Single<&mut CursorOptions, With<PrimaryWindow>>,
    stones: Res<Waystones>,
    mut player: ResMut<Player>,
    mut cam: Query<&mut Transform, With<FlyCamera>>,
    (mut toast, mut sound, mut bursts): (MessageWriter<Notice>, MessageWriter<PlaySound>, MessageWriter<Burst>),
) {
    if is_open.0.is_none() {
        return;
    }
    let p = window.physical_cursor_position();
    let mut clicked = None;
    for (c, node, tf, vis, mut img) in &mut buttons {
        let over = vis.get() && p.is_some_and(|p| node.contains_point(*tf, p));
        let want = if over && mouse.pressed(MouseButton::Left) {
            "button_down"
        } else if over {
            "button_hover"
        } else {
            "button"
        };
        let skin = theme.image(want);
        if img.rect != skin.rect {
            *img = skin;
        }
        if over && mouse.just_pressed(MouseButton::Left) {
            clicked = Some(*c);
        }
    }
    if keys.just_pressed(KeyCode::Escape) {
        clicked = Some(Choice::Close);
    }
    let Some(choice) = clicked else { return };
    is_open.0 = None;
    menus.open = false;
    **root = Visibility::Hidden;
    cursor.grab_mode = CursorGrabMode::Locked;
    cursor.visible = false;
    let Choice::Go(to) = choice else { return };
    let Some(stone) = stones.0.iter().find(|s| s.pos == to) else { return };
    // Step through: a flash of light where you stood and where you come out.
    let leave = player.pos + Vec3::Y;
    bursts.write(Burst::new(leave, BurstKind::Sparkle, 30));
    let dest = arrival(to);
    player.pos = dest;
    player.vel = Vec3::ZERO;
    // Wait for the ground there to load before moving again.
    player.ready = false;
    for mut tf in &mut cam {
        tf.translation = dest + Vec3::Y * crate::player::EYE;
    }
    bursts.write(Burst::new(dest + Vec3::Y, BurstKind::Sparkle, 30));
    bursts.write(Burst::new(dest + Vec3::Y, BurstKind::Pop, 1));
    sound.write(PlaySound::new("craft_shimmer").speed(0.6));
    toast.write(Notice::info(format!("You step through to the waystone on the {}", stone.island)));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stone(pos: [i32; 3]) -> Stone {
        Stone { pos, island: "Main island".into() }
    }

    #[test]
    fn others_skip_this_stone_and_come_nearest_first() {
        let w = Waystones(vec![stone([500, 0, 0]), stone([0, 0, 0]), stone([0, 300, 40])]);
        let list: Vec<[i32; 3]> = w.others([0, 0, 0]).iter().map(|s| s.pos).collect();
        assert_eq!(list, vec![[0, 300, 40], [500, 0, 0]]);
    }

    #[test]
    fn stones_are_added_once_and_removed() {
        let mut w = Waystones::default();
        w.add(stone([1, 2, 3]));
        w.add(stone([1, 2, 3]));
        assert_eq!(w.0.len(), 1);
        assert!(w.remove([1, 2, 3]));
        assert!(!w.remove([1, 2, 3]));
        let text = ron::to_string(&Waystones(vec![stone([4, 5, 6])])).unwrap();
        assert_eq!(ron::from_str::<Waystones>(&text).unwrap().0, vec![stone([4, 5, 6])]);
    }

    #[test]
    fn bearings_name_distance_and_direction() {
        assert_eq!(bearing([0, 0, 0], [0, 50, -100]), "100 blocks N");
        assert_eq!(bearing([0, 0, 0], [300, 0, 0]), "300 blocks E");
        assert_eq!(bearing([0, 0, 0], [-100, 0, 100]), "141 blocks SW");
        assert_eq!(bearing([7, 0, 7], [7, 9, 7]), "right here");
    }

    #[test]
    fn arrival_is_on_top_of_the_stone() {
        assert_eq!(arrival([10, 64, -3]), Vec3::new(10.5, 65.0, -2.5));
    }
}

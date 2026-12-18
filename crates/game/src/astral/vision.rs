//! Brindlespheimer's vision: the menu of places in the astral plane, drawn like
//! an urn's tree (`station::tree`): the same dark opens over the screen (here
//! from its middle, in the plane's violet), the places stand as a path growing
//! upward in story order, and pointing at one shows it on the right with "Go".
//!
//! Opened by his `act: Vision` reply (or `BLOCKGAME_VISION=1`). Going casts the
//! spirit form (`dungeon::spirit`) and the warp takes it to the place: a
//! dungeon's run, or the islands (`astral`). You wake back at his stones.

use bevy::prelude::*;
use bevy::ui::widget::NodeImageMode;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};

use super::rules::{self, Kind};
use super::Data;
use crate::camera::Menus;
use crate::delve::Below;
use crate::dungeon::spirit::Spirit;
use crate::npc::talk::Talk;
use crate::player::Player;
use crate::sound::PlaySound;
use crate::station::tree::UrnVoid;
use crate::theme::{colors, sizes, text, Theme};
use crate::world::Generator;

pub struct VisionPlugin;

impl Plugin for VisionPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Vision>()
            .add_systems(crate::menu::GameStartup, spawn_ui)
            .add_systems(crate::menu::GameUpdate, (open, keys, build, animate, click).chain().after(crate::npc::talk::TalkSet).before(crate::dungeon::spirit::SpiritSet));
    }
}

/// The plane's light in the dark.
const VIOLET: Color = Color::srgb(0.66, 0.5, 1.0);
const OPEN_SECONDS: f32 = 1.0;
const SHOW_AT: f32 = 0.5;
/// The path's area and its places' boxes (px).
const PATH_W: f32 = 260.0;
const NODE_W: f32 = 200.0;
const NODE_H: f32 = 92.0;
const ROW: f32 = 112.0;
const FRAME: f32 = 60.0;
/// Hidden places shown above the open ones (more of the plane, not yet seen).
const HIDDEN: usize = 2;

#[derive(Resource, Default)]
pub struct Vision {
    pub open: bool,
    /// Asked for in a talk: opens once it has closed.
    queued: bool,
    shown: f32,
    /// Index into astral.ron's places.
    selected: usize,
    dirty: bool,
}

#[derive(Component)]
struct VisionRoot;
#[derive(Component)]
struct VisionPanel;
#[derive(Component)]
struct PlaceNode(usize);
#[derive(Component)]
struct GoButton;
#[derive(Component)]
struct Breathe;

fn spawn_ui(mut commands: Commands, mut mats: ResMut<Assets<UrnVoid>>) {
    commands
        .spawn((
            VisionRoot,
            // Shows and hides itself: the cast must not put it away and bring it back.
            crate::npc::talk::KeepShown,
            Node {
                position_type: PositionType::Absolute,
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            MaterialNode(mats.add(UrnVoid::closed())),
            GlobalZIndex(26),
            Visibility::Hidden,
        ))
        .with_children(|c| {
            c.spawn((VisionPanel, Node { flex_direction: FlexDirection::Column, ..default() }, UiTransform::default(), Visibility::Hidden));
        });
}

/// What the vision shows of a place.
struct Shown<'a> {
    place: &'a rules::Place,
    open: bool,
    cleared: bool,
    /// The place before it has fallen, but its crystal hasn't been given yet.
    wants_crystal: bool,
}

fn places<'a>(data: &'a Data, below: &Below, story: Option<&crate::cutscene::Story>) -> Vec<Shown<'a>> {
    let cleared = below.chain_cleared();
    let none = std::collections::BTreeSet::new();
    let flags = story.map_or(&none, |s| &s.flags);
    data.0
        .areas
        .iter()
        .map(|p| {
            let reached = rules::open(p.chain, cleared);
            let given = rules::crystal_given(p, flags);
            Shown {
                place: p,
                open: reached && given,
                cleared: below.chain_ids.iter().any(|(n, id)| *n == p.chain && below.delve.done(*id)),
                wants_crystal: reached && !given,
            }
        })
        .collect()
}

/// His reply opens it once the talk has closed (`BLOCKGAME_VISION=1` at once).
#[allow(clippy::too_many_arguments)]
fn open(
    mut vision: ResMut<Vision>,
    mut talk: ResMut<Talk>,
    mut menus: ResMut<Menus>,
    (data, below, story): (Res<Data>, Res<Below>, Option<Res<crate::cutscene::Story>>),
    mut sounds: MessageWriter<PlaySound>,
    mut forced: Local<bool>,
) {
    if !*forced {
        *forced = true;
        if std::env::var_os("BLOCKGAME_VISION").is_some() {
            vision.queued = true;
        }
    }
    if talk.take_vision() {
        vision.queued = true;
    }
    if !vision.queued || talk.active() || vision.open {
        return;
    }
    vision.queued = false;
    vision.open = true;
    vision.shown = 0.0;
    vision.dirty = true;
    // The newest place you can go first.
    let list = places(&data, &below, story.as_deref());
    vision.selected = list.iter().rposition(|p| p.open && !p.cleared).or_else(|| list.iter().rposition(|p| p.open)).unwrap_or(0);
    menus.open = true;
    sounds.write(PlaySound::new("spell_on").gain(0.6).speed(0.55));
}

fn close(vision: &mut Vision, menus: &mut Menus, cursor: &mut CursorOptions) {
    vision.open = false;
    vision.dirty = true;
    menus.open = false;
    cursor.grab_mode = CursorGrabMode::Locked;
    cursor.visible = false;
}

/// Esc or Tab closes it.
fn keys(mut keys: ResMut<ButtonInput<KeyCode>>, mut vision: ResMut<Vision>, mut menus: ResMut<Menus>, mut cursor: Single<&mut CursorOptions, With<PrimaryWindow>>) {
    if !vision.open {
        return;
    }
    if keys.just_pressed(KeyCode::Escape) || keys.just_pressed(KeyCode::Tab) {
        keys.clear_just_pressed(KeyCode::Escape);
        keys.clear_just_pressed(KeyCode::Tab);
        close(&mut vision, &mut menus, &mut cursor);
        return;
    }
    menus.open = true;
    if !cursor.visible {
        cursor.grab_mode = CursorGrabMode::None;
        cursor.visible = true;
    }
}

#[allow(clippy::too_many_arguments)]
fn build(
    mut commands: Commands,
    theme: Res<Theme>,
    mut vision: ResMut<Vision>,
    (data, below, story, items): (Res<Data>, Res<Below>, Option<Res<crate::cutscene::Story>>, Res<crate::items::Items>),
    mut root: Query<&mut Visibility, (With<VisionRoot>, Without<VisionPanel>)>,
    panel: Query<(Entity, Option<&Children>), With<VisionPanel>>,
) {
    if !vision.dirty {
        return;
    }
    vision.dirty = false;
    let Ok(mut vis) = root.single_mut() else { return };
    let Ok((panel, kids)) = panel.single() else { return };
    for k in kids.into_iter().flatten() {
        commands.entity(*k).despawn();
    }
    if !vision.open {
        *vis = Visibility::Hidden;
        return;
    }
    *vis = Visibility::Inherited;
    let theme = &*theme;
    let list = places(&data, &below, story.as_deref());
    let rows = list.len() + HIDDEN;
    let path_h = rows as f32 * ROW;
    let centre = |k: usize| Vec2::new(PATH_W * 0.5, path_h - ROW * (k as f32 + 0.5));
    let sel = vision.selected.min(list.len().saturating_sub(1));
    commands.entity(panel).insert(Node { flex_direction: FlexDirection::Column, width: Val::Px(1000.0), max_width: Val::Percent(96.0), max_height: Val::Percent(96.0), row_gap: Val::Px(6.0), ..default() });
    commands.entity(panel).with_children(|c| {
        c.spawn(Node { column_gap: Val::Px(12.0), align_items: AlignItems::FlexEnd, ..default() }).with_children(|r| {
            r.spawn((theme.bold(sizes::TITLE), Text::new("The Astral Plane"), TextColor(colors::HEADING)));
            r.spawn((text("Brindlespheimer's vision", sizes::LABEL, colors::MUTED), Node { margin: UiRect::bottom(Val::Px(4.0)), ..default() }));
        });
        c.spawn(text("Where the court hides its enemies. Pick a place and your spirit goes there. You wake by the stones.", sizes::SMALL, colors::MUTED));
        c.spawn(Node { column_gap: Val::Px(24.0), align_items: AlignItems::Center, ..default() }).with_children(|row| {
            row.spawn(Node { width: Val::Px(PATH_W), height: Val::Px(path_h), flex_shrink: 0.0, ..default() }).with_children(|t| {
                for k in 1..rows {
                    let lit = list.get(k).is_some_and(|p| p.open);
                    line(t, centre(k - 1) - Vec2::Y * (NODE_H * 0.5 - 2.0), centre(k) + Vec2::Y * (NODE_H * 0.5 - 2.0), if lit { VIOLET.with_alpha(0.9) } else { Color::srgba(0.45, 0.42, 0.55, 0.35) });
                }
                for k in 0..rows {
                    node(t, theme, list.get(k), k, centre(k), k == sel);
                }
            });
            row.spawn((
                Node { flex_direction: FlexDirection::Column, flex_grow: 1.0, min_height: Val::Px(path_h.min(380.0)), padding: UiRect::axes(Val::Px(18.0), Val::Px(14.0)), row_gap: Val::Px(8.0), ..default() },
                theme.skin("panel"),
            ))
            .with_children(|d| {
                let Some(p) = list.get(sel) else { return };
                d.spawn((theme.bold(sizes::HEADING), Text::new(p.place.title.clone()), TextColor(colors::HEADING)));
                let kind = match p.place.kind {
                    Kind::Dungeon => "A dungeon: rooms that lock behind you, floors down, a boss at the bottom",
                    Kind::Islands => "Islands adrift in the plane: bridges between, and more of the court's foes the longer you stay",
                };
                d.spawn(text(kind, sizes::SMALL, VIOLET));
                d.spawn((Node { flex_direction: FlexDirection::Column, padding: UiRect::all(Val::Px(10.0)), ..default() }, theme.skin("card")))
                    .with_children(|c| {
                        c.spawn(text(p.place.text.clone(), sizes::BODY, colors::TEXT));
                    });
                if p.place.kind == Kind::Islands && p.place.prisoner.is_some() {
                    d.spawn(text("Someone is held there, behind a boss. Boss islands are rare: you'll have to look.", sizes::SMALL, colors::MUTED));
                }
                let crystal = p.place.crystal.as_deref().map_or(String::new(), |c| items.id(c).map_or(c.to_string(), |i| items.get(i).title.clone()));
                let (status, color) = if p.wants_crystal {
                    (format!("Sealed. Bring Brindlespheimer a {crystal} to open it"), colors::GOLD)
                } else if !p.open {
                    ("Sealed until the place before it falls".to_string(), colors::FAINT)
                } else if p.cleared {
                    ("Cleared. You can go back".to_string(), colors::GOOD)
                } else {
                    ("Open to you".to_string(), colors::TEXT)
                };
                d.spawn(text(status, sizes::LABEL, color));
                if p.open {
                    d.spawn(Node { flex_grow: 1.0, ..default() });
                    d.spawn((
                        GoButton,
                        Node { width: Val::Px(220.0), height: Val::Px(44.0), justify_content: JustifyContent::Center, align_items: AlignItems::Center, align_self: AlignSelf::FlexEnd, ..default() },
                        theme.skin("button"),
                        children![text("Go", sizes::LABEL, colors::TEXT)],
                    ));
                }
            });
        });
        c.spawn(text("Point at a place to see it  ·  Go: your spirit leaves your body  ·  Esc: close", sizes::SMALL, colors::FAINT));
    });
}

/// A line between two points in the path area, 4 px wide.
fn line(c: &mut ChildSpawnerCommands, from: Vec2, to: Vec2, color: Color) {
    let d = to - from;
    let len = d.length();
    let mid = (from + to) * 0.5;
    c.spawn((
        Node { position_type: PositionType::Absolute, left: Val::Px(mid.x - len * 0.5), top: Val::Px(mid.y - 2.0), width: Val::Px(len), height: Val::Px(4.0), ..default() },
        UiTransform { rotation: Rot2::radians(d.y.atan2(d.x)), ..default() },
        BackgroundColor(color),
    ));
}

/// One place on the path: a framed picture and its name (a hidden one: a lock and "?").
fn node(c: &mut ChildSpawnerCommands, theme: &Theme, p: Option<&Shown>, k: usize, at: Vec2, selected: bool) {
    let open = p.is_some_and(|p| p.open);
    let cleared = p.is_some_and(|p| p.cleared);
    let mut e = c.spawn(Node {
        position_type: PositionType::Absolute,
        left: Val::Px(at.x - NODE_W * 0.5),
        top: Val::Px(at.y - NODE_H * 0.5),
        width: Val::Px(NODE_W),
        height: Val::Px(NODE_H),
        flex_direction: FlexDirection::Column,
        align_items: AlignItems::Center,
        row_gap: Val::Px(2.0),
        ..default()
    });
    if p.is_some() {
        e.insert(PlaceNode(k));
    }
    e.with_children(|n| {
        n.spawn(Node { width: Val::Px(FRAME), height: Val::Px(FRAME), justify_content: JustifyContent::Center, align_items: AlignItems::Center, ..default() }).with_children(|f| {
            if open && !cleared {
                f.spawn((
                    Breathe,
                    theme.image("node_halo").with_color(VIOLET),
                    Node { position_type: PositionType::Absolute, left: Val::Px(-14.0), top: Val::Px(-14.0), width: Val::Px(FRAME + 28.0), height: Val::Px(FRAME + 28.0), ..default() },
                ));
            }
            let tint = if cleared {
                colors::GOLD
            } else if open {
                Color::WHITE
            } else {
                Color::srgba(0.55, 0.55, 0.6, 0.8)
            };
            f.spawn((theme.image(if selected { "slot_selected" } else { "slot" }).with_color(tint), Node { width: Val::Px(FRAME), height: Val::Px(FRAME), justify_content: JustifyContent::Center, align_items: AlignItems::Center, ..default() }))
                .with_children(|f| {
                let icon = match p.map(|p| p.place.kind) {
                    Some(Kind::Dungeon) => "icon_sword",
                    Some(Kind::Islands) => "icon_star",
                    None => "icon_lock",
                };
                let mut img = theme.image(icon);
                if !open {
                    img = img.with_color(Color::srgba(0.6, 0.6, 0.65, 0.6));
                }
                img.image_mode = NodeImageMode::Auto;
                f.spawn((img, Node { width: Val::Px(36.0), height: Val::Px(36.0), ..default() }));
            });
            let mark = if cleared {
                Some("icon_check")
            } else if !open {
                Some("icon_lock")
            } else {
                None
            };
            if let Some(m) = mark.filter(|_| p.is_some()) {
                f.spawn((theme.image(m), Node { position_type: PositionType::Absolute, right: Val::Px(-8.0), bottom: Val::Px(-6.0), width: Val::Px(20.0), height: Val::Px(20.0), ..default() }));
            }
        });
        let (name, color) = match p {
            Some(p) if p.cleared => (p.place.title.clone(), colors::GOLD),
            Some(p) if p.open => (p.place.title.clone(), colors::TEXT),
            Some(p) => (p.place.title.clone(), colors::FAINT),
            None => ("?".to_string(), colors::FAINT),
        };
        n.spawn((theme.bold(sizes::SMALL), Text::new(name), TextColor(color), TextLayout::justify(Justify::Center)));
    });
}

/// The dark opens from the middle of the screen; the path rises out of it.
fn animate(
    time: Res<Time<Real>>,
    mut vision: ResMut<Vision>,
    window: Single<&Window, With<PrimaryWindow>>,
    root: Query<&MaterialNode<UrnVoid>, With<VisionRoot>>,
    mut mats: ResMut<Assets<UrnVoid>>,
    mut panel: Query<(&mut Visibility, &mut UiTransform), With<VisionPanel>>,
    mut halos: Query<&mut ImageNode, With<Breathe>>,
) {
    if !vision.open {
        return;
    }
    vision.shown += time.delta_secs();
    let t = vision.shown;
    let open = (t / OPEN_SECONDS).min(1.0);
    if let Ok(node) = root.single()
        && let Some(mut m) = mats.get_mut(&node.0)
    {
        let s = window.scale_factor();
        m.set(crate::station::grab::void_clock(&time), open, 4.0 * s, LinearRgba::from(VIOLET), 0.6, Vec2::new(0.5, 0.5), 30.0 * s);
    }
    if let Ok((mut vis, mut tf)) = panel.single_mut() {
        let k = ((open - SHOW_AT) / (1.0 - SHOW_AT)).clamp(0.0, 1.0);
        let want = if open >= SHOW_AT { Visibility::Inherited } else { Visibility::Hidden };
        if *vis != want {
            *vis = want;
        }
        let ease = 1.0 - (1.0 - k).powi(3);
        tf.scale = Vec2::splat(0.94 + 0.06 * ease);
        tf.translation = Val2::px(0.0, 24.0 * (1.0 - ease));
    }
    let breath = 0.55 + 0.45 * (t * 2.4).sin();
    for mut img in &mut halos {
        img.color = img.color.with_alpha(breath);
    }
}

/// Point at a place to see it; "Go" sends your spirit.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn click(
    mouse: Res<ButtonInput<MouseButton>>,
    window: Single<&Window, With<PrimaryWindow>>,
    theme: Res<Theme>,
    mut vision: ResMut<Vision>,
    nodes: Query<(&PlaceNode, &ComputedNode, &UiGlobalTransform, &InheritedVisibility)>,
    mut go: Query<(&ComputedNode, &UiGlobalTransform, &InheritedVisibility, &mut ImageNode), With<GoButton>>,
    (data, generator, player): (Res<Data>, Res<Generator>, Res<Player>),
    mut below: ResMut<Below>,
    mut spirit: ResMut<Spirit>,
    mut menus: ResMut<Menus>,
    mut cursor: Single<&mut CursorOptions, With<PrimaryWindow>>,
    mut sounds: MessageWriter<PlaySound>,
) {
    if !vision.open || vision.shown < OPEN_SECONDS * SHOW_AT {
        return;
    }
    let p = window.physical_cursor_position();
    for (n, node, tf, vis) in &nodes {
        if vis.get() && p.is_some_and(|p| node.contains_point(*tf, p)) && vision.selected != n.0 {
            vision.selected = n.0;
            vision.dirty = true;
            sounds.write(PlaySound::new("ui_tab").gain(0.5));
        }
    }
    let mut pressed = false;
    for (node, tf, vis, mut img) in &mut go {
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
        pressed |= over && mouse.just_pressed(MouseButton::Left);
    }
    if !pressed {
        return;
    }
    let Some(place) = data.0.areas.get(vision.selected) else { return };
    let Some(d) = generator.0.chain_dungeon(place.chain) else { return };
    // Your body waits here, by the stones.
    below.home = Some(player.pos);
    spirit.cast_into(d, (place.kind == Kind::Islands).then_some(place.chain));
    close(&mut vision, &mut menus, &mut cursor);
    // The cast takes the screen from here.
    menus.open = true;
    sounds.write(PlaySound::new("ui_open").gain(0.7));
}

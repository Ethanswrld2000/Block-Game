//! The XP bar and focus meter on the HUD, and the ancestral trees: one map
//! (three trees growing out from the middle) you drag to pan and scroll to
//! zoom; click a skill to spend ancestral souls on it. The tree lives on the
//! inventory's Abilities tab (K opens it there): it is drawn over the area
//! that tab leaves for it (`inventory::ui::TreeArea`).

use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll};
use bevy::prelude::*;
use bevy::window::PrimaryWindow;

use super::skills::{Node as SkillNode, Perks, Tree, TOP_TIER};
use super::xp::Progression;
use super::{Progress, Spells};
use crate::inventory::ui::{InvScreen, Tab, TreeArea};
use crate::theme::{self, colors, sizes, Theme};

pub struct ProgressUiPlugin;

impl Plugin for ProgressUiPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<TreeView>()
            .add_systems(crate::menu::GameStartup, (spawn_hud, spawn_screen))
            .add_systems(crate::menu::GameUpdate, (update_hud, open_close, pan_zoom, click, layout).chain());
    }
}

fn text(s: impl Into<String>, size: f32, color: Color) -> impl Bundle {
    theme::text(s, size, color)
}

#[derive(Component)]
struct XpFill;
#[derive(Component)]
struct LevelText;
#[derive(Component)]
struct FocusPanel;
#[derive(Component)]
struct FocusFill;
#[derive(Component)]
struct SpellText;

const XP_W: f32 = 360.0;
const FOCUS_W: f32 = 170.0;
/// The bars' frame is this thick on each side.
const EDGE: f32 = 3.0;

fn spawn_hud(mut commands: Commands, theme: Res<Theme>) {
    let theme = &*theme;
    // XP: a thin bar just above the hotbar, the level to its left.
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                bottom: Val::Px(84.0),
                width: Val::Percent(100.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                column_gap: Val::Px(8.0),
                ..default()
            },
            Pickable::IGNORE,
        ))
        .with_children(|r| {
            r.spawn(theme.icon("icon_xp"));
            r.spawn((Node { width: Val::Px(XP_W), height: Val::Px(12.0), padding: UiRect::all(Val::Px(EDGE)), ..default() }, theme.skin("bar"))).with_children(|b| {
                b.spawn((XpFill, Node { width: Val::Px(0.0), height: Val::Percent(100.0), ..default() }, BackgroundColor(Color::srgb(0.95, 0.8, 0.3))));
            });
            r.spawn((LevelText, text("1", sizes::SMALL, colors::HEADING), Node { width: Val::Px(150.0), ..default() }));
        });
    // Focus: above the health bars, once you know a spell.
    commands
        .spawn((
            FocusPanel,
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(14.0),
                bottom: Val::Px(152.0),
                padding: UiRect::axes(Val::Px(12.0), Val::Px(8.0)),
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(4.0),
                ..default()
            },
            theme.skin("panel_light"),
            Visibility::Hidden,
        ))
        .with_children(|p| {
            p.spawn(Node { column_gap: Val::Px(8.0), align_items: AlignItems::Center, ..default() }).with_children(|row| {
                row.spawn(theme.icon("icon_focus"));
                row.spawn((text("Focus", sizes::SMALL, colors::TEXT), Node { width: Val::Px(70.0), ..default() }));
                row.spawn((Node { width: Val::Px(FOCUS_W), height: Val::Px(14.0), padding: UiRect::all(Val::Px(EDGE)), ..default() }, theme.skin("bar")))
                    .with_children(|b| {
                        b.spawn((FocusFill, Node { width: Val::Px(FOCUS_W), height: Val::Percent(100.0), ..default() }, BackgroundColor(Color::srgb(0.45, 0.65, 1.0))));
                    });
            });
            p.spawn((SpellText, text("", sizes::SMALL, Color::srgb(0.8, 0.88, 1.0))));
        });
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn update_hud(
    prog: Res<Progression>,
    progress: Res<Progress>,
    perks: Res<Perks>,
    spells: Res<Spells>,
    mut xp: Query<&mut Node, (With<XpFill>, Without<FocusFill>)>,
    mut focus: Query<&mut Node, (With<FocusFill>, Without<XpFill>)>,
    mut level: Query<&mut Text, (With<LevelText>, Without<SpellText>)>,
    mut spell_text: Query<&mut Text, (With<SpellText>, Without<LevelText>)>,
    mut panel: Query<&mut Visibility, With<FocusPanel>>,
) {
    for mut n in &mut xp {
        n.width = Val::Px((XP_W - 2.0 * EDGE) * progress.level.fraction(&prog));
    }
    for mut t in &mut level {
        let s = if progress.learned.souls > 0 {
            format!("Level {}, {} souls (K)", progress.level.level, progress.learned.souls)
        } else {
            format!("Level {}", progress.level.level)
        };
        if t.0 != s {
            t.0 = s;
        }
    }
    let known = !perks.spells.is_empty();
    for mut v in &mut panel {
        let want = if known { Visibility::Inherited } else { Visibility::Hidden };
        if *v != want {
            *v = want;
        }
    }
    for mut n in &mut focus {
        n.width = Val::Px((FOCUS_W - 2.0 * EDGE) * (progress.focus / perks.max_focus()).clamp(0.0, 1.0));
    }
    let mut on = Vec::new();
    for (active, name, key) in [(spells.levitate, "Levitating", "G"), (spells.light, "Light", "X"), (spells.warmth, "Warmth", "V")] {
        if active {
            on.push(format!("{name} ({key})"));
        }
    }
    if spells.feather {
        on.push("Drifting down".into());
    }
    let s = if on.is_empty() {
        perks.spells.iter().map(|s| format!("{}: {}", match s {
            super::Spell::Levitation => "G",
            super::Spell::Light => "X",
            super::Spell::Warmth => "V",
        }, s.title())).collect::<Vec<_>>().join("  ")
    } else {
        on.join("  ")
    };
    for mut t in &mut spell_text {
        if t.0 != s {
            t.0 = s.clone();
        }
    }
}

/// Pan and zoom of the tree map, and what the mouse is over.
#[derive(Resource)]
struct TreeView {
    open: bool,
    /// Where the tree is drawn, in window points.
    area: Rect,
    /// A drag that started on the tree.
    dragging: bool,
    /// Map point at the centre of the screen.
    pan: Vec2,
    zoom: f32,
    hover: Option<SkillNode>,
    dragged: f32,
    message: String,
}

impl Default for TreeView {
    fn default() -> Self {
        Self { open: false, area: Rect::default(), dragging: false, pan: Vec2::ZERO, zoom: 0.4, hover: None, dragged: 0.0, message: String::new() }
    }
}

#[derive(Component)]
struct Screen;
#[derive(Component)]
struct MapNode(SkillNode);
/// Cost and tier written on a stone.
#[derive(Component)]
struct NodeLabel(SkillNode);
/// An ancestor's name and how far into its tree you are.
#[derive(Component)]
struct AncestorLabel(usize);
/// The middle of the map, where the three trees meet.
#[derive(Component)]
struct Hub;
#[derive(Component)]
struct MapEdge {
    /// None = from the middle of the map.
    a: Option<SkillNode>,
    b: SkillNode,
}
#[derive(Component)]
struct Info;
#[derive(Component)]
struct Header;

fn colour((r, g, b): (f32, f32, f32)) -> Color {
    Color::srgb(r, g, b)
}

fn spawn_screen(mut commands: Commands, tree: Res<Tree>, theme: Res<Theme>) {
    let theme = &*theme;
    commands
        .spawn((
            Screen,
            Node { position_type: PositionType::Absolute, width: Val::Percent(100.0), height: Val::Percent(100.0), overflow: Overflow::clip(), ..default() },
            BackgroundColor(Color::srgb(0.03, 0.04, 0.06)),
            GlobalZIndex(25),
            Visibility::Hidden,
        ))
        .with_children(|s| {
            // Edges first so stones draw over them.
            for n in tree.nodes() {
                let after = &tree.skills[n].after;
                let from: Vec<Option<SkillNode>> = if after.is_empty() { vec![None] } else { after.iter().map(|&a| Some(a)).collect() };
                for a in from {
                    s.spawn((
                        MapEdge { a, b: n },
                        Node { position_type: PositionType::Absolute, height: Val::Px(3.0), ..default() },
                        BackgroundColor(Color::srgba(0.5, 0.5, 0.55, 0.5)),
                        UiTransform::default(),
                    ));
                }
            }
            s.spawn((Hub, Node { position_type: PositionType::Absolute, ..default() }, theme.image("node_major")));
            for n in tree.nodes() {
                let k = &tree.skills[n];
                s.spawn((
                    MapNode(n),
                    Node { position_type: PositionType::Absolute, justify_content: JustifyContent::Center, align_items: AlignItems::Center, ..default() },
                    theme.image(if k.key { "node_major" } else { "node_minor" }),
                ))
                .with_children(|c| {
                    c.spawn((NodeLabel(n), text(k.cost.to_string(), sizes::SMALL, colors::TEXT)));
                });
            }
            for (a, anc) in tree.ancestors.iter().enumerate() {
                s.spawn((
                    AncestorLabel(a),
                    Node { position_type: PositionType::Absolute, width: Val::Px(220.0), flex_direction: FlexDirection::Column, align_items: AlignItems::Center, ..default() },
                ))
                .with_children(|l| {
                    l.spawn((theme.bold(sizes::LABEL), Text::new(anc.title.clone()), TextColor(colour(anc.colour))));
                    l.spawn((AncestorLabel(a), text("", sizes::SMALL, colors::MUTED)));
                });
            }
            s.spawn((Node { position_type: PositionType::Absolute, top: Val::Px(12.0), left: Val::Px(14.0), padding: UiRect::axes(Val::Px(14.0), Val::Px(8.0)), ..default() }, theme.skin("header")))
                .with_children(|h| {
                    h.spawn((Header, theme.bold(sizes::LABEL), Text::new(""), TextColor(colors::TEXT)));
                });
            s.spawn((
                Node {
                    position_type: PositionType::Absolute,
                    bottom: Val::Px(14.0),
                    left: Val::Px(18.0),
                    max_width: Val::Px(560.0),
                    padding: UiRect::axes(Val::Px(14.0), Val::Px(10.0)),
                    ..default()
                },
                theme.skin("tooltip"),
            ))
            .with_children(|p| {
                p.spawn((Info, text("", sizes::BODY, colors::TEXT)));
            });
        });
}

/// Show the tree over the Abilities tab's area while that tab is open.
fn open_close(
    screen: Res<InvScreen>,
    mut view: ResMut<TreeView>,
    area: Query<(&ComputedNode, &UiGlobalTransform), With<TreeArea>>,
    mut node: Query<(&mut Node, &mut Visibility), With<Screen>>,
) {
    let rect = area.iter().next().map(|(c, tf)| {
        let k = c.inverse_scale_factor();
        Rect::from_center_size(tf.translation * k, c.size() * k)
    });
    // Inside the frame's border.
    let rect = rect.map(|r| r.inflate(-6.0)).filter(|r| r.width() > 10.0);
    let want = screen.open && screen.tab == Tab::Abilities && rect.is_some();
    if let Some(r) = rect {
        view.area = r;
    }
    for (mut n, mut v) in &mut node {
        let vis = if want { Visibility::Inherited } else { Visibility::Hidden };
        if *v != vis {
            *v = vis;
        }
        if want {
            let r = view.area;
            n.left = Val::Px(r.min.x);
            n.top = Val::Px(r.min.y);
            n.width = Val::Px(r.width());
            n.height = Val::Px(r.height());
        }
    }
    if view.open && !want {
        view.message.clear();
        view.dragging = false;
    }
    view.open = want;
}

/// A map point in window points.
fn to_screen(view: &TreeView, p: (f32, f32)) -> Vec2 {
    view.area.center() + (Vec2::new(p.0, p.1) - view.pan) * view.zoom
}

fn pan_zoom(
    mouse: Res<ButtonInput<MouseButton>>,
    motion: Res<AccumulatedMouseMotion>,
    scroll: Res<AccumulatedMouseScroll>,
    window: Single<&Window, With<PrimaryWindow>>,
    tree: Res<Tree>,
    mut view: ResMut<TreeView>,
) {
    if !view.open {
        return;
    }
    let cursor = window.cursor_position().filter(|c| view.area.contains(*c));
    if mouse.just_pressed(MouseButton::Left) {
        view.dragged = 0.0;
        view.dragging = cursor.is_some();
    }
    if !mouse.pressed(MouseButton::Left) {
        view.dragging = false;
    }
    if view.dragging && motion.delta != Vec2::ZERO {
        let z = view.zoom;
        view.pan -= motion.delta / z;
        view.dragged += motion.delta.length();
    }
    let mid = view.area.center();
    if scroll.delta.y != 0.0
        && let Some(cursor) = cursor
    {
        // Zoom about the cursor.
        let before = view.pan + (cursor - mid) / view.zoom;
        view.zoom = (view.zoom * (1.0 + scroll.delta.y.signum() * 0.12)).clamp(0.2, 2.0);
        view.pan = before - (cursor - mid) / view.zoom;
    }
    view.hover = cursor.and_then(|c| {
        tree.nodes()
            .map(|n| (n, to_screen(&view, tree.pos(n)).distance(c)))
            .filter(|(n, d)| *d < radius(&tree, *n, view.zoom) + 3.0)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(n, _)| n)
    });
}

/// A stone's size on screen: key skills are big, higher tiers a little bigger.
fn radius(tree: &Tree, n: SkillNode, zoom: f32) -> f32 {
    let k = &tree.skills[n];
    let r = if k.key { 26.0 } else { 14.0 + k.tier as f32 * 1.5 };
    r * zoom.max(0.5)
}

fn click(mouse: Res<ButtonInput<MouseButton>>, tree: Res<Tree>, mut view: ResMut<TreeView>, mut progress: ResMut<Progress>) {
    if !view.open || !mouse.just_released(MouseButton::Left) || view.dragged > 6.0 || view.hover.is_none() {
        return;
    }
    let Some(n) = view.hover else { return };
    view.message = match progress.learned.take(&tree, n) {
        Ok(()) => format!("Learned {}", tree.title(n)),
        Err(e) => format!("{}: {e}", tree.title(n)),
    };
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn layout(
    tree: Res<Tree>,
    view: Res<TreeView>,
    progress: Res<Progress>,
    mut nodes: Query<(&MapNode, &mut Node, &mut ImageNode), (Without<MapEdge>, Without<AncestorLabel>, Without<Hub>)>,
    mut hub: Query<&mut Node, (With<Hub>, Without<MapNode>, Without<MapEdge>, Without<AncestorLabel>)>,
    mut labels: Query<(&AncestorLabel, &mut Node), (Without<MapNode>, Without<MapEdge>, Without<Hub>, Without<Text>)>,
    mut edges: Query<(&MapEdge, &mut Node, &mut UiTransform, &mut BackgroundColor), (Without<MapNode>, Without<AncestorLabel>, Without<Hub>)>,
    mut texts: ParamSet<(Query<&mut Text, With<Info>>, Query<&mut Text, With<Header>>, Query<(&AncestorLabel, &mut Text)>, Query<(&NodeLabel, &mut TextColor)>)>,
) {
    if !view.open {
        return;
    }
    let learned = &progress.learned;
    // Positions inside the tree's own node.
    let at = |p: (f32, f32)| to_screen(&view, p) - view.area.min;
    for (m, mut node, mut img) in &mut nodes {
        let r = radius(&tree, m.0, view.zoom);
        let c = at(tree.pos(m.0));
        node.left = Val::Px(c.x - r);
        node.top = Val::Px(c.y - r);
        node.width = Val::Px(r * 2.0);
        node.height = Val::Px(r * 2.0);
        let taken = learned.has(&tree, m.0);
        let cost = tree.cost(&learned.taken, m.0);
        // The stone's colour says what you can do with it; learned ones glow in their ancestor's colour.
        let tint = if taken {
            colour(tree.ancestors[tree.skills[m.0].ancestor].colour)
        } else if cost.is_some_and(|c| c <= learned.souls) {
            Color::srgb(0.5, 0.95, 0.55)
        } else if cost.is_some() {
            Color::srgb(0.5, 0.62, 0.9)
        } else {
            Color::srgb(0.32, 0.33, 0.36)
        };
        let hover = view.hover == Some(m.0);
        img.color = if hover { tint.mix(&Color::WHITE, 0.5) } else { tint };
    }
    for mut node in &mut hub {
        let r = 18.0 * view.zoom.max(0.5);
        let c = at((0.0, 0.0));
        node.left = Val::Px(c.x - r);
        node.top = Val::Px(c.y - r);
        node.width = Val::Px(r * 2.0);
        node.height = Val::Px(r * 2.0);
    }
    for (l, mut node) in &mut labels {
        let c = at(tree.label_pos(l.0));
        node.left = Val::Px(c.x - 110.0);
        node.top = Val::Px(c.y - 20.0);
    }
    for (e, mut node, mut tf, mut bg) in &mut edges {
        let (a, b) = (at(e.a.map_or((0.0, 0.0), |a| tree.pos(a))), at(tree.pos(e.b)));
        let d = b - a;
        let len = d.length();
        let mid = (a + b) * 0.5;
        node.width = Val::Px(len);
        node.left = Val::Px(mid.x - len * 0.5);
        node.top = Val::Px(mid.y - 1.5);
        tf.rotation = Rot2::radians(d.y.atan2(d.x));
        let lit = e.a.is_none_or(|a| learned.has(&tree, a)) && learned.has(&tree, e.b);
        bg.0 = if lit { colour(tree.ancestors[tree.skills[e.b].ancestor].colour).with_alpha(0.9) } else { Color::srgba(0.5, 0.5, 0.58, 0.4) };
    }
    let info = match view.hover {
        Some(n) => {
            let k = &tree.skills[n];
            let gives = tree.gives(n).iter().map(|g| g.describe()).collect::<Vec<_>>().join(", ");
            let state = match learned.check(&tree, n) {
                Ok(c) => format!("click to learn for {c} ancestral soul{}", if c == 1 { "" } else { "s" }),
                Err(e) => e.to_string(),
            };
            format!("{} ({}, tier {}): {gives}\n{state}", k.title, tree.ancestors[k.ancestor].title, k.tier)
        }
        None if !view.message.is_empty() => view.message.clone(),
        None => "Drag to move, scroll to zoom, click a skill to learn it. The number on each stone is its cost in ancestral souls.".into(),
    };
    for mut t in &mut texts.p0() {
        if t.0 != info {
            t.0 = info.clone();
        }
    }
    let header = format!("Ancestral trees: {} soul{} to spend", learned.souls, if learned.souls == 1 { "" } else { "s" });
    for mut t in &mut texts.p1() {
        if t.0 != header {
            t.0 = header.clone();
        }
    }
    for (l, mut t) in &mut texts.p2() {
        let all = tree.skills.iter().filter(|s| s.ancestor == l.0).count();
        let top = tree.skills.iter().filter(|s| s.ancestor == l.0 && learned.taken.contains(&s.id)).map(|s| s.tier).max().unwrap_or(0);
        let s = format!("{}  {}/{all} learned, tier {top} of {TOP_TIER}", tree.ancestors[l.0].about, learned.in_tree(&tree, l.0));
        if t.0 != s {
            t.0 = s;
        }
    }
    for (l, mut c) in &mut texts.p3() {
        let want = if learned.has(&tree, l.0) { Color::srgb(0.1, 0.08, 0.05) } else { colors::TEXT };
        if c.0 != want {
            c.0 = want;
        }
    }
}

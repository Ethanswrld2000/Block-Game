//! The airship's on-screen panel. On deck: what you can do there (walk, take
//! the helm when you're by it, step off). At the helm: the ship's instruments
//! (speed ahead or astern, climb, height, heading) and the flying keys, each
//! lit while you press it. Keys come from `controls`, so rebinding shows here.
//! Replaces the old one-line notices.

use bevy::input::keyboard::KeyCode;
use bevy::prelude::*;

use super::{flight, Airships, MachineBook, HELM, HELM_REACH};
use crate::controls::{self, Action};
use crate::theme::{self, colors, sizes, Theme};

/// Adds the panel: spawned at game start, updated after the ship moves.
pub(super) fn add(app: &mut App) {
    app.add_systems(crate::menu::GameStartup, spawn)
        .add_systems(crate::menu::GameUpdate, update.after(super::steer).after(super::walk_deck));
}

const BAR_W: f32 = 150.0;
const BAR_H: f32 = 12.0;
const KEY_W: f32 = 62.0;

/// The panel's root (always shown; the talk hides it with the rest of the HUD).
#[derive(Component)]
struct HelmRoot;

/// The framed panel, shown only aboard.
#[derive(Component)]
struct Panel;

#[derive(Component)]
struct Title;

/// Instrument rows, shown only at the helm.
#[derive(Component)]
struct Gauges;

#[derive(Component, Clone, Copy, PartialEq)]
enum Gauge {
    Speed,
    Climb,
    Height,
    Heading,
}

#[derive(Component, Clone, Copy, PartialEq)]
enum Fill {
    Speed,
    Climb,
}

/// One row of the key list: which rows it shows in, and its key.
#[derive(Component, Clone, Copy)]
struct KeyRow {
    at_helm: bool,
    /// Shown on deck only when you stand by the helm.
    by_helm: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Key {
    Bound(Action),
    Pair(Action, Action),
    RightClick,
    Walk,
}

#[derive(Component)]
struct KeyCap(Key);

#[derive(Component)]
struct KeyText(Key);

fn spawn(mut commands: Commands, theme: Res<Theme>) {
    commands
        .spawn((
            Name::new("airship panel"),
            HelmRoot,
            Node { position_type: PositionType::Absolute, left: Val::Px(12.0), bottom: Val::Px(92.0), ..default() },
            Pickable::IGNORE,
        ))
        .with_children(|root| {
            root.spawn((
                Panel,
                Node {
                    display: Display::None,
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(5.0),
                    padding: UiRect::axes(Val::Px(12.0), Val::Px(10.0)),
                    ..default()
                },
                theme.skin("panel_light"),
            ))
            .with_children(|col| {
                col.spawn((Title, Text::new("Airship"), theme.bold(sizes::LABEL), TextColor(colors::HEADING)));
                col.spawn((Gauges, Node { flex_direction: FlexDirection::Column, row_gap: Val::Px(3.0), margin: UiRect::bottom(Val::Px(4.0)), ..default() }))
                    .with_children(|g| {
                        gauge_row(g, &theme, "Speed", Gauge::Speed, Some(Fill::Speed));
                        gauge_row(g, &theme, "Climb", Gauge::Climb, Some(Fill::Climb));
                        gauge_row(g, &theme, "Height", Gauge::Height, None);
                        gauge_row(g, &theme, "Heading", Gauge::Heading, None);
                    });
                let rows = [
                    (false, false, Key::Walk, "Walk the deck"),
                    (false, true, Key::RightClick, "Take the helm"),
                    (false, false, Key::Bound(Action::Use), "Step off"),
                    (true, false, Key::Pair(Action::Forward, Action::Back), "Ahead / astern"),
                    (true, false, Key::Pair(Action::Left, Action::Right), "Turn"),
                    (true, false, Key::Bound(Action::Jump), "Rise"),
                    (true, false, Key::Bound(Action::Crouch), "Sink"),
                    (true, false, Key::Bound(Action::Use), "Let go of the helm"),
                ];
                for (at_helm, by_helm, key, what) in rows {
                    col.spawn((KeyRow { at_helm, by_helm }, Node { column_gap: Val::Px(8.0), align_items: AlignItems::Center, ..default() }))
                        .with_children(|r| {
                            r.spawn((
                                KeyCap(key),
                                Node { min_width: Val::Px(KEY_W), justify_content: JustifyContent::Center, padding: UiRect::axes(Val::Px(6.0), Val::Px(2.0)), ..default() },
                                theme.skin("button"),
                            ))
                            .with_children(|k| {
                                k.spawn((KeyText(key), theme::text("", sizes::SMALL, colors::TEXT)));
                            });
                            r.spawn(theme::text(what, sizes::SMALL, colors::MUTED));
                        });
                }
            });
        });
}

fn gauge_row(g: &mut ChildSpawnerCommands, theme: &Theme, label: &str, gauge: Gauge, fill: Option<Fill>) {
    g.spawn(Node { column_gap: Val::Px(8.0), align_items: AlignItems::Center, ..default() }).with_children(|r| {
        r.spawn((theme::text(label, sizes::SMALL, colors::MUTED), Node { width: Val::Px(70.0), ..default() }));
        if let Some(f) = fill {
            r.spawn((Node { width: Val::Px(BAR_W), height: Val::Px(BAR_H), padding: UiRect::all(Val::Px(3.0)), ..default() }, theme.skin("bar")))
                .with_children(|b| {
                    b.spawn((f, Node { width: Val::Percent(0.0), height: Val::Percent(100.0), ..default() }, BackgroundColor(Color::srgb(0.55, 0.72, 0.9))));
                });
        }
        r.spawn((gauge, theme::text("", sizes::SMALL, colors::TEXT)));
    });
}

/// Compass point of a ship's bow (yaw 0 = north, -z) and whole degrees clockwise from north.
pub fn heading(yaw: f32) -> (&'static str, u32) {
    const POINTS: [&str; 8] = ["N", "NE", "E", "SE", "S", "SW", "W", "NW"];
    // Bow points along (-sin yaw, -cos yaw); clockwise from north is towards +x.
    let fwd = Vec2::new(-yaw.sin(), -yaw.cos());
    let deg = fwd.x.atan2(-fwd.y).to_degrees().rem_euclid(360.0);
    (POINTS[((deg / 45.0).round() as usize) % 8], (deg.round() as u32) % 360)
}

/// Speed along the bow (+ ahead, - astern) and up (+) in blocks per second.
pub fn speeds(ship: flight::Ship) -> (f32, f32) {
    let fwd = Vec3::new(-ship.yaw.sin(), 0.0, -ship.yaw.cos());
    (ship.vel.dot(fwd), ship.vel.y)
}

fn key_label(k: Key) -> String {
    let name = |a: Action| controls::key_name(controls::key(a)).unwrap_or("?").to_string();
    match k {
        Key::Bound(a) => name(a),
        Key::Pair(a, b) => format!("{} {}", name(a), name(b)),
        Key::RightClick => "Right click".into(),
        Key::Walk => {
            let [f, l, b, r] = [Action::Forward, Action::Left, Action::Back, Action::Right].map(name);
            format!("{f}{l}{b}{r}")
        }
    }
}

fn pressed(k: Key, keys: &ButtonInput<KeyCode>, mouse: &ButtonInput<MouseButton>) -> bool {
    let p = |a: Action| keys.pressed(controls::key(a));
    match k {
        Key::Bound(a) => p(a),
        Key::Pair(a, b) => p(a) || p(b),
        Key::RightClick => mouse.pressed(MouseButton::Right),
        Key::Walk => p(Action::Forward) || p(Action::Back) || p(Action::Left) || p(Action::Right),
    }
}

#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn update(
    ships: Res<Airships>,
    book: Option<Res<MachineBook>>,
    theme: Res<Theme>,
    (keys, mouse): (Res<ButtonInput<KeyCode>>, Res<ButtonInput<MouseButton>>),
    mut panel: Single<&mut Node, (With<Panel>, Without<Gauges>, Without<KeyRow>, Without<Fill>)>,
    mut gauges_node: Single<&mut Node, (With<Gauges>, Without<Panel>, Without<KeyRow>, Without<Fill>)>,
    mut rows: Query<(&KeyRow, &mut Node), (Without<Panel>, Without<Gauges>, Without<Fill>)>,
    mut fills: Query<(&Fill, &mut Node, &mut BackgroundColor), (Without<Panel>, Without<Gauges>, Without<KeyRow>)>,
    mut title: Single<&mut Text, (With<Title>, Without<Gauge>, Without<KeyText>)>,
    mut texts: Query<(&Gauge, &mut Text), (Without<Title>, Without<KeyText>)>,
    mut key_texts: Query<(&KeyText, &mut Text), (Without<Title>, Without<Gauge>)>,
    mut caps: Query<(&KeyCap, &mut ImageNode)>,
) {
    let helm = ships.aboard;
    let deck = ships.deck;
    let show = |n: &mut Node, on: bool| {
        let d = if on { Display::Flex } else { Display::None };
        if n.display != d {
            n.display = d;
        }
    };
    show(&mut panel, helm.is_some() || deck.is_some());
    let Some(i) = helm.or(deck.map(|d| d.0)) else { return };
    let Some(ship) = ships.ships.get(i).copied() else { return };
    let by_helm = deck.is_some_and(|(_, local)| local.distance(HELM) <= HELM_REACH);

    let name = if helm.is_some() { "Airship: at the helm" } else { "Airship: on deck" };
    if title.0 != name {
        title.0 = name.into();
    }
    show(&mut gauges_node, helm.is_some());
    for (row, mut n) in &mut rows {
        let on = if helm.is_some() { row.at_helm } else { !row.at_helm && (!row.by_helm || by_helm) };
        show(&mut n, on);
    }
    for (k, mut t) in &mut key_texts {
        let s = key_label(k.0);
        if t.0 != s {
            t.0 = s;
        }
    }
    for (k, mut img) in &mut caps {
        let lit = helm.is_some() && pressed(k.0, &keys, &mouse) || k.0 == Key::RightClick && by_helm;
        let want = theme.image(if lit { "button_down" } else { "button" });
        if img.rect != want.rect {
            *img = want;
        }
    }
    if helm.is_none() {
        return;
    }

    let (ahead, up) = speeds(ship);
    let spec = book.map(|b| b.0.airship.clone());
    let (top, climb) = spec.map(|s| (s.speed, s.climb)).unwrap_or((16.0, 6.0));
    for (f, mut n, mut bg) in &mut fills {
        let (share, color) = match f {
            Fill::Speed => ((ahead.abs() / top.max(0.1)), if ahead < -0.05 { Color::srgb(0.95, 0.66, 0.4) } else { Color::srgb(0.55, 0.72, 0.9) }),
            Fill::Climb => ((up.abs() / climb.max(0.1)), if up < -0.05 { Color::srgb(0.95, 0.66, 0.4) } else { Color::srgb(0.6, 0.88, 0.55) }),
        };
        let w = Val::Percent(share.clamp(0.0, 1.0) * 100.0);
        if n.width != w {
            n.width = w;
        }
        if bg.0 != color {
            bg.0 = color;
        }
    }
    let (point, deg) = heading(ship.yaw);
    for (g, mut t) in &mut texts {
        let s = match g {
            Gauge::Speed if ahead.abs() < 0.05 => "stopped".to_string(),
            Gauge::Speed => format!("{:.0} {}", ahead.abs(), if ahead > 0.0 { "ahead" } else { "astern" }),
            Gauge::Climb if up.abs() < 0.05 => "level".to_string(),
            Gauge::Climb => format!("{:.0} {}", up.abs(), if up > 0.0 { "up" } else { "down" }),
            Gauge::Height => format!("y {:.0}", ship.pos.y),
            Gauge::Heading => format!("{point}  {deg}°"),
        };
        if t.0 != s {
            t.0 = s;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heading_follows_the_bow() {
        assert_eq!(heading(0.0), ("N", 0));
        // Turning left (positive yaw) swings the bow west.
        assert_eq!(heading(std::f32::consts::FRAC_PI_2).0, "W");
        assert_eq!(heading(-std::f32::consts::FRAC_PI_2), ("E", 90));
        assert_eq!(heading(std::f32::consts::PI).0, "S");
    }

    #[test]
    fn speed_is_along_the_bow() {
        let mut s = flight::Ship::new(Vec3::ZERO, 0.0);
        s.vel = Vec3::new(0.0, 2.0, -5.0);
        let (a, u) = speeds(s);
        assert!((a - 5.0).abs() < 1e-4 && (u - 2.0).abs() < 1e-4);
    }
}

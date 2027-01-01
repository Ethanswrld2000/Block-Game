//! The shop menu: Wren's and Tallow's wares (trades.ron) in a window, one row per
//! ware with its picture, what it costs, how many of that you have, and a Buy button.
//! The dialogue reply "Let's trade." (service `shop`, `cast::services`) ends the talk
//! and sends `OpenShop`; the window opens once the talk's bars are gone.
//! Wren shows today's stock (`services::stock`), Tallow all of trades.ron `shop`.
//! Esc or Close shuts it, and so does the merchant leaving.

use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};

use super::services::{missing, stock, Trade, Trades};
use crate::camera::Menus;
use crate::clock::WorldClock;
use crate::inventory::{grid::Stack, Inventory, Spill};
use crate::item_art::ItemArt;
use crate::items::Items;
use crate::notice::Notice;
use crate::npc::talk::{Talk, TalkRun};
use crate::npc::{Npc, NpcBook};
use crate::player::Player;
use crate::sound::PlaySound;
use crate::theme::{self, colors, sizes, Theme};

/// Open a merchant's shop (`merchant` = its dialogue tree key).
#[derive(Message, Clone, Debug)]
pub struct OpenShop {
    pub npc: Entity,
    pub merchant: String,
}

pub struct ShopPlugin;

impl Plugin for ShopPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<OpenShop>()
            .init_resource::<Shop>()
            .add_systems(crate::menu::GamePostStartup, spawn_ui)
            .add_systems(crate::menu::GameUpdate, (open, click).chain().after(TalkRun));
    }
}

// ---- Pure rules ----

/// What a merchant sells on a day.
pub fn wares<'a>(trades: &'a Trades, merchant: &str, day: u32) -> Vec<&'a Trade> {
    match merchant {
        "wren" => stock(day, trades.per_visit, trades.trades.len()).into_iter().map(|i| &trades.trades[i]).collect(),
        "tallow" => trades.shop.iter().collect(),
        _ => Vec::new(),
    }
}

/// Whether you can pay for a ware.
pub fn affordable(t: &Trade, have: impl Fn(&str) -> u32) -> bool {
    missing(&t.wants, have).is_empty()
}

// ---- The window ----

#[derive(Resource, Default)]
struct Shop {
    /// Asked for, waiting for the talk to close.
    pending: Option<OpenShop>,
    /// Open now.
    open: Option<OpenShop>,
    /// The wares shown (buttons point into it).
    wares: Vec<Trade>,
}

#[derive(Component)]
struct Root;
#[derive(Component)]
struct Title;
#[derive(Component)]
struct Tagline;
#[derive(Component)]
struct List;

#[derive(Component, Clone, Copy, PartialEq)]
enum ShopButton {
    Buy(usize),
    Close,
}

/// A button that can't be pressed (you can't pay).
#[derive(Component)]
struct Disabled;

const WIDTH: f32 = 720.0;
const ICON: f32 = 44.0;
const COST_ICON: f32 = 24.0;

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
                    max_height: Val::Percent(88.0),
                    ..default()
                },
                theme.skin("panel"),
            ))
            .with_children(|p| {
                p.spawn((Title, theme.bold(sizes::TITLE), Text::new("Shop"), TextColor(colors::HEADING)));
                p.spawn((Tagline, theme::text("", sizes::BODY, colors::MUTED)));
                p.spawn((Node { width: Val::Px(WIDTH), height: Val::Px(8.0), margin: UiRect::vertical(Val::Px(4.0)), ..default() }, theme.skin("divider")));
                p.spawn((List, Node { flex_direction: FlexDirection::Column, row_gap: Val::Px(6.0), overflow: Overflow::clip_y(), ..default() }));
                p.spawn((Node { width: Val::Px(WIDTH), height: Val::Px(8.0), margin: UiRect::vertical(Val::Px(4.0)), ..default() }, theme.skin("divider")));
                p.spawn((
                    ShopButton::Close,
                    Node { width: Val::Px(200.0), min_height: Val::Px(44.0), justify_content: JustifyContent::Center, align_items: AlignItems::Center, ..default() },
                    theme.skin("button"),
                    children![theme::text("Close", sizes::LABEL, colors::TEXT)],
                ));
            });
        });
}

/// An item's picture in a square box.
fn picture(p: &mut ChildSpawnerCommands, art: Option<&ItemArt>, items: &Items, name: &str, size: f32) {
    p.spawn(Node { width: Val::Px(size), height: Val::Px(size), justify_content: JustifyContent::Center, align_items: AlignItems::Center, flex_shrink: 0.0, ..default() })
        .with_children(|b| {
            let Some(id) = items.id(name) else { return };
            if let Some((img, px)) = art.and_then(|a| Some((a.image(id)?, a.size(id)?))) {
                let s = px.as_vec2();
                let k = 2.0f32.min(size / s.x).min(size / s.y);
                b.spawn((img, Node { width: Val::Px(s.x * k), height: Val::Px(s.y * k), ..default() }));
            }
        });
}

/// The rows, for what you carry now.
fn fill(commands: &mut Commands, list: Entity, theme: &Theme, art: Option<&ItemArt>, items: &Items, inv: &Inventory, wares: &[Trade]) {
    let title = |n: &str| items.id(n).map_or(n.to_string(), |i| items.get(i).title.clone());
    let have = |n: &str| items.id(n).map_or(0, |i| inv.count(i));
    commands.entity(list).despawn_related::<Children>();
    commands.entity(list).with_children(|l| {
        if wares.is_empty() {
            l.spawn(theme::text("Nothing for sale right now.", sizes::BODY, colors::TEXT));
        }
        for (i, t) in wares.iter().enumerate() {
            let can = affordable(t, have);
            l.spawn((
                Node {
                    width: Val::Px(WIDTH),
                    align_items: AlignItems::Center,
                    column_gap: Val::Px(12.0),
                    padding: UiRect::axes(Val::Px(12.0), Val::Px(6.0)),
                    ..default()
                },
                theme.skin("panel_light"),
            ))
            .with_children(|r| {
                let (name, count) = &t.gives;
                picture(r, art, items, name, ICON);
                // What you get.
                r.spawn(Node { flex_direction: FlexDirection::Column, flex_grow: 1.0, ..default() }).with_children(|c| {
                    c.spawn(theme::text(title(name), sizes::LABEL, colors::TEXT));
                    c.spawn(theme::text(format!("x{count}   (you have {})", have(name)), sizes::SMALL, colors::MUTED));
                });
                // What it costs.
                r.spawn(Node { flex_direction: FlexDirection::Column, row_gap: Val::Px(2.0), min_width: Val::Px(240.0), ..default() }).with_children(|c| {
                    for (n, want) in &t.wants {
                        let got = have(n);
                        c.spawn(Node { align_items: AlignItems::Center, column_gap: Val::Px(6.0), ..default() }).with_children(|line| {
                            picture(line, art, items, n, COST_ICON);
                            line.spawn(theme::text(format!("{want} {}", title(n)), sizes::BODY, if got >= *want { colors::GOOD } else { colors::BAD }));
                            line.spawn(theme::text(format!("({got})"), sizes::SMALL, colors::MUTED));
                        });
                    }
                });
                let mut b = r.spawn((
                    ShopButton::Buy(i),
                    Node { width: Val::Px(110.0), min_height: Val::Px(40.0), justify_content: JustifyContent::Center, align_items: AlignItems::Center, flex_shrink: 0.0, ..default() },
                ));
                if can {
                    b.insert((theme.skin("button"), children![theme::text("Buy", sizes::LABEL, colors::TEXT)]));
                } else {
                    b.insert((Disabled, theme.skin_tinted("button", Color::srgb(0.5, 0.5, 0.5)), children![theme::text("Buy", sizes::LABEL, colors::FAINT)]));
                }
            });
        }
    });
}

/// Opens the window once the talk that asked for it has closed.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn open(
    mut commands: Commands,
    mut asked: MessageReader<OpenShop>,
    mut shop: ResMut<Shop>,
    talk: Res<Talk>,
    mut menus: ResMut<Menus>,
    (trades, clock, items, inv, book, lines): (Res<Trades>, Res<WorldClock>, Res<Items>, Res<Inventory>, Res<NpcBook>, Res<crate::lines::Lines>),
    (theme, art): (Res<Theme>, Option<Res<ItemArt>>),
    npcs: Query<&Npc>,
    list: Single<Entity, With<List>>,
    mut title: Single<&mut Text, (With<Title>, Without<Tagline>)>,
    mut tagline: Single<&mut Text, (With<Tagline>, Without<Title>)>,
    mut root: Single<&mut Visibility, With<Root>>,
    mut sound: MessageWriter<PlaySound>,
) {
    if let Some(a) = asked.read().last() {
        shop.pending = Some(a.clone());
    }
    if shop.open.is_some() || talk.active() || menus.open {
        return;
    }
    let Some(req) = shop.pending.take() else { return };
    let Ok(npc) = npcs.get(req.npc) else { return };
    let name = book.kinds.get(npc.kind).map_or("Merchant".to_string(), |k| k.name.clone());
    title.0 = format!("{name}'s Wares");
    tagline.0 = lines.get(&format!("{}_TRADE_01", req.merchant.to_uppercase())).map_or(String::new(), |l| l.text.clone());
    shop.wares = wares(&trades, &req.merchant, clock.day).into_iter().cloned().collect();
    fill(&mut commands, *list, &theme, art.as_deref(), &items, &inv, &shop.wares);
    shop.open = Some(req);
    menus.open = true;
    menus.still = true;
    **root = Visibility::Inherited;
    sound.write(PlaySound::new("ui_open"));
}

/// Hover, Buy and Close.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn click(
    mut commands: Commands,
    mouse: Res<ButtonInput<MouseButton>>,
    mut keys: ResMut<ButtonInput<KeyCode>>,
    window: Single<&Window, With<PrimaryWindow>>,
    (theme, art, items): (Res<Theme>, Option<Res<ItemArt>>, Res<Items>),
    mut buttons: Query<(&ShopButton, &ComputedNode, &UiGlobalTransform, &InheritedVisibility, &mut ImageNode, Has<Disabled>)>,
    mut shop: ResMut<Shop>,
    (mut menus, mut inv, player): (ResMut<Menus>, ResMut<Inventory>, Res<Player>),
    npcs: Query<(), With<Npc>>,
    list: Single<Entity, With<List>>,
    mut root: Single<&mut Visibility, With<Root>>,
    mut cursor: Single<&mut CursorOptions, With<PrimaryWindow>>,
    (mut toast, mut sound, mut spill, mut hand_over): (MessageWriter<Notice>, MessageWriter<PlaySound>, MessageWriter<Spill>, MessageWriter<crate::npc::handover::HandOver>),
) {
    let Some(npc) = shop.open.as_ref().map(|o| o.npc) else { return };
    let p = window.physical_cursor_position();
    let mut clicked = None;
    for (b, node, tf, vis, mut img, disabled) in &mut buttons {
        if disabled {
            continue;
        }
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
            clicked = Some(*b);
        }
    }
    if keys.just_pressed(KeyCode::Escape) {
        // Taken here so the pause menu doesn't open on the same press.
        keys.clear_just_pressed(KeyCode::Escape);
        clicked = Some(ShopButton::Close);
    }
    // The merchant left (Wren flies off).
    if npcs.get(npc).is_err() {
        clicked = Some(ShopButton::Close);
    }
    match clicked {
        None => {}
        Some(ShopButton::Close) => {
            shop.open = None;
            menus.open = false;
            menus.still = false;
            **root = Visibility::Hidden;
            cursor.grab_mode = CursorGrabMode::Locked;
            cursor.visible = false;
            sound.write(PlaySound::new("ui_close"));
        }
        Some(ShopButton::Buy(i)) => {
            let Some(t) = shop.wares.get(i).cloned() else { return };
            let have = |inv: &Inventory, n: &str| items.id(n).map_or(0, |i| inv.count(i));
            if !affordable(&t, |n| have(&inv, n)) {
                return;
            }
            for (n, c) in &t.wants {
                if let Some(id) = items.id(n) {
                    inv.take(id, *c);
                }
            }
            let (name, count) = &t.gives;
            if let Some(id) = items.id(name) {
                hand_over.write(crate::npc::handover::HandOver { npc, item: id });
                if let Some(left) = inv.add(&items, Stack::new(id, *count as u16)) {
                    spill.write(Spill { stack: left, at: player.pos + Vec3::Y });
                }
                toast.write(Notice::good(format!("Bought {count} {}", items.get(id).title)));
            }
            sound.write(PlaySound::new("ui_equip"));
            fill(&mut commands, *list, &theme, art.as_deref(), &items, &inv, &shop.wares);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn trades() -> Trades {
        ron::from_str(include_str!("../../../../assets/data/trades.ron")).expect("trades.ron")
    }

    #[test]
    fn wren_sells_todays_stock_and_tallow_everything() {
        let t = trades();
        let w = wares(&t, "wren", 4);
        assert_eq!(w.len(), t.per_visit);
        assert_eq!(w.iter().map(|x| x.id.clone()).collect::<Vec<_>>(), wares(&t, "wren", 4).iter().map(|x| x.id.clone()).collect::<Vec<_>>());
        assert_eq!(wares(&t, "tallow", 4).len(), t.shop.len());
        assert!(wares(&t, "bram", 4).is_empty());
    }

    #[test]
    fn you_can_buy_only_what_you_can_pay_for() {
        let t = Trade { id: "x".into(), gives: ("coal".into(), 6), wants: BTreeMap::from([("raw_wood".into(), 8), ("flint".into(), 1)]) };
        assert!(affordable(&t, |n| if n == "raw_wood" { 8 } else { 1 }));
        assert!(!affordable(&t, |n| if n == "raw_wood" { 7 } else { 1 }));
        assert!(!affordable(&t, |_| 0));
    }
}

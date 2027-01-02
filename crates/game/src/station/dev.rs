//! The dev menu (F9): test stations, items and NPCs without gathering for
//! them. Three tabs:
//!
//! - Urns: one row per urn. Give urn (its item, to set down yourself), Set down
//!   (on the ground in front of you), Items (what its next step still needs),
//!   Next step / All steps (finish steps; they give what they give), Reset
//!   (empty the urn and forget its steps).
//! - Items: every item as a picture, filtered by kind and paged (wheel or the
//!   arrows). Click one to get it: 1, 8 or a full stack. Empty pockets clears
//!   pockets, bag, left hand and weapon slot (clothes stay on).
//! - NPCs: one button per kind in npcs.ron; it stands in front of you and
//!   follows you (`npc::SpawnKind`).
//! - Creatures: one button per kind in creatures.ron (animals, hunters,
//!   spirits, critters) and foes.ron (dungeon foes and bosses), read from the
//!   data, so new kinds show up by themselves. Click one and it appears a few
//!   blocks ahead of you (`creatures::SpawnCreature`, `combat::SpawnFoe`).
//! - World: jump to a season; Build house puts a plank cube (5 x 3 x 5 inside,
//!   door facing you, torch inside: a proper home) a few blocks ahead; Skip
//!   tutorial finishes the guide up to the mossy stones (`skip_tutorial`): next
//!   is Brindlespheimer's vision into the astral plane.
//!
//! `BLOCKGAME_DEVMENU=1` (or `=urns|items|npcs|creatures|world`) opens it for screenshots.

use bevy::input::mouse::MouseWheel;
use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};

use super::urns::State;
use super::{placed_facing, StepDone, UrnBook, Urns};
use crate::camera::{FlyCamera, Menus};
use voxel::{BlockId, BlockPos};
use crate::clock::{Seasons, WorldClock};
use crate::inventory::grid::Stack;
use crate::inventory::{Inventory, Spill};
use crate::item_art::ItemArt;
use crate::items::{ItemId, ItemKind, Items};
use crate::combat::{FoeBook, SpawnFoe};
use crate::creatures::SpawnCreature;
use crate::creatures::data::{Kinds, Temper};
use crate::npc::{NpcBook, SpawnKind};
use crate::notice::Notice;
use crate::theme::{colors, sizes, text, Theme};
use crate::serpent::SpawnSerpent;
use crate::worm::SpawnWorm;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Tab {
    #[default]
    Urns,
    Items,
    Npcs,
    Creatures,
    World,
}

const TABS: [(Tab, &str); 5] = [(Tab::Urns, "Urns"), (Tab::Items, "Items"), (Tab::Npcs, "NPCs"), (Tab::Creatures, "Creatures"), (Tab::World, "World")];

/// How far ahead of you the Creatures tab puts what you pick.
const SPAWN_AHEAD: f32 = 5.0;

/// The giant worm starts further off.
const WORM_AHEAD: f32 = 12.0;
/// The bone serpent comes in from further still.
const SERPENT_AHEAD: f32 = 30.0;

/// Which items the Items tab shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Cat {
    #[default]
    All,
    Tools,
    Blocks,
    Food,
    Materials,
    Clothes,
    Other,
}

const CATS: [(Cat, &str); 7] =
    [(Cat::All, "All"), (Cat::Tools, "Tools"), (Cat::Blocks, "Blocks"), (Cat::Food, "Food"), (Cat::Materials, "Materials"), (Cat::Clothes, "Clothes"), (Cat::Other, "Other")];

fn cat_of(kind: &ItemKind) -> Cat {
    match kind {
        ItemKind::Tool { .. } => Cat::Tools,
        ItemKind::Block(_) => Cat::Blocks,
        ItemKind::Food { .. } => Cat::Food,
        ItemKind::Material => Cat::Materials,
        ItemKind::Wear { .. } | ItemKind::Bag { .. } => Cat::Clothes,
        ItemKind::Torch | ItemKind::Machine(_) | ItemKind::Station(_) => Cat::Other,
    }
}

fn kind_name(kind: &ItemKind) -> &'static str {
    match kind {
        ItemKind::Tool { .. } => "tool",
        ItemKind::Block(_) => "block",
        ItemKind::Food { .. } => "food",
        ItemKind::Material => "material",
        ItemKind::Wear { .. } => "clothes",
        ItemKind::Bag { .. } => "bag",
        ItemKind::Torch => "torch",
        ItemKind::Machine(_) => "machine",
        ItemKind::Station(_) => "station",
    }
}

/// How many one click on an item gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Amount {
    #[default]
    One,
    Eight,
    Stack,
}

const AMOUNTS: [(Amount, &str); 3] = [(Amount::One, "1"), (Amount::Eight, "8"), (Amount::Stack, "Stack")];

/// Item tiles per row and rows per page.
const COLS: usize = 12;
const ROWS: usize = 6;
const PER_PAGE: usize = COLS * ROWS;
const TILE: f32 = 56.0;

#[derive(Resource, Default)]
pub struct DevMenu {
    pub open: bool,
    dirty: bool,
    tab: Tab,
    cat: Cat,
    amount: Amount,
    page: usize,
}

#[derive(Component)]
pub(super) struct DevRoot;

#[derive(Component)]
pub(super) struct DevPanel;

/// The line under the item grid: what the cursor is over, or the page.
#[derive(Component)]
pub(super) struct DevHint;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Act {
    Give,
    SetDown,
    Items,
    Next,
    All,
    Reset,
}

const ACTS: [(Act, &str); 6] = [(Act::Give, "Give urn"), (Act::SetDown, "Set down"), (Act::Items, "Items"), (Act::Next, "Next step"), (Act::All, "All steps"), (Act::Reset, "Reset")];

#[derive(Debug, Clone, Copy, PartialEq)]
enum Press {
    Tab(Tab),
    Urn(usize, Act),
    Cat(Cat),
    Amount(Amount),
    Item(ItemId),
    Page(i32),
    Empty,
    Npc(usize),
    Creature(usize),
    Foe(usize),
    Worm(usize),
    Watchers,
    Bats(&'static str),
    Fish,
    Wizard,
    Mermaid,
    Serpent,
    Tensillator,
    Spider(usize),
    Gorilla,
    /// A ghost ship of this ghost_ships.ron id.
    GhostShip(&'static str),
    Season(usize),
    House,
    SkipTutorial,
}

/// How a button is drawn: plain, hovered, and when it is the chosen one (or held down).
#[derive(Debug, Clone, Copy)]
enum Look {
    Button,
    Tab,
    Slot,
}

impl Look {
    fn skins(self) -> [&'static str; 3] {
        match self {
            Look::Button => ["button", "button_hover", "button_down"],
            Look::Tab => ["tab", "tab_hover", "tab_active"],
            Look::Slot => ["slot", "slot_hover", "slot_selected"],
        }
    }
}

#[derive(Component)]
pub(super) struct DevButton {
    press: Press,
    look: Look,
    /// Shown as chosen (the open tab, the filter, the amount).
    on: bool,
}

fn button(press: Press, look: Look, on: bool) -> DevButton {
    DevButton { press, look, on }
}

pub(super) fn spawn_dev_ui(mut commands: Commands) {
    commands
        .spawn((
            DevRoot,
            Node { position_type: PositionType::Absolute, width: Val::Percent(100.0), height: Val::Percent(100.0), justify_content: JustifyContent::Center, align_items: AlignItems::Center, ..default() },
            BackgroundColor(Color::srgba(0.0, 0.0, 0.02, 0.45)),
            GlobalZIndex(26),
            Visibility::Hidden,
        ))
        .with_children(|c| {
            c.spawn((DevPanel, Node { flex_direction: FlexDirection::Column, ..default() }));
        });
}

/// F9 opens and closes the dev menu; Esc closes it.
pub(super) fn dev_keys(
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut dev: ResMut<DevMenu>,
    mut menus: ResMut<Menus>,
    mut cursor: Single<&mut CursorOptions, With<PrimaryWindow>>,
    (urns, inv): (Res<Urns>, Res<Inventory>),
    mut forced: Local<bool>,
) {
    if !*forced {
        *forced = true;
        if let Ok(v) = std::env::var("BLOCKGAME_DEVMENU") {
            dev.tab = match v.as_str() {
                "items" => Tab::Items,
                "npcs" => Tab::Npcs,
                "creatures" => Tab::Creatures,
                "world" => Tab::World,
                _ => Tab::Urns,
            };
            dev.open = true;
            dev.dirty = true;
            menus.open = true;
        }
    }
    let toggle = keys.just_pressed(KeyCode::F9);
    if dev.open && (toggle || keys.just_pressed(KeyCode::Escape)) {
        keys.clear_just_pressed(KeyCode::Escape);
        dev.open = false;
        dev.dirty = true;
        menus.open = false;
        cursor.grab_mode = CursorGrabMode::Locked;
        cursor.visible = false;
        return;
    }
    if toggle && !menus.open {
        dev.open = true;
        dev.dirty = true;
        menus.open = true;
    }
    if dev.open {
        if !cursor.visible {
            cursor.grab_mode = CursorGrabMode::None;
            cursor.visible = true;
        }
        // The Urns tab shows progress; the Items tab doesn't need a rebuild per item given.
        if dev.tab == Tab::Urns && (urns.is_changed() || inv.is_changed()) {
            dev.dirty = true;
        }
    }
}

/// The items the Items tab lists under the current filter.
fn shown_items(items: &Items, cat: Cat) -> Vec<ItemId> {
    items.ids().filter(|&id| cat == Cat::All || cat_of(&items.get(id).kind) == cat).collect()
}

fn pages(n: usize) -> usize {
    n.div_ceil(PER_PAGE).max(1)
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(super) fn dev_click(
    mouse: Res<ButtonInput<MouseButton>>,
    mut wheel: MessageReader<MouseWheel>,
    window: Single<&Window, With<PrimaryWindow>>,
    theme: Res<Theme>,
    mut buttons: Query<(&DevButton, &ComputedNode, &UiGlobalTransform, &InheritedVisibility, &mut ImageNode)>,
    mut hint: Query<&mut Text, With<DevHint>>,
    (book, items, mut dev): (Option<Res<UrnBook>>, Res<Items>, ResMut<DevMenu>),
    (player, cam): (Res<crate::player::Player>, Single<&Transform, With<FlyCamera>>),
    (mut inv, mut urns): (ResMut<Inventory>, ResMut<Urns>),
    (mut done, mut spill, mut toast, mut npc): (MessageWriter<StepDone>, MessageWriter<Spill>, MessageWriter<Notice>, MessageWriter<SpawnKind>),
    (npcs, seasons, mut clock): (Res<NpcBook>, Res<Seasons>, ResMut<WorldClock>),
    (mut world, blocks): (ResMut<crate::world::World>, Res<crate::blocks::Blocks>),
    (creatures, foes, mut spawn_creature, mut spawn_foe): (Option<Res<Kinds>>, Res<FoeBook>, MessageWriter<SpawnCreature>, MessageWriter<SpawnFoe>),
    (mut spawn_worm, mut spawn_serpent, mut spawn_watchers, mut spawn_tens, mut spawn_gorilla, mut spawn_bats, mut spawn_wizard): (MessageWriter<SpawnWorm>, MessageWriter<SpawnSerpent>, MessageWriter<crate::watcher::SpawnWatchers>, MessageWriter<crate::tensillator::SpawnTensillator>, MessageWriter<crate::gorilla::SpawnGorilla>, MessageWriter<crate::bat::SpawnBats>, MessageWriter<crate::wizard::SpawnWizard>),
    (spiders, mut spawn_spider, mut spawn_fish, ghosts, water, mut spawn_ghost, mut spawn_mermaid): (Res<crate::spider::SpiderBook>, MessageWriter<crate::spider::SpawnSpiders>, MessageWriter<crate::fish::SpawnFish>, Res<crate::ghost_ship::GhostBook>, Option<Res<crate::boat::Water>>, MessageWriter<crate::ghost_ship::SpawnGhostShip>, MessageWriter<crate::mermaid::SpawnMermaid>),
    mut skip: Skip,
) {
    let scrolled: f32 = wheel.read().map(|w| w.y).sum();
    let Some(book) = book else { return };
    if !dev.open {
        return;
    }
    let p = window.physical_cursor_position();
    let mut clicked = None;
    let mut hovered_item = None;
    for (b, node, tf, vis, mut img) in &mut buttons {
        let over = vis.get() && p.is_some_and(|p| node.contains_point(*tf, p));
        let [plain, hover, chosen] = b.look.skins();
        let want = if b.on || (over && mouse.pressed(MouseButton::Left)) {
            chosen
        } else if over {
            hover
        } else {
            plain
        };
        let skin = theme.image(want);
        if img.rect != skin.rect {
            *img = skin;
        }
        if over {
            if let Press::Item(id) = b.press {
                hovered_item = Some(id);
            }
            if mouse.just_pressed(MouseButton::Left) {
                clicked = Some(b.press);
            }
        }
    }

    // Items tab: the line under the grid, and the wheel turning pages.
    if dev.tab == Tab::Items {
        let total = pages(shown_items(&items, dev.cat).len());
        if scrolled != 0.0 {
            let page = if scrolled < 0.0 { (dev.page + 1).min(total - 1) } else { dev.page.saturating_sub(1) };
            if page != dev.page {
                dev.page = page;
                dev.dirty = true;
            }
        }
        if let Ok(mut t) = hint.single_mut() {
            let line = match hovered_item {
                Some(id) => {
                    let it = items.get(id);
                    format!("{} ({}, stacks to {}) - you have {}", it.title, kind_name(&it.kind), it.stack, inv.count(id))
                }
                None => format!("Page {} of {}. Wheel or the arrows turn pages.", dev.page + 1, total),
            };
            if t.0 != line {
                t.0 = line;
            }
        }
    }

    let Some(press) = clicked else { return };
    let mut give = |inv: &mut Inventory, name: &str, n: u32| {
        let Some(id) = items.id(name) else { return };
        let mut left = n;
        while left > 0 {
            let k = left.min(items.get(id).stack as u32).max(1);
            if let Some(rest) = inv.add(&items, Stack::new(id, k as u16)) {
                spill.write(Spill { stack: rest, at: player.pos + Vec3::Y });
            }
            left -= k;
        }
    };
    match press {
        Press::Tab(t) => {
            dev.tab = t;
            dev.dirty = true;
        }
        Press::Cat(c) => {
            dev.cat = c;
            dev.page = 0;
            dev.dirty = true;
        }
        Press::Amount(a) => {
            dev.amount = a;
            dev.dirty = true;
        }
        Press::Page(d) => {
            let total = pages(shown_items(&items, dev.cat).len()) as i32;
            dev.page = (dev.page as i32 + d).clamp(0, total - 1) as usize;
            dev.dirty = true;
        }
        Press::Item(id) => {
            let it = items.get(id);
            let n = match dev.amount {
                Amount::One => 1,
                Amount::Eight => 8,
                Amount::Stack => it.stack.max(1) as u32,
            };
            give(&mut inv, &it.name, n);
            toast.write(Notice::info(format!("Dev: gave you {n} {}", it.title)));
        }
        Press::Empty => {
            inv.empty_carried();
            toast.write(Notice::info("Dev: emptied your pockets, bag, hands and weapon slot".to_string()));
        }
        Press::Npc(k) => {
            npc.write(SpawnKind(k));
            if let Some(kind) = npcs.kinds.get(k) {
                toast.write(Notice::info(format!("Dev: {} is in front of you", kind.name)));
            }
        }
        Press::Creature(k) => {
            let (at, yaw) = spot_ahead(&world, &blocks, player.pos, cam.forward().as_vec3());
            spawn_creature.write(SpawnCreature { kind: k, at, yaw });
            if let Some(kind) = creatures.as_ref().and_then(|c| c.list.get(k)) {
                toast.write(Notice::info(format!("Dev: a {} is in front of you", kind.title)));
            }
        }
        Press::Foe(k) => {
            let (at, _) = spot_ahead(&world, &blocks, player.pos, cam.forward().as_vec3());
            spawn_foe.write(SpawnFoe::new(k, at));
            if let Some(kind) = foes.kinds.get(k) {
                toast.write(Notice::info(format!("Dev: a {} is in front of you", kind.title)));
            }
        }
        Press::Worm(kind) => {
            let fwd = cam.forward().as_vec3();
            spawn_worm.write(SpawnWorm { at: player.pos + Vec3::new(fwd.x, 0.0, fwd.z).normalize_or(Vec3::NEG_Z) * WORM_AHEAD, kind, wild: false });
            let what = if kind == 0 { "a giant worm" } else { "an ice worm" };
            toast.write(Notice::info(format!("Dev: {what} is under the ground ahead of you")));
        }
        Press::Watchers => {
            spawn_watchers.write(crate::watcher::ahead(&cam, 10.0, 3));
            toast.write(Notice::info("Dev: three watcher angels are ahead of you"));
        }
        Press::Tensillator => {
            let (at, _) = spot_ahead(&world, &blocks, player.pos, cam.forward().as_vec3());
            spawn_tens.write(crate::tensillator::SpawnTensillator { at, boost: 1.0, astral: false });
            toast.write(Notice::info("Dev: a tensillator is in front of you"));
        }
        Press::Bats(kind) => {
            let n = if kind == "spirit_bat" { 5 } else { 1 };
            spawn_bats.write(crate::bat::SpawnBats::ahead(&cam, kind, 8.0, n));
            toast.write(Notice::info(match kind {
                "night_bat" => "Dev: a night bat is ahead of you",
                "spirit_night_bat" => "Dev: a spirit night bat is ahead of you",
                _ => "Dev: spirit bats are ahead of you",
            }));
        }
        Press::Fish => {
            let (at, _) = spot_ahead(&world, &blocks, player.pos, cam.forward().as_vec3());
            spawn_fish.write(crate::fish::SpawnFish { at, kind: "crypt_flier".into(), count: 1, boost: 1.0, astral: false, find_water: true });
            toast.write(Notice::info("Dev: a flying fish is in the water ahead (or on the ground if there's none)"));
        }
        Press::Wizard => {
            let (at, _) = spot_ahead(&world, &blocks, player.pos, cam.forward().as_vec3());
            spawn_wizard.write(crate::wizard::SpawnWizard { at, boost: 1.0, astral: false });
            toast.write(Notice::info("Dev: an eyeball wizard is in front of you"));
        }
        Press::GhostShip(kind) => {
            let seed = (player.pos.x.to_bits() as u64) << 32 | player.pos.z.to_bits() as u64;
            if crate::ghost_ship::spawn_near(kind, &ghosts, &world, &blocks, water.as_deref(), player.pos, seed, &mut spawn_ghost) {
                toast.write(Notice::info("Dev: a ghost ship rises near you"));
            } else {
                toast.write(Notice::info("Dev: no open water near enough for a ghost ship"));
            }
        }
        Press::Mermaid => {
            let (at, _) = spot_ahead(&world, &blocks, player.pos, cam.forward().as_vec3());
            spawn_mermaid.write(crate::mermaid::SpawnMermaid { at, boost: 1.0, astral: false });
            toast.write(Notice::info("Dev: a mermaid is in front of you"));
        }
        Press::Serpent => {
            let fwd = cam.forward().as_vec3();
            spawn_serpent.write(SpawnSerpent { at: player.pos + Vec3::new(fwd.x, 0.0, fwd.z).normalize_or(Vec3::NEG_Z) * SERPENT_AHEAD + Vec3::Y * 10.0, astral: false });
            toast.write(Notice::info("Dev: a bone serpent is in the sky ahead of you"));
        }
        Press::Spider(k) => {
            if let Some(kind) = spiders.0.kinds.get(k) {
                spawn_spider.write(crate::spider::SpawnSpiders::one(&kind.name, crate::spider::ahead(&player, &cam, 6.0)));
                toast.write(Notice::info(format!("Dev: a {} is in front of you", kind.title)));
            }
        }
        Press::Gorilla => {
            spawn_gorilla.write(crate::gorilla::dev_spawn(&player, cam.forward().as_vec3()));
            toast.write(Notice::info("Dev: a great jungle gorilla drops in ahead of you"));
        }
        Press::Season(k) => {
            clock.day = seasons.next_start(clock.day, k);
            dev.dirty = true;
            toast.write(Notice::info(format!("Dev: it is now {} (day {})", seasons.list[k].title, clock.day + 1)));
        }
        Press::House => {
            let line = match build_house(&mut world, &blocks, player.pos, cam.forward().as_vec3()) {
                Ok(()) => "Dev: built a house in front of you".to_string(),
                Err(missing) => format!("Dev: can't build a house, no block \"{missing}\""),
            };
            toast.write(Notice::info(line));
        }
        Press::SkipTutorial => {
            skip_tutorial(&mut skip, &mut world, &blocks, &mut urns, &npcs, player.pos, cam.forward().as_vec3());
            give(&mut inv, "rough_axe", 1);
            toast.write(Notice::info("Dev: tutorial done up to the mossy stones. Talk to Brindlespheimer to go to the astral plane"));
        }
        Press::Urn(i, act) => urn_act(i, act, &book, &mut urns, &mut inv, &mut give, &player, &cam, &mut done, &mut toast),
    }
}

#[allow(clippy::too_many_arguments)]
fn urn_act(
    i: usize,
    act: Act,
    book: &UrnBook,
    urns: &mut Urns,
    inv: &mut Inventory,
    give: &mut impl FnMut(&mut Inventory, &str, u32),
    player: &crate::player::Player,
    cam: &Transform,
    done: &mut MessageWriter<StepDone>,
    toast: &mut MessageWriter<Notice>,
) {
    let def = &book.0.urns[i];
    match act {
        Act::Give => {
            if let Some(it) = &def.item {
                give(inv, it, 1);
                toast.write(Notice::info(format!("Dev: gave you the {}", def.title)));
            }
        }
        Act::SetDown => {
            if def.item.is_some() {
                let mut f = cam.forward().as_vec3();
                f.y = 0.0;
                let f = f.normalize_or(Vec3::NEG_Z);
                urns.placed.insert(def.name.clone(), placed_facing(player.pos + f * 3.0, f));
                toast.write(Notice::info(format!("Dev: set the {} down in front of you", def.title)));
            }
        }
        Act::Items => {
            let p = urns.of(&def.name).clone();
            match p.next(def) {
                Some(s) => {
                    for (name, n) in p.missing(s) {
                        give(inv, &name, n);
                    }
                    toast.write(Notice::info(format!("Dev: gave you what the {} needs", s.title)));
                }
                None => {
                    toast.write(Notice::info(format!("Dev: the {} has no open step", def.title)));
                }
            }
        }
        Act::Next | Act::All => loop {
            let p = urns.of_mut(&def.name);
            let Some(s) = def.steps.iter().find(|s| p.state(s) == State::Open) else { break };
            p.finish(&s.name);
            done.write(StepDone(s.name.clone()));
            if act == Act::Next {
                break;
            }
        },
        Act::Reset => {
            urns.progress.remove(&def.name);
            urns.placed.remove(&def.name);
            toast.write(Notice::info(format!("Dev: reset the {}", def.title)));
        }
    }
}

fn labelled(c: &mut ChildSpawnerCommands, theme: &Theme, b: DevButton, label: &str, width: f32) {
    let skin = theme.skin(b.look.skins()[0]);
    c.spawn((
        b,
        Node { width: Val::Px(width), height: Val::Px(36.0), justify_content: JustifyContent::Center, align_items: AlignItems::Center, ..default() },
        skin,
        children![text(label, sizes::SMALL, colors::TEXT)],
    ));
}

#[allow(clippy::too_many_arguments)]
pub(super) fn dev_build(
    mut commands: Commands,
    theme: Res<Theme>,
    mut dev: ResMut<DevMenu>,
    (book, urns): (Option<Res<UrnBook>>, Res<Urns>),
    (items, art, npcs): (Res<Items>, Res<ItemArt>, Res<NpcBook>),
    (seasons, clock): (Res<Seasons>, Res<WorldClock>),
    (creatures, foes, spiders): (Option<Res<Kinds>>, Res<FoeBook>, Res<crate::spider::SpiderBook>),
    mut root: Query<&mut Visibility, With<DevRoot>>,
    panel: Query<(Entity, Option<&Children>), With<DevPanel>>,
) {
    if !dev.dirty {
        return;
    }
    let Some(book) = book else { return };
    dev.dirty = false;
    let (Ok(mut vis), Ok((panel, kids))) = (root.single_mut(), panel.single()) else { return };
    for k in kids.into_iter().flatten() {
        commands.entity(*k).despawn();
    }
    if !dev.open {
        *vis = Visibility::Hidden;
        return;
    }
    *vis = Visibility::Inherited;
    let theme = &*theme;
    let dev = &*dev;
    commands.entity(panel).insert((Node { flex_direction: FlexDirection::Column, padding: UiRect::axes(Val::Px(20.0), Val::Px(14.0)), row_gap: Val::Px(8.0), ..default() }, theme.skin("panel")));
    commands.entity(panel).with_children(|c| {
        c.spawn(Node { align_items: AlignItems::Center, column_gap: Val::Px(16.0), ..default() }).with_children(|r| {
            r.spawn((theme.bold(sizes::TITLE), Text::new("Dev"), TextColor(colors::HEADING)));
            r.spawn(Node { column_gap: Val::Px(4.0), ..default() }).with_children(|r| {
                for (t, label) in TABS {
                    labelled(r, theme, button(Press::Tab(t), Look::Tab, dev.tab == t), label, 110.0);
                }
            });
            r.spawn(text("F9 or Esc closes", sizes::SMALL, colors::MUTED));
        });
        match dev.tab {
            Tab::Urns => urns_tab(c, theme, &book, &urns),
            Tab::Items => items_tab(c, theme, dev, &items, &art),
            Tab::Npcs => npcs_tab(c, theme, &npcs),
            Tab::Creatures => creatures_tab(c, theme, creatures.as_deref(), &foes, &spiders),
            Tab::World => world_tab(c, theme, &seasons, &clock),
        }
    });
}

fn urns_tab(c: &mut ChildSpawnerCommands, theme: &Theme, book: &UrnBook, urns: &Urns) {
    c.spawn(text("Hand yourself urns and skip steps to test the stations.", sizes::SMALL, colors::MUTED));
    for (i, def) in book.0.urns.iter().enumerate() {
        let p = urns.of(&def.name);
        let n = def.steps.iter().filter(|s| p.is_done(&s.name)).count();
        let where_ = if def.item.is_none() {
            "by the bedroll"
        } else if urns.placed.contains_key(&def.name) {
            "set down"
        } else {
            "not set down"
        };
        c.spawn(Node { align_items: AlignItems::Center, column_gap: Val::Px(6.0), ..default() }).with_children(|r| {
            r.spawn(Node { flex_direction: FlexDirection::Column, width: Val::Px(250.0), ..default() }).with_children(|t| {
                t.spawn((theme.bold(sizes::BODY), Text::new(format!("{} · {}", def.title, def.station)), TextColor(colors::TEXT)));
                let next = p.next(def).map_or("all done".to_string(), |s| format!("next: {}", s.title));
                t.spawn(text(format!("{n}/{} steps, {where_}, {next}", def.steps.len()), sizes::TINY, colors::MUTED));
            });
            for (act, label) in ACTS {
                if def.item.is_none() && matches!(act, Act::Give | Act::SetDown) {
                    r.spawn(Node { width: Val::Px(112.0), height: Val::Px(36.0), ..default() });
                    continue;
                }
                labelled(r, theme, button(Press::Urn(i, act), Look::Button, false), label, 112.0);
            }
        });
    }
}

fn items_tab(c: &mut ChildSpawnerCommands, theme: &Theme, dev: &DevMenu, items: &Items, art: &ItemArt) {
    c.spawn(Node { align_items: AlignItems::Center, column_gap: Val::Px(4.0), ..default() }).with_children(|r| {
        for (cat, label) in CATS {
            labelled(r, theme, button(Press::Cat(cat), Look::Button, dev.cat == cat), label, 100.0);
        }
    });
    c.spawn(Node { align_items: AlignItems::Center, column_gap: Val::Px(4.0), ..default() }).with_children(|r| {
        r.spawn(text("Each click gives", sizes::SMALL, colors::MUTED));
        for (a, label) in AMOUNTS {
            labelled(r, theme, button(Press::Amount(a), Look::Button, dev.amount == a), label, 72.0);
        }
        r.spawn(Node { width: Val::Px(24.0), ..default() });
        labelled(r, theme, button(Press::Empty, Look::Button, false), "Empty pockets", 170.0);
    });
    let shown = shown_items(items, dev.cat);
    let page = dev.page.min(pages(shown.len()) - 1);
    c.spawn(Node { display: Display::Grid, grid_template_columns: RepeatedGridTrack::px(COLS as u16, TILE), grid_auto_rows: vec![GridTrack::px(TILE)], column_gap: Val::Px(4.0), row_gap: Val::Px(4.0), min_height: Val::Px(ROWS as f32 * (TILE + 4.0)), ..default() })
        .with_children(|g| {
            for &id in shown.iter().skip(page * PER_PAGE).take(PER_PAGE) {
                g.spawn((
                    button(Press::Item(id), Look::Slot, false),
                    Node { width: Val::Px(TILE), height: Val::Px(TILE), justify_content: JustifyContent::Center, align_items: AlignItems::Center, ..default() },
                    theme.skin("slot"),
                ))
                .with_children(|s| {
                    let Some(img) = art.image(id) else {
                        s.spawn(text(items.get(id).title.chars().take(3).collect::<String>(), sizes::TINY, colors::TEXT));
                        return;
                    };
                    // Fit the sprite in the tile, at most 2x.
                    let px = art.size(id).unwrap_or(UVec2::splat(20)).as_vec2();
                    let k = (40.0 / px.x).min(40.0 / px.y).min(2.0);
                    s.spawn((img, Node { width: Val::Px(px.x * k), height: Val::Px(px.y * k), ..default() }));
                });
            }
        });
    c.spawn(Node { align_items: AlignItems::Center, column_gap: Val::Px(8.0), ..default() }).with_children(|r| {
        labelled(r, theme, button(Press::Page(-1), Look::Button, false), "<", 48.0);
        labelled(r, theme, button(Press::Page(1), Look::Button, false), ">", 48.0);
        r.spawn((DevHint, text(format!("Page {} of {}. Wheel or the arrows turn pages.", page + 1, pages(shown.len())), sizes::SMALL, colors::TEXT)));
    });
}

fn npcs_tab(c: &mut ChildSpawnerCommands, theme: &Theme, npcs: &NpcBook) {
    c.spawn(text("Click a person to have them stand in front of you and follow you.", sizes::SMALL, colors::MUTED));
    c.spawn(Node { display: Display::Grid, grid_template_columns: RepeatedGridTrack::px(3, 345.0), column_gap: Val::Px(6.0), row_gap: Val::Px(6.0), ..default() }).with_children(|g| {
        for (k, kind) in npcs.kinds.iter().enumerate() {
            let label = if kind.title.is_empty() { kind.name.clone() } else { format!("{} · {}", kind.name, kind.title) };
            labelled(g, theme, button(Press::Npc(k), Look::Button, false), &label, 345.0);
        }
    });
}

/// The ground a few blocks ahead of `feet` along `forward`, and the yaw that
/// faces back at you.
fn spot_ahead(world: &crate::world::World, blocks: &crate::blocks::Blocks, feet: Vec3, forward: Vec3) -> (Vec3, f32) {
    let fwd = Vec3::new(forward.x, 0.0, forward.z).normalize_or(Vec3::NEG_Z);
    let at = feet + fwd * SPAWN_AHEAD;
    let (x, z) = (at.x.floor() as i32, at.z.floor() as i32);
    let y = crate::creatures::ground_near(world, blocks, x, z, at.y as i32 + 6, at.y as i32 - 8, false).map_or(at.y, |y| y as f32);
    (Vec3::new(x as f32 + 0.5, y, z as f32 + 0.5), crate::npc::yaw_of(-fwd))
}

/// One labelled group of spawn buttons in the Creatures tab.
fn spawn_group(c: &mut ChildSpawnerCommands, theme: &Theme, heading: &str, buttons: Vec<(Press, String)>) {
    if buttons.is_empty() {
        return;
    }
    c.spawn((theme.bold(sizes::BODY), Text::new(heading), TextColor(colors::HEADING)));
    c.spawn(Node { display: Display::Grid, grid_template_columns: RepeatedGridTrack::px(5, 205.0), column_gap: Val::Px(4.0), row_gap: Val::Px(4.0), ..default() }).with_children(|g| {
        for (press, label) in buttons {
            labelled(g, theme, button(press, Look::Button, false), &label, 205.0);
        }
    });
}

fn creatures_tab(c: &mut ChildSpawnerCommands, theme: &Theme, creatures: Option<&Kinds>, foes: &FoeBook, spiders: &crate::spider::SpiderBook) {
    c.spawn(text("Click one to put it a few blocks in front of you.", sizes::SMALL, colors::MUTED));
    let list = creatures.map_or(&[][..], |k| &k.list[..]);
    let of = |want: &dyn Fn(Temper) -> bool| list.iter().enumerate().filter(|(_, k)| want(k.temper)).map(|(i, k)| (Press::Creature(i), k.title.clone())).collect::<Vec<_>>();
    spawn_group(c, theme, "Animals", of(&|t| matches!(t, Temper::Skittish | Temper::Neutral)));
    spawn_group(c, theme, "Hunters and spirits", of(&|t| matches!(t, Temper::Hostile | Temper::Spirit)));
    spawn_group(c, theme, "Critters", of(&|t| t == Temper::Critter));
    let (bosses, rest): (Vec<_>, Vec<_>) = foes.kinds.iter().enumerate().partition(|(_, k)| k.boss.is_some());
    spawn_group(c, theme, "Foes", rest.into_iter().map(|(i, k)| (Press::Foe(i), k.title.clone())).collect());
    spawn_group(c, theme, "Bosses", bosses.into_iter().map(|(i, k)| (Press::Foe(i), k.title.clone())).collect());
    spawn_group(c, theme, "Giants", vec![(Press::Worm(0), "Giant worm".to_string()), (Press::Worm(crate::worm::rules::ICE_WORM), "Ice worm".to_string()), (Press::Watchers, "Watcher angels".to_string()), (Press::Bats("spirit_bat"), "Spirit bats".to_string()), (Press::Bats("night_bat"), "Night bat".to_string()), (Press::Bats("spirit_night_bat"), "Spirit night bat".to_string()), (Press::Fish, "Flying fish".to_string()), (Press::Serpent, "Bone serpent".to_string()), (Press::Tensillator, "Tensillator".to_string()), (Press::Gorilla, "Jungle gorilla".to_string()), (Press::GhostShip("ghost_ship"), "Ghost ship".to_string()), (Press::GhostShip("legendary_ghost_ship"), "Legendary ghost ship".to_string())]);
    spawn_group(c, theme, "Climbers", spiders.0.kinds.iter().enumerate().map(|(i, k)| (Press::Spider(i), k.title.clone())).collect());
    spawn_group(c, theme, "Casters", vec![(Press::Wizard, "Eyeball wizard".to_string()), (Press::Mermaid, "Mermaid".to_string())]);
}

fn world_tab(c: &mut ChildSpawnerCommands, theme: &Theme, seasons: &Seasons, clock: &WorldClock) {
    let now = seasons.at(clock).current;
    c.spawn(text("Season: jumps ahead to the first day of the one you pick (time of day stays).", sizes::SMALL, colors::MUTED));
    c.spawn(Node { align_items: AlignItems::Center, column_gap: Val::Px(4.0), ..default() }).with_children(|r| {
        for (k, s) in seasons.list.iter().enumerate() {
            labelled(r, theme, button(Press::Season(k), Look::Button, k == now), &s.title, 130.0);
        }
    });
    c.spawn(text("Build house: a plank cube with a door facing you and a torch inside, a few blocks ahead.", sizes::SMALL, colors::MUTED));
    labelled(c, theme, button(Press::House, Look::Button, false), "Build house", 200.0);
    c.spawn(text("Skip tutorial: finishes the guide up to the mossy stones (camp, stations, Bram, flags). Next is the astral plane.", sizes::SMALL, colors::MUTED));
    labelled(c, theme, button(Press::SkipTutorial, Look::Button, false), "Skip tutorial", 200.0);
}

/// What Skip tutorial changes besides the urns and the world.
#[derive(bevy::ecs::system::SystemParam)]
pub(super) struct Skip<'w, 's> {
    story: ResMut<'w, crate::cutscene::Story>,
    camp: ResMut<'w, crate::survival::camp::Camp>,
    homes: ResMut<'w, crate::npc::homes::Homes>,
    guide: Res<'w, crate::guide::GuideBook>,
    places: Res<'w, crate::cutscene::Places>,
    waypoints: ResMut<'w, crate::map::Waypoints>,
    people: Query<'w, 's, &'static crate::npc::Npc>,
}

/// The stations the guide has you make and set down, before the astral plane (the crafting mat is carried, `roll`).
const TUTORIAL_STATIONS: [&str; 3] = ["carpentry_bench", "map_table", "cooking_pot"];

/// Finish the guide up to and including the mossy stones step (`guide::rules::WALK_UNTIL`), as if
/// played: the opening and every step's cutscene count as played, the bedroll is laid out ahead of
/// you (unless it is already), the stations it has you make stand by it, a campfire burns beside it,
/// Brindlespheimer is met and his stones are marked, and Bram heads for the ancestral urn to live there.
fn skip_tutorial(
    skip: &mut Skip,
    world: &mut crate::world::World,
    blocks: &crate::blocks::Blocks,
    urns: &mut Urns,
    npcs: &NpcBook,
    feet: Vec3,
    forward: Vec3,
) {
    use crate::guide::rules;
    let story = &mut *skip.story;
    for step in &skip.guide.0.steps {
        story.flags.insert(rules::flag(&step.id));
        if let Some(c) = &step.cutscene {
            story.played.insert(c.clone());
        }
        if step.id == rules::WALK_UNTIL {
            break;
        }
    }
    for f in [rules::ON, "met_bram", "world_begun", crate::map::SHOW_GATE, crate::map::GATE_SHOWN, "met_brindlespheimer", crate::survival::camp::SLEPT, super::roll::FLAG] {
        story.flags.insert(f.to_string());
    }
    for c in ["C01", "G_maptable", "C03"] {
        story.played.insert(c.to_string());
    }
    for m in ["bram", "brindlespheimer"] {
        story.met.insert(m.to_string());
    }
    for m in ["rough_axe", "campfire", "wood_slats"] {
        story.made.insert(m.to_string());
    }
    if !story.clues.iter().any(|c| c == "rotting_gate_east") {
        story.clues.push("rotting_gate_east".to_string());
    }
    if let Some(stones) = skip.places.0.get("stones").copied()
        && !skip.waypoints.list.iter().any(|w| w.icon == crate::map::Icon::Dungeon && Vec2::new(w.pos[0] - stones.x, w.pos[2] - stones.z).length() < 8.0)
    {
        skip.waypoints.list.push(crate::map::Waypoint { name: "The mossy stones".into(), pos: stones.to_array(), icon: crate::map::Icon::Dungeon });
    }

    // Camp: the bedroll a few blocks ahead (the ancestral urn stands by it).
    let flat = Vec3::new(forward.x, 0.0, forward.z).normalize_or(Vec3::Z);
    let bed = *skip.camp.bedroll.get_or_insert_with(|| {
        let at = super::ground(world, blocks, feet + flat * 4.0);
        crate::survival::camp::Bedroll { pos: (at.x.round(), at.y, at.z.round()), along_x: flat.x.abs() > flat.z.abs() }
    });
    let (along, side) = if bed.along_x { (Vec3::X, Vec3::Z) } else { (Vec3::Z, Vec3::X) };
    // The ancestral urn and its stations are on the -side; these go on the other.
    for (k, name) in TUTORIAL_STATIONS.iter().enumerate() {
        if urns.stations.iter().any(|s| s.kind == *name) {
            continue;
        }
        let spot = bed.center() + side * 3.0 + along * (k as f32 - 1.5) * 2.6;
        let at = super::ground(world, blocks, spot);
        urns.stations.push(super::SetDown { kind: name.to_string(), pos: (at.x, at.y, at.z), turns: u8::from(bed.along_x) * 2, carried: false });
    }
    // The campfire, at the foot of the bedroll.
    if let Some(fire) = blocks.registry.id("campfire") {
        let at = super::ground(world, blocks, bed.center() + along * 2.5);
        let cell = BlockPos::new(at.x.floor() as i32, at.y.floor() as i32, at.z.floor() as i32);
        let free = world.block(cell).is_some_and(|b| b == BlockId::AIR || blocks.registry.get(b).shape.is_detail());
        if free {
            world.set_block(cell, fire);
        }
    }

    // Bram: walking with you, he heads home by himself now the stones step is done; otherwise he turns up there.
    let bram = npcs.kinds.iter().position(|k| k.dialogue == crate::npc::homes::GUIDE);
    if let Some(b) = bram
        && !skip.people.iter().any(|n| n.kind == b)
    {
        skip.homes.waiting.entry(crate::npc::homes::GUIDE.to_string()).or_default();
    }
}

/// What goes in one cell of the dev house.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    Wall,
    Air,
    Door,
    Torch,
}

/// Inside size of the dev house (x, y, z): `guide::rules::HOME_MIN`, so it counts as a home.
const HOUSE_INSIDE: IVec3 = IVec3::new(5, 3, 5);
/// Blocks between your feet and the house's front wall.
const HOUSE_GAP: i32 = 2;

/// The dev house's cells, relative to the cell at your feet, for someone looking
/// along `forward` (snapped to x or z): floor one below your feet, walls and roof
/// of planks, everything inside cleared, a two-high door in the middle of the
/// wall facing you and a torch on the floor at the back. Pure.
fn house_cells(forward: Vec3) -> Vec<(IVec3, Part)> {
    let (w, h, d) = (HOUSE_INSIDE.x + 2, HOUSE_INSIDE.y + 2, HOUSE_INSIDE.z + 2);
    // "ahead" and "right" as whole-block steps.
    let ahead = if forward.x.abs() > forward.z.abs() { IVec3::new(forward.x.signum() as i32, 0, 0) } else { IVec3::new(0, 0, if forward.z < 0.0 { -1 } else { 1 }) };
    let right = IVec3::new(-ahead.z, 0, ahead.x);
    let mid = w / 2;
    let mut cells = Vec::with_capacity((w * h * d) as usize);
    for a in 0..d {
        for s in 0..w {
            for y in 0..h {
                let edge = a == 0 || a == d - 1 || s == 0 || s == w - 1 || y == 0 || y == h - 1;
                let part = if a == 0 && s == mid && (y == 1 || y == 2) {
                    Part::Door
                } else if a == d - 2 && s == mid && y == 1 {
                    Part::Torch
                } else if edge {
                    Part::Wall
                } else {
                    Part::Air
                };
                let at = ahead * (HOUSE_GAP + 1 + a) + right * (s - mid) + IVec3::Y * (y - 1);
                cells.push((at, part));
            }
        }
    }
    cells
}

/// Build the dev house in front of `feet`. Walls first, then the door and torch,
/// so they have something to stand against. Errs with the name of a missing block.
fn build_house(world: &mut crate::world::World, blocks: &crate::blocks::Blocks, feet: Vec3, forward: Vec3) -> Result<(), &'static str> {
    let id = |name: &'static str| blocks.registry.id(name).ok_or(name);
    let (wall, door, torch) = (id("planks")?, id("wooden_door")?, id("torch")?);
    let base = BlockPos::from_world(feet.to_array());
    let cells = house_cells(forward);
    for pass in [Part::Wall, Part::Air, Part::Door, Part::Torch] {
        for &(at, part) in cells.iter().filter(|c| c.1 == pass) {
            let b = match part {
                Part::Wall => wall,
                Part::Air => BlockId::AIR,
                Part::Door => door,
                Part::Torch => torch,
            };
            world.set_block(BlockPos::new(base.x + at.x, base.y + at.y, base.z + at.z), b);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn house_is_a_closed_cube_with_a_door_toward_you() {
        let cells = house_cells(Vec3::NEG_Z);
        let n = |p: Part| cells.iter().filter(|c| c.1 == p).count();
        let (w, h, d) = (HOUSE_INSIDE.x + 2, HOUSE_INSIDE.y + 2, HOUSE_INSIDE.z + 2);
        assert_eq!(cells.len() as i32, w * h * d);
        assert_eq!(n(Part::Door), 2);
        assert_eq!(n(Part::Torch), 1);
        assert_eq!(n(Part::Air) + 1, (HOUSE_INSIDE.x * HOUSE_INSIDE.y * HOUSE_INSIDE.z) as usize);
        // The door is in the near wall, straight ahead, at foot and head height.
        for (at, _) in cells.iter().filter(|c| c.1 == Part::Door) {
            assert_eq!((at.x, at.z), (0, -(HOUSE_GAP + 1)));
            assert!(at.y == 0 || at.y == 1);
        }
        // Floor sits one below your feet.
        assert_eq!(cells.iter().map(|c| c.0.y).min(), Some(-1));
    }

    #[test]
    fn house_turns_with_the_view() {
        let east = house_cells(Vec3::X);
        let door = east.iter().find(|c| c.1 == Part::Door).unwrap().0;
        assert_eq!((door.x, door.z), (HOUSE_GAP + 1, 0));
    }
}

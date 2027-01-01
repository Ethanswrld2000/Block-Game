//! The story: beats (`assets/data/story.ron`, pure rules in `beats`) that start
//! cutscenes when their conditions hold, and the journal (J, the inventory's Journal tab)
//! listing the clues found. Progress lives in `cutscene::Story` (`story.ron`).

pub mod beats;
pub mod tracker;

use std::collections::BTreeSet;

use bevy::prelude::*;

use crate::camera::{FlyCamera, Menus};
use crate::cutscene::{Places, Playing, StartCutscene, Story};
use crate::inventory::ui::{InvScreen, JournalArea, Tab};
use crate::inventory::Inventory;
use crate::items::Items;
use crate::npc::{talk::Talk, Npc, NpcBook};
use crate::player::Player;
use crate::book::{ink, Book, BookLook, INK_FAINT};
use crate::theme::{sizes, NoShadow, Theme};
use beats::StoryData;

pub struct StoryPlugin;

impl Plugin for StoryPlugin {
    fn build(&self, app: &mut App) {
        let data = beats::load(include_str!("../../../../assets/data/story.ron")).unwrap_or_else(|e| panic!("story.ron: {e}"));
        app.insert_resource(StoryBook(data))
            .init_resource::<Journal>()
            .add_systems(crate::menu::GameStartup, (spawn_journal, tracker::spawn_tracker))
            .add_systems(crate::menu::GameUpdate, (note, check_beats, track_clicks, journal, tracker::update_tracker).chain().after(crate::npc::talk::TalkSet));
    }
}

#[derive(Resource)]
pub struct StoryBook(pub StoryData);

/// `Npc.post` of a prisoner on the astral islands (not saved; it goes with the visit, `astral`).
pub const PRISON_POST: u64 = u64::MAX - 3;
/// How often beats are checked (seconds).
const CHECK_EVERY: f32 = 0.5;

/// Remembers who you've met, when things first came true, and the telescope.
#[allow(clippy::too_many_arguments)]
fn note(
    mut story: ResMut<Story>,
    book: Res<StoryBook>,
    talk: Res<Talk>,
    npc_book: Res<NpcBook>,
    npcs: Query<&Npc>,
    clock: Res<crate::clock::WorldClock>,
    urns: Res<crate::station::Urns>,
    scope: Option<Res<crate::station::telescope::Scope>>,
) {
    if let Some(k) = talk.with().and_then(|e| npcs.get(e).ok()).and_then(|n| npc_book.kinds.get(n.kind))
        && !story.met.contains(&k.dialogue)
    {
        story.met.insert(k.dialogue.clone());
    }
    if scope.is_some_and(|s| s.open) && !story.flags.contains("used_telescope") {
        story.flags.insert("used_telescope".into());
    }
    let keys = book.0.dated();
    let (flags, played) = (story.flags.clone(), story.played.clone());
    beats::note_days(&mut story.when, &keys, clock.day, |k| beats::key_true(k, &flags, &played, |s| urns.has(s)));
}

/// Starts the first beat whose conditions hold (when nothing else is going on).
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn check_beats(
    time: Res<Time<Real>>,
    mut timer: Local<f32>,
    book: Res<StoryBook>,
    story: Res<Story>,
    playing: Res<Playing>,
    (player, talk, menus, places): (Res<Player>, Res<Talk>, Res<Menus>, Res<Places>),
    (npc_book, npcs): (Res<NpcBook>, Query<(&Transform, &Npc), Without<FlyCamera>>),
    (world, blocks, clock, survival): (Res<crate::world::World>, Res<crate::blocks::Blocks>, Res<crate::clock::WorldClock>, Res<crate::survival::Survival>),
    (urns, inv, items, below, encounters): (Res<crate::station::Urns>, Res<Inventory>, Res<Items>, Option<Res<crate::delve::Below>>, Res<crate::encounter::Encounters>),
    mut start: MessageWriter<StartCutscene>,
) {
    *timer -= time.delta_secs();
    if *timer > 0.0 {
        return;
    }
    *timer = CHECK_EVERY;
    if playing.busy() || !player.ready || talk.active() || menus.open || menus.still || survival.dead_for.is_some() {
        return;
    }
    let mut f = beats::Facts {
        day: clock.day,
        met: Some(&story.met),
        played: Some(&story.played),
        when: Some(&story.when),
        ..Default::default()
    };
    f.base.player = player.pos;
    f.base.npcs = crate::cutscene::sight(&player, &npc_book, npcs.iter(), &world, &blocks);
    f.base.places = places.0.clone();
    f.base.cleared = Some(&encounters.cleared);
    f.base.boss = below.as_ref().map_or(0, |b| b.chain_cleared());
    f.base.made = Some(&story.made);
    f.base.placed = Some(&story.placed);
    f.base.hour = clock.hour();
    f.base.flags = Some(&story.flags);
    // Urns you have: carried, set down, or growing.
    f.urns = urns.placed.keys().chain(urns.progress.keys()).cloned().collect();
    for p in &inv.pockets.items {
        if let Some(n) = items.get(p.stack.item).name.strip_suffix("_urn") {
            f.urns.insert(n.to_string());
        }
    }
    f.steps = book.0.steps().into_iter().filter(|s| urns.has(s)).collect();
    f.recruited = npcs
        .iter()
        .filter(|(_, n)| n.flags.contains(crate::npc::RECRUITED))
        .filter_map(|(_, n)| npc_book.kinds.get(n.kind).map(|k| k.dialogue.clone()))
        .collect::<BTreeSet<_>>();
    if let Some(b) = beats::next(&book.0.beats, &f) {
        info!("story beat {} -> {}", b.id, b.play);
        start.write(StartCutscene(b.play.clone()));
    }
}

// ---- The journal ----

/// The main quest's journal entry (title, text): only the step under way, with how far
/// along the quest it is. Finished steps aren't listed. None before the opening and once
/// every step is done.
pub fn quest_entry(data: &crate::guide::rules::GuideData, flags: &BTreeSet<String>) -> Option<(String, String)> {
    let q = tracker::quests(data, flags).into_iter().find(|q| q.id == tracker::MAIN)?;
    Some((format!("{}: {}", q.name, q.step), format!("{}\n\nStep {} of {}", q.text, q.at, q.of)))
}

/// The journal: the clues found so far, in a `crate::book` you page through, on the
/// inventory's Journal tab (J opens it there; `inventory::ui` handles the key).
#[derive(Resource, Default)]
pub struct Journal {
    pub open: bool,
    shown: usize,
    /// Whether the main quest was tracked when the pages were last filled.
    tracking: bool,
}

#[derive(Component)]
struct JournalUi;

/// A quest's Track / Tracked button on a journal page.
#[derive(Component)]
struct TrackButton(&'static str);

/// Rough size of a page in characters, to split the clues into pages.
const JOURNAL_PAGE: usize = 520;

fn spawn_journal(mut commands: Commands) {
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            Visibility::Hidden,
            GlobalZIndex(25),
            JournalUi,
        ))
        .with_children(|root| {
            crate::book::build(root, BookLook { sides: 2, page: Vec2::new(330.0, 430.0), wheel: true }, ());
        });
}

/// Shown over the Journal tab's area while that tab is open (`BLOCKGAME_JOURNAL=1`, `=all` for
/// every clue, opens it for screenshots); the clues are listed in the order found.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn journal(
    mut commands: Commands,
    mut j: ResMut<Journal>,
    story: Res<Story>,
    data: Res<StoryBook>,
    theme: Res<Theme>,
    screen: Res<InvScreen>,
    area: Query<(&ComputedNode, &UiGlobalTransform), With<JournalArea>>,
    ui: Single<(&mut Node, &mut Visibility, &Children), With<JournalUi>>,
    mut books: Query<&mut Book>,
    guide: Res<crate::guide::GuideBook>,
) {
    let rect = area.iter().next().map(|(c, tf)| {
        let k = c.inverse_scale_factor();
        Rect::from_center_size(tf.translation * k, c.size() * k)
    });
    let rect = rect.filter(|r| r.width() > 10.0);
    let open = screen.open && screen.tab == Tab::Journal && rect.is_some();
    if open && !j.open {
        // Newly opened: start at the last page written.
        j.shown = usize::MAX;
    }
    j.open = open;
    let (mut node, mut vis, kids) = ui.into_inner();
    let want = if open { Visibility::Inherited } else { Visibility::Hidden };
    if *vis != want {
        *vis = want;
    }
    if let Some(r) = rect.filter(|_| open) {
        node.left = Val::Px(r.min.x);
        node.top = Val::Px(r.min.y);
        node.width = Val::Px(r.width());
        node.height = Val::Px(r.height());
    }
    let Some(book_e) = kids.iter().find(|e| books.contains(*e)) else { return };
    let Ok(mut book) = books.get_mut(book_e) else { return };
    if !j.open {
        return;
    }
    // The clues, split into pages by how much they say.
    // `BLOCKGAME_JOURNAL=all` shows every clue (screenshots).
    let all: Vec<String> = if std::env::var("BLOCKGAME_JOURNAL").is_ok_and(|v| v == "all") { data.0.clues.keys().cloned().collect() } else { story.clues.clone() };
    let mut clues: Vec<(String, String)> = all.iter().map(|id| data.0.clues.get(id).map_or((id.clone(), String::new()), |c| (c.title.clone(), c.text.clone()))).collect();
    // The main quest's step under way comes first, then the clues.
    let quest = quest_entry(&guide.0, &story.flags);
    let progress = crate::guide::rules::current(&guide.0, &story.flags).map_or(usize::MAX, |(i, _)| i);
    let has_quest = quest.is_some();
    if let Some(q) = quest {
        clues.insert(0, q);
    }
    let tracking = tracker::is_tracked(&story.flags, tracker::MAIN);
    if j.tracking != tracking {
        // Only the button changes: stay on this page.
        j.tracking = tracking;
        book.refill();
    }
    let costs: Vec<usize> = clues.iter().map(|(t, b)| 80 + t.len() + b.len()).collect();
    let pages = crate::book::paginate(&costs, JOURNAL_PAGE);
    book.set_pages(pages.len().max(1));
    let written = all.len() + progress.wrapping_mul(1000);
    if j.shown != written {
        // Newly opened, a clue found or a step done: open at the last page written.
        j.shown = written;
        book.open_at(usize::MAX);
        book.refill();
    }
    if !book.take_refill() {
        return;
    }
    for (page_e, n) in book.shown() {
        commands.entity(page_e).despawn_related::<Children>();
        commands.entity(page_e).with_children(|l| {
            if n == 0 {
                l.spawn((theme.bold(sizes::TITLE), Text::new("Journal"), TextColor(crate::book::INK), NoShadow));
                if clues.is_empty() {
                    l.spawn(ink("Nothing written down yet.", sizes::BODY, INK_FAINT));
                }
            }
            let range = pages.get(n).cloned().unwrap_or(0..0);
            for (k, (title, body)) in clues[range.clone()].iter().enumerate() {
                let is_quest = has_quest && range.start + k == 0;
                l.spawn(Node { flex_direction: FlexDirection::Column, row_gap: Val::Px(4.0), margin: UiRect::bottom(Val::Px(8.0)), ..default() }).with_children(|c| {
                    c.spawn((theme.bold(sizes::LABEL), Text::new(title.clone()), TextColor(crate::book::INK), NoShadow));
                    if is_quest {
                        let label = if tracking { "Tracked" } else { "Track" };
                        c.spawn((
                            TrackButton(tracker::MAIN),
                            Node { padding: UiRect::axes(Val::Px(10.0), Val::Px(3.0)), align_self: AlignSelf::Start, ..default() },
                            theme.skin(if tracking { "button_down" } else { "button" }),
                        ))
                        .with_children(|b| {
                            b.spawn(crate::theme::text(label, sizes::SMALL, if tracking { crate::theme::colors::GOOD } else { crate::theme::colors::TEXT }));
                        });
                    }
                    c.spawn(ink(body.clone(), sizes::BODY, INK_FAINT));
                });
            }
        });
    }
}

/// Clicking a quest's Track button in the open journal turns tracking it on or off.
fn track_clicks(
    j: Res<Journal>,
    mouse: Res<ButtonInput<MouseButton>>,
    window: Single<&Window, With<bevy::window::PrimaryWindow>>,
    buttons: Query<(&TrackButton, &ComputedNode, &UiGlobalTransform)>,
    mut story: ResMut<Story>,
) {
    if !j.open || !mouse.just_pressed(MouseButton::Left) {
        return;
    }
    let Some(c) = window.physical_cursor_position() else { return };
    if let Some((b, _, _)) = buttons.iter().find(|(_, n, t)| n.contains_point(**t, c)) {
        tracker::toggle(&mut story.flags, b.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cutscene::script::{self, Runner, Status, Step};
    use crate::encounter::rules;

    /// The raid: C11 plays, ends on encounter raid_camp, which drops court soldiers from
    /// an airship; beating them all plays C12, which buries Bram and burns Sporrow.
    #[test]
    fn the_raid_runs_start_to_finish() {
        let data = beats::load(include_str!("../../../../assets/data/story.ron")).unwrap();
        let scenes = script::load(include_str!("../../../../assets/data/cutscenes.ron")).unwrap();
        let encounters = rules::load(include_str!("../../../../assets/data/encounters.ron")).unwrap();
        // The night after Messler's story, at camp.
        let played: BTreeSet<String> = ["C10".to_string()].into();
        let mut f = beats::Facts { day: 4, played: Some(&played), ..Default::default() };
        f.base.hour = 22.0;
        f.base.places.insert("camp".into(), Vec3::ZERO);
        f.base.player = Vec3::new(2.0, 0.0, 0.0);
        assert_eq!(beats::next(&data.beats, &f).map(|b| b.play.as_str()), Some("C11"));
        // C11 runs to its encounter and waits there.
        let c11 = scenes.iter().find(|c| c.id == "C11").unwrap();
        let mut r = Runner::default();
        let mut started = Vec::new();
        let said = Status { line_said: true, arrived: true, cleared: false };
        for _ in 0..100 {
            started.extend(r.tick(&c11.steps, 0.5, said));
        }
        let fight = started.iter().find_map(|&i| if let Step::Encounter(id) = &c11.steps[i] { Some(id.clone()) } else { None }).expect("C11 starts an encounter");
        assert_eq!(fight, "raid_camp");
        assert!(!r.over(&c11.steps), "waits for the fight");
        // The encounter: an airship comes down, court soldiers drop, all fall.
        let def = encounters.iter().find(|d| d.id == fight).unwrap();
        assert!(matches!(def.from, rules::From::Airship(_)));
        assert!(def.foes.iter().all(|(k, _)| k == "court_soldier"));
        let foes = include_str!("../../../../assets/data/foes.ron");
        assert!(foes.contains("name: \"court_soldier\"") && foes.contains("close: Some("), "soldiers shoot and cut");
        let mut run = rules::Running::start(def, [0.0; 3]);
        assert_eq!(run.tick(0.1, true), Some(rules::Go::Ship));
        let mut spawned = false;
        for _ in 0..100 {
            spawned |= run.tick(0.1, true) == Some(rules::Go::Spawn);
        }
        assert!(spawned);
        assert!(run.slain(run.total), "all beaten");
        // C11 ends; C12 follows.
        r.tick(&c11.steps, 0.1, Status { cleared: true, ..said });
        assert!(r.over(&c11.steps));
        let next = def.then.cutscene.clone().expect("C12 follows");
        let c12 = scenes.iter().find(|c| c.id == next).unwrap();
        let mut r = Runner::default();
        let mut done = Vec::new();
        for _ in 0..200 {
            done.extend(r.tick(&c12.steps, 0.5, said));
        }
        assert!(r.over(&c12.steps));
        let did = |want: &dyn Fn(&Step) -> bool| done.iter().any(|&i| want(&c12.steps[i]));
        assert!(did(&|s| matches!(s, Step::Remove(a) if a == "bram")), "Bram leaves the ancestral urn");
        assert!(did(&|s| matches!(s, Step::Place(_, b) if b == "grave")), "his grave");
        assert!(did(&|s| matches!(s, Step::Swap { to, .. } if to == "burnt_stem")) && did(&|s| matches!(s, Step::Swap { to, .. } if to == "burnt_cap")), "Sporrow burnt");
        let blocks = include_str!("../../../../assets/data/blocks.ron");
        for b in ["burnt_stem", "burnt_cap", "grave"] {
            assert!(blocks.contains(&format!("name: \"{b}\"")), "no block {b}");
        }
    }

    #[test]
    fn the_journal_shows_only_the_main_quest_step_under_way() {
        let data = crate::guide::rules::load(include_str!("../../../../assets/data/guide.ron")).unwrap();
        let mut flags = BTreeSet::new();
        assert!(quest_entry(&data, &flags).is_none(), "nothing before the opening");
        flags.insert("guide_on".to_string());
        let (title, body) = quest_entry(&data, &flags).unwrap();
        assert_eq!(title, format!("Main quest: {}", data.steps[0].title));
        assert!(body.ends_with(&format!("Step 1 of {}", data.steps.len())));
        flags.insert(crate::guide::rules::flag(&data.steps[0].id));
        let (title, _) = quest_entry(&data, &flags).unwrap();
        assert_eq!(title, format!("Main quest: {}", data.steps[1].title), "done steps aren't listed");
        flags.insert("guide_done".to_string());
        assert!(quest_entry(&data, &flags).is_none());
    }


}

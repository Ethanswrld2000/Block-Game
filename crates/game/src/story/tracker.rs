//! Trackable quests: the journal lists them (only the main quest for now) with a
//! Track button, and the tracked one's current objective shows in a small panel on
//! the right of the screen (in `hud::TopRight`, under the weather). Tracking is on by
//! default; turning it off sets story flag `untracked:<id>` (saved in `story.ron`).

use std::collections::BTreeSet;

use bevy::prelude::*;

use crate::camera::Menus;
use crate::cutscene::{Playing, Story};
use crate::guide::rules::{self, GuideData};
use crate::npc::talk::Talk;
use crate::theme::{self, colors, sizes, Theme};

/// The main quest's id.
pub const MAIN: &str = "main";
/// Width of the tracker panel's text (points).
const WIDTH: f32 = 250.0;

/// A quest as the journal and the tracker show it.
#[derive(Clone, Debug, PartialEq)]
pub struct Quest {
    pub id: &'static str,
    pub name: &'static str,
    /// The objective under way.
    pub step: String,
    pub text: String,
    /// Step number (from 1) and how many there are.
    pub at: usize,
    pub of: usize,
}

/// The story flag that turns tracking a quest off.
pub fn untracked_flag(id: &str) -> String {
    format!("untracked:{id}")
}

pub fn is_tracked(flags: &BTreeSet<String>, id: &str) -> bool {
    !flags.contains(&untracked_flag(id))
}

/// The quests under way, in journal order: only the main quest for now (none before
/// the opening or once every step is done).
pub fn quests(data: &GuideData, flags: &BTreeSet<String>) -> Vec<Quest> {
    if !flags.contains(rules::ON) || flags.contains(rules::DONE) {
        return Vec::new();
    }
    rules::current(data, flags)
        .map(|(i, s)| Quest { id: MAIN, name: "Main quest", step: s.title.clone(), text: s.text.clone(), at: i + 1, of: data.steps.len() })
        .into_iter()
        .collect()
}

/// The quest shown on screen: the first one being tracked.
pub fn tracked(data: &GuideData, flags: &BTreeSet<String>) -> Option<Quest> {
    quests(data, flags).into_iter().find(|q| is_tracked(flags, q.id))
}

/// Turns tracking a quest on or off.
pub fn toggle(flags: &mut BTreeSet<String>, id: &str) {
    let f = untracked_flag(id);
    if !flags.remove(&f) {
        flags.insert(f);
    }
}

#[derive(Component)]
pub(super) struct TrackerPanel;

#[derive(Component)]
pub(super) struct TrackerName;

#[derive(Component)]
pub(super) struct TrackerStep;

pub(super) fn spawn_tracker(mut commands: Commands, theme: Res<Theme>, top_right: Res<crate::hud::TopRight>) {
    commands
        .spawn((
            Name::new("quest tracker"),
            TrackerPanel,
            ChildOf(top_right.0),
            Node {
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(2.0),
                padding: UiRect::axes(Val::Px(12.0), Val::Px(8.0)),
                align_items: AlignItems::Start,
                max_width: Val::Px(WIDTH + 24.0),
                ..default()
            },
            theme.skin("panel_light"),
            Visibility::Hidden,
            Pickable::IGNORE,
        ))
        .with_children(|col| {
            col.spawn((TrackerName, theme::text("", sizes::SMALL, colors::HEADING)));
            col.spawn((TrackerStep, theme::text("", sizes::BODY, colors::TEXT), Node { max_width: Val::Px(WIDTH), ..default() }));
        });
}

/// Keeps the panel on the tracked quest's objective; hidden with no quest tracked, in
/// menus, talks and cutscenes.
#[allow(clippy::type_complexity)]
pub(super) fn update_tracker(
    story: Res<Story>,
    guide: Res<crate::guide::GuideBook>,
    (menus, talk, playing): (Res<Menus>, Res<Talk>, Res<Playing>),
    mut panel: Single<&mut Visibility, With<TrackerPanel>>,
    mut name: Single<&mut Text, (With<TrackerName>, Without<TrackerStep>)>,
    mut step: Single<&mut Text, (With<TrackerStep>, Without<TrackerName>)>,
) {
    let quest = tracked(&guide.0, &story.flags);
    let show = quest.is_some() && !menus.open && !talk.active() && !playing.active();
    let want = if show { Visibility::Inherited } else { Visibility::Hidden };
    if **panel != want {
        **panel = want;
    }
    let Some(q) = quest else { return };
    let head = format!("{}  ({}/{})", q.name, q.at, q.of);
    if name.0 != head {
        name.0 = head;
    }
    if step.0 != q.step {
        step.0 = q.step;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_main_quest_is_trackable_and_it_starts_tracked() {
        let data = rules::load(include_str!("../../../../assets/data/guide.ron")).unwrap();
        let mut flags = BTreeSet::new();
        assert!(quests(&data, &flags).is_empty(), "nothing before the opening");
        flags.insert(rules::ON.to_string());
        let qs = quests(&data, &flags);
        assert_eq!(qs.len(), 1);
        assert_eq!(qs[0].id, MAIN);
        assert_eq!(qs[0].step, data.steps[0].title);
        assert_eq!((qs[0].at, qs[0].of), (1, data.steps.len()));
        assert_eq!(tracked(&data, &flags).map(|q| q.id), Some(MAIN));
        // The tracker follows the step under way.
        flags.insert(rules::flag(&data.steps[0].id));
        assert_eq!(tracked(&data, &flags).unwrap().step, data.steps[1].title);
        // Untracked: the journal still lists it, the screen doesn't.
        toggle(&mut flags, MAIN);
        assert!(tracked(&data, &flags).is_none());
        assert_eq!(quests(&data, &flags).len(), 1);
        toggle(&mut flags, MAIN);
        assert!(tracked(&data, &flags).is_some());
        flags.insert(rules::DONE.to_string());
        assert!(tracked(&data, &flags).is_none());
    }
}

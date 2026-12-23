//! On-screen notices: the one way to tell the player something that isn't
//! obvious from the world itself (XP gained, a new place, a spell wearing off,
//! "can't do that here"). Write a `Notice` message from anywhere:
//!
//! ```ignore
//! notices.write(Notice::info("Not enough focus"));
//! notices.write(Notice::xp("Found Sporrow", 40.0));
//! notices.write(Notice::place("Swamp", "Spring, day 3"));
//! notices.write(Notice::warn("Dungeons are protected").keyed("ward"));
//! ```
//!
//! Notices stack as slim pills under the compass, newest at the bottom, at most
//! `MOST` at once. One with a `key` replaces the showing notice with the same key
//! instead of stacking (for things that update, like eating). The same text again
//! while it still shows just refreshes it. Rules in `Board` (pure).

use bevy::prelude::*;

use crate::theme::{self, colors, sizes, Theme};

pub struct NoticePlugin;

impl Plugin for NoticePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<Notice>()
            .init_resource::<Board>()
            .add_systems(crate::menu::GamePostStartup, (spawn, samples))
            .add_systems(crate::menu::GameUpdate, (take, show).chain());
    }
}

/// Seconds a notice stays (from its last refresh) before it fades ...
pub const HOLD: f32 = 3.5;
/// ... and how long the fade takes.
pub const FADE: f32 = 0.4;
/// Notices on screen at once; the oldest goes first.
pub const MOST: usize = 4;

/// What kind of thing a notice says; sets its accent colour and icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tone {
    /// Plain information.
    #[default]
    Info,
    /// Something went well (a level, a reward).
    Good,
    /// Can't do that, or danger.
    Warn,
    /// XP gained.
    Xp,
    /// A place reached.
    Place,
}

impl Tone {
    fn accent(self) -> Color {
        match self {
            Tone::Info => colors::MUTED,
            Tone::Good => colors::GOOD,
            Tone::Warn => colors::BAD,
            Tone::Xp => colors::GOLD,
            Tone::Place => colors::HEADING,
        }
    }

    fn icon(self) -> Option<&'static str> {
        match self {
            Tone::Xp => Some("icon_xp"),
            Tone::Good | Tone::Place => Some("icon_star"),
            Tone::Info | Tone::Warn => None,
        }
    }
}

/// Tell the player something.
#[derive(Message, Debug, Clone, PartialEq)]
pub struct Notice {
    /// The main words.
    pub text: String,
    /// Smaller, after the main words (a place's season, "+40 XP").
    pub detail: Option<String>,
    pub tone: Tone,
    /// Replaces a showing notice with the same key instead of stacking.
    pub key: Option<String>,
    /// Seconds it holds before fading (`HOLD` unless set).
    pub hold: f32,
}

impl Notice {
    pub fn new(tone: Tone, text: impl Into<String>) -> Self {
        Self { text: text.into(), detail: None, tone, key: None, hold: HOLD }
    }

    /// Plain information.
    pub fn info(text: impl Into<String>) -> Self {
        Self::new(Tone::Info, text)
    }

    /// Something good happened.
    pub fn good(text: impl Into<String>) -> Self {
        Self::new(Tone::Good, text)
    }

    /// A refusal or a danger.
    pub fn warn(text: impl Into<String>) -> Self {
        Self::new(Tone::Warn, text)
    }

    /// XP gained, and why.
    pub fn xp(why: impl Into<String>, xp: f32) -> Self {
        Self::new(Tone::Xp, why).detail(format!("+{xp:.0} XP"))
    }

    /// A place reached: its name and a line about it.
    pub fn place(name: impl Into<String>, about: impl Into<String>) -> Self {
        Self::new(Tone::Place, name).detail(about)
    }

    /// Adds the smaller words after the main ones.
    pub fn detail(mut self, d: impl Into<String>) -> Self {
        let d = d.into();
        self.detail = (!d.is_empty()).then_some(d);
        self
    }

    /// Replaces any showing notice with this key.
    pub fn keyed(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }

    /// Holds for `secs` before fading.
    pub fn hold(mut self, secs: f32) -> Self {
        self.hold = secs;
        self
    }
}

/// A notice on the board.
#[derive(Debug, Clone, PartialEq)]
pub struct Shown {
    pub id: u64,
    pub notice: Notice,
    /// When it first showed.
    pub born: f32,
    /// When it was last refreshed.
    pub bumped: f32,
    /// Bumped up each time its words change, so the screen redraws them.
    pub version: u32,
}

impl Shown {
    /// 1 while it holds, then down to 0.
    pub fn alpha(&self, now: f32) -> f32 {
        1.0 - ((now - self.bumped - self.notice.hold) / FADE).clamp(0.0, 1.0)
    }
}

/// The notices showing, oldest first.
#[derive(Resource, Debug, Default)]
pub struct Board {
    pub shown: Vec<Shown>,
    next: u64,
    /// Screenshot runs keep notices up.
    pub frozen: bool,
}

impl Board {
    /// Show `n` at `now`.
    pub fn push(&mut self, n: Notice, now: f32) {
        let same = |s: &Shown| s.alpha(now) >= 1.0 && if n.key.is_some() { s.notice.key == n.key } else { s.notice == n };
        if let Some(s) = self.shown.iter_mut().find(|s| same(s)) {
            if s.notice != n {
                s.notice = n;
                s.version += 1;
            }
            s.bumped = now;
            return;
        }
        self.next += 1;
        self.shown.push(Shown { id: self.next, notice: n, born: now, bumped: now, version: 0 });
        while self.shown.len() > MOST {
            self.shown.remove(0);
        }
    }

    /// Drop the notices that have faded off.
    pub fn prune(&mut self, now: f32) {
        if self.frozen {
            return;
        }
        self.shown.retain(|s| s.alpha(now) > 0.0);
    }
}

/// The column the notices stack in, under the compass.
#[derive(Component)]
struct BoardRoot;

/// A notice on screen.
#[derive(Component)]
struct NoticeUi {
    id: u64,
    version: u32,
}

/// Parts that fade with their notice: the frame, accent, icon and words.
#[derive(Component)]
struct Fades;

/// A notice's main words (0) or its detail (1).
#[derive(Component)]
struct Words(u8);

fn spawn(mut commands: Commands) {
    commands.spawn((
        BoardRoot,
        Name::new("notices"),
        Node {
            position_type: PositionType::Absolute,
            top: Val::Percent(27.0),
            width: Val::Percent(100.0),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            row_gap: Val::Px(4.0),
            ..default()
        },
        Pickable::IGNORE,
        GlobalZIndex(4),
    ));
}

/// `BLOCKGAME_NOTICE=1` puts one of each kind up, for screenshots.
fn samples(mut board: ResMut<Board>) {
    if crate::save::screenshot_run() {
        board.frozen = true;
    }
    if std::env::var_os("BLOCKGAME_NOTICE").is_none() {
        return;
    }
    for n in [
        Notice::place("Swamp", "Spring, day 3"),
        Notice::xp("Found the Rotting Gate", 40.0),
        Notice::good("Level 2!").detail("1 ancestral soul to spend (K)"),
        Notice::warn("Dungeons Are Protected From Mining"),
    ] {
        board.push(n, 0.0);
    }
}

fn take(time: Res<Time<Real>>, mut msgs: MessageReader<Notice>, mut board: ResMut<Board>) {
    let now = time.elapsed_secs();
    for n in msgs.read() {
        info!("notice: {}{}", n.text, n.detail.as_ref().map(|d| format!(" ({d})")).unwrap_or_default());
        board.push(n.clone(), now);
    }
    if board.frozen {
        for s in &mut board.shown {
            s.bumped = now;
        }
    }
    board.prune(now);
}

#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn show(
    mut commands: Commands,
    time: Res<Time<Real>>,
    theme: Res<Theme>,
    board: Res<Board>,
    root: Single<Entity, With<BoardRoot>>,
    mut notes: Query<(Entity, &mut NoticeUi, &mut UiTransform)>,
    kids: Query<&Children>,
    mut words: Query<(&Words, &mut Text)>,
    mut images: Query<&mut ImageNode, With<Fades>>,
    mut texts: Query<(&mut TextColor, &mut TextShadow), With<Fades>>,
) {
    let now = time.elapsed_secs();
    for (e, mut ui, _) in &mut notes {
        match board.shown.iter().find(|s| s.id == ui.id) {
            None => commands.entity(e).despawn(),
            // New words: put them in.
            Some(s) if s.version != ui.version => {
                let n = &s.notice;
                let mut has_detail = false;
                for part in kids.iter_descendants(e) {
                    if let Ok((w, mut t)) = words.get_mut(part) {
                        has_detail |= w.0 == 1;
                        let want = if w.0 == 0 { Some(&n.text) } else { n.detail.as_ref() };
                        if let Some(want) = want
                            && t.0 != *want
                        {
                            t.0 = want.clone();
                        }
                    }
                }
                // A detail came or went: build it again.
                if has_detail != n.detail.is_some() {
                    commands.entity(e).despawn_related::<Children>();
                    fill(&mut commands.entity(e), &theme, n);
                }
                ui.version = s.version;
            }
            _ => {}
        }
    }
    for s in &board.shown {
        let Some((e, _, mut tf)) = notes.iter_mut().find(|(_, ui, _)| ui.id == s.id) else {
            spawn_notice(&mut commands, *root, &theme, s);
            continue;
        };
        // Drops in from above in 3 steps, fades in 4 steps and rises as it goes.
        let a = (s.alpha(now) * 4.0).ceil() / 4.0;
        let drop = -8.0 * (1.0 - theme::stepped((now - s.born) / theme::SNAP, 3));
        let lift = -(1.0 - a) * 8.0;
        let want = UiTransform { translation: Val2::px(0.0, drop + lift), ..default() };
        if *tf != want {
            *tf = want;
        }
        for part in std::iter::once(e).chain(kids.iter_descendants(e)) {
            if let Ok(mut img) = images.get_mut(part)
                && img.color.alpha() != a
            {
                img.color.set_alpha(a);
            }
            if let Ok((mut col, mut shadow)) = texts.get_mut(part)
                && col.0.alpha() != a
            {
                col.0.set_alpha(a);
                shadow.color.set_alpha(theme::SHADOW.color.alpha() * a);
            }
        }
    }
}

fn spawn_notice(commands: &mut Commands, root: Entity, theme: &Theme, s: &Shown) {
    let mut e = commands.spawn((
        NoticeUi { id: s.id, version: s.version },
        ChildOf(root),
        Node { align_items: AlignItems::Center, column_gap: Val::Px(8.0), padding: UiRect::new(Val::Px(6.0), Val::Px(12.0), Val::Px(4.0), Val::Px(4.0)), ..default() },
        UiTransform { translation: Val2::px(0.0, -8.0), ..default() },
        theme.skin("panel_light"),
        Fades,
    ));
    fill(&mut e, theme, &s.notice);
}

/// The inside of a notice: accent bar, icon, words, detail.
fn fill(e: &mut EntityCommands, theme: &Theme, n: &Notice) {
    let accent = n.tone.accent();
    e.with_children(|c| {
        c.spawn((Node { width: Val::Px(4.0), align_self: AlignSelf::Stretch, ..default() }, theme.image("white").with_color(accent), Fades));
        if let Some(icon) = n.tone.icon() {
            c.spawn((theme.icon(icon), Fades));
        }
        let main = if matches!(n.tone, Tone::Place | Tone::Good) { theme.bold(sizes::BODY) } else { TextFont { font_size: bevy::text::FontSize::Px(sizes::BODY), ..default() } };
        let main_col = if n.tone == Tone::Place { colors::HEADING } else { colors::TEXT };
        c.spawn((Words(0), Text::new(n.text.clone()), main, TextColor(main_col), theme::SHADOW, Fades));
        if let Some(d) = &n.detail {
            let col = if n.tone == Tone::Xp { colors::GOLD } else { colors::MUTED };
            c.spawn((Words(1), Text::new(d.clone()), TextFont { font_size: bevy::text::FontSize::Px(sizes::SMALL), ..default() }, TextColor(col), theme::SHADOW, Fades));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notices_stack_and_the_oldest_goes_first() {
        let mut b = Board::default();
        for i in 0..(MOST + 2) {
            b.push(Notice::info(format!("note {i}")), 0.0);
        }
        assert_eq!(b.shown.len(), MOST);
        assert_eq!(b.shown[0].notice.text, "note 2");
    }

    #[test]
    fn a_keyed_notice_replaces_the_one_with_its_key() {
        let mut b = Board::default();
        b.push(Notice::info("Eating... 10%").keyed("eat"), 0.0);
        b.push(Notice::info("Something else"), 0.1);
        b.push(Notice::info("Eating... 50%").keyed("eat"), 0.5);
        assert_eq!(b.shown.len(), 2);
        assert_eq!(b.shown[0].notice.text, "Eating... 50%");
        assert_eq!((b.shown[0].version, b.shown[0].bumped), (1, 0.5));
    }

    #[test]
    fn the_same_words_again_refresh_instead_of_stacking() {
        let mut b = Board::default();
        b.push(Notice::warn("Not enough focus"), 0.0);
        b.push(Notice::warn("Not enough focus"), 2.0);
        assert_eq!(b.shown.len(), 1);
        assert_eq!(b.shown[0].version, 0);
        // Once it has started to fade, the same words start a new one.
        b.push(Notice::warn("Not enough focus"), 2.0 + HOLD + FADE * 0.5);
        assert_eq!(b.shown.len(), 2);
    }

    #[test]
    fn notices_fade_after_their_hold() {
        let mut b = Board::default();
        b.push(Notice::info("short").hold(1.0), 0.0);
        b.push(Notice::info("long"), 0.0);
        assert_eq!(b.shown[0].alpha(0.9), 1.0);
        assert!(b.shown[0].alpha(1.0 + FADE * 0.5) < 1.0);
        b.prune(1.0 + FADE + 0.01);
        assert_eq!(b.shown.len(), 1);
        assert_eq!(b.shown[0].notice.text, "long");
        b.prune(HOLD + FADE + 0.01);
        assert!(b.shown.is_empty());
    }

    #[test]
    fn xp_and_place_notices_carry_their_detail() {
        assert_eq!(Notice::xp("Found Sporrow", 40.0).detail.as_deref(), Some("+40 XP"));
        assert_eq!(Notice::place("Swamp", "").detail, None);
    }
}

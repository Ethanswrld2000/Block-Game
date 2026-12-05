//! Settings and the pause menu.
//!
//! Esc opens the menu (Resume, Settings, Save and quit to title); the title screen's
//! Settings button opens the same panel. Settings has tabs: Graphics (preset, view
//! distance, field of view, anti-aliasing, shadows, bloom, clouds), Sound, Controls
//! (mouse speed and rebindable keys, see `controls`) and Game. They are saved to
//! `settings.ron` in the saves folder, so every world shares them.
//! `BLOCKGAME_PAUSE=settings[:graphics|sound|controls|game]` opens the panel in a world,
//! `BLOCKGAME_MENU=settings[:tab]` on the title screen, for screenshots.

use bevy::anti_alias::fxaa::Fxaa;
use bevy::anti_alias::smaa::Smaa;
use bevy::post_process::bloom::Bloom;
use bevy::prelude::*;
use bevy::render::view::Msaa;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::camera::{FlyCamera, Menus};
use crate::controls::{self, Action};
use crate::theme::{colors, sizes, Theme};
use crate::world::ViewDistance;

pub struct SettingsPlugin;

#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct ApplySettings;

impl SettingsPlugin {
    /// Settings are applied in this set (the bench overrides them after it).
    pub const APPLY: ApplySettings = ApplySettings;
}

impl Plugin for SettingsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Settings>()
            .init_resource::<PauseMenu>()
            .add_systems(Startup, (load_settings, spawn_menu).chain())
            // Before other screens see Esc, so closing one of them doesn't also pause;
            // a key being bound is taken before anything else sees it.
            .add_systems(
                PreUpdate,
                (capture_key, open_close.run_if(crate::menu::in_game), title_escape.run_if(not(crate::menu::in_game)))
                    .chain()
                    .after(bevy::input::InputSystems),
            )
            .add_systems(Update, (hover_and_click, refresh, save_settings).chain())
            .add_systems(crate::menu::GameUpdate, apply.in_set(SettingsPlugin::APPLY));
    }
}

/// How edges are smoothed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum AntiAliasing {
    Off,
    /// Multisampling, 4 samples (Bevy's default; what the game always used).
    #[default]
    Msaa4,
    /// Fast approximate: cheap, a little soft.
    Fxaa,
    /// Subpixel morphological: sharper than FXAA, also smooths leaf and texture edges.
    Smaa,
}

impl AntiAliasing {
    const ALL: [AntiAliasing; 4] = [AntiAliasing::Off, AntiAliasing::Fxaa, AntiAliasing::Msaa4, AntiAliasing::Smaa];

    fn name(self) -> &'static str {
        match self {
            AntiAliasing::Off => "off",
            AntiAliasing::Msaa4 => "MSAA 4x",
            AntiAliasing::Fxaa => "FXAA",
            AntiAliasing::Smaa => "SMAA",
        }
    }
}

#[derive(Resource, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Chunks loaded around you.
    pub view_distance: i32,
    /// Multiplies mouse look speed.
    pub sensitivity: f32,
    /// Vertical field of view, degrees.
    pub fov: f32,
    /// 0..1, all sound.
    pub volume: f32,
    /// 0..1, wind, rain and night sounds.
    pub ambience: f32,
    /// 0..1, music.
    pub music: f32,
    /// The F3 overlay at start.
    pub debug_overlay: bool,
    /// 0 off, 1 on (three layers).
    pub clouds: u8,
    /// Temperatures shown in °F (else °C).
    pub fahrenheit: bool,
    pub anti_aliasing: AntiAliasing,
    /// Sun shadows.
    pub shadows: bool,
    /// Glow round bright things.
    pub bloom: bool,
    /// Rebound keys: action -> key name (`controls::to_saved`).
    pub keys: BTreeMap<String, String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            view_distance: 12,
            sensitivity: 1.0,
            fov: 70.0,
            volume: 0.8,
            ambience: 0.7,
            music: 0.6,
            debug_overlay: true,
            clouds: 1,
            fahrenheit: true,
            anti_aliasing: AntiAliasing::Msaa4,
            shadows: true,
            bloom: true,
            keys: BTreeMap::new(),
        }
    }
}

/// Graphics presets: view distance, anti-aliasing, shadows, bloom, clouds.
const PRESETS: [(&str, i32, AntiAliasing, bool, bool, u8); 4] = [
    ("Low", 8, AntiAliasing::Off, false, false, 0),
    ("Medium", 12, AntiAliasing::Msaa4, true, true, 1),
    ("High", 16, AntiAliasing::Smaa, true, true, 1),
    ("Ultra", 24, AntiAliasing::Smaa, true, true, 1),
];

/// The preset the graphics settings match, if any.
fn preset_of(s: &Settings) -> Option<usize> {
    PRESETS.iter().position(|p| (p.1, p.2, p.3, p.4, p.5) == (s.view_distance, s.anti_aliasing, s.shadows, s.bloom, s.clouds))
}

fn use_preset(s: &mut Settings, i: usize) {
    let p = PRESETS[i];
    (s.view_distance, s.anti_aliasing, s.shadows, s.bloom, s.clouds) = (p.1, p.2, p.3, p.4, p.5);
}

/// The settings panel's tabs.
const TABS: [&str; 4] = ["Graphics", "Sound", "Controls", "Game"];

/// One adjustable line in the settings panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Knob {
    Preset,
    ViewDistance,
    Fov,
    AntiAliasing,
    Shadows,
    Bloom,
    Clouds,
    Volume,
    Ambience,
    Music,
    Sensitivity,
    Temperature,
    DebugOverlay,
}

impl Knob {
    const ALL: [Knob; 13] = [
        Knob::Preset,
        Knob::ViewDistance,
        Knob::Fov,
        Knob::AntiAliasing,
        Knob::Shadows,
        Knob::Bloom,
        Knob::Clouds,
        Knob::Volume,
        Knob::Ambience,
        Knob::Music,
        Knob::Sensitivity,
        Knob::Temperature,
        Knob::DebugOverlay,
    ];

    /// Which tab it's on.
    fn tab(self) -> usize {
        match self {
            Knob::Preset | Knob::ViewDistance | Knob::Fov | Knob::AntiAliasing | Knob::Shadows | Knob::Bloom | Knob::Clouds => 0,
            Knob::Volume | Knob::Ambience | Knob::Music => 1,
            Knob::Sensitivity => 2,
            Knob::Temperature | Knob::DebugOverlay => 3,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Knob::Preset => "Preset",
            Knob::ViewDistance => "View distance",
            Knob::Fov => "Field of view",
            Knob::AntiAliasing => "Anti-aliasing",
            Knob::Shadows => "Shadows",
            Knob::Bloom => "Bloom",
            Knob::Clouds => "Clouds",
            Knob::Volume => "Volume",
            Knob::Ambience => "Ambience",
            Knob::Music => "Music",
            Knob::Sensitivity => "Mouse speed",
            Knob::Temperature => "Temperature",
            Knob::DebugOverlay => "Debug overlay (F3)",
        }
    }

    fn value(self, s: &Settings) -> String {
        let on = |b: bool| if b { "on" } else { "off" }.to_string();
        match self {
            Knob::Preset => preset_of(s).map_or("Custom", |i| PRESETS[i].0).into(),
            Knob::ViewDistance => format!("{} chunks", s.view_distance),
            Knob::Fov => format!("{:.0}°", s.fov),
            Knob::AntiAliasing => s.anti_aliasing.name().into(),
            Knob::Shadows => on(s.shadows),
            Knob::Bloom => on(s.bloom),
            Knob::Clouds => on(s.clouds > 0),
            Knob::Volume => format!("{:.0}%", s.volume * 100.0),
            Knob::Ambience => format!("{:.0}%", s.ambience * 100.0),
            Knob::Music => format!("{:.0}%", s.music * 100.0),
            Knob::Sensitivity => format!("{:.0}%", s.sensitivity * 100.0),
            Knob::Temperature => if s.fahrenheit { "°F" } else { "°C" }.into(),
            Knob::DebugOverlay => on(s.debug_overlay),
        }
    }

    fn step(self, s: &mut Settings, dir: f32) {
        let d = dir as i32;
        match self {
            Knob::Preset => {
                let to = match preset_of(s) {
                    Some(i) => (i as i32 + d).clamp(0, PRESETS.len() as i32 - 1) as usize,
                    // From a custom mix, either button goes to the preset nearest in view distance.
                    None => PRESETS.iter().enumerate().min_by_key(|(_, p)| (p.1 - s.view_distance).abs()).map_or(1, |(i, _)| i),
                };
                use_preset(s, to);
            }
            Knob::ViewDistance => s.view_distance = (s.view_distance + 2 * d).clamp(4, 32),
            Knob::Fov => s.fov = (s.fov + 5.0 * dir).clamp(50.0, 110.0),
            Knob::AntiAliasing => {
                let all = AntiAliasing::ALL;
                let i = all.iter().position(|a| *a == s.anti_aliasing).unwrap_or(0) as i32;
                s.anti_aliasing = all[(i + d).clamp(0, all.len() as i32 - 1) as usize];
            }
            Knob::Shadows => s.shadows = !s.shadows,
            Knob::Bloom => s.bloom = !s.bloom,
            Knob::Clouds => s.clouds = (s.clouds as i32 + d).clamp(0, 1) as u8,
            Knob::Volume => s.volume = (s.volume + 0.1 * dir).clamp(0.0, 1.0),
            Knob::Ambience => s.ambience = (s.ambience + 0.1 * dir).clamp(0.0, 1.0),
            Knob::Music => s.music = (s.music + 0.1 * dir).clamp(0.0, 1.0),
            Knob::Sensitivity => s.sensitivity = (s.sensitivity + 0.1 * dir).clamp(0.2, 3.0),
            Knob::Temperature => s.fahrenheit = !s.fahrenheit,
            Knob::DebugOverlay => s.debug_overlay = !s.debug_overlay,
        }
    }
}

/// The temperature unit for display, mirrored from `Settings.fahrenheit` so
/// any text can format a temperature without the resource.
static FAHRENHEIT: AtomicBool = AtomicBool::new(true);

fn unit() -> (bool, char) {
    let f = FAHRENHEIT.load(Ordering::Relaxed);
    (f, if f { 'F' } else { 'C' })
}

/// A temperature (given in °C) in the chosen unit, e.g. "68°F".
pub fn temp(celsius: f32, decimals: usize) -> String {
    let (f, u) = unit();
    let v = if f { celsius * 1.8 + 32.0 } else { celsius };
    format!("{v:.decimals$}°{u}")
}

/// A temperature difference (given in °C) in the chosen unit, e.g. "9°F";
/// `signed` adds a + to positive values.
pub fn temp_diff(celsius: f32, decimals: usize, signed: bool) -> String {
    let (f, u) = unit();
    let v = if f { celsius * 1.8 } else { celsius };
    if signed { format!("{v:+.decimals$}°{u}") } else { format!("{v:.decimals$}°{u}") }
}

/// The pause menu and settings panel.
#[derive(Resource, Default)]
pub struct PauseMenu {
    pub open: bool,
    settings: bool,
    /// Settings tab shown (index into `TABS`).
    tab: usize,
    /// The action waiting for a key press.
    capture: Option<usize>,
    /// Opened from the title screen: Back closes it.
    from_title: bool,
}

impl PauseMenu {
    /// The title screen's Settings button.
    pub fn open_from_title(&mut self) {
        self.open = true;
        self.settings = true;
        self.from_title = true;
        self.capture = None;
    }
}

#[derive(Component, Clone, Copy, PartialEq, Debug)]
enum Button {
    Resume,
    Settings,
    Back,
    Quit,
    Step(usize, i8),
    Tab(usize),
    Bind(usize),
    ResetKeys,
}

#[derive(Component)]
struct MenuRoot;
#[derive(Component)]
struct MainPage;
#[derive(Component)]
struct SettingsPage;
#[derive(Component)]
struct TabPage(usize);
#[derive(Component)]
struct KnobValue(usize);
#[derive(Component)]
struct KeyLabel(usize);

fn settings_file() -> std::path::PathBuf {
    crate::save::saves_root().join("settings.ron")
}

fn tab_named(name: &str) -> usize {
    TABS.iter().position(|t| t.eq_ignore_ascii_case(name)).unwrap_or(0)
}

fn load_settings(mut settings: ResMut<Settings>, mut pause: ResMut<PauseMenu>) {
    if let Ok(text) = std::fs::read_to_string(settings_file()) {
        match ron::from_str::<Settings>(&text) {
            Ok(s) => *settings = s,
            Err(e) => warn!("settings.ron: {e}"),
        }
    }
    controls::set(controls::from_saved(&settings.keys));
    // `BLOCKGAME_MENU=settings[:tab]`: the panel over the title screen.
    if let Ok(v) = std::env::var("BLOCKGAME_MENU")
        && let Some(rest) = v.strip_prefix("settings")
    {
        pause.open_from_title();
        pause.tab = tab_named(rest.trim_start_matches(':'));
    }
}

/// Saves settings.ron whenever settings change (not on the first frame, and not in screenshot runs).
fn save_settings(settings: Res<Settings>, mut first: Local<bool>) {
    let skip = !*first;
    *first = true;
    if skip || !settings.is_changed() || std::env::var_os("BLOCKGAME_SCREENSHOT").is_some() {
        return;
    }
    if let Ok(text) = ron::ser::to_string_pretty(&*settings, ron::ser::PrettyConfig::default())
        && let Err(e) = std::fs::write(settings_file(), text)
    {
        warn!("saving settings.ron: {e}");
    }
}

fn text(s: impl Into<String>, size: f32) -> impl Bundle {
    crate::theme::text(s, size, colors::TEXT)
}

fn button_h(theme: &Theme, kind: Button, label: &str, width: f32, height: f32) -> impl Bundle {
    (
        kind,
        Node { width: Val::Px(width), height: Val::Px(height), justify_content: JustifyContent::Center, align_items: AlignItems::Center, ..default() },
        theme.skin("button"),
        children![text(label.to_string(), sizes::LABEL)],
    )
}

fn button(theme: &Theme, kind: Button, label: &str, width: f32) -> impl Bundle {
    button_h(theme, kind, label, width, 44.0)
}

fn knob_row(p: &mut ChildSpawnerCommands, theme: &Theme, i: usize, k: Knob) {
    p.spawn(Node { width: Val::Px(560.0), align_items: AlignItems::Center, column_gap: Val::Px(10.0), ..default() }).with_children(|row| {
        row.spawn((Node { width: Val::Px(250.0), ..default() }, children![text(k.label(), sizes::LABEL)]));
        row.spawn(button(theme, Button::Step(i, -1), "-", 44.0));
        row.spawn((
            Node { width: Val::Px(160.0), height: Val::Px(40.0), justify_content: JustifyContent::Center, align_items: AlignItems::Center, ..default() },
            theme.skin("inset"),
            children![(KnobValue(i), crate::theme::text("", sizes::LABEL, colors::HEADING))],
        ));
        row.spawn(button(theme, Button::Step(i, 1), "+", 44.0));
    });
}

fn spawn_menu(mut commands: Commands, theme: Res<Theme>) {
    let theme = &*theme;
    let page = |display| Node {
        display,
        flex_direction: FlexDirection::Column,
        align_items: AlignItems::Center,
        row_gap: Val::Px(10.0),
        padding: UiRect::axes(Val::Px(36.0), Val::Px(26.0)),
        ..default()
    };
    commands
        .spawn((
            MenuRoot,
            Node {
                position_type: PositionType::Absolute,
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            BackgroundColor(Color::srgba(0.0, 0.01, 0.0, 0.7)),
            GlobalZIndex(30),
            Visibility::Hidden,
        ))
        .with_children(|root| {
            root.spawn((MainPage, page(Display::Flex), theme.skin("panel"))).with_children(|p| {
                p.spawn((theme.bold(sizes::TITLE), Text::new("Paused"), TextColor(colors::HEADING)));
                p.spawn((Node { width: Val::Px(260.0), height: Val::Px(8.0), margin: UiRect::bottom(Val::Px(6.0)), ..default() }, theme.skin("divider")));
                p.spawn(button(theme, Button::Resume, "Resume", 260.0));
                p.spawn(button(theme, Button::Settings, "Settings", 260.0));
                p.spawn(button(theme, Button::Quit, "Save and quit to title", 260.0));
            });
            root.spawn((SettingsPage, page(Display::None), theme.skin("panel"))).with_children(|p| {
                p.spawn((theme.bold(sizes::TITLE), Text::new("Settings"), TextColor(colors::HEADING)));
                p.spawn(Node { column_gap: Val::Px(8.0), ..default() }).with_children(|row| {
                    for (t, name) in TABS.iter().enumerate() {
                        row.spawn(button(theme, Button::Tab(t), name, 150.0));
                    }
                });
                p.spawn((Node { width: Val::Px(640.0), height: Val::Px(8.0), margin: UiRect::bottom(Val::Px(4.0)), ..default() }, theme.skin("divider")));
                // Every tab is the same height, so the panel doesn't jump.
                p.spawn(Node { min_height: Val::Px(440.0), flex_direction: FlexDirection::Column, align_items: AlignItems::Center, ..default() }).with_children(|area| {
                    for t in 0..TABS.len() {
                        area.spawn((TabPage(t), Node { display: Display::None, flex_direction: FlexDirection::Column, align_items: AlignItems::Center, row_gap: Val::Px(8.0), ..default() }))
                            .with_children(|tp| {
                                for (i, k) in Knob::ALL.iter().enumerate().filter(|(_, k)| k.tab() == t) {
                                    knob_row(tp, theme, i, *k);
                                }
                                if t == 2 {
                                    key_grid(tp, theme);
                                }
                            });
                    }
                });
                p.spawn(button(theme, Button::Back, "Back", 260.0));
            });
        });
}

/// Two columns of action / key buttons, and a reset.
fn key_grid(p: &mut ChildSpawnerCommands, theme: &Theme) {
    let half = Action::ALL.len().div_ceil(2);
    p.spawn(Node { column_gap: Val::Px(28.0), margin: UiRect::top(Val::Px(4.0)), ..default() }).with_children(|cols| {
        for c in 0..2 {
            cols.spawn(Node { flex_direction: FlexDirection::Column, row_gap: Val::Px(4.0), ..default() }).with_children(|col| {
                for (i, a) in Action::ALL.iter().enumerate().skip(c * half).take(half) {
                    col.spawn(Node { align_items: AlignItems::Center, column_gap: Val::Px(8.0), ..default() }).with_children(|row| {
                        row.spawn((Node { width: Val::Px(160.0), ..default() }, children![crate::theme::text(a.label(), sizes::BODY, colors::TEXT)]));
                        row.spawn((
                            Button::Bind(i),
                            Node { width: Val::Px(140.0), height: Val::Px(34.0), justify_content: JustifyContent::Center, align_items: AlignItems::Center, ..default() },
                            theme.skin("button"),
                            children![(KeyLabel(i), crate::theme::text("", sizes::BODY, colors::HEADING))],
                        ));
                    });
                }
            });
        }
    });
    p.spawn(button_h(theme, Button::ResetKeys, "Default keys", 220.0, 36.0));
}

/// While an action waits for a key: the next key pressed is bound (Esc cancels).
/// The press is taken, so nothing else reacts to it.
fn capture_key(mut keys: ResMut<ButtonInput<KeyCode>>, mut pause: ResMut<PauseMenu>, mut settings: ResMut<Settings>) {
    let Some(i) = pause.capture else { return };
    let Some(k) = keys.get_just_pressed().next().copied() else { return };
    keys.clear_just_pressed(k);
    pause.capture = None;
    if k == KeyCode::Escape || controls::key_name(k).is_none() {
        return;
    }
    let mut b = controls::from_saved(&settings.keys);
    controls::rebind(&mut b, Action::ALL[i], k);
    settings.keys = controls::to_saved(&b);
    controls::set(b);
}

/// Esc closes the panel over the title screen.
fn title_escape(keys: Res<ButtonInput<KeyCode>>, mut pause: ResMut<PauseMenu>) {
    if pause.open && keys.just_pressed(KeyCode::Escape) {
        pause.open = false;
    }
}

fn open_close(
    keys: Res<ButtonInput<KeyCode>>,
    mut pause: ResMut<PauseMenu>,
    mut menus: ResMut<Menus>,
    mut cursor: Single<&mut CursorOptions, With<PrimaryWindow>>,
    mut forced: Local<bool>,
) {
    // `BLOCKGAME_PAUSE=1` (or `=settings[:tab]`) opens the menu for screenshots.
    if !*forced {
        *forced = true;
        if let Ok(v) = std::env::var("BLOCKGAME_PAUSE") {
            pause.open = true;
            if let Some(rest) = v.strip_prefix("settings") {
                pause.settings = true;
                pause.tab = tab_named(rest.trim_start_matches(':'));
            }
            menus.open = true;
            return;
        }
    }
    if !keys.just_pressed(KeyCode::Escape) {
        return;
    }
    if pause.open {
        if pause.settings {
            pause.settings = false;
        } else {
            pause.open = false;
            menus.open = false;
            cursor.grab_mode = CursorGrabMode::Locked;
            cursor.visible = false;
        }
    } else if !menus.open {
        // Esc closes other screens itself; with none open it pauses.
        pause.open = true;
        menus.open = true;
    }
}

#[allow(clippy::too_many_arguments)]
fn hover_and_click(
    mouse: Res<ButtonInput<MouseButton>>,
    window: Single<&Window, With<PrimaryWindow>>,
    mut buttons: Query<(&Button, &ComputedNode, &UiGlobalTransform, &InheritedVisibility, &mut ImageNode)>,
    theme: Res<Theme>,
    mut pause: ResMut<PauseMenu>,
    mut menus: ResMut<Menus>,
    mut settings: ResMut<Settings>,
    mut cursor: Single<&mut CursorOptions, With<PrimaryWindow>>,
    mut exit: MessageWriter<AppExit>,
) {
    if !pause.open {
        return;
    }
    let p = window.physical_cursor_position();
    let mut clicked = None;
    for (b, node, tf, vis, mut img) in &mut buttons {
        let over = vis.get() && p.is_some_and(|p| node.contains_point(*tf, p));
        let picked = match b {
            Button::Tab(t) => *t == pause.tab,
            Button::Bind(i) => pause.capture == Some(*i),
            _ => false,
        };
        let want = if picked || (over && mouse.pressed(MouseButton::Left)) {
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
    if mouse.just_pressed(MouseButton::Left) && pause.capture.is_some() {
        pause.capture = None;
    }
    match clicked {
        Some(Button::Resume) => {
            pause.open = false;
            menus.open = false;
            cursor.grab_mode = CursorGrabMode::Locked;
            cursor.visible = false;
        }
        Some(Button::Settings) => pause.settings = true,
        Some(Button::Back) => {
            pause.settings = false;
            if pause.from_title {
                pause.open = false;
            }
        }
        // Every system that saves on exit runs before the app closes; then the
        // game starts again on the title screen (`menu::relaunch_to_title`).
        Some(Button::Quit) => {
            crate::menu::RETURN_TO_TITLE.store(true, std::sync::atomic::Ordering::Relaxed);
            exit.write(AppExit::Success);
        }
        Some(Button::Step(i, d)) => Knob::ALL[i].step(&mut settings, d as f32),
        Some(Button::Tab(t)) => pause.tab = t,
        Some(Button::Bind(i)) => pause.capture = Some(i),
        Some(Button::ResetKeys) => {
            settings.keys.clear();
            controls::set(controls::defaults());
        }
        None => {}
    }
}

#[allow(clippy::type_complexity)]
fn refresh(
    pause: Res<PauseMenu>,
    settings: Res<Settings>,
    mut root: Query<&mut Visibility, With<MenuRoot>>,
    mut main: Query<&mut Node, (With<MainPage>, Without<SettingsPage>, Without<TabPage>)>,
    mut page: Query<&mut Node, (With<SettingsPage>, Without<MainPage>, Without<TabPage>)>,
    mut tabs: Query<(&TabPage, &mut Node), (Without<MainPage>, Without<SettingsPage>)>,
    mut values: Query<(&KnobValue, &mut Text), Without<KeyLabel>>,
    mut keys: Query<(&KeyLabel, &mut Text), Without<KnobValue>>,
) {
    if !pause.is_changed() && !settings.is_changed() {
        return;
    }
    for mut v in &mut root {
        *v = if pause.open { Visibility::Inherited } else { Visibility::Hidden };
    }
    for mut n in &mut main {
        n.display = if pause.settings { Display::None } else { Display::Flex };
    }
    for mut n in &mut page {
        n.display = if pause.settings { Display::Flex } else { Display::None };
    }
    for (t, mut n) in &mut tabs {
        n.display = if t.0 == pause.tab { Display::Flex } else { Display::None };
    }
    for (k, mut t) in &mut values {
        t.0 = Knob::ALL[k.0].value(&settings);
    }
    for (k, mut t) in &mut keys {
        t.0 = if pause.capture == Some(k.0) {
            "press a key".into()
        } else {
            controls::key_name(controls::key(Action::ALL[k.0])).unwrap_or("?").into()
        };
    }
}

/// Settings take effect when they change; the -/= keys change the view
/// distance setting too.
#[allow(clippy::too_many_arguments)]
fn apply(
    mut commands: Commands,
    mut settings: ResMut<Settings>,
    mut view: ResMut<ViewDistance>,
    mut cams: Query<(Entity, &mut FlyCamera, &mut Projection)>,
    mut sun: Query<&mut DirectionalLight, With<crate::sky::Sun>>,
    mut first: Local<bool>,
) {
    FAHRENHEIT.store(settings.fahrenheit, Ordering::Relaxed);
    if view.is_changed() && !settings.is_changed() && view.chunks != settings.view_distance && *first {
        settings.view_distance = view.chunks;
    }
    *first = true;
    if !settings.is_changed() {
        return;
    }
    if view.chunks != settings.view_distance {
        view.chunks = settings.view_distance;
    }
    for (e, mut c, mut proj) in &mut cams {
        c.sensitivity = 0.002 * settings.sensitivity;
        if let Projection::Perspective(p) = &mut *proj {
            p.fov = settings.fov.to_radians();
        }
        let mut cam = commands.entity(e);
        match settings.anti_aliasing {
            AntiAliasing::Off => cam.insert(Msaa::Off).remove::<(Fxaa, Smaa)>(),
            AntiAliasing::Msaa4 => cam.insert(Msaa::Sample4).remove::<(Fxaa, Smaa)>(),
            AntiAliasing::Fxaa => cam.insert((Msaa::Off, Fxaa::default())).remove::<Smaa>(),
            AntiAliasing::Smaa => cam.insert((Msaa::Off, Smaa::default())).remove::<Fxaa>(),
        };
        if settings.bloom {
            cam.insert(crate::atmosphere::bloom());
        } else {
            cam.remove::<Bloom>();
        }
    }
    for mut light in &mut sun {
        light.shadow_maps_enabled = settings.shadows;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knobs_stay_in_range() {
        let mut s = Settings::default();
        for _ in 0..50 {
            Knob::ViewDistance.step(&mut s, 1.0);
            Knob::Volume.step(&mut s, -1.0);
        }
        assert_eq!(s.view_distance, 32);
        assert_eq!(s.volume, 0.0);
        let text = ron::to_string(&s).unwrap();
        assert_eq!(ron::from_str::<Settings>(&text).unwrap(), s);
        // Missing fields fall back to defaults.
        assert_eq!(ron::from_str::<Settings>("(fov: 90.0)").unwrap().view_distance, 12);
    }

    #[test]
    fn presets() {
        let mut s = Settings::default();
        // The defaults are the Medium preset.
        assert_eq!(Knob::Preset.value(&s), "Medium");
        Knob::Preset.step(&mut s, -1.0);
        assert_eq!((Knob::Preset.value(&s).as_str(), s.view_distance, s.shadows), ("Low", 8, false));
        Knob::Preset.step(&mut s, -1.0);
        assert_eq!(Knob::Preset.value(&s), "Low");
        Knob::Shadows.step(&mut s, 1.0);
        assert_eq!(Knob::Preset.value(&s), "Custom");
        // From custom, the nearest preset by view distance.
        Knob::Preset.step(&mut s, 1.0);
        assert_eq!(Knob::Preset.value(&s), "Low");
        for _ in 0..5 {
            Knob::Preset.step(&mut s, 1.0);
        }
        assert_eq!((Knob::Preset.value(&s).as_str(), s.anti_aliasing), ("Ultra", AntiAliasing::Smaa));
        let text = ron::to_string(&s).unwrap();
        assert_eq!(ron::from_str::<Settings>(&text).unwrap(), s);
    }

    #[test]
    fn temperature_units() {
        let mut s = Settings::default();
        assert!(s.fahrenheit);
        FAHRENHEIT.store(true, Ordering::Relaxed);
        assert_eq!(temp(20.0, 0), "68°F");
        assert_eq!(temp_diff(5.0, 0, true), "+9°F");
        assert_eq!(temp_diff(-2.5, 1, false), "-4.5°F");
        Knob::Temperature.step(&mut s, 1.0);
        assert!(!s.fahrenheit);
        FAHRENHEIT.store(false, Ordering::Relaxed);
        assert_eq!(temp(20.0, 1), "20.0°C");
        assert_eq!(temp_diff(5.0, 0, true), "+5°C");
        FAHRENHEIT.store(true, Ordering::Relaxed);
    }
}

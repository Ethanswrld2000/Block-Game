//! The dial at the top of the screen. A round sky disc in the middle turns
//! with the time of day (sun at noon, moon at midnight, stars at night), and
//! the ring round it is a weather forecast for the next day: each weather
//! gets its own colour, pattern and picture. The dial hangs upside down, half
//! off the top of the screen, so only its lower half shows: the gold pointer at
//! the bottom is now; what's coming sits clockwise from it and turns down towards
//! the pointer. Drawn by a UI shader (`assets/shaders/weather_dial.wesl`).
//!
//! Storm warning: a minute before severe weather (`severe`) the line under
//! the dial says what's coming and counts down, the ring's rim pulses red, and
//! Bram, if he's nearby, says so.

use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, ShaderType};
use bevy::shader::ShaderRef;
use bevy::ui_render::prelude::{MaterialNode, UiMaterial};

use crate::clock::{Seasons, WorldClock};
use crate::theme::{self, colors, sizes};
use crate::weather::{pick_weather, weather_days, Conditions, WeatherKind, WeatherKinds, WeatherState};

pub struct WeatherDialPlugin;

impl Plugin for WeatherDialPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(bevy::ui_render::UiMaterialPlugin::<DialMaterial>::default())
            .add_systems(crate::menu::GameStartup, spawn)
            .add_systems(crate::menu::GameUpdate, (update_dial, warn, threat_line).after(crate::weather::WeatherSet));
    }
}

/// Size of the dial in points.
pub const DIAL: f32 = 136.0;
/// Space the dial's visible half takes at the top of the screen; other things
/// along the top (the waypoint strip) go below it.
pub const DIAL_SPACE: f32 = DIAL / 2.0 + 6.0;
/// The warning line sits this far under the dial, below the waypoint strip.
const WARN_GAP: f32 = 34.0;
/// Real seconds before severe weather that the warning shows.
pub const WARN_SECONDS: f32 = 60.0;
/// How far ahead the ring looks, in days (one full turn).
const AHEAD_DAYS: f64 = 1.0;
/// Most weathers shown on the ring at once (matches the shader).
const SEGMENTS: usize = 6;

/// Severe weather gets a warning: thunder, gales, deep cold, downpours.
pub fn severe(k: &WeatherKind) -> bool {
    k.lightning || k.wind >= 12.0 || k.chill <= -10.0 || k.precipitation >= 1.0
}

/// The weather from now on: `(end, kind)` pairs, `end` in total days, until
/// `now + days`. Worked out the same way `weather::change_weather` picks them,
/// so it is what will come (unless F4 changes it). A held weather is one span.
pub fn forecast(kinds: &WeatherKinds, seasons: &Seasons, seed: u64, state: &WeatherState, now: f64, days: f64) -> Vec<(f64, usize)> {
    let horizon = now + days;
    let (Some(mut until), Some(mut next)) = (state.until, state.next) else {
        return vec![(horizon, state.current)];
    };
    let mut out = vec![(until, state.current)];
    while until < horizon && out.len() < SEGMENTS {
        let kind = next;
        let start = until;
        until = start + weather_days(&kinds.list[kind], seed, start);
        let later = WorldClock { day: until as u32, time: until.fract() as f32, speed: 1.0 };
        next = pick_weather(kinds, &seasons.list[seasons.at(&later).current], seed, until, kind);
        out.push((until, kind));
    }
    out
}

/// The severe weather coming within `WARN_SECONDS`, and the seconds left.
pub fn warning(kinds: &WeatherKinds, state: &WeatherState, now: f64) -> Option<(usize, f32)> {
    let next = state.next?;
    let left = state.seconds_left(now)?;
    (left <= WARN_SECONDS && severe(&kinds.list[next]) && !severe(&kinds.list[state.current])).then_some((next, left))
}

/// Picture on the ring (matches `icon_bits` in the shader).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Sun = 0,
    Cloud = 1,
    Rain = 2,
    Snow = 3,
    Bolt = 4,
    Mist = 5,
    Wind = 6,
    /// The astral plane's stillness.
    Sparkle = 7,
    ShootingStar = 8,
}

/// Pattern over the ring (matches the shader).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pattern {
    Clear = 0,
    Clouds = 1,
    Rain = 2,
    Snow = 3,
    Storm = 4,
    Mist = 5,
    Wind = 6,
    Frost = 7,
    /// The astral plane's weathers.
    Still = 8,
    Starfall = 9,
    Motes = 10,
}

/// How a weather looks on the ring: colour (sRGB), pattern and picture. Worked
/// out from its numbers in weather.ron, so new kinds get a look of their own.
pub fn look(k: &WeatherKind, snowing: bool) -> ([f32; 3], Pattern, Icon) {
    let sky = [0.47, 0.72, 0.93];
    let grey = [0.55, 0.58, 0.64];
    let cover = (k.clouds * (1.0 - k.light * 0.6)).clamp(0.0, 1.0);
    let mut col = [0.0; 3];
    for i in 0..3 {
        col[i] = sky[i] + (grey[i] - sky[i]) * cover;
    }
    let dark = 1.0 - (1.0 - k.cloud_shade) * 0.8;
    let shade = |c: [f32; 3], d: f32| [c[0] * d, c[1] * d, c[2] * d];
    if k.lightning {
        return ([0.30, 0.24, 0.42], Pattern::Storm, Icon::Bolt);
    }
    if k.precipitation > 0.0 && k.wind < 15.0 {
        return if snowing { ([0.78, 0.84, 0.92], Pattern::Snow, Icon::Snow) } else { (shade([0.32, 0.46, 0.68], dark.max(0.7)), Pattern::Rain, Icon::Rain) };
    }
    if k.wind >= 15.0 {
        return ([0.36, 0.56, 0.58], Pattern::Wind, Icon::Wind);
    }
    if k.chill <= -10.0 {
        return ([0.62, 0.86, 0.96], Pattern::Frost, Icon::Snow);
    }
    if k.visibility < 150.0 {
        return ([0.74, 0.76, 0.78], Pattern::Mist, Icon::Mist);
    }
    if k.clouds >= 0.5 {
        return (shade(col, dark), Pattern::Clouds, Icon::Cloud);
    }
    ([0.98, 0.80, 0.38], Pattern::Clear, Icon::Sun)
}

/// How one of the astral plane's weathers looks on its dial (`astral::weather`),
/// worked out from its numbers like `look`: in the plane's blues, purples and greens.
pub fn astral_look(k: &crate::astral::weather::Kind) -> ([f32; 3], Pattern, Icon) {
    if k.rifts {
        return ([0.24, 0.10, 0.38], Pattern::Storm, Icon::Bolt);
    }
    if k.wind >= 12.0 {
        return ([0.22, 0.34, 0.66], Pattern::Wind, Icon::Wind);
    }
    if k.stars >= 10.0 {
        return ([0.14, 0.18, 0.52], Pattern::Starfall, Icon::ShootingStar);
    }
    if k.motes >= 4.0 {
        return ([0.26, 0.58, 0.42], Pattern::Motes, Icon::Mist);
    }
    ([0.44, 0.26, 0.68], Pattern::Still, Icon::Sparkle)
}

/// The astral dial's ring covers this many seconds (one turn).
const ASTRAL_AHEAD: f32 = 480.0;

#[derive(Asset, TypePath, AsBindGroup, Clone)]
pub struct DialMaterial {
    #[uniform(0)]
    params: DialParams,
}

#[derive(Clone, Copy, Default, ShaderType)]
struct DialParams {
    /// Time of day (0..1), a clock in seconds, share of the day the sun is up, moon phase.
    look: Vec4,
    /// Warning pulse (0..1), lightning flash, 1 on the astral plane, -.
    state: Vec4,
    /// Per weather on the ring: where it ends (turns ahead, 0..1), pattern, picture, where its picture sits (-1: none).
    seg: [Vec4; SEGMENTS],
    /// Per weather: colour (linear).
    col: [Vec4; SEGMENTS],
}

impl UiMaterial for DialMaterial {
    fn fragment_shader() -> ShaderRef {
        "shaders/weather_dial.wesl".into()
    }
}

#[derive(Component)]
struct Dial;

#[derive(Component)]
struct WarnLine;

/// On the astral plane, under the dial where the storm warning goes: the threat
/// level (`astral::rules::threat`) and a bar filling towards the next one.
#[derive(Component)]
struct ThreatLine;

#[derive(Component)]
struct ThreatText;

#[derive(Component)]
struct ThreatFill;

/// Width of the threat bar, points.
const THREAT_BAR: f32 = 120.0;

fn threat_line(
    astral: Res<crate::astral::Astral>,
    cam: Query<&Transform, With<crate::camera::FlyCamera>>,
    mut line: Query<&mut Visibility, With<ThreatLine>>,
    mut text: Query<(&mut Text, &mut TextColor), With<ThreatText>>,
    mut fill: Query<(&mut Node, &mut BackgroundColor), With<ThreatFill>>,
) {
    let seconds = astral.visit.as_ref().map(|v| v.seconds).filter(|_| cam.single().is_ok_and(|t| crate::astral::in_astral(t.translation)));
    let want = if seconds.is_some() { Visibility::Inherited } else { Visibility::Hidden };
    for mut v in &mut line {
        if *v != want {
            *v = want;
        }
    }
    let Some(s) = seconds else { return };
    let (level, next) = crate::astral::rules::threat(s);
    let heat = (level as f32 - 1.0) / (crate::astral::rules::THREAT_NAMES.len() as f32 - 1.0);
    let color = colors::GOLD.mix(&colors::BAD, heat);
    let words = format!("Threat {level}: {}", crate::astral::rules::threat_name(level));
    for (mut t, mut c) in &mut text {
        if t.0 != words {
            t.0 = words.clone();
        }
        if c.0 != color {
            c.0 = color;
        }
    }
    for (mut n, mut bg) in &mut fill {
        let w = Val::Px(THREAT_BAR * next);
        if n.width != w {
            n.width = w;
        }
        if bg.0 != color {
            bg.0 = color;
        }
    }
}

fn spawn(mut commands: Commands, mut mats: ResMut<Assets<DialMaterial>>) {
    commands
        .spawn((
            Name::new("weather dial"),
            Node {
                position_type: PositionType::Absolute,
                // Half the dial is above the screen's top edge.
                top: Val::Px(-DIAL / 2.0),
                left: Val::Px(0.0),
                width: Val::Percent(100.0),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                row_gap: Val::Px(2.0),
                ..default()
            },
        ))
        .with_children(|c| {
            c.spawn((
                Dial,
                Node { width: Val::Px(DIAL), height: Val::Px(DIAL), ..default() },
                MaterialNode(mats.add(DialMaterial { params: DialParams::default() })),
            ));
            c.spawn((WarnLine, theme::text("", sizes::SMALL, colors::BAD), Node { margin: UiRect::top(Val::Px(WARN_GAP)), ..default() }, Visibility::Hidden));
            c.spawn((
                ThreatLine,
                Node { position_type: PositionType::Absolute, top: Val::Px(DIAL + WARN_GAP), left: Val::Px(0.0), width: Val::Percent(100.0), flex_direction: FlexDirection::Column, align_items: AlignItems::Center, row_gap: Val::Px(3.0), ..default() },
                Visibility::Hidden,
            ))
            .with_children(|t| {
                t.spawn((ThreatText, theme::text("", sizes::SMALL, colors::GOLD)));
                t.spawn((Node { width: Val::Px(THREAT_BAR), height: Val::Px(4.0), ..default() }, BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.45))))
                    .with_children(|b| {
                        b.spawn((ThreatFill, Node { width: Val::Px(0.0), height: Val::Percent(100.0), ..default() }, BackgroundColor(colors::GOLD)));
                    });
            });
        });
}

#[allow(clippy::too_many_arguments)]
fn update_dial(
    time: Res<Time<Real>>,
    clock: Res<WorldClock>,
    seasons: Res<Seasons>,
    kinds: Res<WeatherKinds>,
    state: Res<WeatherState>,
    c: Res<Conditions>,
    generator: Option<Res<crate::world::Generator>>,
    dial: Query<&MaterialNode<DialMaterial>, With<Dial>>,
    mut mats: ResMut<Assets<DialMaterial>>,
    (astral, cam): (Res<crate::astral::weather::AstralWeather>, Query<&Transform, With<crate::camera::FlyCamera>>),
) {
    let Ok(node) = dial.single() else { return };
    let Some(mut mat) = mats.get_mut(&node.0) else { return };
    // The astral plane has its own dial: its weathers on the ring, a violet sky disc.
    if cam.single().is_ok_and(|t| crate::astral::in_astral(t.translation)) {
        let t = time.elapsed_secs();
        let p = &mut mat.params;
        p.look = Vec4::new((t / 600.0).fract(), t, 0.0, 0.0);
        p.state = Vec4::new(0.0, c.flash, 1.0, 0.0);
        p.seg = [Vec4::new(2.0, 0.0, 0.0, -1.0); SEGMENTS];
        let mut start = 0.0;
        for (i, (end, kind)) in astral.forecast(ASTRAL_AHEAD).into_iter().take(SEGMENTS).enumerate() {
            let end = (end / ASTRAL_AHEAD).clamp(0.0, 1.0);
            let (rgb, pattern, icon) = astral_look(&astral.kinds[kind]);
            let mid = if end - start >= 0.07 { (start + end) * 0.5 } else { -1.0 };
            p.seg[i] = Vec4::new(if i + 1 == SEGMENTS || end >= 1.0 { 2.0 } else { end }, pattern as u32 as f32, icon as u32 as f32, mid);
            p.col[i] = Color::srgb(rgb[0], rgb[1], rgb[2]).to_linear().to_vec4();
            start = end;
            if end >= 1.0 {
                break;
            }
        }
        return;
    }
    let now = clock.total_days();
    let seed = generator.map(|g| g.0.seed()).unwrap_or(1);
    let season = seasons.at(&clock);
    let daylight = seasons.blended(season, |s| s.daylight);
    let t = time.elapsed_secs();
    let p = &mut mat.params;
    p.look = Vec4::new(clock.time, t, daylight, crate::sky::moon_phase(&clock));
    let pulse = if warning(&kinds, &state, now).is_some() { 0.5 + 0.5 * (t * 6.0).sin() } else { 0.0 };
    p.state = Vec4::new(pulse, c.flash, 0.0, 0.0);
    p.seg = [Vec4::new(2.0, 0.0, 0.0, -1.0); SEGMENTS];
    let mut start = 0.0;
    for (i, (end, kind)) in forecast(&kinds, &seasons, seed, &state, now, AHEAD_DAYS).into_iter().enumerate() {
        let end = ((end - now) / AHEAD_DAYS).clamp(0.0, 1.0) as f32;
        let (rgb, pattern, icon) = look(&kinds.list[kind], c.snowing);
        // A picture in the middle of the part that shows, if there is room for it.
        let mid = if end - start >= 0.07 { (start + end) * 0.5 } else { -1.0 };
        p.seg[i] = Vec4::new(if i + 1 == SEGMENTS { 2.0 } else { end }, pattern as u32 as f32, icon as u32 as f32, mid);
        p.col[i] = Color::srgb(rgb[0], rgb[1], rgb[2]).to_linear().to_vec4();
        start = end;
        if end >= 1.0 {
            p.seg[i].x = 2.0;
            break;
        }
    }
}

/// The warning line, and Bram's word when it starts.
#[allow(clippy::too_many_arguments)]
fn warn(
    time: Res<Time<Real>>,
    clock: Res<WorldClock>,
    kinds: Res<WeatherKinds>,
    state: Res<WeatherState>,
    c: Res<Conditions>,
    player: Res<crate::player::Player>,
    book: Res<crate::npc::NpcBook>,
    npcs: Query<(&crate::npc::Npc, &Transform)>,
    mut line: Query<(&mut Text, &mut TextColor, &mut Visibility), With<WarnLine>>,
    mut bark: MessageWriter<crate::lines::Bark>,
    mut was: Local<Option<usize>>,
) {
    let Ok((mut text, mut color, mut vis)) = line.single_mut() else { return };
    let now = clock.total_days();
    // No overworld storm warnings on the astral plane.
    let warned = if crate::astral::in_astral(player.pos) { None } else { warning(&kinds, &state, now) };
    let Some((next, left)) = warned else {
        *was = None;
        if *vis != Visibility::Hidden {
            *vis = Visibility::Hidden;
        }
        return;
    };
    let k = &kinds.list[next];
    let name = crate::weather_hud::title(&k.name, &k.title, c.snowing, k.precipitation);
    let s = format!("Storm warning: {name} in {}", crate::weather_hud::clock_text(left));
    if text.0 != s {
        text.0 = s;
    }
    let a = 0.65 + 0.35 * (time.elapsed_secs() * 6.0).sin().abs();
    color.0 = colors::BAD.with_alpha(a);
    if *vis != Visibility::Inherited {
        *vis = Visibility::Inherited;
    }
    if *was != Some(next) {
        *was = Some(next);
        let bram = npcs.iter().find(|(n, tf)| book.kinds.get(n.kind).is_some_and(|k| k.dialogue == "bram") && tf.translation.distance(player.pos) <= 40.0);
        if let Some((_, tf)) = bram {
            bark.write(crate::lines::Bark { speaker: "bram".into(), trigger: "storm_coming".into(), at: Some(tf.translation + Vec3::Y) });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::DAY_SECONDS;

    fn kinds() -> WeatherKinds {
        WeatherKinds::from_ron(include_str!("../../../assets/data/weather.ron")).unwrap()
    }

    #[test]
    fn storms_and_gales_are_severe_clear_is_not() {
        let k = kinds();
        let is = |n: &str| severe(&k.list[k.find(n).unwrap()]);
        assert!(is("storm") && is("gale") && is("cold_snap"));
        assert!(!is("clear") && !is("rain") && !is("overcast") && !is("mist"));
    }

    #[test]
    fn every_weather_gets_its_own_look() {
        let k = kinds();
        let looks: Vec<_> = k.list.iter().map(|w| look(w, false)).collect();
        for (i, a) in looks.iter().enumerate() {
            for b in &looks[i + 1..] {
                assert!(a.1 != b.1, "two weathers share the pattern {:?}", a.1);
            }
        }
        assert_eq!(look(&k.list[k.find("rain").unwrap()], true).2, Icon::Snow);
    }

    #[test]
    fn forecast_follows_the_weather_and_covers_a_day() {
        let k = kinds();
        let seasons = Seasons::from_ron(include_str!("../../../assets/data/seasons.ron")).unwrap();
        let mut state = WeatherState::new(0, false);
        state.since = 2.0;
        state.until = Some(2.1);
        state.next = Some(k.find("storm").unwrap());
        let f = forecast(&k, &seasons, 7, &state, 2.05, 1.0);
        assert_eq!(f[0], (2.1, 0));
        assert_eq!(f[1].1, state.next.unwrap());
        assert!(f.windows(2).all(|w| w[0].0 < w[1].0 && w[0].1 != w[1].1));
        assert!(f.last().unwrap().0 >= 3.05 || f.len() == SEGMENTS);
        // Warned a minute before the storm, not before.
        let minute = WARN_SECONDS as f64 / DAY_SECONDS as f64;
        assert!(warning(&k, &state, 2.1 - minute * 0.5).is_some());
        assert!(warning(&k, &state, 2.1 - minute * 1.5).is_none());
        // A held weather is one span.
        state.until = None;
        state.next = None;
        assert_eq!(forecast(&k, &seasons, 7, &state, 2.05, 1.0), vec![(3.05, 0)]);
    }
}

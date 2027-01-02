//! Sun, moon, sky and fog, driven by the clock, the season, the weather and
//! the biome around the camera.
//!
//! One directional light is the sun by day and the moon by night. The sky is a
//! big sphere that follows the camera with its own shader (`shaders/sky.wesl`);
//! its horizon colour is also the fog colour, so far-off land melts into it.

use std::f32::consts::{PI, TAU};

use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, ShaderType};
use bevy::shader::ShaderRef;

use crate::blocks::{Blocks, VoxelMaterial};
use crate::camera::FlyCamera;
use crate::clock::{Seasons, WorldClock};
use crate::atmosphere::Atmos;
use crate::weather::{Conditions, LocalClimate};

/// Radius of the sky sphere. The camera's far plane is beyond it.
pub const SKY_RADIUS: f32 = 4500.0;
/// Fog never reaches further than this: the edge of the distant terrain.
pub const MAX_VISIBILITY: f32 = 1500.0;
/// How far the sun's path leans away from straight overhead (radians).
/// The faint band of distant stars across the night sky. Off for now (Ethan
/// asked for it removed); set to `true` to bring it back. Stars stay either way.
pub const MILKY_WAY: bool = false;

const SUN_TILT: f32 = 0.38;
/// The moon's path leans differently, so it crosses a different part of the sky.
const MOON_TILT: f32 = 0.62;
/// How much of a turn the stars make in a day. Much slower than the sun (one
/// turn) and the moon (a little under one): over a night they wheel about 40°.
/// The turn is counted from midnight, so each night shows the same sky at the
/// same hour; the jump back happens at noon, when no stars show.
pub const STAR_TURNS_PER_DAY: f32 = 0.25;
/// Most named (constellation) stars the sky dome can draw.
pub const MAX_NAMED_STARS: usize = 64;
/// Days from one full moon to the next. The moon rises 24/8 = 3 hours later each day.
pub const LUNAR_DAYS: f64 = 8.0;

pub type SkyMaterial = ExtendedMaterial<StandardMaterial, SkyExtension>;

#[derive(ShaderType, Clone, Copy, Debug)]
pub struct SkyParams {
    pub zenith: Vec4,
    pub horizon: Vec4,
    pub sun_dir: Vec4,
    pub sun_color: Vec4,
    pub moon_dir: Vec4,
    pub extra: Vec4,
    /// Rows of the matrix that turns a view direction into star-map space,
    /// so the stars wheel across the sky around the same axis as the sun.
    pub star_x: Vec4,
    pub star_y: Vec4,
    pub star_z: Vec4,
    /// The middle band of the three-stop gradient (horizon, mid, zenith).
    pub mid: Vec4,
    /// x: daytime haze brightening towards the sun (same as the fog's),
    /// y: brightness of the band of faint stars across the night sky
    /// (0 while [`MILKY_WAY`] is off).
    /// w: extra star brightness while looking through the telescope.
    pub haze: Vec4,
    /// Rainbow: xyz the point the bow circles (opposite the sun, see
    /// [`rainbow_centre`]), w its strength (0 = none).
    pub bow: Vec4,
    /// Named stars (the constellations), in star-map space: xyz direction,
    /// w brightness (0 = unused).
    pub named: [Vec4; MAX_NAMED_STARS],
}

impl Default for SkyParams {
    fn default() -> Self {
        Self {
            zenith: Vec4::ZERO,
            horizon: Vec4::ZERO,
            sun_dir: Vec4::ZERO,
            sun_color: Vec4::ZERO,
            moon_dir: Vec4::ZERO,
            extra: Vec4::ZERO,
            star_x: Vec4::ZERO,
            star_y: Vec4::ZERO,
            star_z: Vec4::ZERO,
            mid: Vec4::ZERO,
            haze: Vec4::ZERO,
            bow: Vec4::ZERO,
            named: [Vec4::ZERO; MAX_NAMED_STARS],
        }
    }
}

/// The constellation stars the dome draws (filled by the telescope from
/// constellations.ron, so the telescope looks at the same stars), and how far
/// the telescope is raised (0..1), which brings out fainter stars.
#[derive(Resource, Default)]
pub struct SkyStars {
    pub named: Vec<Vec4>,
    pub scope: f32,
}

#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
pub struct SkyExtension {
    #[uniform(100)]
    pub params: SkyParams,
}

impl MaterialExtension for SkyExtension {
    fn fragment_shader() -> ShaderRef {
        "shaders/sky.wesl".into()
    }
}

pub struct SkyPlugin;

impl Plugin for SkyPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(MaterialPlugin::<SkyMaterial>::default())
            .init_resource::<SkyStars>()
            .insert_resource(ClearColor(Color::srgb(0.46, 0.53, 0.47)))
            .insert_resource(GlobalAmbientLight { color: Color::WHITE, brightness: 400.0, ..default() })
            .add_systems(crate::menu::GameStartup, spawn_sky)
            .add_systems(crate::menu::GameUpdate, (
                    // After the weather: on the astral plane `astral::weather::conditions`
                    // overwrites the overworld's blend in that set. Unordered, some frames
                    // read the overworld's clouds and visibility and others the plane's,
                    // so the dome's stars and fog veil flickered.
                    update_sky.after(crate::weather::WeatherSet),
                    follow_camera,
                    season_tint,
                    night_glow,
                ),
            );
    }
}

#[derive(Component)]
pub struct Sun;

#[derive(Component)]
pub struct SkyDome;

fn spawn_sky(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<SkyMaterial>>) {
    commands.spawn((
        Sun,
        DirectionalLight { illuminance: 9_000.0, shadow_maps_enabled: true, ..default() },
        Transform::default().looking_to(Vec3::new(-0.4, -1.0, -0.6), Vec3::Y),
    ));
    commands.spawn((
        SkyDome,
        Mesh3d(meshes.add(Sphere::new(SKY_RADIUS).mesh().uv(48, 24))),
        MeshMaterial3d(materials.add(SkyMaterial {
            base: StandardMaterial {
                unlit: true,
                fog_enabled: false,
                cull_mode: None,
                ..default()
            },
            extension: SkyExtension { params: SkyParams::default() },
        })),
        Transform::default(),
        NotShadowCaster,
        NotShadowReceiver,
    ));
}

/// Direction to the sun for a time of day (0..1) when the sun is up for
/// `daylight` of the day: rises at 0.5 - daylight/2, sets at 0.5 + daylight/2.
pub fn sun_direction(time: f32, daylight: f32) -> Vec3 {
    let rise = 0.5 - daylight * 0.5;
    let set = 0.5 + daylight * 0.5;
    let angle = if (rise..set).contains(&time) {
        (time - rise) / (set - rise) * PI
    } else {
        let night = (time - set).rem_euclid(1.0) / (1.0 - (set - rise));
        PI + night * PI
    };
    Vec3::new(angle.cos(), angle.sin() * SUN_TILT.cos(), angle.sin() * SUN_TILT.sin()).normalize()
}

/// Axis the sky turns around: perpendicular to the sun's path.
fn sky_axis() -> Vec3 {
    Vec3::new(0.0, -SUN_TILT.sin(), SUN_TILT.cos())
}

/// How the stars have turned at this time of day: none at midnight, a
/// [`STAR_TURNS_PER_DAY`] share of a turn per day either side of it.
pub fn star_rotation(time: f32) -> Quat {
    let from_midnight = (time + 0.5).rem_euclid(1.0) - 0.5;
    Quat::from_axis_angle(sky_axis(), from_midnight * TAU * STAR_TURNS_PER_DAY)
}

/// Moon phase, 0..1: 0 new moon, 0.5 full moon.
pub fn moon_phase(clock: &WorldClock) -> f32 {
    // Start a new world just after full moon so the first nights have light.
    ((clock.total_days() / LUNAR_DAYS + 0.45).rem_euclid(1.0)) as f32
}

/// Share of the moon's face that is lit, 0..1.
pub fn moon_lit(phase: f32) -> f32 {
    (1.0 - (phase * TAU).cos()) * 0.5
}

pub fn moon_phase_name(phase: f32) -> &'static str {
    const NAMES: [&str; 8] = [
        "new moon", "waxing crescent", "first quarter", "waxing gibbous",
        "full moon", "waning gibbous", "last quarter", "waning crescent",
    ];
    NAMES[((phase * 8.0 + 0.5) as usize) % 8]
}

/// Direction to the moon. It runs its own course: each day it lags the sun
/// by a further 1/LUNAR_DAYS of a turn (so it is opposite the sun at full
/// moon, beside it at new moon), on a path tilted differently from the sun's.
pub fn moon_direction(time: f32, phase: f32) -> Vec3 {
    let a = (time - 0.25 - phase) * TAU;
    Vec3::new(a.cos(), a.sin() * MOON_TILT.cos(), a.sin() * MOON_TILT.sin()).normalize()
}

fn srgb(r: f32, g: f32, b: f32) -> Vec3 {
    let c = Color::srgb(r, g, b).to_linear();
    Vec3::new(c.red, c.green, c.blue)
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn luma(c: Vec3) -> f32 {
    c.dot(Vec3::new(0.2126, 0.7152, 0.0722))
}

#[allow(clippy::too_many_arguments)]
/// Ambient light down a dungeon (lux): low, so halls without a sconce need a torch.
pub const DUNGEON_AMBIENT: f32 = 22.0;
/// The astral plane's sky (linear): deep violet above, a magenta glow at the horizon, and its haze (start, end).
pub const ASTRAL_ZENITH: Vec3 = Vec3::new(0.012, 0.004, 0.05);
pub const ASTRAL_HORIZON: Vec3 = Vec3::new(0.2, 0.05, 0.3);
pub const ASTRAL_FOG: (f32, f32) = (60.0, 340.0);
/// How much a rift's flash lights the astral sky dome (the overworld's lightning uses 0.6).
const RIFT_DOME_FLASH: f32 = 0.1;
/// Fog down a dungeon: where it starts and where nothing shows through (blocks), and its colour.
pub const DUNGEON_FOG: (f32, f32) = (5.0, 30.0);
pub const DUNGEON_FOG_COLOR: Vec3 = Vec3::new(0.012, 0.013, 0.016);

#[allow(clippy::too_many_arguments)]
pub fn update_sky(
    clock: Res<WorldClock>,
    seasons: Res<Seasons>,
    weather: Res<Conditions>,
    climate: Res<LocalClimate>,
    mut clear: ResMut<ClearColor>,
    mut ambient: ResMut<GlobalAmbientLight>,
    mut sun_q: Query<(&mut DirectionalLight, &mut Transform), With<Sun>>,
    mut fog_q: Query<&mut DistanceFog>,
    dome: Query<&MeshMaterial3d<SkyMaterial>, With<SkyDome>>,
    mut materials: ResMut<Assets<SkyMaterial>>,
    mut atmos: ResMut<Atmos>,
    sky_stars: Res<SkyStars>,
    eye: Query<&Transform, (With<FlyCamera>, Without<Sun>)>,
    astral_weather: Option<Res<crate::astral::weather::AstralWeather>>,
) {
    let season = seasons.at(&clock);
    let daylight_share = seasons.blended(season, |s| s.daylight);
    let sun = sun_direction(clock.time, daylight_share);
    let phase = moon_phase(&clock);
    let lit = moon_lit(phase);
    let moon = moon_direction(clock.time, phase);

    let day = smoothstep(-0.1, 0.22, sun.y);
    let sunset = smoothstep(-0.22, 0.0, sun.y) * (1.0 - smoothstep(0.0, 0.3, sun.y));
    let cloudy = smoothstep(0.3, 0.95, weather.clouds);
    let dim = 0.45 + 0.55 * weather.light;

    // Sky colours. Nights are deep blue-black; a moon that is up lifts them a little.
    let moon_up = smoothstep(0.02, 0.18, moon.y) * lit;
    let night_zenith = srgb(0.007, 0.011, 0.032).lerp(srgb(0.014, 0.022, 0.058), moon_up);
    let night_horizon = srgb(0.024, 0.032, 0.066).lerp(srgb(0.04, 0.052, 0.095), moon_up);
    let mut zenith = night_zenith.lerp(srgb(0.22, 0.42, 0.85), day);
    let mut horizon = night_horizon.lerp(srgb(0.66, 0.79, 0.93), day);
    let sunset_color = atmos.sunset;
    horizon = horizon.lerp(sunset_color * 0.8, sunset * 0.45);
    zenith = zenith.lerp(srgb(0.3, 0.27, 0.52), sunset * 0.35);
    // The local biome tints the haze (green-grey over the swamp, sandy over
    // dunes), and the sky above a little.
    let biome = Vec3::from_array(climate.fog.to_array()).powf(2.2) * (0.06 + 0.94 * day);
    horizon = horizon.lerp(biome, 0.45);
    zenith = zenith.lerp(biome * 0.6, 0.08 * day);
    // Clouds and rain wash the colour out.
    horizon = horizon.lerp(Vec3::splat(luma(horizon)), cloudy * 0.7);
    zenith = zenith.lerp(horizon * 0.95, cloudy * 0.85);
    zenith *= dim;
    horizon *= dim;
    // Middle of the sky: between the two, a touch deeper in colour.
    let mid_raw = horizon.lerp(zenith, 0.55);
    let mid = Vec3::splat(luma(mid_raw)).lerp(mid_raw, 1.0 + 0.25 * (1.0 - cloudy)).max(Vec3::ZERO);
    let flash = weather.flash;
    horizon += Vec3::splat(flash * 0.35);

    clear.0 = Color::linear_rgb(horizon.x, horizon.y, horizon.z);

    // Sun or moon light.
    let sun_amount = smoothstep(-0.02, 0.15, sun.y);
    let moon_amount = smoothstep(0.02, 0.18, moon.y);
    let warm = smoothstep(0.0, 0.35, sun.y);
    if let Ok((mut light, mut tf)) = sun_q.single_mut() {
        let sun_lux = 9_500.0 * sun_amount * weather.light;
        let moon_lux = 300.0 * moon_amount * lit * weather.light.sqrt();
        let (dir, lux, color) = if sun_lux >= moon_lux {
            let c = srgb(1.0, 0.62, 0.38).lerp(srgb(1.0, 0.97, 0.92), warm);
            (sun, sun_lux, c)
        } else {
            (moon, moon_lux, srgb(0.62, 0.72, 1.0))
        };
        light.illuminance = lux;
        light.color = Color::linear_rgb(color.x, color.y, color.z);
        // Point the light away from the sun (or moon); keep it off the
        // horizontal so shadows never stretch to infinity.
        let d = Vec3::new(dir.x, dir.y.max(0.08), dir.z).normalize();
        *tf = Transform::default().looking_to(-d, Vec3::Y);
    }

    // Ambient: sky light. By day strong enough that shade stays readable; at
    // night dim and blue, just enough to make out shapes under a new moon and
    // clearly more under a full one, so torches really matter.
    let sky_tint = (zenith * 0.4 + horizon * 0.6).normalize_or_zero() * 1.7;
    let night_tint = srgb(0.55, 0.66, 1.0);
    let tint = night_tint.lerp(sky_tint, day).min(Vec3::ONE);
    ambient.color = Color::linear_rgb(tint.x, tint.y, tint.z);
    let night_light = 42.0 + 58.0 * lit * moon_amount;
    ambient.brightness = (night_light + 1_100.0 * day) * (0.55 + 0.45 * weather.light) + flash * 2500.0;

    // Fog. Terrain fogs itself towards the sky in the direction you look (see
    // `atmosphere`, same numbers as the dome below); Bevy's fog covers the rest
    // (creatures, clouds, items) with the plain horizon colour.
    let visibility = (weather.visibility * climate.haze).clamp(30.0, MAX_VISIBILITY);
    let sc = sunset_color.lerp(srgb(1.0, 0.95, 0.85), warm);
    let glow_amount = sunset * (1.0 - cloudy * 0.8);
    let day_haze = 0.35 * day * (1.0 - cloudy);
    for mut fog in &mut fog_q {
        fog.color = Color::linear_rgb(horizon.x, horizon.y, horizon.z);
        let glow = sunset_color * (sunset * (1.0 - cloudy));
        fog.directional_light_color = Color::linear_rgba(glow.x, glow.y, glow.z, 0.6 * sunset);
        fog.directional_light_exponent = 12.0;
        fog.falloff = FogFalloff::Linear { start: visibility * 0.2, end: visibility };
    }
    atmos.params.horizon = horizon.extend(visibility * 0.2);
    atmos.params.glow = sc.extend(visibility);
    atmos.params.sun = sun.extend(glow_amount);
    atmos.params.mist.w = day_haze;
    atmos.night = 1.0 - day;
    // Morning: from just before sunrise until the sun is well up.
    let morning = if clock.time < 0.5 { 1.0 } else { 0.0 };
    atmos.dawn = morning * smoothstep(-0.25, -0.02, sun.y) * (1.0 - smoothstep(0.12, 0.4, sun.y));

    // Down a dungeon (the pocket, `worldgen::in_pocket`) the hour and the
    // weather don't reach: no sun or moon, the same dim ambient day and night,
    // dark haze. The sconces' block light does the lighting.
    if let Ok(eye) = eye.single()
        && crate::delve::in_dungeon(eye.translation)
    {
        if let Ok((mut light, _)) = sun_q.single_mut() {
            light.illuminance = 0.0;
        }
        ambient.color = Color::linear_rgb(1.0, 0.86, 0.7);
        ambient.brightness = DUNGEON_AMBIENT;
        // A close, grey-dark fog: the far end of a hall fades out.
        let dark = DUNGEON_FOG_COLOR;
        clear.0 = Color::linear_rgb(dark.x, dark.y, dark.z);
        for mut fog in &mut fog_q {
            fog.color = Color::linear_rgb(dark.x, dark.y, dark.z);
            fog.directional_light_color = Color::NONE;
            fog.falloff = FogFalloff::Linear { start: DUNGEON_FOG.0, end: DUNGEON_FOG.1 };
        }
        atmos.params.horizon = dark.extend(DUNGEON_FOG.0);
        atmos.params.glow = dark.extend(DUNGEON_FOG.1);
        atmos.params.sun = sun.extend(0.0);
        atmos.params.mist.w = 0.0;
        atmos.night = 0.0;
        atmos.dawn = 0.0;
    }

    // Out on the astral plane (`astral`): a realm of its own. No hour, no
    // overworld weather, sun or moon: a deep violet sky full of stars and a
    // glowing magenta horizon, soft violet light from high above, and a violet
    // haze, all as the plane's own weather has them (`astral::weather`).
    let on_plane = eye.single().is_ok_and(|e| crate::astral::in_astral(e.translation));
    let (zenith, horizon, mid, sun, moon) = match eye.single() {
        Ok(e) if crate::astral::in_astral(e.translation) => {
            let (z, h, fog, light) = match &astral_weather {
                Some(w) => (w.look.zenith, w.look.horizon, w.look.fog, w.look.light),
                None => (ASTRAL_ZENITH, ASTRAL_HORIZON, ASTRAL_FOG, 1.0),
            };
            // A rift's flash warms the haze a little violet. Only a little: a
            // full overworld flash on this dark sky lit the whole screen up and
            // strobed with each flicker. The bolt itself carries the light.
            let h = h + Vec3::new(0.05, 0.02, 0.08) * flash;
            let m = h.lerp(z, 0.6);
            if let Ok((mut light_c, mut tf)) = sun_q.single_mut() {
                light_c.illuminance = 2_800.0 * light;
                light_c.color = Color::linear_rgb(0.8, 0.68, 1.0);
                *tf = Transform::default().looking_to(-Vec3::new(0.25, 1.0, 0.35).normalize(), Vec3::Y);
            }
            ambient.color = Color::linear_rgb(0.72, 0.56, 1.0);
            ambient.brightness = 480.0 * light;
            clear.0 = Color::linear_rgb(h.x, h.y, h.z);
            for mut f in &mut fog_q {
                f.color = Color::linear_rgb(h.x, h.y, h.z);
                f.directional_light_color = Color::NONE;
                f.falloff = FogFalloff::Linear { start: fog.0, end: fog.1 };
            }
            atmos.params.horizon = h.extend(fog.0);
            atmos.params.glow = h.extend(fog.1);
            // The sun and moon are put out of sight, so the stars stay up.
            let gone = Vec3::new(0.2, -0.95, 0.1).normalize();
            atmos.params.sun = gone.extend(0.0);
            atmos.params.mist.w = 0.0;
            atmos.night = 0.0;
            atmos.dawn = 0.0;
            (z, h, m, gone, Vec3::new(-0.2, -0.95, -0.1).normalize())
        }
        _ => (zenith, horizon, mid, sun, moon),
    };

    if let Ok(handle) = dome.single()
        && let Some(mut mat) = materials.get_mut(&handle.0)
    {
        // Inverse rotation, as columns; the shader uses them as rows (transpose = inverse).
        let inv = Mat3::from_quat(star_rotation(clock.time));
        let mut named = [Vec4::ZERO; MAX_NAMED_STARS];
        for (n, s) in named.iter_mut().zip(&sky_stars.named) {
            *n = *s;
        }
        mat.extension.params = SkyParams {
            zenith: zenith.extend(1.0),
            horizon: horizon.extend(1.0),
            sun_dir: sun.extend(if on_plane { 0.0 } else { glow_amount }),
            sun_color: sc.extend(1.0),
            // No moon on the astral plane (0 = not drawn at all; it used to show below you).
            moon_dir: moon.extend(if on_plane { 0.0 } else { 0.35 + 0.65 * (1.0 - day) }),
            extra: Vec4::new((1.0 - smoothstep(-0.32, -0.08, sun.y)) * 1.4, lit, flash * if on_plane { RIFT_DOME_FLASH } else { 0.6 }, cloudy),
            star_x: inv.x_axis.extend(0.0),
            star_y: inv.y_axis.extend(0.0),
            star_z: inv.z_axis.extend(0.0),
            mid: mid.extend(1.0),
            haze: Vec4::new(
                day_haze,
                if MILKY_WAY { 1.0 - smoothstep(-0.3, 0.0, sun.y) } else { 0.0 },
                fog_veil(visibility),
                sky_stars.scope,
            ),
            bow: rainbow_centre(sun).extend(weather.rainbow * smoothstep(0.0, 0.08, sun.y) * (1.0 - 0.7 * cloudy)),
            named,
        };
    }
}

/// Where the rainbow is centred: the point opposite the sun. A real bow sinks
/// below the horizon once the sun is over 42° up; here the centre never drops
/// more than about 14° below it, so a bow after midday rain still shows (lower and flatter).
pub fn rainbow_centre(sun: Vec3) -> Vec3 {
    let anti = -sun;
    Vec3::new(anti.x, anti.y.max(-0.25), anti.z).normalize_or(Vec3::NEG_Y)
}

fn follow_camera(cam: Query<&Transform, (With<FlyCamera>, Without<SkyDome>)>, mut dome: Query<&mut Transform, With<SkyDome>>) {
    if let (Ok(c), Ok(mut d)) = (cam.single(), dome.single_mut()) {
        d.translation = c.translation;
    }
}

/// Glowcaps glow from dusk to dawn (the voxel material's `glow` uniform).
fn night_glow(
    clock: Res<WorldClock>,
    seasons: Res<Seasons>,
    blocks: Res<Blocks>,
    mut materials: ResMut<Assets<VoxelMaterial>>,
    mut last: Local<Option<f32>>,
) {
    let daylight = seasons.blended(seasons.at(&clock), |s| s.daylight);
    let sun = sun_direction(clock.time, daylight);
    let strength = 1.0 - smoothstep(-0.15, 0.08, sun.y);
    if last.is_some_and(|l| (l - strength).abs() < 0.01) {
        return;
    }
    if let Some(h) = &blocks.material
        && let Some(mut m) = materials.get_mut(h)
    {
        m.extension.glow.y = strength;
        *last = Some(strength);
    }
}

/// Tint grass and leaves for the season (see `foliage` in seasons.ron).
fn season_tint(
    clock: Res<WorldClock>,
    seasons: Res<Seasons>,
    blocks: Res<Blocks>,
    mut materials: ResMut<Assets<VoxelMaterial>>,
    mut last: Local<Vec4>,
) {
    let p = seasons.at(&clock);
    let (a, b) = (seasons.list[p.current].foliage, seasons.list[p.next].foliage);
    let ca = Vec3::new(a.color.0, a.color.1, a.color.2);
    let cb = Vec3::new(b.color.0, b.color.1, b.color.2);
    let tint = ca.lerp(cb, p.blend).extend(a.amount + (b.amount - a.amount) * p.blend);
    if (tint - *last).abs().max_element() < 0.005 {
        return;
    }
    let mut done = false;
    for h in [&blocks.material, &blocks.translucent_material].into_iter().flatten() {
        if let Some(mut m) = materials.get_mut(h) {
            m.extension.season = tint;
            done = true;
        }
    }
    if done {
        *last = tint;
    }
}

/// How much of the sky dome fog hides, 0..1, for how far you can see: none
/// past 500 blocks, all of it in mist (under 100).
pub fn fog_veil(visibility: f32) -> f32 {
    1.0 - smoothstep(100.0, 500.0, visibility)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mist_hides_the_sky_and_clear_days_dont() {
        let kinds = crate::weather::WeatherKinds::from_ron(include_str!("../../../assets/data/weather.ron")).unwrap();
        let vis = |n: &str| kinds.list[kinds.find(n).unwrap()].visibility;
        assert_eq!(fog_veil(vis("mist")), 1.0);
        assert_eq!(fog_veil(vis("clear")), 0.0);
        assert!(fog_veil(vis("storm")) > 0.8);
    }

    #[test]
    fn stars_turn_much_slower_than_the_sun() {
        // Over the two hours after dusk, a star on the sky's equator moves a
        // quarter as far as the sun does.
        let (a, b) = (20.0 / 24.0, 22.0 / 24.0);
        let star = |t| star_rotation(t) * Vec3::X;
        let sun_moved = sun_direction(a, 0.5).angle_between(sun_direction(b, 0.5));
        let star_moved = star(a).angle_between(star(b));
        assert!((star_moved - sun_moved * STAR_TURNS_PER_DAY).abs() < 1e-3, "{star_moved} vs {sun_moved}");
        // The moon keeps near the sun's pace (it slips back a little each day
        // through `moon_phase`), far quicker than the stars.
        let moon_moved = moon_direction(a, 0.3).angle_between(moon_direction(b, 0.3));
        assert!(moon_moved > star_moved * 2.0);
        // Same sky at midnight every night.
        assert!(star_rotation(0.0).angle_between(Quat::IDENTITY) < 1e-6);
    }

    #[test]
    fn moon_phases_follow_its_place_in_the_sky() {
        // Full moon: opposite the sun. New moon: next to it.
        let full = moon_direction(0.5, 0.5);
        assert!(full.dot(sun_direction(0.5, 0.5)) < -0.9);
        let new = moon_direction(0.5, 0.0);
        assert!(new.dot(sun_direction(0.5, 0.5)) > 0.9);
        assert!(moon_lit(0.5) > 0.99 && moon_lit(0.0) < 0.01);
        assert_eq!(moon_phase_name(0.5), "full moon");
        assert_eq!(moon_phase_name(0.99), "new moon");
        // The moon rises later each day: at the same hour it sits further back.
        let c = |day| WorldClock { day, time: 0.0, speed: 1.0 };
        let (p0, p1) = (moon_phase(&c(0)), moon_phase(&c(1)));
        assert!(((p1 - p0).rem_euclid(1.0) - 1.0 / LUNAR_DAYS as f32).abs() < 1e-4);
    }

    #[test]
    fn sun_rises_and_sets_on_time() {
        // Equinox: up at 06:00, highest at noon, down at 18:00.
        assert!(sun_direction(0.25, 0.5).y.abs() < 1e-4);
        assert!(sun_direction(0.75, 0.5).y.abs() < 1e-4);
        assert!(sun_direction(0.5, 0.5).y > 0.9);
        assert!(sun_direction(0.0, 0.5).y < -0.9);
        // Longer summer day: still up at 07:00 in the evening.
        assert!(sun_direction(19.0 / 24.0, 0.6).y > 0.0);
        assert!(sun_direction(19.0 / 24.0, 0.5).y < 0.0);
    }
}

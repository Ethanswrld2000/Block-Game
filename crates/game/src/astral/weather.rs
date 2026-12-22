//! The astral plane's own weather (`assets/data/astral_weather.ron`).
//!
//! The plane is a realm of its own: none of the overworld's weather reaches it.
//! While the camera is there, `conditions` writes the plane's weather into
//! `weather::Conditions` (after the overworld's is blended, before its lightning
//! runs), so clouds, rain, snow and rainbows are gone and the wind, felt
//! temperature and lightning everything else reads are the plane's. The
//! overworld's weather keeps its own clock meanwhile and is back when you are.
//!
//! Kinds: Stillness, Starfall (shooting stars), Mote Tide (thick glowing haze),
//! Void Gale (cold wind that pushes you about) and Rift Storm (violet lightning,
//! `lightning` draws it from above the islands down into the void). Each visit
//! starts on a random one; the rules are pure (`AstralWeather::advance`).
//! `BLOCKGAME_ASTRAL_WEATHER=starfall` holds one for screenshots.

use bevy::prelude::*;
use serde::Deserialize;

use crate::camera::FlyCamera;
use crate::notice::Notice;
use crate::weather::Conditions;

/// Seconds a change takes to blend in.
pub const BLEND: f32 = 12.0;
/// Weathers picked ahead of the current one (enough to fill the dial's ring).
const AHEAD: usize = 6;

#[derive(Deserialize, Debug, Clone)]
pub struct Kind {
    pub name: String,
    pub title: String,
    pub about: String,
    pub weight: f32,
    pub seconds: (f32, f32),
    pub zenith: (f32, f32, f32),
    pub mid: (f32, f32, f32),
    pub horizon: (f32, f32, f32),
    pub fog: (f32, f32),
    pub light: f32,
    pub motes: f32,
    pub wind: f32,
    pub chill: f32,
    pub stars: f32,
    pub rifts: bool,
}

#[derive(Deserialize, Debug, Clone)]
pub struct Kinds {
    pub kinds: Vec<Kind>,
}

pub fn load(text: &str) -> Result<Kinds, String> {
    let k: Kinds = ron::from_str(text).map_err(|e| format!("astral_weather.ron: {e}"))?;
    if k.kinds.is_empty() {
        return Err("astral_weather.ron: no kinds".into());
    }
    for kind in &k.kinds {
        if kind.weight <= 0.0 || kind.seconds.0 <= 0.0 || kind.seconds.1 < kind.seconds.0 || kind.fog.1 <= kind.fog.0 {
            return Err(format!("astral_weather.ron: '{}' needs weight > 0, 0 < seconds min <= max and fog start < end", kind.name));
        }
    }
    Ok(k)
}

/// What the plane's weather is like right now (blended between two kinds).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    pub zenith: Vec3,
    pub mid: Vec3,
    pub horizon: Vec3,
    pub fog: (f32, f32),
    pub light: f32,
    pub motes: f32,
    pub wind: f32,
    pub chill: f32,
    pub stars: f32,
}

impl Look {
    pub fn of(k: &Kind) -> Self {
        Self {
            zenith: Vec3::from(k.zenith),
            mid: Vec3::from(k.mid),
            horizon: Vec3::from(k.horizon),
            fog: k.fog,
            light: k.light,
            motes: k.motes,
            wind: k.wind,
            chill: k.chill,
            stars: k.stars,
        }
    }

    pub fn lerp(self, o: Look, t: f32) -> Self {
        let m = |a: f32, b: f32| a + (b - a) * t;
        Self {
            zenith: self.zenith.lerp(o.zenith, t),
            mid: self.mid.lerp(o.mid, t),
            horizon: self.horizon.lerp(o.horizon, t),
            fog: (m(self.fog.0, o.fog.0), m(self.fog.1, o.fog.1)),
            light: m(self.light, o.light),
            motes: m(self.motes, o.motes),
            wind: m(self.wind, o.wind),
            chill: m(self.chill, o.chill),
            stars: m(self.stars, o.stars),
        }
    }
}

/// A weighted pick (`roll` 0..1), never `not` while there is another to pick.
pub fn pick(kinds: &[Kind], not: Option<usize>, roll: f32) -> usize {
    let open = |i: usize| kinds.len() == 1 || Some(i) != not;
    let total: f32 = kinds.iter().enumerate().filter(|(i, _)| open(*i)).map(|(_, k)| k.weight).sum();
    let mut at = roll.clamp(0.0, 0.999_999) * total;
    for (i, k) in kinds.iter().enumerate().filter(|(i, _)| open(*i)) {
        if at < k.weight {
            return i;
        }
        at -= k.weight;
    }
    kinds.iter().enumerate().rposition(|(i, _)| open(i)).unwrap_or(0)
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[derive(Resource)]
pub struct AstralWeather {
    pub kinds: Vec<Kind>,
    pub current: usize,
    pub previous: usize,
    /// 0..1 of the way from `previous` to `current`.
    pub blend: f32,
    /// Seconds until the next change, and how long this one lasts.
    pub left: f32,
    pub total: f32,
    pub look: Look,
    /// Held by `BLOCKGAME_ASTRAL_WEATHER` (never changes).
    pub held: bool,
    /// The weathers to come, in order, with how long each lasts (picked ahead, so the dial can show them).
    pub ahead: Vec<(usize, f32)>,
    /// The visit this weather belongs to (`Astral::visits`).
    visit: u32,
    rng: u32,
}

impl AstralWeather {
    pub fn new(kinds: Vec<Kind>, seed: u32) -> Self {
        let look = Look::of(&kinds[0]);
        Self { kinds, current: 0, previous: 0, blend: 1.0, left: 0.0, total: 0.0, look, held: false, ahead: Vec::new(), visit: 0, rng: seed | 1 }
    }

    fn roll(&mut self) -> f32 {
        self.rng = self.rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.rng >> 8) as f32 / (1u32 << 24) as f32
    }

    fn last(&mut self, k: usize) -> f32 {
        let (lo, hi) = self.kinds[k].seconds;
        lo + (hi - lo) * self.roll()
    }

    /// Keep `AHEAD` weathers picked ahead of the current one.
    fn fill(&mut self) {
        while self.ahead.len() < AHEAD {
            let before = self.ahead.last().map_or(self.current, |a| a.0);
            let r = self.roll();
            let k = pick(&self.kinds, Some(before), r);
            let s = self.last(k);
            self.ahead.push((k, s));
        }
    }

    /// Start afresh on `kind` (or a random one), fully in.
    pub fn begin(&mut self, kind: Option<usize>) {
        let r = self.roll();
        let k = kind.unwrap_or_else(|| pick(&self.kinds, None, r));
        self.current = k;
        self.previous = k;
        self.blend = 1.0;
        self.total = self.last(k);
        self.left = self.total;
        self.look = Look::of(&self.kinds[k]);
        self.ahead.clear();
        self.fill();
    }

    /// What's coming within `span` seconds: (seconds from now it ends, kind), the current one first.
    /// A held weather holds for the whole span.
    pub fn forecast(&self, span: f32) -> Vec<(f32, usize)> {
        if self.held {
            return vec![(span, self.current)];
        }
        let mut out = vec![(self.left.max(0.0), self.current)];
        let mut end = self.left.max(0.0);
        for &(k, s) in &self.ahead {
            if end >= span {
                break;
            }
            end += s;
            out.push((end, k));
        }
        out
    }

    /// Run the weather on by `dt` seconds; the kind it changed to, if it did.
    pub fn advance(&mut self, dt: f32) -> Option<usize> {
        let mut changed = None;
        if !self.held {
            self.left -= dt;
            if self.left <= 0.0 {
                self.fill();
                let (k, s) = self.ahead.remove(0);
                self.previous = self.current;
                self.current = k;
                self.blend = 0.0;
                self.total = s;
                self.left = s;
                self.fill();
                changed = Some(self.current);
            }
        }
        self.blend = (self.blend + dt / BLEND).min(1.0);
        self.look = Look::of(&self.kinds[self.previous]).lerp(Look::of(&self.kinds[self.current]), smooth(self.blend));
        changed
    }

    pub fn now(&self) -> &Kind {
        &self.kinds[self.current]
    }

    /// Rifts strike once a rift storm is half in.
    pub fn rifts(&self) -> bool {
        self.kinds[self.current].rifts && self.blend > 0.5
    }
}

/// `BLOCKGAME_ASTRAL_WEATHER=<name>`: hold that weather on the plane.
fn held_kind(kinds: &[Kind]) -> Option<usize> {
    let n = std::env::var("BLOCKGAME_ASTRAL_WEATHER").ok()?;
    let k = kinds.iter().position(|k| k.name == n);
    if k.is_none() {
        warn!("BLOCKGAME_ASTRAL_WEATHER: no weather called '{n}' in astral_weather.ron");
    }
    k
}

pub fn plugin(app: &mut App) {
    let kinds = load(include_str!("../../../../assets/data/astral_weather.ron")).unwrap_or_else(|e| panic!("{e}"));
    let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(7, |t| t.subsec_nanos());
    app.insert_resource(AstralWeather::new(kinds.kinds, seed))
        .init_gizmo_group::<StarGizmos>()
        .init_resource::<Shooting>()
        .add_systems(crate::menu::GameStartup, setup_gizmos)
        .add_systems(crate::menu::GameUpdate, (tick.before(crate::weather::WeatherSet), shooting_stars));
}

/// A new visit starts the plane's weather afresh; it runs on while you're there.
fn tick(time: Res<Time>, astral: Res<super::Astral>, mut w: ResMut<AstralWeather>, mut toast: MessageWriter<Notice>) {
    if astral.visit.is_none() {
        return;
    }
    if w.visit != astral.visits {
        w.visit = astral.visits;
        let held = held_kind(&w.kinds);
        w.held = held.is_some();
        w.begin(held);
        let k = w.now();
        toast.write(Notice::info(k.title.clone()).detail(k.about.clone()));
        return;
    }
    if let Some(k) = w.advance(time.delta_secs()) {
        let k = &w.kinds[k];
        let n = if k.rifts || k.wind >= 12.0 { Notice::warn(k.title.clone()) } else { Notice::info(k.title.clone()) };
        toast.write(n.detail(k.about.clone()));
    }
}

/// On the plane the overworld's weather doesn't reach: its own takes its place
/// (runs in `weather::WeatherSet`, after the blend, before the lightning).
pub fn conditions(w: Option<Res<AstralWeather>>, cam: Query<&Transform, With<FlyCamera>>, mut c: ResMut<Conditions>) {
    let (Some(w), Ok(tf)) = (w, cam.single()) else { return };
    if !super::in_astral(tf.translation) {
        return;
    }
    let l = w.look;
    c.clouds = 0.0;
    c.cloud_shade = 0.0;
    c.precipitation = 0.0;
    c.rainbow = 0.0;
    c.snowing = false;
    c.visibility = l.fog.1;
    c.light = l.light;
    c.wind = l.wind;
    c.chill = l.chill;
    c.air = 1.0;
    c.lightning = w.rifts();
}

#[derive(Default, Reflect, GizmoConfigGroup)]
struct StarGizmos;

fn setup_gizmos(mut config: ResMut<GizmoConfigStore>) {
    let (c, _) = config.config_mut::<StarGizmos>();
    c.line.width = 2.0;
}

/// Shooting stars: a direction on the sky, the way it runs, its age and life (s).
#[derive(Resource, Default)]
struct Shooting {
    list: Vec<(Vec3, Vec3, f32, f32)>,
    wait: f32,
    rng: u32,
}

/// How far out shooting stars are drawn (inside the sky dome, past the islands' haze).
const STAR_DISTANCE: f32 = 2_400.0;

fn shooting_stars(
    time: Res<Time>,
    w: Res<AstralWeather>,
    astral: Res<super::Astral>,
    cam: Query<&Transform, With<FlyCamera>>,
    mut s: ResMut<Shooting>,
    mut gizmos: Gizmos<StarGizmos>,
) {
    let Ok(tf) = cam.single() else { return };
    if astral.visit.is_none() || !super::in_astral(tf.translation) {
        s.list.clear();
        return;
    }
    let dt = time.delta_secs();
    let mut rand = {
        let mut r = s.rng.max(1);
        move || {
            r = r.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((r >> 8) as f32 / (1u32 << 24) as f32, r)
        }
    };
    s.wait -= dt;
    if w.look.stars > 0.05 && s.wait <= 0.0 {
        let (a, _) = rand();
        let (b, _) = rand();
        let (c, _) = rand();
        let (d, r) = rand();
        s.rng = r;
        // Each comes on average 60/stars seconds after the last.
        s.wait = 60.0 / w.look.stars * (0.3 + 1.4 * a);
        // Somewhere up the sky, mostly ahead of you.
        let fwd = tf.forward().as_vec3();
        let yaw = fwd.z.atan2(fwd.x) + (b - 0.5) * 2.6;
        let up = 0.25 + 0.6 * c;
        let from = Vec3::new(yaw.cos() * (1.0 - up * up).sqrt(), up, yaw.sin() * (1.0 - up * up).sqrt());
        let side = from.cross(Vec3::Y).normalize_or(Vec3::X);
        let run = (side * if d < 0.5 { 1.0 } else { -1.0 } - Vec3::Y * 0.45).normalize() * (0.18 + 0.12 * d);
        s.list.push((from, run, 0.0, 0.6 + 0.6 * b));
    }
    for star in s.list.iter_mut() {
        star.2 += dt;
    }
    s.list.retain(|st| st.2 < st.3);
    let eye = tf.translation;
    for &(from, run, age, life) in &s.list {
        let t = age / life;
        let head = (from + run * t).normalize();
        let tail = (from + run * (t - 0.25).max(0.0)).normalize();
        let fade = (1.0 - t) * (t * 6.0).min(1.0);
        let col = Color::linear_rgba(4.0 * fade, 3.2 * fade, 6.0 * fade, fade);
        gizmos.line_gradient(eye + tail * STAR_DISTANCE, eye + head * STAR_DISTANCE, Color::linear_rgba(1.2, 0.6, 2.0, 0.0), col);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() -> Vec<Kind> {
        load(include_str!("../../../../assets/data/astral_weather.ron")).unwrap().kinds
    }

    #[test]
    fn file_parses_and_has_rifts_starfall_and_a_gale() {
        let k = data();
        assert!(k.iter().any(|k| k.rifts));
        assert!(k.iter().any(|k| k.stars >= 20.0));
        assert!(k.iter().any(|k| k.wind >= 12.0));
        // Blue overhead, purple through the middle; the horizon glows green or blue.
        for kind in &k {
            let (z, m) = (kind.zenith, kind.mid);
            assert!(z.2 > z.0 && z.2 > z.1, "{}: blue zenith", kind.name);
            assert!(m.0 > m.1 && m.2 > m.1, "{}: purple middle", kind.name);
        }
        assert!(k.iter().any(|k| k.horizon.1 > k.horizon.0 && k.horizon.1 > k.horizon.2), "some horizon glows green");
    }

    #[test]
    fn pick_follows_weights_and_never_repeats() {
        let k = data();
        for i in 0..k.len() {
            for r in 0..100 {
                assert_ne!(pick(&k, Some(i), r as f32 / 100.0), i);
            }
        }
        let mut seen = vec![0; k.len()];
        for r in 0..1000 {
            seen[pick(&k, None, r as f32 / 1000.0)] += 1;
        }
        assert!(seen.iter().all(|&n| n > 0), "every kind comes up: {seen:?}");
        assert!(seen[0] > seen[k.len() - 1], "stillness (heaviest) beats the rift storm (lightest)");
    }

    #[test]
    fn weather_changes_when_its_time_is_up_and_blends_in() {
        let mut w = AstralWeather::new(data(), 99);
        w.begin(Some(0));
        let first = w.total;
        assert!(w.advance(first - 1.0).is_none());
        let to = w.advance(2.0).expect("changes");
        assert_ne!(to, 0);
        assert!(w.blend < 0.5 && w.look != Look::of(&w.kinds[to]));
        w.advance(BLEND);
        assert_eq!(w.look, Look::of(&w.kinds[to]));
    }

    #[test]
    fn forecast_lists_what_comes_next_in_order() {
        let mut w = AstralWeather::new(data(), 11);
        w.begin(Some(0));
        let f = w.forecast(600.0);
        assert_eq!(f[0], (w.left, 0));
        assert!(f.len() >= 2 && f.windows(2).all(|p| p[1].0 > p[0].0 && p[1].1 != p[0].1), "{f:?}");
        assert!(f.last().unwrap().0 >= 600.0 || f.len() == AHEAD + 1);
        // What the forecast said comes next is what comes.
        let next = f[1].1;
        assert_eq!(w.advance(w.left + 0.01), Some(next));
    }

    #[test]
    fn held_weather_never_changes() {
        let mut w = AstralWeather::new(data(), 3);
        w.begin(Some(1));
        w.held = true;
        for _ in 0..100 {
            assert!(w.advance(10.0).is_none());
        }
        assert_eq!(w.current, 1);
    }
}

//! Progression: experience and levels (`xp`), the skill tree (`skills`),
//! spells and the focus that powers them, and the skill tree screen (`ui`).
//!
//! XP comes from mining, hunting, crafting and finding places (amounts in
//! `assets/data/progression.ron`). Each level gives an ancestral soul to spend
//! in the three ancestral trees (K). Spells: G levitates (Space rises, Ctrl/C sinks), X calls a
//! light, V warms you. They drain focus, which refills while unused.

pub mod skills;
mod ui;
pub mod xp;

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use crate::camera::FlyCamera;
use crate::interact::Mined;
use crate::player::{Body, MoveMode, Player};
use crate::save::SaveDir;
use crate::notice::Notice;
use crate::survival::{Survival, SurvivalSet};
use skills::{Learned, Perks, Spell, Tree};
use xp::{Level, Progression};

pub struct ProgressPlugin;

impl Plugin for ProgressPlugin {
    fn build(&self, app: &mut App) {
        let tree = Tree::from_ron(include_str!("../../../../assets/data/skills.ron")).unwrap_or_else(|e| panic!("{e}"));
        let prog = Progression::from_ron(include_str!("../../../../assets/data/progression.ron")).unwrap_or_else(|e| panic!("{e}"));
        let progress = Progress::new(&prog);
        app.insert_resource(tree)
            .insert_resource(prog)
            .insert_resource(progress)
            .init_resource::<Perks>()
            .init_resource::<Spells>()
            .insert_resource(Potions::from_ron(include_str!("../../../../assets/data/potions.ron")).unwrap_or_else(|e| panic!("{e}")))
            .add_message::<GainXp>()
            .add_systems(crate::menu::GamePostStartup, load_progress)
            .add_systems(
                crate::menu::GameUpdate,
                (xp_from_mining, xp_from_sky, gain_xp, update_perks, drink, cast, apply_to_body, follow_light)
                    .chain()
                    .after(SurvivalSet)
                    .after(crate::interact::InteractSet),
            )
            .add_systems(crate::menu::GameUpdate, save_progress)
            .add_systems(Last, save_progress_on_exit.run_if(crate::menu::in_game))
            .add_plugins(ui::ProgressUiPlugin);
    }
}

/// Earned experience; `why` shows briefly on screen.
#[derive(Message, Debug, Clone)]
pub struct GainXp {
    pub xp: f32,
    pub why: String,
}

#[derive(Resource, Debug, Clone, Serialize, Deserialize)]
pub struct Progress {
    pub level: Level,
    pub learned: Learned,
    pub focus: f32,
    /// Has stood on a sky island.
    #[serde(default)]
    pub sky: bool,
    /// Places found (village, barrow and region keys), each worth XP once.
    #[serde(default)]
    pub found: std::collections::BTreeSet<String>,
}

impl Progress {
    fn new(p: &Progression) -> Self {
        Self { level: Level::default(), learned: Learned { souls: p.start_points, ..default() }, focus: BASE_FOCUS, sky: false, found: Default::default() }
    }
}

/// Focus everyone has, before skills.
pub const BASE_FOCUS: f32 = 60.0;
const BASE_REGEN: f32 = 2.0;
/// Focus per second while levitating (before skills).
pub(crate) const LEVITATE_DRAIN: f32 = 1.8;
pub(crate) const LIGHT_DRAIN: f32 = 0.8;
pub(crate) const WARMTH_DRAIN: f32 = 1.2;
/// How much warmer the Warmth spell makes cold feel.
pub const WARMTH_SPELL: f32 = 14.0;
/// Levitation: climbing and sinking speed, blocks/s.
pub const LEVITATE_UP: f32 = 10.0;
pub const LEVITATE_DOWN: f32 = 4.0;

/// The spells running now.
#[derive(Resource, Debug, Default, Clone, Copy)]
pub struct Spells {
    pub levitate: bool,
    pub light: bool,
    pub warmth: bool,
    /// Focus ran dry mid-air: drift down instead of dropping.
    pub feather: bool,
    /// Seconds left of a cauldron draught running each spell for free
    /// (levitation, light, warmth).
    pub brewed: [f32; 3],
}

const SPELLS: [Spell; 3] = [Spell::Levitation, Spell::Light, Spell::Warmth];

impl Spells {
    fn on(&mut self, spell: Spell) -> &mut bool {
        match spell {
            Spell::Levitation => &mut self.levitate,
            Spell::Light => &mut self.light,
            Spell::Warmth => &mut self.warmth,
        }
    }

    /// Whether a draught is running this spell now.
    pub fn free(&self, spell: Spell) -> bool {
        self.brewed[SPELLS.iter().position(|s| *s == spell).unwrap_or(0)] > 0.0
    }
}

/// What each cauldron draught does, from `assets/data/potions.ron`.
#[derive(Deserialize, Debug, Clone, Copy, PartialEq)]
pub struct Potion {
    #[serde(default)]
    pub spell: Option<Spell>,
    #[serde(default)]
    pub seconds: f32,
    #[serde(default)]
    pub focus: f32,
    /// Its colour in the bottle (`potion`).
    #[serde(default)]
    pub color: Option<(f32, f32, f32)>,
}

#[derive(Resource, Debug, Clone, Default)]
pub struct Potions(pub std::collections::BTreeMap<String, Potion>);

impl Potions {
    pub fn from_ron(text: &str) -> Result<Self, String> {
        ron::from_str(text).map(Self).map_err(|e| format!("potions.ron: {e}"))
    }
}

/// Drinking a draught: its spell runs for free a while, or focus comes back.
fn drink(
    mut ate: MessageReader<crate::survival::Ate>,
    items: Res<crate::items::Items>,
    potions: Res<Potions>,
    perks: Res<Perks>,
    mut spells: ResMut<Spells>,
    mut progress: ResMut<Progress>,
    mut toast: MessageWriter<Notice>,
) {
    for crate::survival::Ate(id) in ate.read() {
        let Some(p) = potions.0.get(&items.get(*id).name) else { continue };
        if let Some(spell) = p.spell {
            let i = SPELLS.iter().position(|s| *s == spell).unwrap_or(0);
            spells.brewed[i] = spells.brewed[i].max(p.seconds);
            *spells.on(spell) = true;
            spells.feather = false;
            toast.write(Notice::info(format!("{} for {:.0} seconds, without focus", spell.title(), p.seconds)));
        }
        if p.focus > 0.0 {
            progress.focus = (progress.focus + p.focus).min(perks.max_focus());
        }
    }
}

impl Perks {
    pub fn max_focus(&self) -> f32 {
        BASE_FOCUS + self.focus
    }
}

fn screenshot_run() -> bool {
    std::env::var_os("BLOCKGAME_SCREENSHOT").is_some()
}

fn xp_from_mining(mut mined: MessageReader<Mined>, blocks: Res<crate::blocks::Blocks>, prog: Res<Progression>, mut gain: MessageWriter<GainXp>) {
    let mut total = 0.0;
    for m in mined.read() {
        let h = blocks.registry.get(m.block).hardness.max(0.0);
        total += (h * prog.xp.mine).min(prog.xp.mine_cap);
    }
    if total > 0.0 {
        gain.write(GainXp { xp: total, why: String::new() });
    }
}

/// The first time you stand on a sky island.
fn xp_from_sky(
    player: Res<Player>,
    mode: Res<MoveMode>,
    generator: Option<Res<crate::world::Generator>>,
    prog: Res<Progression>,
    mut progress: ResMut<Progress>,
    mut gain: MessageWriter<GainXp>,
) {
    let Some(generator) = generator else { return };
    if progress.sky || *mode != MoveMode::Walk || !player.on_ground || player.pos.y < 300.0 {
        return;
    }
    let (x, z) = (player.pos.x.floor() as i32, player.pos.z.floor() as i32);
    if generator.0.island_span(x, z).is_some() {
        progress.sky = true;
        gain.write(GainXp { xp: prog.xp.sky_island, why: "First steps on a sky island".into() });
    }
}

fn gain_xp(mut gains: MessageReader<GainXp>, prog: Res<Progression>, mut progress: ResMut<Progress>, mut toast: MessageWriter<Notice>, s: Res<Survival>) {
    for g in gains.read() {
        if s.dead_for.is_some() {
            continue;
        }
        if !g.why.is_empty() {
            toast.write(Notice::xp(g.why.clone(), g.xp));
        }
        let p = &mut *progress;
        let up = p.level.add(&prog, g.xp);
        if up > 0 {
            p.learned.souls += up * prog.points;
            toast.write(Notice::good(format!("Level {}!", p.level.level)).detail(format!("{} ancestral soul{} to spend (K)", p.learned.souls, if p.learned.souls == 1 { "" } else { "s" })));
        }
    }
}

fn update_perks(tree: Res<Tree>, progress: Res<Progress>, mut perks: ResMut<Perks>) {
    if progress.is_changed() {
        let p = progress.learned.perks(&tree);
        if *perks != p {
            *perks = p;
        }
    }
}

/// Spell keys and the focus they burn.
#[allow(clippy::too_many_arguments)]
fn cast(
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    menus: Res<crate::camera::Menus>,
    mode: Res<MoveMode>,
    perks: Res<Perks>,
    player: Res<Player>,
    s: Res<Survival>,
    mut spells: ResMut<Spells>,
    mut progress: ResMut<Progress>,
    mut toast: MessageWriter<Notice>,
) {
    let dt = time.delta_secs();
    let dead = s.dead_for.is_some();
    if !menus.open && !dead && *mode == MoveMode::Walk {
        for (key, spell) in [(KeyCode::KeyG, Spell::Levitation), (KeyCode::KeyX, Spell::Light), (KeyCode::KeyV, Spell::Warmth)] {
            if !keys.just_pressed(key) {
                continue;
            }
            if !perks.spells.contains(&spell) {
                toast.write(Notice::info(format!("You haven't learned {} (K for skills)", spell.title())));
                continue;
            }
            let on = match spell {
                Spell::Levitation => &mut spells.levitate,
                Spell::Light => &mut spells.light,
                Spell::Warmth => &mut spells.warmth,
            };
            if !*on && progress.focus < 3.0 {
                toast.write(Notice::info("Not enough focus"));
                continue;
            }
            *on = !*on;
        }
    }
    if dead {
        *spells = Spells::default();
    }
    // Draughts wear off; a spell you know keeps going on your own focus.
    for (i, spell) in SPELLS.iter().enumerate() {
        if spells.brewed[i] <= 0.0 {
            continue;
        }
        spells.brewed[i] = (spells.brewed[i] - dt).max(0.0);
        if spells.brewed[i] <= 0.0 {
            let known = perks.spells.contains(spell);
            if !known {
                if *spell == Spell::Levitation && spells.levitate {
                    spells.feather = true;
                }
                *spells.on(*spell) = false;
            }
            toast.write(Notice::info(format!("The {} draught wears off", spell.title())));
        }
    }
    let max = perks.max_focus();
    let costs = |s: Spell| !spells.free(s);
    let drain = if spells.levitate && costs(Spell::Levitation) { LEVITATE_DRAIN * (1.0 - perks.levitate_cost.min(0.8)) } else { 0.0 }
        + if spells.light && costs(Spell::Light) { LIGHT_DRAIN } else { 0.0 }
        + if spells.warmth && costs(Spell::Warmth) { WARMTH_DRAIN } else { 0.0 };
    let p = progress.bypass_change_detection();
    // Like the clock, focus stands still during a screenshot run.
    let drain = if screenshot_run() { 0.0 } else { drain };
    if drain > 0.0 {
        p.focus -= drain * dt;
    } else {
        p.focus = (p.focus + (BASE_REGEN + perks.focus_regen) * dt).min(max);
    }
    p.focus = p.focus.min(max);
    if p.focus <= 0.0 {
        p.focus = 0.0;
        if spells.levitate && !spells.free(Spell::Levitation) {
            spells.feather = true;
            toast.write(Notice::info("Your focus is spent: drifting down"));
        }
        for spell in SPELLS {
            if !spells.free(spell) {
                *spells.on(spell) = false;
            }
        }
    }
    // Feather fall lasts until you land.
    if spells.feather && (player.on_ground || player.in_water) {
        spells.feather = false;
    }
}

/// Skills and spells change how the body moves.
fn apply_to_body(perks: Res<Perks>, spells: Res<Spells>, mut body: ResMut<Body>) {
    body.speed *= 1.0 + perks.speed;
    body.jump *= perks.jump_speed();
    body.levitate = spells.levitate;
    body.feather = spells.feather;
}

#[derive(Component)]
struct SpellLight;

/// The Light spell: a soft light floating over your shoulder.
fn follow_light(
    mut commands: Commands,
    time: Res<Time>,
    spells: Res<Spells>,
    cam: Single<&Transform, (With<FlyCamera>, Without<SpellLight>)>,
    mut q: Query<(Entity, &mut Transform), With<SpellLight>>,
) {
    let want = cam.translation + cam.right() * 0.7 + Vec3::Y * 0.9;
    match (spells.light, q.single_mut()) {
        (true, Ok((_, mut tf))) => {
            let t = time.elapsed_secs();
            let bob = Vec3::Y * (t * 2.0).sin() * 0.08;
            tf.translation = tf.translation.lerp(want + bob, (time.delta_secs() * 6.0).min(1.0));
        }
        (true, Err(_)) => {
            commands.spawn((
                SpellLight,
                PointLight { color: Color::srgb(0.75, 0.88, 1.0), intensity: 90_000.0, range: 16.0, shadow_maps_enabled: false, ..default() },
                Transform::from_translation(want),
            ));
        }
        (false, Ok((e, _))) => commands.entity(e).despawn(),
        (false, Err(_)) => {}
    }
}

/// `progress.ron` from before the ancestral trees: the old skill tree's nodes.
#[derive(Deserialize)]
struct OldProgress {
    level: Level,
    focus: f32,
    #[serde(default)]
    sky: bool,
    #[serde(default)]
    found: std::collections::BTreeSet<String>,
}

/// Every soul a character has earned: the start, one per level, one per sky shrine.
fn souls_earned(prog: &Progression, p: &Progress) -> u32 {
    let shrines = p.found.iter().filter(|k| k.starts_with("shrine:")).count() as u32;
    prog.start_points + p.level.level.saturating_sub(1) * prog.points + shrines
}

fn load_progress(dir: Res<SaveDir>, tree: Res<Tree>, prog: Res<Progression>, mut progress: ResMut<Progress>, mut perks: ResMut<Perks>, mut spells: ResMut<Spells>) {
    if !screenshot_run()
        && let Ok(text) = std::fs::read_to_string(dir.file("progress.ron"))
    {
        match ron::from_str::<Progress>(&text) {
            Ok(p) => *progress = p,
            Err(e) => match ron::from_str::<OldProgress>(&text) {
                // The old tree is gone: everything earned comes back as souls.
                Ok(old) => {
                    *progress = Progress { level: old.level, learned: Learned::default(), focus: old.focus, sky: old.sky, found: old.found };
                    progress.learned.souls = souls_earned(&prog, &progress);
                }
                Err(_) => warn!("progress.ron: {e}"),
            },
        }
    }
    // Skills taken out of skills.ron give their souls back.
    if progress.learned.drop_unknown(&tree) > 0 {
        progress.learned.souls = souls_earned(&prog, &progress).saturating_sub(progress.learned.spent(&tree));
    }
    // `BLOCKGAME_SKILLS=n` hands out n extra souls and learns the Magician's first two skills (for screenshots).
    if let Ok(n) = std::env::var("BLOCKGAME_SKILLS").map(|v| v.parse::<u32>().unwrap_or(0)) {
        progress.learned.souls += n;
        for id in ["mg_spark", "mg_rising"] {
            if let Some(s) = tree.find(id) {
                let _ = progress.learned.take(&tree, s);
            }
        }
    }
    *perks = progress.learned.perks(&tree);
    // `BLOCKGAME_CAST=levitate,light,warmth` starts with those spells running (for screenshots).
    if let Ok(list) = std::env::var("BLOCKGAME_CAST") {
        spells.levitate = list.contains("levitate");
        spells.light = list.contains("light");
        spells.warmth = list.contains("warmth");
    }
}

fn store(dir: &SaveDir, p: &Progress) {
    match ron::ser::to_string_pretty(p, ron::ser::PrettyConfig::default()) {
        Ok(text) => {
            if let Err(e) = std::fs::write(dir.file("progress.ron"), text) {
                warn!("saving progress.ron: {e}");
            }
        }
        Err(e) => warn!("progress.ron: {e}"),
    }
}

fn save_progress(time: Res<Time>, mut timer: Local<f32>, dir: Res<SaveDir>, p: Res<Progress>) {
    *timer += time.delta_secs();
    if *timer < 30.0 || screenshot_run() {
        return;
    }
    *timer = 0.0;
    store(&dir, &p);
}

fn save_progress_on_exit(mut exit: MessageReader<AppExit>, dir: Res<SaveDir>, p: Res<Progress>) {
    if exit.read().next().is_some() && !screenshot_run() {
        store(&dir, &p);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Balance: with the Magician's first two skills a full focus bar
    /// lifts you from sea level to the lowest sky islands.
    #[test]
    fn levitation_reaches_the_sky_islands() {
        let tree = Tree::from_ron(include_str!("../../../../assets/data/skills.ron")).unwrap();
        let prog = Progression::from_ron(include_str!("../../../../assets/data/progression.ron")).unwrap();
        let mut p = Progress::new(&prog);
        p.learned.souls += prog.points; // level 2
        p.learned.take(&tree, tree.find("mg_spark").unwrap()).unwrap();
        p.learned.take(&tree, tree.find("mg_rising").unwrap()).unwrap();
        let perks = p.learned.perks(&tree);
        assert!(perks.spells.contains(&Spell::Levitation));
        let seconds = perks.max_focus() / (LEVITATE_DRAIN * (1.0 - perks.levitate_cost));
        let climb = seconds * LEVITATE_UP;
        let lowest_island_top = (worldgen::SKY_MIN + 40) as f32;
        assert!(climb > lowest_island_top - worldgen::SEA_LEVEL as f32, "climbs {climb:.0} blocks");
    }

    /// A save from the old skill tree loads with every earned soul back.
    #[test]
    fn old_saves_get_their_souls_back() {
        let prog = Progression::from_ron(include_str!("../../../../assets/data/progression.ron")).unwrap();
        let text = r#"(level: (level: 4, xp: 10.0), learned: (taken: [Major(0), Minor(0, 2)], points: 1), focus: 30.0, found: ["shrine:1,2,3"])"#;
        assert!(ron::from_str::<Progress>(text).is_err());
        let old: OldProgress = ron::from_str(text).unwrap();
        let p = Progress { level: old.level, learned: Learned::default(), focus: old.focus, sky: old.sky, found: old.found };
        assert_eq!(souls_earned(&prog, &p), prog.start_points + 3 * prog.points + 1);
    }
}

//! The way into a dungeon. Nobody walks in: Brindlespheimer's spell lifts you
//! out of your body (`dungeon::spirit`), and the warp takes the spirit down.
//!
//! The pull (`PULL` seconds): the view widens and rolls, the camera drifts up,
//! light streaks rush out from the middle of the screen, thicken and whiten, and
//! melt into a glowing white screen. Then the run's floor is built and you stand
//! in its start room. The white holds (breathing gently) while the place loads:
//! the ground under you and every chunk round you meshed and drawn
//! (`World::drawn_around`). Then you're marked ready, cutscene `D_enter`
//! (cutscenes.ron) starts at once, dropping you from near the room's ceiling to the
//! floor and looking round the room, and the white clears over it. The dungeon's title card shows when it ends.
//! Every run starts this way, and so does every astral plane visit
//! (`astral::arrive` starts the cutscene there).

use std::f32::consts::TAU;
use std::sync::Arc;

use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};
use worldgen::Dungeon;

use super::{save, Travel};
use crate::camera::{FlyCamera, Menus};
use crate::world::camera_chunk;
use crate::cutscene::{Playing, StartCutscene};
use crate::dungeon::spirit::{CastUi, Spirit};
use crate::inventory::Inventory;
use crate::items::Items;
use crate::npc::talk::KeepShown;
use crate::save::SaveDir;
use crate::sound::PlaySound;
use crate::station::particles::{Burst, BurstKind};
use crate::notice::Notice;

/// The cutscene that drops you into the start room.
pub const ENTER_CUTSCENE: &str = "D_enter";
/// Seconds the pull takes, up to the full glare.
const PULL: f32 = 1.9;
/// Seconds the glare takes to clear once the cutscene is running.
const CLEAR: f32 = 0.7;
/// Give up waiting for the place to load after this long (seconds) and go on anyway.
const WAIT_MAX: f32 = 20.0;
/// Chunks round you (across, and up and down) that must be drawn before the white clears.
const LOAD_XZ: i32 = 2;
const LOAD_Y: i32 = 1;
/// How much wider the view gets at the end of the pull (degrees).
const STRETCH: f32 = 45.0;
/// How far the view rolls over the pull (radians).
const TWIST: f32 = 0.5;
/// How far the camera drifts up over the pull (blocks).
const LIFT: f32 = 1.2;
const STREAKS: usize = 36;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Stage {
    /// Pulled away from the entrance.
    Pull,
    /// The floor is built; waiting for its ground and the cutscene.
    Arrive,
    /// The cutscene plays; the glare clears.
    Reveal,
}

#[derive(Resource, Default)]
pub struct Warp {
    stage: Option<Stage>,
    dungeon: Option<Arc<Dungeon>>,
    /// Seconds into the current stage (real time).
    t: f32,
    /// The cutscene has been seen playing.
    seen: bool,
    /// The new place has loaded round you (Arrive).
    loaded: bool,
    /// Where the camera was when the pull began.
    from: Option<Vec3>,
    /// Going to story place n's astral islands (`astral`) instead of the floors.
    astral: Option<u8>,
}

impl Warp {
    /// Start the warp down into `d`.
    pub fn start(&mut self, d: Arc<Dungeon>) {
        *self = Warp { stage: Some(Stage::Pull), dungeon: Some(d), ..default() };
    }

    /// Start the warp out to story place n's astral islands.
    pub fn start_astral(&mut self, d: Arc<Dungeon>, n: u8) {
        *self = Warp { stage: Some(Stage::Pull), dungeon: Some(d), astral: Some(n), ..default() };
    }

    pub fn busy(&self) -> bool {
        self.stage.is_some()
    }

    /// How much of the screen the glare covers (0..1).
    fn glare(&self) -> f32 {
        match self.stage {
            None => 0.0,
            Some(Stage::Pull) => smooth((self.t - 0.5) / (PULL - 0.5)),
            Some(Stage::Arrive) => 1.0,
            Some(Stage::Reveal) => 1.0 - smooth(self.t / CLEAR),
        }
    }

    /// How far into the pull (0..1); 0 outside it.
    fn pull(&self) -> f32 {
        if self.stage == Some(Stage::Pull) { (self.t / PULL).clamp(0.0, 1.0) } else { 0.0 }
    }
}

/// The glow over the white: clear in the middle, pale blue towards the corners.
/// `cover` 0..1 is how much the white covers; `breath` 0..1 swells the edge.
/// Stops stay at fixed positions; only their alpha moves.
fn glow_gradient(cover: f32, breath: f32) -> BackgroundGradient {
    let edge = |a: f32| Color::srgba(0.72, 0.84, 1.0, a * cover);
    BackgroundGradient::from(RadialGradient::new(
        UiPosition::CENTER,
        RadialGradientShape::FarthestCorner,
        vec![
            ColorStop::percent(edge(0.0), 25.0),
            ColorStop::percent(edge(0.12 + 0.06 * breath), 70.0),
            ColorStop::percent(edge(0.38 + 0.12 * breath), 100.0),
        ],
    ))
}

fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

#[derive(Component)]
pub(super) struct Wash;

/// The glow over the white: a bright middle fading to pale blue at the edges, breathing while it loads.
#[derive(Component)]
pub(super) struct Glow;

/// A light streak: its angle round the screen's middle, speed and starting phase.
#[derive(Component)]
pub(super) struct Streak {
    angle: f32,
    speed: f32,
    phase: f32,
}

pub(super) fn spawn_ui(mut commands: Commands) {
    commands
        .spawn((
            CastUi,
            KeepShown,
            Node { position_type: PositionType::Absolute, width: Val::Percent(100.0), height: Val::Percent(100.0), overflow: Overflow::clip(), ..default() },
            GlobalZIndex(58),
            Pickable::IGNORE,
            Visibility::Hidden,
        ))
        .with_children(|c| {
            for i in 0..STREAKS {
                // Spread round evenly, nudged by a fixed hash so they don't look ruled.
                let j = ((i as f32 * 12.9898).sin() * 43_758.547).fract().abs();
                c.spawn((
                    Streak { angle: (i as f32 + j * 0.8) / STREAKS as f32 * TAU, speed: 0.7 + j * 0.8, phase: j },
                    Node { position_type: PositionType::Absolute, left: Val::Percent(50.0), top: Val::Percent(50.0), width: Val::Px(0.0), height: Val::Px(3.0), ..default() },
                    BackgroundColor(Color::NONE),
                    UiTransform::default(),
                    Pickable::IGNORE,
                ));
            }
            c.spawn((
                Wash,
                Node { position_type: PositionType::Absolute, width: Val::Percent(100.0), height: Val::Percent(100.0), ..default() },
                BackgroundColor(Color::NONE),
                Pickable::IGNORE,
            ));
            c.spawn((
                Glow,
                Node { position_type: PositionType::Absolute, width: Val::Percent(100.0), height: Val::Percent(100.0), ..default() },
                glow_gradient(0.0, 0.0),
                Pickable::IGNORE,
            ));
        });
}

/// Runs the warp: the pull, the floor built under you, the cutscene and the glare clearing.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(super) fn run(
    mut t: Travel,
    real: Res<Time<Real>>,
    mut warp: ResMut<Warp>,
    (mut spirit, mut menus, playing): (ResMut<Spirit>, ResMut<Menus>, Res<Playing>),
    (inv, items, dir, mut arrive): (Res<Inventory>, Res<Items>, Res<SaveDir>, ResMut<crate::astral::Arrive>),
    mut proj: Query<&mut Projection, With<FlyCamera>>,
    mut cursor: Single<&mut CursorOptions, With<PrimaryWindow>>,
    settings: Option<Res<crate::settings::Settings>>,
    (mut sounds, mut bursts, mut toast, mut cutscene): (
        MessageWriter<PlaySound>,
        MessageWriter<Burst>,
        MessageWriter<Notice>,
        MessageWriter<StartCutscene>,
    ),
    window: Single<&Window, With<PrimaryWindow>>,
    mut ui: Query<&mut Visibility, (With<CastUi>, With<KeepShown>, Without<ChildOf>)>,
    mut wash: Query<&mut BackgroundColor, (With<Wash>, Without<Streak>)>,
    mut glow: Query<&mut BackgroundGradient, With<Glow>>,
    mut streaks: Query<(&Streak, &mut Node, &mut UiTransform, &mut BackgroundColor), Without<Wash>>,
) {
    let Some(stage) = warp.stage else {
        for mut v in &mut ui {
            if *v != Visibility::Hidden {
                *v = Visibility::Hidden;
            }
        }
        return;
    };
    let dt = real.delta_secs().min(0.05);
    let before = warp.t;
    warp.t += dt;
    let now = warp.t;
    let base_fov = settings.as_ref().map_or(70.0, |s| s.fov);
    match stage {
        Stage::Pull => {
            menus.open = true;
            menus.still = true;
            if before == 0.0 {
                sounds.write(PlaySound::new("spell_on").gain(0.9).speed(1.4));
            }
            if before < PULL - 0.25 && now >= PULL - 0.25 {
                sounds.write(PlaySound::new("craft_pop").gain(1.0).speed(0.6));
            }
            let k = warp.pull();
            let ease = k * k;
            // Stretch, twist and lift the view (after the player has set it this frame).
            for mut p in &mut proj {
                if let Projection::Perspective(p) = &mut *p {
                    p.fov = (base_fov + STRETCH * ease).to_radians();
                }
            }
            for (mut tf, fly) in &mut t.cam {
                let from = *warp.from.get_or_insert(tf.translation);
                tf.translation = from + Vec3::Y * LIFT * ease;
                tf.rotation = Quat::from_euler(EulerRot::YXZ, fly.yaw, fly.pitch + 0.15 * ease, TWIST * ease);
            }
            // Sparkles drawn in round you.
            if (before * 10.0).floor() != (now * 10.0).floor()
                && let Some((tf, _)) = t.cam.iter().next()
            {
                let a = now * 7.0;
                let around = tf.translation + tf.rotation * Vec3::new(a.cos() * 0.9, a.sin() * 0.6, -1.4);
                bursts.write(Burst::new(around, BurstKind::Sparkle, 3));
                bursts.write(Burst::new(tf.translation + tf.forward() * 2.0, BurstKind::Wisp, 2));
            }
            if now >= PULL {
                // Down: the floor is built and you stand in its start room.
                for mut p in &mut proj {
                    if let Projection::Perspective(p) = &mut *p {
                        p.fov = base_fov.to_radians();
                    }
                }
                spirit.hold = false;
                if let Some(n) = warp.astral {
                    // Out onto the islands: `astral` lays them out, stands you on the
                    // start island and starts the same drop-in cutscene.
                    arrive.0 = Some(n);
                    warp.stage = Some(Stage::Arrive);
                    warp.t = 0.0;
                } else {
                    if let Some(d) = warp.dungeon.clone() {
                        t.begin(d, None, &inv, &items);
                        save(&t.below.delve, &dir);
                    }
                    cutscene.write(StartCutscene(ENTER_CUTSCENE.into()));
                    warp.stage = Some(Stage::Arrive);
                    warp.t = 0.0;
                }
            }
        }
        Stage::Arrive => {
            menus.open = true;
            menus.still = true;
            // Hold the white until the place round you is built and drawn. `menus.still`
            // keeps the player from marking itself ready, so the warp does it here,
            // and the waiting cutscene starts on the next frame.
            if !warp.loaded {
                let feet = voxel::BlockPos::from_world(t.player.pos.to_array());
                let ground = t.world.block(voxel::BlockPos::new(feet.x, feet.y - 1, feet.z)).is_some() && t.world.block(feet).is_some();
                let drawn = t.cam.iter().next().is_some_and(|(tf, _)| t.world.drawn_around(camera_chunk(tf), LOAD_XZ, LOAD_Y));
                if (ground && drawn) || now > WAIT_MAX {
                    warp.loaded = true;
                    t.player.ready = true;
                }
            }
            if playing.active() {
                warp.seen = true;
                warp.stage = Some(Stage::Reveal);
                warp.t = 0.0;
                sounds.write(PlaySound::new("spell_off").gain(0.7).speed(0.8));
            } else if now > WAIT_MAX + 2.0 {
                // No cutscene: just clear the glare and hand back.
                warp.stage = Some(Stage::Reveal);
                warp.t = 0.0;
            }
        }
        Stage::Reveal => {
            if !playing.active() && (warp.seen || now >= CLEAR) {
                if !warp.seen {
                    menus.open = false;
                    menus.still = false;
                    cursor.grab_mode = CursorGrabMode::Locked;
                    cursor.visible = false;
                }
                if let (Some(d), Some(run)) = (warp.dungeon.clone(), t.below.run) {
                    let theme = &t.generator.0.delves.themes[d.theme].def;
                    toast.write(Notice::place(d.name.clone(), format!("{} . Floor {} of {}", theme.title, run.floor, run.floors)));
                    toast.write(Notice::info(format!("Your spirit falls into {}: floor {} of {}", d.name, run.floor, run.floors)));
                }
                *warp = Warp::default();
            }
        }
    }

    // The overlay: a faint blue wash, streaks rushing out that thicken and whiten
    // and melt into a glowing white, held while the place loads.
    let glare = warp.glare();
    let pull = warp.pull();
    let breath = if warp.stage == Some(Stage::Arrive) { 0.5 - 0.5 * (now * 2.4).cos() } else { 0.0 };
    let on = warp.busy();
    for mut v in &mut ui {
        let want = if on { Visibility::Inherited } else { Visibility::Hidden };
        if *v != want {
            *v = want;
        }
    }
    for mut c in &mut wash {
        let w = smooth(glare);
        // Deep blue first, then pure white as it covers (fully, outside the pull too).
        let tint = 0.25 * smooth(pull * 3.0) * (1.0 - glare);
        c.0 = Color::srgba(0.35 + 0.65 * w, 0.6 + 0.4 * w, 1.0, (tint + glare).min(1.0));
    }
    for mut g in &mut glow {
        *g = glow_gradient(glare, breath);
    }
    let half = window.size().length() * 0.5;
    // Streaks stay until the white has all but covered them, so they melt into it.
    let streaking = smooth(pull * 2.5) * (1.0 - smooth((glare - 0.85) / 0.15));
    for (s, mut node, mut tf, mut c) in &mut streaks {
        if streaking <= 0.0 {
            if c.0 != Color::NONE {
                c.0 = Color::NONE;
            }
            continue;
        }
        // Each streak runs out from near the middle to past the edge, faster as the pull goes on.
        let go = (s.phase + now * s.speed * (0.8 + 2.5 * pull)).fract();
        let dist = 30.0 + go * go * half;
        let len = (20.0 + 220.0 * go * (0.4 + pull)) * (1.0 + 1.5 * glare);
        let thick = 3.0 + 14.0 * glare * glare;
        node.width = Val::Px(len);
        node.height = Val::Px(thick);
        node.margin = UiRect { left: Val::Px(-len * 0.5), top: Val::Px(-thick * 0.5), ..default() };
        let dir = Vec2::from_angle(s.angle);
        tf.translation = Val2::px(dir.x * dist, dir.y * dist);
        tf.rotation = Rot2::radians(s.angle);
        // Pale blue to white as the glare comes up.
        c.0 = Color::srgba(0.75 + 0.25 * glare, 0.9 + 0.1 * glare, 1.0, (0.85 + 0.15 * glare) * streaking * (1.0 - go * 0.6 * (1.0 - glare)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_glare_covers_the_jump_and_clears_after() {
        let mut w = Warp::default();
        assert_eq!(w.glare(), 0.0);
        w.stage = Some(Stage::Pull);
        assert!(w.glare() < 0.01, "the pull starts clear");
        w.t = PULL;
        assert!((w.glare() - 1.0).abs() < 1e-4, "fully covered when the floor is built");
        w.stage = Some(Stage::Arrive);
        assert_eq!(w.glare(), 1.0);
        w.stage = Some(Stage::Reveal);
        w.t = 0.0;
        assert_eq!(w.glare(), 1.0);
        w.t = CLEAR;
        assert!(w.glare() < 1e-4);
    }

    #[test]
    fn the_enter_cutscene_is_in_the_book() {
        let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/data/cutscenes.ron")).unwrap();
        let book = crate::cutscene::script::load(&text).unwrap();
        let c = book.iter().find(|c| c.id == ENTER_CUTSCENE).expect("D_enter");
        assert!(c.trigger.is_none(), "only the warp starts it");
        assert!(c.steps.iter().any(|s| matches!(s, crate::cutscene::script::Step::Dive(..))), "it drops you in");
    }
}

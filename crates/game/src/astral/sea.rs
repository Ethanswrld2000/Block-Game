//! The Flooded Crypt's sea: poisonous water in place of the void, and its tide.
//!
//! A theme with a `sea` (dungeons.ron) lays its astral islands out as stone
//! pillars standing in `foul_water` (`worldgen::astral`). Being in it drains
//! Blood (`poison` a second, and for `linger` seconds after you climb out).
//! Some plain islands are low pillars just over the water; every `every`
//! seconds a bell tolls (`tide_bell`) and `warn` seconds later the tide rises
//! `height` blocks over them, holds, then drains. The tide isn't blocks: the
//! generated water stays at its calm height and a flat sheet of the same water
//! (`chunk_mesh::sheet_mesh`) rises over it. `Tide::level` is the water's top
//! now, and `Tide::water_at` says whether a point is under it; `player` swims
//! in it like any water. Screenshots: `BLOCKGAME_TIDE=1` holds the tide full.

use bevy::prelude::*;
use worldgen::delve::TideDef;

use super::Astral;
use crate::blocks::Blocks;
use crate::camera::FlyCamera;
use crate::notice::Notice;
use crate::player::Player;
use crate::sound::PlaySound;
use crate::survival::health::Layer;
use crate::survival::Survival;
use crate::world::Generator;

/// The calm water's top sits this far under its top block's upper face (as the mesher draws it).
pub const WATERLINE: f32 = 0.12;
/// How wide the tide's sheet is (blocks), centred on the camera.
const SHEET: f32 = 1024.0;

pub fn plugin(app: &mut App) {
    app.init_resource::<Tide>().add_systems(crate::menu::GameUpdate, (run_tide, poison).chain().after(super::run_visit));
}

/// Where the tide is in its cycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Phase {
    #[default]
    Calm,
    /// The bell has tolled: it rises soon.
    Warning,
    Rising,
    High,
    Falling,
}

/// How high the tide is (0 calm .. 1 full) `seconds` into a visit, and its phase.
pub fn tide_at(def: &TideDef, seconds: f32) -> (Phase, f32) {
    let u = seconds - def.first;
    if u < 0.0 {
        return (if u >= -def.warn { Phase::Warning } else { Phase::Calm }, 0.0);
    }
    let c = u.rem_euclid(def.every);
    let ease = |t: f32| t * t * (3.0 - 2.0 * t);
    if c < def.rise {
        (Phase::Rising, ease(c / def.rise))
    } else if c < def.rise + def.high {
        (Phase::High, 1.0)
    } else if c < def.rise + def.high + def.fall {
        (Phase::Falling, 1.0 - ease((c - def.rise - def.high) / def.fall))
    } else if c >= def.every - def.warn {
        (Phase::Warning, 0.0)
    } else {
        (Phase::Calm, 0.0)
    }
}

/// The sea of the visit you're on, if it has one.
#[derive(Resource, Default)]
pub struct Tide {
    /// The water's top now (world y); `None` off a sea.
    pub level: Option<f32>,
    pub phase: Phase,
    /// Blood lost per second in it.
    pub poison: f32,
    /// Seconds of poison still to come after climbing out.
    left: f32,
    linger: f32,
}

impl Tide {
    /// Is a point under the sea's water now (inside the rim; a solid block there is still solid)?
    pub fn water_at(&self, p: Vec3) -> bool {
        self.level.is_some_and(|l| p.y < l && worldgen::astral::in_sea(p.x.floor() as i32, p.z.floor() as i32))
    }
}

/// Follow the tide: its height, the bell and notices, and the sheet of water it rises as.
#[allow(clippy::too_many_arguments)]
fn run_tide(
    mut commands: Commands,
    astral: Res<Astral>,
    generator: Res<Generator>,
    blocks: Res<Blocks>,
    mut tide: ResMut<Tide>,
    cam: Query<&Transform, (With<FlyCamera>, Without<Sheet>)>,
    mut sheet: Query<(Entity, &mut Transform, &mut Visibility), With<Sheet>>,
    mut meshes: ResMut<Assets<Mesh>>,
    (mut sound, mut toast): (MessageWriter<PlaySound>, MessageWriter<Notice>),
) {
    let here = astral.visit.as_ref().and_then(|v| {
        let sea = generator.0.delves.themes[v.dungeon.theme].sea.as_ref()?;
        let levels = v.area.sea?;
        Some((v.seconds, sea.def.clone(), levels))
    });
    let Some((seconds, def, levels)) = here else {
        if tide.level.is_some() {
            *tide = Tide::default();
        }
        for (e, ..) in &sheet {
            commands.entity(e).despawn();
        }
        return;
    };
    let (phase, f) = tide_at(&def.tide, seconds);
    // `BLOCKGAME_TIDE=0.8` holds the tide that high for screenshots.
    let (phase, f) = std::env::var("BLOCKGAME_TIDE").ok().and_then(|v| v.parse::<f32>().ok()).map_or((phase, f), |h| (Phase::High, h.clamp(0.0, 1.0)));
    if phase != tide.phase && tide.level.is_some() {
        match phase {
            Phase::Warning => {
                sound.write(PlaySound::new("tide_bell"));
                toast.write(Notice::warn("A bell tolls in the deep").detail("The tide is coming. Get to high ground").keyed("tide"));
            }
            Phase::Rising => {
                toast.write(Notice::warn("The tide rises").detail("The low pillars go under").keyed("tide"));
            }
            Phase::Falling => {
                toast.write(Notice::info("The tide goes out").keyed("tide"));
            }
            _ => {}
        }
    }
    let calm = (levels.surface + 1) as f32 - WATERLINE;
    let level = calm + f * def.tide.height;
    *tide = Tide { level: Some(level), phase, poison: def.poison, linger: def.linger, left: tide.left };
    // The sheet: up only while the tide is over the calm water.
    let Ok(eye) = cam.single() else { return };
    let at = Vec3::new((eye.translation.x - SHEET / 2.0).floor(), level, (eye.translation.z - SHEET / 2.0).floor());
    let show = if f > 0.001 { Visibility::Inherited } else { Visibility::Hidden };
    if let Some((_, mut tf, mut vis)) = sheet.iter_mut().next() {
        tf.translation = at;
        vis.set_if_neq(show);
        return;
    }
    let Some(mat) = blocks.translucent_material.clone() else { return };
    let tile = blocks.registry.get(levels.water).textures[voxel::Face::PosY as usize];
    commands.spawn((Sheet, Mesh3d(meshes.add(crate::chunk_mesh::sheet_mesh(SHEET, tile))), MeshMaterial3d(mat), Transform::from_translation(at), show));
}

/// The tide's water surface.
#[derive(Component)]
struct Sheet;

/// The water burns: Blood drains while you're in it, and a little after.
fn poison(time: Res<Time>, player: Res<Player>, mut tide: ResMut<Tide>, mut s: ResMut<Survival>, mut toast: MessageWriter<Notice>) {
    if tide.level.is_none() {
        tide.left = 0.0;
        return;
    }
    let dt = time.delta_secs();
    if player.in_water {
        if tide.left <= 0.0 {
            toast.write(Notice::warn("The water burns").detail("Get out of it").keyed("foul_water"));
        }
        tide.left = tide.linger;
        s.vitals.health.hit(Layer::Blood, tide.poison * dt);
    } else if tide.left > 0.0 {
        tide.left -= dt;
        s.vitals.health.hit(Layer::Blood, tide.poison * 0.5 * dt);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn def() -> TideDef {
        TideDef { first: 100.0, every: 200.0, warn: 20.0, rise: 10.0, high: 30.0, fall: 20.0, height: 4.0 }
    }

    #[test]
    fn the_bell_warns_before_every_tide() {
        let d = def();
        assert_eq!(tide_at(&d, 0.0), (Phase::Calm, 0.0));
        assert_eq!(tide_at(&d, 85.0).0, Phase::Warning);
        for k in 0..5 {
            let start = d.first + k as f32 * d.every;
            assert_eq!(tide_at(&d, start - 1.0).0, Phase::Warning, "tide {k}");
            assert_eq!(tide_at(&d, start - d.warn - 1.0).0, Phase::Calm);
            assert_eq!(tide_at(&d, start + 1.0).0, Phase::Rising);
        }
    }

    #[test]
    fn the_tide_rises_holds_and_drains() {
        let d = def();
        let mut last = 0.0;
        for i in 0..=10 {
            let (p, f) = tide_at(&d, 100.0 + i as f32 * 0.999);
            assert_eq!(p, Phase::Rising);
            assert!(f >= last);
            last = f;
        }
        assert_eq!(tide_at(&d, 125.0), (Phase::High, 1.0));
        let (p, f) = tide_at(&d, 150.0);
        assert_eq!(p, Phase::Falling);
        assert!(f > 0.0 && f < 1.0);
        assert_eq!(tide_at(&d, 175.0), (Phase::Calm, 0.0));
    }

    #[test]
    fn the_crypt_tide_covers_its_low_pillars() {
        let blocks = voxel::BlockRegistry::from_ron(include_str!("../../../../assets/data/blocks.ron"), &voxel::TileSheet::from_ron(include_str!("../../../../assets/textures/blocks.ron")).unwrap()).unwrap();
        let delves = worldgen::Delves::load(include_str!("../../../../assets/data/dungeons.ron"), include_str!("../../../../assets/data/rooms.ron"), &blocks).unwrap();
        let crypt = delves.themes.iter().find(|t| t.def.name == "flooded_crypt").expect("the crypt");
        let sea = crypt.sea.as_ref().expect("the crypt has a sea");
        let l = worldgen::astral::SeaLevels::of(sea);
        let calm = (l.surface + 1) as f32 - WATERLINE;
        let high = calm + sea.def.tide.height;
        // Dry at low tide, well under at high tide (head and all).
        let feet = (l.low_top + 1) as f32;
        assert!(feet > calm);
        assert!(feet + crate::player::EYE < high, "the tide goes over your head on a low pillar");
        // The tall islands stay dry.
        assert!(((worldgen::ASTRAL[1] - 5) as f32) > high);
        // The jungle has none.
        assert!(delves.themes.iter().find(|t| t.def.name == "jungle").unwrap().sea.is_none());
    }
}

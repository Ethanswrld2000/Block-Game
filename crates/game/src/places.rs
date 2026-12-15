//! Named places: walking into a village, down into a barrow, or across into a
//! new region puts a small notice with its name on screen (`notice::Notice::place`).

use std::collections::HashMap;

use bevy::prelude::*;

use crate::clock::{Seasons, WorldClock};
use crate::player::Player;
use crate::world::Generator;

pub struct PlacesPlugin;

impl Plugin for PlacesPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Here>().add_systems(crate::menu::GameUpdate, notice);
    }
}

/// A region must stay the same this long before its notice shows.
const SETTLE: f32 = 3.0;
/// The same place doesn't announce itself again within this many seconds.
const AGAIN: f64 = 90.0;
#[derive(Debug, Clone, PartialEq)]
enum Place {
    Village(u64),
    Barrow(u64),
    Dungeon(u64),
    Wild,
}

/// Where you are, and what was announced when.
#[derive(Resource, Default)]
struct Here {
    place: Option<Place>,
    biome: Option<String>,
    /// The biome you're standing in and since when.
    seen_biome: Option<(String, f32)>,
    shown: HashMap<String, f64>,
    tick: f32,
}

fn lower_the(title: &str) -> String {
    match title.strip_prefix("The ") {
        Some(rest) => format!("the {rest}"),
        None => title.to_string(),
    }
}

/// Work out where you are and announce new places.
#[allow(clippy::too_many_arguments)]
fn notice(
    time: Res<Time>,
    generator: Option<Res<Generator>>,
    player: Res<Player>,
    mode: Res<crate::player::MoveMode>,
    clock: Res<WorldClock>,
    seasons: Res<Seasons>,
    mut here: ResMut<Here>,
    mut notices: MessageWriter<crate::notice::Notice>,
    (mut progress, prog, mut gain): (ResMut<crate::progress::Progress>, Res<crate::progress::xp::Progression>, MessageWriter<crate::progress::GainXp>),
) {
    let Some(generator) = generator else { return };
    let wg = &generator.0;
    here.tick -= time.delta_secs();
    if here.tick > 0.0 || !(player.ready || *mode == crate::player::MoveMode::Fly) {
        return;
    }
    here.tick = 0.4;
    let now = time.elapsed_secs_f64();
    let p = player.pos.floor().as_ivec3();
    let (x, y, z) = (p.x, p.y, p.z);
    let biome = wg.biome_at(x, y, z);
    let barrow = wg.barrows_in(x, z, x, z).into_iter().find(|b| b.contains(x, y, z));
    let village = wg.villages_in(x, z, x, z).into_iter().find(|v| {
        let (dx, dz) = (x - v.center[0], z - v.center[2]);
        dx * dx + dz * dz <= v.radius * v.radius && (y - v.center[1]).abs() < 24
    });
    let dungeon = wg.dungeons_in(x, z, x, z).into_iter().find(|d| d.inside(player.pos.to_array()));
    let (place, card) = if let Some(d) = dungeon {
        (Place::Dungeon(d.id), Some((format!("dungeon:{}", d.id), d.name.clone(), "A warded dungeon".to_string())))
    } else if let Some(b) = barrow {
        (Place::Barrow(b.id), Some((format!("barrow:{}", b.id), b.name.clone(), "A barrow of the old dead".to_string())))
    } else if let Some(v) = village {
        (Place::Village(v.id), Some((format!("village:{}", v.id), v.name.clone(), format!("A village of {}", lower_the(&biome.title)))))
    } else {
        (Place::Wild, None)
    };
    if here.place.as_ref() != Some(&place) {
        here.place = Some(place.clone());
        if let Some((key, title, subtitle)) = card
            && here.shown.get(&key).is_none_or(|t| now - t > AGAIN)
        {
            if progress.found.insert(key.clone()) {
                let xp = if key.starts_with("barrow") || key.starts_with("dungeon") { prog.xp.barrow } else { prog.xp.village };
                gain.write(crate::progress::GainXp { xp, why: format!("Found {title}") });
            }
            here.shown.insert(key, now);
            notices.write(crate::notice::Notice::place(title, subtitle));
            // Arriving in a village counts as arriving in its region too.
            here.biome = Some(biome.name.clone());
        }
    }
    // Regions announce themselves once you've been in one a little while.
    let t = time.elapsed_secs();
    match &here.seen_biome {
        Some((name, _)) if *name == biome.name => {}
        _ => here.seen_biome = Some((biome.name.clone(), t)),
    }
    if place == Place::Wild
        && let Some((name, since)) = here.seen_biome.clone()
        && t - since > SETTLE
        && here.biome.as_ref() != Some(&name)
    {
        here.biome = Some(name.clone());
        let key = format!("biome:{name}");
        if here.shown.get(&key).is_none_or(|t| now - t > AGAIN) {
            if progress.found.insert(key.clone()) && progress.found.len() > 1 {
                // (The region you start in isn't a find.)
                gain.write(crate::progress::GainXp { xp: prog.xp.region, why: format!("Reached {}", biome.title) });
            }
            here.shown.insert(key, now);
            let sp = seasons.at(&clock);
            let season = &seasons.list[sp.current].title;
            notices.write(crate::notice::Notice::place(biome.title.clone(), format!("{season}, day {}", sp.day_in_season + 1)));
        }
    }
}

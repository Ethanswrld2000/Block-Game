//! The sound of a dungeon: water dripping somewhere near, now and then
//! something growling far off. (Footsteps echo there too: `sound::footsteps`
//! plays `step_echo` down a dungeon.) Sounds from `tools/gen_placeholder_sounds.py`
//! (`--only drip_ growl_ step_echo_`); they follow the ambience volume.

use bevy::prelude::*;

use crate::creatures::brain::Rng;
use crate::player::Player;
use crate::sound::PlaySound;

/// Seconds between drips, and between growls.
const DRIP_EVERY: (f32, f32) = (1.2, 4.5);
const GROWL_EVERY: (f32, f32) = (22.0, 55.0);
/// How far off they come from (blocks).
const DRIP_FAR: (f32, f32) = (3.0, 14.0);
const GROWL_FAR: (f32, f32) = (24.0, 45.0);

pub struct AmbiencePlugin;

impl Plugin for AmbiencePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(crate::menu::GameUpdate, sounds);
    }
}

struct Clock {
    rng: Rng,
    drip: f32,
    growl: f32,
}

impl Default for Clock {
    fn default() -> Self {
        Self { rng: Rng(0x5EED_D1B5), drip: 2.0, growl: 15.0 }
    }
}

/// A point `far` blocks off in a random direction, up a little (the ceiling drips).
fn somewhere(rng: &mut Rng, at: Vec3, far: (f32, f32), up: (f32, f32)) -> Vec3 {
    let a = rng.range(0.0, std::f32::consts::TAU);
    let d = rng.range(far.0, far.1);
    at + Vec3::new(a.cos() * d, rng.range(up.0, up.1), a.sin() * d)
}

fn sounds(time: Res<Time>, player: Res<Player>, mut clock: Local<Clock>, mut out: MessageWriter<PlaySound>) {
    if !super::in_dungeon(player.pos) {
        return;
    }
    let dt = time.delta_secs();
    let c = &mut *clock;
    c.drip -= dt;
    c.growl -= dt;
    if c.drip <= 0.0 {
        c.drip = c.rng.range(DRIP_EVERY.0, DRIP_EVERY.1);
        let at = somewhere(&mut c.rng, player.pos, DRIP_FAR, (2.0, 5.0));
        let n = c.rng.next() % 3;
        let gain = c.rng.range(0.35, 0.8);
        out.write(PlaySound::ambient_at(format!("drip_{n}"), at, gain).speed(c.rng.range(0.85, 1.15)));
    }
    if c.growl <= 0.0 {
        c.growl = c.rng.range(GROWL_EVERY.0, GROWL_EVERY.1);
        let at = somewhere(&mut c.rng, player.pos, GROWL_FAR, (-6.0, 6.0));
        let n = c.rng.next() % 2;
        out.write(PlaySound::ambient_at(format!("growl_{n}"), at, 0.9).speed(c.rng.range(0.75, 1.0)));
    }
}

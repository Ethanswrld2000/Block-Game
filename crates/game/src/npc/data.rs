//! NPC kinds from `assets/data/npcs.ron`: who they are, how they look and
//! sound, and which dialogue tree they use. Pure, no Bevy.

use serde::Deserialize;

/// An sRGB colour, 0..1 per channel.
pub type Rgb = (f32, f32, f32);

#[derive(Deserialize, Clone, Debug)]
pub struct Looks {
    pub skin: Rgb,
    pub hair: Rgb,
    pub shirt: Rgb,
    pub trousers: Rgb,
    /// Boots; on a small creature, the bare skin of its paws, ears, nose and tail.
    pub boots: Rgb,
    /// The coloured ring round each pupil.
    pub iris: Rgb,
    /// What it is: the shape of its body and face.
    #[serde(default)]
    pub body: Species,
    /// Size of the whole body (0.55 = one block tall, for mushroom folk).
    #[serde(default = "one")]
    pub scale: f32,
    /// Extra boxes: a mushroom cap, ears, a snout, a tail, a hat, a robe.
    #[serde(default)]
    pub extras: Vec<Extra>,
    /// No expression: the brows stay flat and the hands still, whatever it says.
    #[serde(default)]
    pub blank: bool,
}

fn one() -> f32 {
    1.0
}

/// The kind of body (`npc::body::build` shapes each its own way; the joints are
/// the same, so every animation works on all of them).
#[derive(Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub enum Species {
    #[default]
    Human,
    /// Mushroom folk: stubby legs, a stem of a body, a cap (`hair` colour) with gills under it.
    Mushroom,
    /// A small creature on four legs (a rat, ...): its build is data, so new
    /// ones need no code. Fur is `skin`, a darker back `hair`, the belly
    /// `shirt`, bare skin (paws, ears, nose, tail) `boots`.
    Small(Small),
}

/// The build of a small four-legged creature (blocks at scale 1; the model
/// faces -Z). The trunk is a bigger rear and a narrower front; the head sits
/// at the front with a snout below the eyes.
#[derive(Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Small {
    /// Trunk (width, height, length).
    pub trunk: (f32, f32, f32),
    /// Hip and shoulder height (leg length).
    pub leg: f32,
    /// Leg thickness.
    pub paw: f32,
    /// Head (width, height, length), without the snout.
    pub head: (f32, f32, f32),
    /// Snout (width, height, length) in front of the head's lower half; 0 length = none.
    #[serde(default)]
    pub snout: (f32, f32, f32),
    /// Ear size; 0 = none.
    #[serde(default)]
    pub ear: f32,
    /// Tail (length, thickness); 0 length = none.
    #[serde(default)]
    pub tail: (f32, f32),
    #[serde(default)]
    pub whiskers: bool,
    /// Ground covered by one full stride, so the feet don't slide.
    pub stride: f32,
    /// Size of the eyes, brows and mouth against a person's (1).
    #[serde(default = "face_size")]
    pub face: f32,
}

fn face_size() -> f32 {
    0.5
}

/// Which part of the body an extra box rides on.
#[derive(Deserialize, Clone, Copy, Debug, PartialEq)]
pub enum On {
    Head,
    Torso,
    Hips,
}

/// A box added to a body (blocks, in the part's own frame at full size; the model faces -Z).
#[derive(Deserialize, Clone, Debug)]
pub struct Extra {
    pub on: On,
    pub size: (f32, f32, f32),
    pub at: (f32, f32, f32),
    pub color: Rgb,
}

#[derive(Deserialize, Clone, Debug)]
pub struct Voice {
    /// Playback speed of the voice sounds: 1 = as recorded, higher = higher voice.
    pub pitch: f32,
    /// Syllables per second.
    pub rate: f32,
}

#[derive(Deserialize, Clone, Debug)]
pub struct Kind {
    /// Shown in the talk bars.
    pub name: String,
    #[serde(default)]
    pub title: String,
    /// Key of its tree in dialogue.ron.
    pub dialogue: String,
    pub voice: Voice,
    pub looks: Looks,
    /// Walking speed, blocks per second (it jogs at about twice this).
    #[serde(default = "walk_speed")]
    pub walk: f32,
    /// The urn it belongs to (urns.ron name). Once met (asked to follow, or a cutscene's
    /// `Follow`) it leaves and turns up near that urn when you have it set down; within
    /// `homes::LINK` blocks of it, it moves in (`npc::homes`).
    #[serde(default)]
    pub urn: Option<String>,
    /// An urn step that must be done before it moves in (Bram waits for the map table).
    #[serde(default)]
    pub home_after: Option<String>,
}

fn walk_speed() -> f32 {
    2.4
}

pub fn load(text: &str) -> Result<Vec<Kind>, String> {
    ron::from_str(text).map_err(|e| e.to_string())
}

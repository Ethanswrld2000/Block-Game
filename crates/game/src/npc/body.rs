//! The NPC's jointed body and face, and how they move.
//!
//! The model is boxes on a tree of joints: hips, two legs with knees, a torso
//! that leans and twists, shoulders with elbows, a neck and a head. Every
//! species (`data::Species`: human, mushroom folk, small creatures) has the
//! same joints with its own boxes and proportions (`Frame`), so all animations
//! fit all of them. Small creatures (`Species::Small`, Messler the rat) stand
//! on four legs: the hips carry the hind legs, the torso is the trunk reaching
//! forward with the front legs on its "shoulders", and `small_body` moves them
//! in a trot and turns the dialogue animations into animal ones (sitting up on
//! the haunches, lifting a paw). Dialogue nodes can start body animations (`motion::act`:
//! wave, nod, sit on the ground, ...), layered over the stance. The face
//! has eye whites with an iris and a black pupil that move around, lids that
//! blink, brows that follow the mood, and a rectangular mouth that opens on
//! each syllable to show the upper and lower teeth.
//!
//! Every joint goes through a spring each frame (`motion::Spring`), so walking,
//! stopping, turning and gesturing all blend on curves. Animation runs on real
//! time, so faces stay alive while a conversation pauses the game.

use bevy::light::NotShadowCaster;
use bevy::prelude::*;

use super::dialogue::{Anim, Mood};
use super::lying::Lying;
use super::motion::{self, Gaze, Pose, Spring};
use super::data::{Looks, On, Small, Species};
use super::{Npc, NpcBook, EYES};
use crate::camera::FlyCamera;
use crate::swing::Limbs;

pub struct BodyPlugin;

impl Plugin for BodyPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<SpawnNpc>()
            .init_resource::<LookAt>()
            .add_systems(crate::menu::GameUpdate, (spawn, animate, match_light).chain().after(super::NpcSet).after(super::talk::TalkSet));
    }
}

/// Put an NPC in the world, feet at `at`.
#[derive(Message, Debug)]
pub struct SpawnNpc {
    pub npc: Npc,
    pub at: Vec3,
}

/// Joints and face parts of one NPC, and their animation state.
#[derive(Component)]
pub struct Rig {
    hips: Entity,
    legs: [Entity; 2],
    knees: [Entity; 2],
    torso: Entity,
    shoulders: [Entity; 2],
    elbows: [Entity; 2],
    /// Where each fist is (on the forearm): things held go here.
    pub hands: [Entity; 2],
    head: Entity,
    pupils: [Entity; 2],
    lids: [Entity; 2],
    brows: [Entity; 2],
    mouth: Entity,
    hole: Entity,
    jaw: Entity,
    teeth: [Entity; 2],
    /// A small creature's tail (sways).
    tail: Option<Entity>,
    /// Stride length against a person's (`motion::stride`).
    stride: f32,
    /// Where its joints and face sit.
    frame: Frame,
    // State.
    t: f32,
    phase: f32,
    pace: Spring,
    yaw: Spring,
    joints: [Spring; Pose::JOINTS],
    gaze: Gaze,
    gesture: Spring,
    open: Spring,
    wide: Spring,
    brow: [Spring; 3],
    /// The chest's twist and roll follow the hips a moment later.
    chest: [Spring; 2],
    /// Its own materials and their colours as built, darkened and torch-lit
    /// to match the terrain's light where it stands (`match_light`).
    mats: Vec<(Handle<StandardMaterial>, LinearRgba)>,
    /// Sky and torch brightness now (eased), 0..1.
    lit: Vec2,
    /// Lit by the world's light (off for the inventory picture).
    pub follows_light: bool,
    /// A red flash over the body when it's hurt (1 = full red, eased out by
    /// whoever sets it), and how red it was drawn last.
    pub flash: f32,
    flashed: f32,
    /// Body animation: the last one asked for, the one playing, seconds
    /// into it, whether a new one waits for it to fade out, and its weight.
    act_seen: Option<(Anim, u32)>,
    shown: Option<Anim>,
    act_t: f32,
    queued: bool,
    act_w: Spring,
    /// Seconds added to the idle clock, so bodies don't sway in step.
    idle_off: f32,
    /// Little steps while turning on the spot (`motion::turn_steps`), eased.
    shuffle: Spring,
    /// Last velocity and the eased lean into speeding up and stopping (NPCs; your body's comes from `avatar`).
    went: Vec2,
    weight: [Spring; 2],
    /// Lying asleep, 0..1 (eased): laid down, eyes shut (`npc::routine`).
    sleep: Spring,
    /// How it lies (picked at random each time it lies down) and whether it was asleep last frame.
    lying: Lying,
    was_asleep: bool,
    naps: u32,
    /// Eyes held shut (a foe rising out of its portal, `portal`).
    pub shut: bool,
}

impl Rig {
    /// A four-legged body (`Species::Small`).
    pub fn quad(&self) -> bool {
        self.frame.quad
    }

    /// Lie down asleep (or get up), eased like a sleeping NPC (your body in the sleep cinematic).
    pub fn lie(&mut self, asleep: bool, dt: f32) {
        // A fresh position each time it lies down (once it's back up far enough).
        if asleep && !self.was_asleep && self.sleep.x < 0.3 {
            self.naps = self.naps.wrapping_add(1);
            self.lying = Lying::pick(self.idle_off.to_bits() ^ self.t.to_bits() ^ self.naps.wrapping_mul(0x632B_E5AB));
        }
        self.was_asleep = asleep;
        self.sleep.step(if asleep { 1.0 } else { 0.0 }, 0.5, dt);
    }

    /// Where its eyes are in the world, from the head joint as last drawn
    /// (so size, species, sitting and nodding all count).
    pub fn eyes(&self, globals: &Query<&GlobalTransform>) -> Option<Vec3> {
        globals.get(self.head).ok().map(|g| g.transform_point(Vec3::new(0.0, self.frame.eye.y, self.frame.face)))
    }

    /// Where the body faces now (it turns on a spring).
    pub fn facing(&self) -> f32 {
        self.yaw.x
    }

    /// The joints clothes and armor hang from (`inventory::preview::dress`).
    pub fn anchors(&self) -> Anchors {
        Anchors { head: self.head, torso: self.torso, legs: self.legs, knees: self.knees, shoulders: self.shoulders }
    }
}

/// Joints of a body, for things worn on it. Positions on them are in the
/// same frame as `build`'s parts (blocks; the model faces -Z; [left, right]).
#[derive(Debug, Clone, Copy)]
pub struct Anchors {
    pub head: Entity,
    pub torso: Entity,
    pub legs: [Entity; 2],
    pub knees: [Entity; 2],
    pub shoulders: [Entity; 2],
}

/// Where a species' joints and face sit (blocks, from the feet; the model
/// faces -Z; left is -X).
#[derive(Clone, Copy, Debug)]
struct Frame {
    hip_y: f32,
    hip_x: f32,
    knee: f32,
    shoulder: Vec3,
    elbow: f32,
    hand: f32,
    /// Where the neck sits on the torso.
    neck: Vec3,
    /// The face's front surface (head-local z).
    face: f32,
    eye: Vec2,
    brow_y: f32,
    /// The mouth's height and the surface it sits on (head-local y, z).
    mouth: Vec2,
    /// Size of eyes, brows and mouth (1 = a person's).
    face_size: f32,
    /// On four legs (`small_body`).
    quad: bool,
}

impl Frame {
    fn of(s: Species) -> Self {
        match s {
            Species::Human => Frame {
                hip_y: 0.76,
                hip_x: 0.12,
                knee: 0.40,
                shoulder: Vec3::new(0.31, 0.50, 0.0),
                elbow: 0.25,
                hand: 0.25,
                neck: Vec3::Y * 0.58,
                face: -0.21,
                eye: Vec2::new(0.105, 0.255),
                brow_y: 0.315,
                mouth: Vec2::new(0.10, -0.21),
                face_size: 1.0,
                quad: false,
            },
            Species::Mushroom => Frame {
                hip_y: 0.40,
                hip_x: 0.14,
                knee: 0.22,
                shoulder: Vec3::new(0.33, 0.44, 0.0),
                elbow: 0.20,
                hand: 0.22,
                neck: Vec3::Y * 0.50,
                face: -0.20,
                eye: Vec2::new(0.11, 0.22),
                brow_y: 0.285,
                mouth: Vec2::new(0.085, -0.20),
                face_size: 1.0,
                quad: false,
            },
            Species::Small(b) => {
                // Hips over the hind legs, a little in from the rump; the
                // trunk reaches forward from them to the front legs and neck.
                let (w, h, l) = b.trunk;
                let rump = REAR * l;
                let (hh, hl) = (b.head.1, b.head.2);
                let eye_y = b.snout.1 * 0.5 + 0.02 * b.face;
                Frame {
                    hip_y: b.leg,
                    hip_x: w * 0.5 - b.paw * 0.6,
                    knee: b.leg * 0.5,
                    shoulder: Vec3::new(w * 0.5 - b.paw * 0.8, 0.0, rump - 0.84 * l),
                    elbow: b.leg * 0.5,
                    hand: b.leg * 0.5,
                    neck: Vec3::new(0.0, h * 0.3, rump - 0.95 * l),
                    face: -hl,
                    eye: Vec2::new(b.head.0 * 0.27, eye_y),
                    brow_y: eye_y + 0.06 * b.face,
                    mouth: Vec2::new(-hh * 0.5 + b.snout.1 * 0.3, -hl - b.snout.2),
                    face_size: b.face,
                    quad: true,
                }
            }
        }
    }
}

/// How much of a small creature's trunk lies behind its hips (a share of its length).
const REAR: f32 = 0.22;

/// Mouth hole height shut and fully open.
const MOUTH_SHUT: f32 = 0.018;
const MOUTH_OPEN: f32 = 0.085;
/// Eye white (wide, not tall), iris and pupil, and the lid that covers the
/// white (a person's size; scaled by `Frame::face_size`).
const EYE: Vec2 = Vec2::new(0.13, 0.064);
const EYE_IRIS: Vec2 = Vec2::new(0.054, 0.054);
const EYE_PUPIL: Vec2 = Vec2::new(0.028, 0.038);
const LID: Vec2 = Vec2::new(0.14, 0.072);
/// Pupil travel from the eye's centre (the iris stays inside the white).
const PUPIL_X: f32 = 0.03;
const PUPIL_Y: f32 = 0.005;

struct Kit<'a> {
    meshes: &'a mut Assets<Mesh>,
    mats: Vec<Handle<StandardMaterial>>,
}

/// Material slots.
const SKIN: usize = 0;
const HAIR: usize = 1;
const SHIRT: usize = 2;
const TROUSERS: usize = 3;
const BOOTS: usize = 4;
const WHITE: usize = 5;
const IRIS: usize = 6;
const BLACK: usize = 7;
const MOUTH: usize = 8;
const TEETH: usize = 9;
/// A mushroom's gills (under the cap).
const GILLS: usize = 10;

fn joint(commands: &mut Commands, parent: Entity, at: Vec3) -> Entity {
    commands.spawn((Transform::from_translation(at), Visibility::default(), ChildOf(parent))).id()
}

impl Rig {
    /// The two moving eye nodes (iris and pupil hang under each).
    pub fn eye_nodes(&self) -> [Entity; 2] {
        self.pupils
    }
}

impl Kit<'_> {
    fn part(&mut self, commands: &mut Commands, parent: Entity, size: Vec3, center: Vec3, mat: usize) -> Entity {
        commands
            .spawn((Mesh3d(self.meshes.add(Cuboid::from_size(size))), MeshMaterial3d(self.mats[mat].clone()), Transform::from_translation(center), ChildOf(parent)))
            .id()
    }

    /// A small face part: no shadow of its own.
    fn detail(&mut self, commands: &mut Commands, parent: Entity, size: Vec3, center: Vec3, mat: usize) -> Entity {
        let e = self.part(commands, parent, size, center, mat);
        commands.entity(e).insert(NotShadowCaster);
        e
    }
}

fn spawn(
    mut commands: Commands,
    mut msgs: MessageReader<SpawnNpc>,
    book: Res<NpcBook>,
    (world, blocks): (Res<crate::world::World>, Res<crate::blocks::Blocks>),
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    for m in msgs.read() {
        let Some(kind) = book.kinds.get(m.npc.kind) else { continue };
        // Never inside a block (a chair, a dug-down layer), unless it rides a ship's deck.
        let at = if m.npc.riding { m.at } else { crate::collide::fit_in(&world, &blocks, m.at, super::HALF, super::HEIGHT * kind.looks.scale) };
        let (root, rig) = build(&mut commands, &mut meshes, &mut materials, &kind.looks, at, m.npc.yaw);
        commands.entity(root).insert((Name::new(kind.name.clone()), clone_npc(&m.npc), rig));
    }
}

/// Build a jointed body with these looks, feet at `at`, facing `yaw`.
/// Returns its root (no `Rig` on it yet) and the rig to put on it. The
/// player's body (`avatar`) is built the same way.
pub fn build(c: &mut Commands, meshes: &mut Assets<Mesh>, materials: &mut Assets<StandardMaterial>, l: &Looks, at: Vec3, yaw: f32) -> (Entity, Rig) {
    let flat = |c: (f32, f32, f32), rough: f32| StandardMaterial { base_color: Color::srgb(c.0, c.1, c.2), perceptual_roughness: rough, ..default() };
    let mats = [
        flat(l.skin, 0.8),
        flat(l.hair, 0.9),
        flat(l.shirt, 0.95),
        flat(l.trousers, 0.95),
        flat(l.boots, 0.85),
        flat((0.95, 0.94, 0.90), 0.4),
        flat(l.iris, 0.4),
        flat((0.02, 0.02, 0.025), 0.3),
        flat((0.28, 0.07, 0.07), 0.9),
        flat((0.97, 0.95, 0.88), 0.5),
        flat((l.skin.0 * 0.6 + 0.36, l.skin.1 * 0.6 + 0.33, l.skin.2 * 0.6 + 0.26), 0.9),
    ]
    .into_iter()
    .map(|m| materials.add(m))
    .collect();
    let mut kit = Kit { meshes, mats };
    let f = Frame::of(l.body);
    let root = c.spawn((Transform::from_translation(at).with_rotation(Quat::from_rotation_y(yaw)).with_scale(Vec3::splat(l.scale)), Visibility::default())).id();

    // Joints: the same for every species, placed by its frame.
    let hips = joint(c, root, Vec3::Y * f.hip_y);
    let torso = joint(c, hips, Vec3::ZERO);
    let neck = joint(c, torso, f.neck);
    let head = joint(c, neck, Vec3::Y * 0.05);
    let mut legs = [root; 2];
    let mut knees = [root; 2];
    let mut shoulders = [root; 2];
    let mut elbows = [root; 2];
    let mut hands = [root; 2];
    for (i, side) in [-1.0f32, 1.0].into_iter().enumerate() {
        legs[i] = joint(c, hips, Vec3::X * f.hip_x * side);
        knees[i] = joint(c, legs[i], Vec3::Y * -f.knee);
        shoulders[i] = joint(c, torso, f.shoulder * Vec3::new(side, 1.0, 1.0));
        elbows[i] = joint(c, shoulders[i], Vec3::Y * -f.elbow);
        hands[i] = joint(c, elbows[i], Vec3::Y * -f.hand);
    }
    let joints = Joints { hips, torso, neck, head, legs, knees, shoulders, elbows };
    let tail = match l.body {
        Species::Human => {
            human(c, &mut kit, &joints);
            None
        }
        Species::Mushroom => {
            mushroom(c, &mut kit, &joints);
            None
        }
        Species::Small(b) => small(c, &mut kit, &joints, &b),
    };
    let stride = match l.body {
        Species::Small(b) => b.stride * l.scale / motion::stride(1.0),
        _ => 1.0,
    };
    let (face, eye) = (f.face, f.eye);
    let fs = f.face_size;

    // Eyes: white, then iris and pupil on a moving node, then the lid (scaled down from the top).
    let mut pupils = [root; 2];
    let mut lids = [root; 2];
    let mut brows = [root; 2];
    for (i, side) in [-1.0f32, 1.0].into_iter().enumerate() {
        let x = eye.x * side;
        kit.detail(c, head, (EYE * fs).extend(0.012), Vec3::new(x, eye.y, face - 0.006), WHITE);
        pupils[i] = joint(c, head, Vec3::new(x, eye.y, face - 0.013));
        kit.detail(c, pupils[i], (EYE_IRIS * fs).extend(0.004), Vec3::ZERO, IRIS);
        kit.detail(c, pupils[i], (EYE_PUPIL * fs).extend(0.004), Vec3::Z * -0.003, BLACK);
        lids[i] = joint(c, head, Vec3::new(x, eye.y + LID.y * 0.5 * fs, face - 0.019));
        kit.detail(c, lids[i], (LID * fs).extend(0.006), Vec3::Y * -LID.y * 0.5 * fs, SKIN);
        brows[i] = joint(c, head, Vec3::new(x, f.brow_y, face - 0.009));
        kit.detail(c, brows[i], Vec3::new(0.14 * fs, 0.03 * fs, 0.016), Vec3::ZERO, HAIR);
    }

    // Mouth: a dark hole hanging from its top edge, upper teeth under the
    // top edge, lower teeth on the jaw at the bottom edge.
    let mouth = joint(c, head, Vec3::new(0.0, f.mouth.x, f.mouth.y - 0.003));
    let hole = joint(c, mouth, Vec3::ZERO);
    kit.detail(c, hole, Vec3::new(0.17 * fs, 1.0, 0.006), Vec3::Y * -0.5, MOUTH);
    let top = kit.detail(c, mouth, Vec3::new(0.15 * fs, 0.022 * fs, 0.004), Vec3::new(0.0, -0.012 * fs, -0.005), TEETH);
    let jaw = joint(c, mouth, Vec3::Y * -MOUTH_SHUT * fs);
    let low = kit.detail(c, jaw, Vec3::new(0.13 * fs, 0.02 * fs, 0.004), Vec3::new(0.0, 0.011 * fs, -0.005), TEETH);

    // Extras (caps, ears, hats, robes), each in its own colour.
    for x in &l.extras {
        let mat = kit.mats.len();
        kit.mats.push(materials.add(flat(x.color, 0.9)));
        place(c, &mut kit, &joints, &[(Bone::of(x.on), Vec3::new(x.size.0, x.size.1, x.size.2), Vec3::new(x.at.0, x.at.1, x.at.2), mat, false)]);
    }

    let seed = (at.x.to_bits() as u64) << 32 ^ at.z.to_bits() as u64 ^ 0x9E37_79B9;
    let mats = kit.mats.iter().map(|h| (h.clone(), materials.get(h).map_or(LinearRgba::WHITE, |m| m.base_color.to_linear()))).collect();
    let rig = Rig {
        hips,
        legs,
        knees,
        torso,
        shoulders,
        elbows,
        hands,
        head,
        pupils,
        lids,
        brows,
        mouth,
        hole,
        jaw,
        teeth: [top, low],
        tail,
        stride,
        frame: f,
        t: 0.0,
        phase: 0.0,
        pace: Spring::default(),
        yaw: Spring::new(yaw),
        joints: motion::idle(0.0).to_array().map(Spring::new),
        gaze: Gaze::new(seed),
        gesture: Spring::default(),
        open: Spring::default(),
        wide: Spring::new(0.8),
        brow: [Spring::default(); 3],
        chest: [Spring::default(); 2],
        mats,
        lit: Vec2::new(1.0, 0.0),
        follows_light: true,
        flash: 0.0,
        flashed: 0.0,
        act_seen: None,
        shown: None,
        act_t: 0.0,
        queued: false,
        act_w: Spring::new(1.0),
        idle_off: (seed % 4096) as f32 * 0.61,
        shuffle: Spring::default(),
        went: Vec2::ZERO,
        weight: [Spring::default(); 2],
        sleep: Spring::new(0.0),
        lying: Lying::Back,
        was_asleep: false,
        naps: 0,
        shut: false,
    };
    (root, rig)
}

/// The joints a species' boxes hang on.
struct Joints {
    hips: Entity,
    torso: Entity,
    neck: Entity,
    head: Entity,
    legs: [Entity; 2],
    knees: [Entity; 2],
    shoulders: [Entity; 2],
    elbows: [Entity; 2],
}

/// A person: shirt, trousers, boots, hair round the head.
/// Which joint a body box hangs on (`Leg`..`Elbow`: on both sides).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Bone {
    Hips,
    Torso,
    Neck,
    Head,
    Leg,
    Knee,
    Shoulder,
    Elbow,
}

impl Bone {
    /// The joint an extra (`npcs.ron` / `foes.ron` looks) sits on.
    pub(crate) fn of(on: On) -> Self {
        match on {
            On::Head => Bone::Head,
            On::Torso => Bone::Torso,
            On::Hips => Bone::Hips,
        }
    }
}

/// One box of a body: joint, size, centre (in the joint's frame), material,
/// and whether it is a small face part (`Kit::detail`).
type BodyBox = (Bone, Vec3, Vec3, usize, bool);

fn place(c: &mut Commands, kit: &mut Kit, j: &Joints, boxes: &[BodyBox]) {
    for &(bone, size, at, mat, detail) in boxes {
        let on: Vec<Entity> = match bone {
            Bone::Hips => vec![j.hips],
            Bone::Torso => vec![j.torso],
            Bone::Neck => vec![j.neck],
            Bone::Head => vec![j.head],
            Bone::Leg => j.legs.to_vec(),
            Bone::Knee => j.knees.to_vec(),
            Bone::Shoulder => j.shoulders.to_vec(),
            Bone::Elbow => j.elbows.to_vec(),
        };
        for e in on {
            if detail {
                kit.detail(c, e, size, at, mat);
            } else {
                kit.part(c, e, size, at, mat);
            }
        }
    }
}

fn human(c: &mut Commands, kit: &mut Kit, j: &Joints) {
    place(c, kit, j, &human_boxes());
}

fn human_boxes() -> Vec<BodyBox> {
    use Bone::*;
    let mut v = vec![
        (Leg, Vec3::new(0.21, 0.40, 0.23), Vec3::Y * -0.20, TROUSERS, false),
        (Knee, Vec3::new(0.20, 0.30, 0.22), Vec3::Y * -0.14, TROUSERS, false),
        (Knee, Vec3::new(0.22, 0.10, 0.30), Vec3::new(0.0, -0.31, -0.03), BOOTS, false),
        (Shoulder, Vec3::new(0.15, 0.28, 0.16), Vec3::Y * -0.11, SHIRT, false),
        (Elbow, Vec3::new(0.13, 0.22, 0.14), Vec3::Y * -0.10, SKIN, false),
        (Elbow, Vec3::new(0.14, 0.10, 0.15), Vec3::Y * -0.25, SKIN, false),
        (Torso, Vec3::new(0.50, 0.56, 0.28), Vec3::Y * 0.28, SHIRT, false),
        (Torso, Vec3::new(0.52, 0.06, 0.30), Vec3::Y * 0.08, BOOTS, false),
        (Neck, Vec3::new(0.16, 0.08, 0.16), Vec3::Y * 0.02, SKIN, false),
        (Head, Vec3::new(0.46, 0.42, 0.42), Vec3::Y * 0.21, SKIN, false),
        (Head, Vec3::new(0.48, 0.08, 0.44), Vec3::new(0.0, 0.43, 0.0), HAIR, false),
        (Head, Vec3::new(0.48, 0.30, 0.08), Vec3::new(0.0, 0.28, 0.20), HAIR, false),
    ];
    for side in [-1.0f32, 1.0] {
        v.push((Head, Vec3::new(0.03, 0.20, 0.30), Vec3::new(0.235 * side, 0.31, 0.06), HAIR, false));
    }
    v.push((Head, Vec3::new(0.46, 0.05, 0.03), Vec3::new(0.0, 0.385, -0.215), HAIR, true));
    v.push((Head, Vec3::new(0.08, 0.10, 0.05), Vec3::new(0.0, 0.18, -0.235), SKIN, true));
    v
}

/// A small creature on four legs (`Species::Small`): hind legs with thick
/// thighs on the hips, front legs on the trunk's "shoulders", a trunk that is
/// a bigger rump and a narrower front, a head with a snout below the eyes,
/// round ears, whiskers and a tail (returned: its joint, which `drive`
/// sways). Fur is `skin`, the back `hair`, the belly `shirt`, bare skin `boots`.
fn small(c: &mut Commands, kit: &mut Kit, j: &Joints, b: &Small) -> Option<Entity> {
    let (w, h, l) = b.trunk;
    let (leg, paw) = (b.leg, b.paw);
    let rump = REAR * l;
    let mid = h * 0.5 - 0.3 * h;
    for (i, side) in [-1.0f32, 1.0].into_iter().enumerate() {
        // Hind: a thick thigh, a thin shin, a long bare foot.
        kit.part(c, j.legs[i], Vec3::new(paw * 1.4, leg * 0.62, paw * 1.9), Vec3::new(0.0, -leg * 0.2, 0.0), SKIN);
        kit.part(c, j.knees[i], Vec3::new(paw * 0.8, leg * 0.5, paw * 0.8), Vec3::Y * -leg * 0.25, SKIN);
        kit.part(c, j.knees[i], Vec3::new(paw, 0.035, paw * 2.4), Vec3::new(0.0, -leg * 0.5 + 0.0175, -paw * 0.7), BOOTS);
        // Front: thinner, with small bare paws.
        kit.part(c, j.shoulders[i], Vec3::new(paw, leg * 0.55, paw * 1.1), Vec3::Y * -leg * 0.22, SKIN);
        kit.part(c, j.elbows[i], Vec3::new(paw * 0.75, leg * 0.5, paw * 0.75), Vec3::Y * -leg * 0.25, SKIN);
        kit.part(c, j.elbows[i], Vec3::new(paw * 0.9, 0.03, paw * 1.5), Vec3::new(0.0, -leg * 0.5 + 0.015, -paw * 0.3), BOOTS);
        if b.ear > 0.0 {
            // Round ears near the back of the head, bare inside.
            let at = Vec3::new(b.head.0 * 0.36 * side, b.head.1 * 0.5 + b.ear * 0.35, -b.head.2 * 0.3);
            kit.part(c, j.head, Vec3::new(b.ear, b.ear, 0.035), at, SKIN);
            kit.detail(c, j.head, Vec3::new(b.ear * 0.62, b.ear * 0.62, 0.01), at + Vec3::new(0.0, -0.01, -0.022), BOOTS);
        }
        if b.whiskers && b.snout.2 > 0.0 {
            let base = Vec3::new(b.snout.0 * 0.5 * side, -b.head.1 * 0.5 + b.snout.1 * 0.55, -b.head.2 - b.snout.2 * 0.7);
            kit.detail(c, j.head, Vec3::new(0.2, 0.008, 0.008), base + Vec3::new(0.09 * side, 0.012, 0.0), WHITE);
            kit.detail(c, j.head, Vec3::new(0.18, 0.008, 0.008), base + Vec3::new(0.08 * side, -0.014, 0.02), WHITE);
        }
    }
    // Trunk: rump, front, a darker back and a pale belly.
    kit.part(c, j.torso, Vec3::new(w, h, l * 0.58), Vec3::new(0.0, mid, rump - l * 0.29), SKIN);
    kit.part(c, j.torso, Vec3::new(w * 0.8, h * 0.84, l * 0.5), Vec3::new(0.0, mid - h * 0.04, rump - l * 0.75), SKIN);
    kit.part(c, j.torso, Vec3::new(w * 0.7, 0.03, l * 0.5), Vec3::new(0.0, mid + h * 0.5 + 0.012, rump - l * 0.3), HAIR);
    kit.part(c, j.torso, Vec3::new(w * 0.66, 0.03, l * 0.78), Vec3::new(0.0, mid - h * 0.44 - 0.012, rump - l * 0.52), SHIRT);
    // Head: the skull, then the snout below the eyes with a bare nose on its tip.
    let (hw, hh, hl) = b.head;
    kit.part(c, j.head, Vec3::new(hw, hh, hl), Vec3::new(0.0, 0.0, -hl * 0.5), SKIN);
    if b.snout.2 > 0.0 {
        let (sw, sh, sl) = b.snout;
        kit.part(c, j.head, Vec3::new(sw, sh, sl), Vec3::new(0.0, -hh * 0.5 + sh * 0.5, -hl - sl * 0.5), SKIN);
        kit.detail(c, j.head, Vec3::new(sw * 0.5, sh * 0.35, 0.03), Vec3::new(0.0, -hh * 0.5 + sh * 0.82, -hl - sl - 0.012), BOOTS);
    }
    // Tail: from the rump, back and drooping in three thinning steps.
    let (tl, tw) = b.tail;
    (tl > 0.0).then(|| {
        let tail = joint(c, j.hips, Vec3::new(0.0, mid - h * 0.15, rump));
        for (k, thin) in [1.0f32, 0.8, 0.6].into_iter().enumerate() {
            let along = tl * (k as f32 + 0.5) / 3.0;
            kit.part(c, tail, Vec3::new(tw * thin, tw * thin, tl / 3.0 + 0.02), Vec3::new(0.0, -0.06 * along * along / tl, along), BOOTS);
        }
        tail
    })
}

/// Mushroom folk: stubby legs, a stem of a body, a pale stem head with no
/// hair under a wide cap (`hair` colour) with gills beneath it.
fn mushroom(c: &mut Commands, kit: &mut Kit, j: &Joints) {
    place(c, kit, j, &mushroom_boxes());
}

fn mushroom_boxes() -> Vec<BodyBox> {
    use Bone::*;
    vec![
        (Leg, Vec3::new(0.22, 0.22, 0.24), Vec3::Y * -0.11, TROUSERS, false),
        (Knee, Vec3::new(0.21, 0.10, 0.22), Vec3::Y * -0.05, TROUSERS, false),
        (Knee, Vec3::new(0.24, 0.09, 0.30), Vec3::new(0.0, -0.135, -0.03), BOOTS, false),
        (Shoulder, Vec3::new(0.14, 0.22, 0.15), Vec3::Y * -0.10, SHIRT, false),
        (Elbow, Vec3::new(0.12, 0.16, 0.13), Vec3::Y * -0.08, SKIN, false),
        (Elbow, Vec3::new(0.13, 0.09, 0.14), Vec3::Y * -0.20, SKIN, false),
        (Torso, Vec3::new(0.56, 0.48, 0.40), Vec3::Y * 0.26, SHIRT, false),
        (Torso, Vec3::new(0.62, 0.08, 0.46), Vec3::Y * 0.04, TROUSERS, false),
        (Torso, Vec3::new(0.58, 0.05, 0.42), Vec3::Y * 0.12, BOOTS, false),
        (Neck, Vec3::new(0.34, 0.08, 0.30), Vec3::Y * 0.02, SKIN, false),
        (Head, Vec3::new(0.44, 0.40, 0.40), Vec3::Y * 0.20, SKIN, false),
        (Head, Vec3::new(0.08, 0.08, 0.04), Vec3::new(0.0, 0.15, -0.22), SKIN, true),
        (Head, Vec3::new(0.74, 0.03, 0.70), Vec3::Y * 0.42, GILLS, false),
        (Head, Vec3::new(0.84, 0.22, 0.80), Vec3::Y * 0.54, HAIR, false),
        (Head, Vec3::new(0.66, 0.10, 0.62), Vec3::Y * 0.70, HAIR, false),
    ]
}

fn clone_npc(n: &Npc) -> Npc {
    let mut out = Npc::new(n.kind, n.yaw);
    out.order = n.order;
    out.flags = n.flags.clone();
    out.asked = n.asked.clone();
    out.post = n.post;
    out
}

/// Brows for a mood: (lift, inner end up, left extra lift).
fn brows_of(mood: Mood) -> [f32; 3] {
    match mood {
        Mood::Neutral => [0.0, 0.0, 0.0],
        Mood::Happy => [0.008, -0.05, 0.0],
        Mood::Curious => [0.004, 0.0, 0.018],
        Mood::Worried => [0.006, 0.3, 0.0],
        Mood::Sad => [-0.002, 0.35, 0.0],
        Mood::Angry => [-0.012, -0.35, 0.0],
        Mood::Surprised => [0.024, 0.08, 0.0],
    }
}

/// How much the hands move while saying something in this mood.
fn energy_of(mood: Mood) -> f32 {
    match mood {
        Mood::Angry => 1.0,
        Mood::Surprised | Mood::Happy => 0.8,
        Mood::Curious | Mood::Neutral => 0.6,
        Mood::Worried => 0.45,
        Mood::Sad => 0.25,
    }
}

/// The parts of every body (joints and boxes), moved by `drive`.
pub type Parts<'w, 's> = Query<'w, 's, (&'static mut Transform, &'static mut Visibility), Without<Rig>>;

/// What a body is doing this frame; `drive` turns it into joint motion.
pub struct Drive {
    /// Where the body faces (it turns towards it on a spring) and about how
    /// many seconds the turn takes.
    pub yaw: f32,
    pub turn: f32,
    /// Horizontal speed and the walking speed it is measured against.
    pub speed: f32,
    pub walk: f32,
    /// Game-time step, for the stride (stops while the game is paused).
    pub game_dt: f32,
    /// (yaw, pitch) to look at, relative to the body; `None` glances about.
    pub focus: Option<[f32; 2]>,
    /// Hand movement while talking (0..1) and the mood shown on the face.
    pub gesture: f32,
    pub mood: Mood,
    /// Mouth (open, wide) and how much it is speaking (0..1).
    pub mouth: (f32, f32),
    pub speaking: f32,
    /// Arms holding something or swinging it (they take over from the stance).
    pub arms: Option<Limbs>,
    /// Extra lean forward and roll to the left (radians), e.g. from speeding
    /// up, stopping or turning.
    pub sway: [f32; 2],
    /// A body animation and its number (a new number starts it again).
    pub act: Option<(Anim, u32)>,
    /// A kick with the right leg, this far through (0..1).
    pub kick: Option<f32>,
    /// A four-legged body's swipe with its right front paw, this far through
    /// (0..1; the blow lands at `Swing::Slash.contact()`).
    pub swipe: Option<f32>,
    /// A fighting stance (0..1) with this leg leading (0 left, 1 right):
    /// knees bent, feet apart front and back, leaning in (`motion::brace`).
    pub brace: (f32, usize),
}

/// Points a body should look at this frame instead of at you (a cutscene's
/// speakers and listeners looking at each other). Refilled every frame.
#[derive(Resource, Default)]
pub struct LookAt(pub std::collections::HashMap<Entity, Vec3>);

#[allow(clippy::too_many_arguments)]
fn animate(
    real: Res<Time<Real>>,
    game: Res<Time>,
    book: Res<NpcBook>,
    cam: Single<&GlobalTransform, With<FlyCamera>>,
    player: Option<Res<crate::player::Player>>,
    look_at: Res<LookAt>,
    mut npcs: Query<(Entity, &mut Transform, &Npc, &mut Rig)>,
    mut parts: Parts,
) {
    let dt = real.delta_secs().min(0.05);
    let gdt = game.delta_secs().min(0.05);
    // Your head, not the camera: a pulled-back or cutscene camera isn't you.
    let eye = player.map_or(cam.translation(), |p| p.pos + Vec3::Y * p.eye);
    for (e, mut tf, npc, mut rig) in &mut npcs {
        // Where to look: what a cutscene says, else at you when near or talking, else idle glances.
        let head_at = tf.translation + Vec3::Y * EYES * tf.scale.y;
        let told = look_at.0.get(&e).copied();
        let d = told.unwrap_or(eye) - head_at;
        let near = told.is_some() || npc.talking || d.length() < 10.0;
        let yaw = rig.yaw.x;
        rig.lie(npc.asleep, dt);
        let focus = if npc.asleep {
            // Head resting straight.
            Some([0.0, 0.0])
        } else {
            near.then(|| {
                let flat = Vec2::new(d.x, d.z).length();
                [motion::wrap(super::yaw_of(d) - yaw), d.y.atan2(flat)]
            })
        };
        let blank = book.kinds.get(npc.kind).is_some_and(|k| k.looks.blank);
        // Weight: lean into setting off, rock back on stopping, tip into turns.
        let vel = Vec2::new(npc.vel.x, npc.vel.z);
        let accel = if gdt > 0.0 { (vel - rig.went) / gdt } else { Vec2::ZERO };
        rig.went = vel;
        let ahead = Vec2::new(-yaw.sin(), -yaw.cos());
        let left = Vec2::new(-yaw.cos(), yaw.sin());
        let lean = (accel.dot(ahead) * LEAN_PER_ACCEL).clamp(-MAX_LEAN, MAX_LEAN);
        let tip = (accel.dot(left) * LEAN_PER_ACCEL * 0.6).clamp(-MAX_LEAN, MAX_LEAN);
        let sway = [rig.weight[0].step(lean, 0.25, dt), rig.weight[1].step(tip, 0.25, dt)];
        let drive_with = Drive {
            yaw: npc.yaw,
            turn: 0.28,
            speed: Vec2::new(npc.vel.x, npc.vel.z).length(),
            walk: book.kinds.get(npc.kind).map_or(2.4, |k| k.walk),
            game_dt: gdt,
            focus,
            gesture: if blank { 0.0 } else { npc.speaking * energy_of(npc.mood) },
            mood: if blank { Mood::Neutral } else { npc.mood },
            mouth: npc.mouth,
            speaking: npc.speaking,
            arms: None,
            sway,
            act: npc.act,
            kick: None,
            swipe: None,
            brace: (0.0, 0),
        };
        drive(&mut tf, &mut rig, &mut parts, dt, &drive_with);
    }
}

/// Lean per block/s² of speeding up or slowing down, and the most (radians); as `avatar`.
const LEAN_PER_ACCEL: f32 = 0.007;
const MAX_LEAN: f32 = 0.14;

/// Move one body for a frame (real-time `dt`): turn, walk, stance, gaze,
/// arms, face.
pub fn drive(tf: &mut Transform, rig: &mut Rig, parts: &mut Parts, dt: f32, d: &Drive) {
    rig.t += dt;
    let t = rig.t;
    // Turn the whole body towards where it faces.
    let yaw = rig.yaw.step_angle(d.yaw, d.turn, dt);
    tf.rotation = Quat::from_rotation_y(yaw);
    // Asleep: laid down about the feet, head along +z, on its back, side or
    // stomach (`Lying`; four-legged bodies stay on their feet).
    let lie = if rig.frame.quad { 0.0 } else { rig.sleep.x.clamp(0.0, 1.0) };
    if lie > 0.001 {
        tf.rotation *= rig.lying.turn(lie);
    }

    // Walking: pace eases in and out; the stride advances with the distance
    // covered, one stride per `motion::stride`, so the feet don't slide.
    let pace = rig.pace.step((d.speed / d.walk.max(0.1)).min(2.0), 0.12, dt);
    rig.phase += d.speed * d.game_dt / (motion::stride(pace) * rig.stride) * std::f32::consts::TAU;
    // Turning on the spot: small steps round instead of sliding feet.
    let (step_pace, step_rate) = motion::turn_steps(rig.yaw.v);
    let still = (1.0 - pace).max(0.0) * (1.0 - lie);
    let shuffle = rig.shuffle.step(step_pace * still, 0.1, dt);
    rig.phase = (rig.phase + step_rate * still * dt) % std::f32::consts::TAU;

    let look = rig.gaze.step(dt, d.focus);
    let act = step_act(rig, d.act, dt);

    // Pose: the stance (idle and talking hands, and any body animation)
    // eases on springs; the walk cycle goes straight on top, scaled by the
    // eased pace, so the legs keep their full swing and timing. Talking
    // hands quieten while an animation has the arms.
    let busy = if rig.shown.is_some() { rig.act_w.x } else { 0.0 };
    let energy = rig.gesture.step(d.gesture, 0.35, dt) * (1.0 - 0.7 * busy);
    let mut stance = motion::idle(t + rig.idle_off).lerp(Pose::default(), pace.min(1.0)).add(motion::gesture(t, energy)).add(act);
    // A fighting stance takes the legs (fading while it walks, so the stride stays clean).
    if d.brace.0 > 0.0 && !rig.frame.quad {
        stance = motion::brace(stance, d.brace.1, rig.frame.hip_y, d.brace.0 * (1.0 - 0.7 * pace.min(1.0)));
    }
    // Asleep: the limbs settle into the position's pose.
    if lie > 0.001 {
        stance = stance.lerp(rig.lying.pose(t + rig.idle_off), lie);
    }
    let mut arr = stance.to_array();
    for (i, s) in rig.joints.iter_mut().enumerate() {
        arr[i] = s.step(arr[i], motion::EASE[i], dt);
    }
    let mut pose = Pose::from_array(arr).add(motion::walk(rig.phase, pace.max(shuffle)));
    // Follow-through: the chest's turn lags the hips a touch, and it rocks
    // against them, so the upper body flows rather than moving locked to the legs.
    pose.twist = rig.chest[0].step(pose.twist, 0.06, dt);
    let chest_roll = rig.chest[1].step(-pose.roll * 0.6, 0.08, dt);
    pose.lean += d.sway[0];
    pose.roll += d.sway[1];
    // Arms at work: straight from the swing's keys (no spring, so the blow
    // lands on time), the walk's arm swing only faintly under them.
    let mut arm_yaw = 0.0;
    let mut wrist = [0.0; 2];
    if let Some(a) = d.arms {
        pose.twist += a.twist;
        pose.lean += a.lean;
        pose.shoulder[1] = a.shoulder + pose.shoulder[1] * 0.15;
        pose.arm_out[1] = a.arm_out;
        pose.elbow[1] = a.elbow;
        pose.shoulder[0] = a.left_shoulder + pose.shoulder[0] * (1.0 - (a.left_shoulder.abs() * 2.0).min(1.0));
        pose.elbow[0] = pose.elbow[0].max(a.left_elbow);
        arm_yaw = a.yaw;
        wrist = a.wrist;
    }
    if let Some(t) = d.kick {
        let (hip, knee, lean) = crate::combat::kick::leg_body(t);
        pose.hip[1] = hip;
        pose.knee[1] = knee;
        pose.lean += lean;
    }
    let twist = pose.twist + look.twist;

    macro_rules! set {
        ($e:expr, |$t:ident| $body:expr) => {
            if let Ok((mut $t, _)) = parts.get_mut($e) {
                $body;
            }
        };
    }
    let f = rig.frame;
    if f.quad {
        small_body(rig, parts, &act, &look, t, pace.max(shuffle), energy, d.swipe.map_or((0.0, 0.0), swipe_pose));
    } else {
        set!(rig.hips, |t| {
            t.translation.y = f.hip_y + pose.bob;
            t.translation.x = pose.shift;
            // Lying down: lifted off the ground by the body's depth (and the bedroll).
            t.translation.z = 0.0;
            t.translation += rig.lying.raise(lie);
            t.rotation = Quat::from_rotation_z(pose.roll);
        });
        for i in 0..2 {
            let side = if i == 0 { -1.0 } else { 1.0 };
            let (hip, knee) = (pose.hip[i], pose.knee[i]);
            // Legs stay upright under a rolling pelvis.
            set!(rig.legs[i], |t| t.rotation = Quat::from_rotation_z(-pose.roll) * Quat::from_rotation_x(hip));
            set!(rig.knees[i], |t| t.rotation = Quat::from_rotation_x(-knee));
            let (sh, out, el) = (pose.shoulder[i], pose.arm_out[i], pose.elbow[i]);
            let turn = if i == 1 { arm_yaw } else { 0.0 };
            set!(rig.shoulders[i], |t| t.rotation = Quat::from_rotation_y(turn) * Quat::from_rotation_z(out * side) * Quat::from_rotation_x(sh));
            set!(rig.elbows[i], |t| t.rotation = Quat::from_rotation_x(el));
        }
        // The held item: tip down (pitch) and rolled about the forearm.
        set!(rig.hands[1], |t| t.rotation = Quat::from_rotation_y(wrist[1]) * Quat::from_rotation_x(wrist[0]));
        set!(rig.torso, |t| t.rotation = Quat::from_rotation_z(chest_roll) * Quat::from_rotation_y(twist) * Quat::from_rotation_x(-pose.lean));
        // The head looks where the gaze says, undoing the torso's twist and lean,
        // with a small nod while talking and a tilt when curious.
        let nod = 0.035 * energy * (t * 5.3).sin();
        let tilt = if d.mood == Mood::Curious { 0.12 } else { 0.0 } + 0.02 * (t * 0.7).sin();
        set!(rig.head, |t| {
            t.rotation = Quat::from_rotation_y(look.head_yaw - twist + pose.shake) * Quat::from_rotation_x(look.head_pitch + pose.lean + nod + pose.nod) * Quat::from_rotation_z(tilt);
        });
    }

    // Eyes.
    for (e, side) in rig.pupils.into_iter().zip([-1.0, 1.0]) {
        let p = Vec3::new(f.eye.x * side - look.pupil[0] * PUPIL_X * f.face_size, f.eye.y + look.pupil[1] * PUPIL_Y * f.face_size, f.face - 0.013);
        set!(e, |t| t.translation = p);
    }
    // Lids: also half-lower when looking down.
    let lid = if rig.shut { 1.0 } else { (look.blink + (-look.pupil[1]).max(0.0) * 0.25).clamp(0.0, 1.0).max(rig.sleep.x.clamp(0.0, 1.0)) };
    for e in rig.lids {
        if let Ok((mut t, mut v)) = parts.get_mut(e) {
            t.scale.y = lid.max(0.02);
            let want = if lid < 0.04 { Visibility::Hidden } else { Visibility::Inherited };
            if *v != want {
                *v = want;
            }
        }
    }
    // Brows.
    let target = brows_of(d.mood);
    let lift = rig.brow[0].step(target[0] + 0.006 * energy * (t * 3.1).sin().max(0.0), 0.15, dt) * f.face_size;
    let inner = rig.brow[1].step(target[1], 0.15, dt);
    let left = rig.brow[2].step(target[2], 0.15, dt) * f.face_size;
    for (e, side) in rig.brows.into_iter().zip([-1.0f32, 1.0]) {
        let y = f.brow_y + lift + if side < 0.0 { left } else { 0.0 };
        if let Ok((mut t, _)) = parts.get_mut(e) {
            t.translation.y = y;
            t.rotation = Quat::from_rotation_z(inner * -side);
        }
    }

    // Mouth: open on each syllable; at rest a happy face shows its teeth a little.
    let rest = match d.mood {
        Mood::Happy => 0.12,
        Mood::Surprised => 0.25,
        _ => 0.0,
    };
    let open = rig.open.step(d.mouth.0.max(rest * (1.0 - d.speaking)), 0.035, dt).clamp(0.0, 1.2);
    let wide = rig.wide.step(if d.speaking > 0.0 { d.mouth.1 } else { 0.85 + rest }, 0.06, dt);
    let h = (MOUTH_SHUT + (MOUTH_OPEN - MOUTH_SHUT) * open) * f.face_size;
    set!(rig.mouth, |t| t.scale.x = wide.clamp(0.4, 1.3));
    set!(rig.hole, |t| t.scale.y = h);
    set!(rig.jaw, |t| t.translation.y = -h);
    // Teeth show once the lips part.
    let shown = if h > MOUTH_SHUT * f.face_size * 1.6 { Visibility::Inherited } else { Visibility::Hidden };
    for e in rig.teeth {
        if let Ok((_, mut v)) = parts.get_mut(e)
            && *v != shown
        {
            *v = shown;
        }
    }
}

/// A small creature's body for a frame: a trot in diagonal pairs (hind left
/// with front right) driven by the stride, a little bob, a sniffing nose,
/// and the dialogue animations as an animal does them: `Sit` sits up on the
/// haunches with the front paws held up, a wave or point lifts a paw, a bow
/// dips the front, nods and head shakes move the head; talking bobs the head
/// and lifts the front a touch.
#[allow(clippy::too_many_arguments)]
fn small_body(rig: &Rig, parts: &mut Parts, act: &Pose, look: &motion::Look, t: f32, pace: f32, energy: f32, (raise, rake): (f32, f32)) {
    macro_rules! set {
        ($e:expr, |$t:ident| $body:expr) => {
            if let Ok((mut $t, _)) = parts.get_mut($e) {
                $body;
            }
        };
    }
    let f = rig.frame;
    let a = pace.min(1.6);
    let p = rig.phase;
    // How far into sitting up, and how far each front paw is raised (wave, point, cheer).
    let sit = (act.hip[0] / 1.9).clamp(0.0, 1.0);
    let mut paws = [0, 1].map(|i| (act.arm_out[i].max(act.shoulder[i] - 0.55 * sit) / 1.6).clamp(0.0, 1.0));
    // A swipe: the right paw drawn up high, then raked down and forward.
    paws[1] = paws[1].max(raise);
    let swing = 0.5 * a;
    let fold = |c: f32| ((1.0 + c) * 0.5).powi(2);
    let breath = 0.004 * (t * 2.1).sin();
    let bob = 0.012 * a * (2.0 * p).sin().abs() + breath;
    set!(rig.hips, |tf| {
        tf.translation.y = f.hip_y * (1.0 - 0.5 * sit) + bob;
        tf.translation.x = 0.0;
        tf.rotation = Quat::IDENTITY;
    });
    // The trunk: up on the haunches when sitting, dips for a bow, rises a touch
    // while talking or lifting a paw.
    let pitch = 0.95 * sit + 0.12 * energy + 0.12 * paws[0].max(paws[1]) + 0.2 * raise - 0.25 * rake - 0.45 * act.lean + 0.02 * (2.0 * p).sin() * a;
    set!(rig.torso, |tf| tf.rotation = Quat::from_rotation_x(pitch));
    for (i, lift) in paws.into_iter().enumerate() {
        let side = if i == 0 { 0.0 } else { std::f32::consts::PI };
        let hind = p + side;
        let front = p + std::f32::consts::PI - side;
        // Sitting: hind legs fold under, front paws come up to the chest.
        let (h_hip, h_knee) = (swing * hind.sin() + 1.1 * sit, a * 0.7 * fold(hind.cos()) + 2.0 * sit);
        set!(rig.legs[i], |tf| tf.rotation = Quat::from_rotation_x(h_hip));
        set!(rig.knees[i], |tf| tf.rotation = Quat::from_rotation_x(-h_knee));
        let (rake, wave) = if i == 1 { (rake, 1.0 - raise) } else { (0.0, 1.0) };
        let f_sh = swing * front.sin() - pitch * (1.0 - sit) + 0.4 * sit + 1.2 * lift + 0.5 * rake;
        let f_el = a * 0.6 * fold(front.cos()) + 1.4 * sit + 0.9 * lift * (1.0 + 0.3 * wave * (t * 9.0).sin()) - 0.8 * rake * lift;
        set!(rig.shoulders[i], |tf| tf.rotation = Quat::from_rotation_x(f_sh));
        set!(rig.elbows[i], |tf| tf.rotation = Quat::from_rotation_x(-f_el));
    }
    // Head: where the gaze says, level whatever the trunk does; it sniffs now and then.
    let sniff = if (t * 0.53).sin() > 0.55 { 0.04 * (t * 14.0).sin() } else { 0.0 };
    let nod = act.nod + sniff + 0.07 * energy * (t * 6.0).sin();
    set!(rig.head, |tf| {
        tf.rotation = Quat::from_rotation_y(look.head_yaw + act.shake) * Quat::from_rotation_x(look.head_pitch + nod - pitch) * Quat::from_rotation_z(0.02 * (t * 0.7).sin());
    });
    // The tail sways lazily, and more as it trots.
    if let Some(tail) = rig.tail {
        let swish = (0.25 + 0.2 * a) * (t * (1.4 + a)).sin();
        set!(tail, |tf| tf.rotation = Quat::from_rotation_y(swish) * Quat::from_rotation_x(0.1 - 0.12 * a));
    }
}

/// A four-legged swipe `t` (0..1) through: how high the paw is drawn up and
/// how far it is raked forward. Up during the wind-up, raked through the
/// blow (`Swing::Slash.contact()`), both settle by the end.
pub fn swipe_pose(t: f32) -> (f32, f32) {
    let ease = |a: f32, b: f32| {
        let x = ((t - a) / (b - a)).clamp(0.0, 1.0);
        x * x * (3.0 - 2.0 * x)
    };
    let hit = crate::swing::Swing::Slash.contact();
    let raise = ease(0.0, hit * 0.85) * (1.0 - ease(hit + 0.05, hit + 0.35));
    let rake = ease(hit * 0.8, hit) * (1.0 - ease(hit + 0.2, 1.0));
    (raise, rake)
}

/// The body animation's pose this frame. A new one asked for waits for the
/// one playing to fade out; a one-off ends by itself; `Stand` or none lets a
/// held one fade.
fn step_act(rig: &mut Rig, asked: Option<(Anim, u32)>, dt: f32) -> Pose {
    if asked != rig.act_seen {
        rig.act_seen = asked;
        rig.queued = true;
    }
    let fading = rig.queued && rig.shown.is_some();
    rig.act_w.step(if fading { 0.0 } else { 1.0 }, 0.3, dt);
    if rig.queued && (!fading || rig.act_w.x < 0.03) {
        rig.queued = false;
        rig.shown = asked.map(|(a, _)| a).filter(|a| *a != Anim::Stand);
        rig.act_t = 0.0;
        rig.act_w = Spring::new(1.0);
    }
    let Some(a) = rig.shown else { return Pose::default() };
    rig.act_t += dt;
    if !a.held() && rig.act_t >= a.length() {
        rig.shown = None;
        return Pose::default();
    }
    motion::act(a, rig.act_t, rig.frame.hip_y).scale(rig.act_w.x)
}

/// A limp body's joints (radians), from `portal::ragdoll`: [left, right]
/// where there are two.
#[derive(Debug, Clone, Copy, Default)]
pub struct Limp {
    /// Legs swung forward (+) or back, and spread out to the side.
    pub leg: [f32; 2],
    pub spread: [f32; 2],
    pub knee: [f32; 2],
    /// Arms raised forward (+) or back, and out to the side.
    pub shoulder: [f32; 2],
    pub arm_out: [f32; 2],
    pub elbow: [f32; 2],
    /// The head dropped forward (+) or back, and turned to one side.
    pub head_pitch: f32,
    pub head_turn: f32,
    /// The chest bent forward (+).
    pub torso: f32,
}

/// Lay a body's joints out limp (a ragdoll: `drive` no longer runs on it).
/// Eyes shut, jaw slack. Four-legged bodies use the legs and arms as their
/// hind and front legs.
pub fn go_limp(rig: &mut Rig, parts: &mut Parts, l: &Limp) {
    macro_rules! set {
        ($e:expr, |$t:ident| $body:expr) => {
            if let Ok((mut $t, _)) = parts.get_mut($e) {
                $body;
            }
        };
    }
    let f = rig.frame;
    set!(rig.hips, |t| {
        t.translation = Vec3::new(0.0, f.hip_y, 0.0);
        t.rotation = Quat::IDENTITY;
    });
    for i in 0..2 {
        let side = if i == 0 { -1.0 } else { 1.0 };
        set!(rig.legs[i], |t| t.rotation = Quat::from_rotation_z(l.spread[i] * side) * Quat::from_rotation_x(l.leg[i]));
        set!(rig.knees[i], |t| t.rotation = Quat::from_rotation_x(-l.knee[i]));
        set!(rig.shoulders[i], |t| t.rotation = Quat::from_rotation_z(l.arm_out[i] * side) * Quat::from_rotation_x(l.shoulder[i]));
        set!(rig.elbows[i], |t| t.rotation = Quat::from_rotation_x(l.elbow[i]));
    }
    set!(rig.torso, |t| t.rotation = Quat::from_rotation_x(-l.torso));
    set!(rig.head, |t| t.rotation = Quat::from_rotation_y(l.head_turn) * Quat::from_rotation_x(l.head_pitch));
    if let Some(tail) = rig.tail {
        set!(tail, |t| t.rotation = Quat::from_rotation_y(l.head_turn * 0.8));
    }
    for e in rig.lids {
        if let Ok((mut t, mut v)) = parts.get_mut(e) {
            t.scale.y = 1.0;
            *v = Visibility::Inherited;
        }
    }
    let h = (MOUTH_SHUT + (MOUTH_OPEN - MOUTH_SHUT) * 0.35) * f.face_size;
    set!(rig.hole, |t| t.scale.y = h);
    set!(rig.jaw, |t| t.translation.y = -h);
}

/// Feet position and the box you aim at to talk (for `talk`).
pub fn talk_box(at: Vec3) -> (Vec3, Vec3) {
    (at - Vec3::new(0.35, 0.0, 0.35), at + Vec3::new(0.35, super::HEIGHT, 0.35))
}

/// Boxes worn over a body (armor, clothes, extras: name, joint, size, centre)
/// that would flicker against it or let a face part poke through: a face of
/// one lying within `FLUSH` of a face of a body box (or another worn box)
/// pointing the same way where they overlap (boxes that only touch are fine), or a box over the face that isn't `FACE_CLEAR` in
/// front of every eye, brow, lid and mouth part behind it (through their
/// whole range of motion). Human and mushroom bodies; small ones are skipped.
#[cfg(test)]
pub(crate) fn clashes(body: Species, worn: &[(String, Bone, Vec3, Vec3)]) -> Vec<String> {
    const FLUSH: f32 = 0.006;
    const FACE_CLEAR: f32 = 0.01;
    let boxes = match body {
        Species::Human => human_boxes(),
        Species::Mushroom => mushroom_boxes(),
        Species::Small(_) => return Vec::new(),
    };
    let f = Frame::of(body);
    // The torso joint sits on the hips: the same place at rest.
    let same = |a: Bone, b: Bone| a == b || matches!((a, b), (Bone::Hips, Bone::Torso) | (Bone::Torso, Bone::Hips));
    let aabb = |size: Vec3, at: Vec3| (at - size * 0.5, at + size * 0.5);
    let flush = |a: (Vec3, Vec3), b: (Vec3, Vec3)| {
        (0..3).any(|k| {
            let (o1, o2) = ((k + 1) % 3, (k + 2) % 3);
            let overlap = |o: usize| a.1[o].min(b.1[o]) - a.0[o].max(b.0[o]) > 0.001;
            overlap(o1) && overlap(o2) && ((a.0[k] - b.0[k]).abs() < FLUSH || (a.1[k] - b.1[k]).abs() < FLUSH)
        })
    };
    // Face parts in the head's frame, grown by how far they move.
    let mut face: Vec<(&str, (Vec3, Vec3))> = Vec::new();
    for side in [-1.0f32, 1.0] {
        let x = f.eye.x * side;
        face.push(("eye", aabb(EYE.extend(0.012), Vec3::new(x, f.eye.y, f.face - 0.006))));
        face.push(("pupil", aabb(Vec3::new(EYE_IRIS.x + 2.0 * PUPIL_X, EYE_IRIS.y + 2.0 * PUPIL_Y, 0.004), Vec3::new(x, f.eye.y, f.face - 0.013))));
        face.push(("lid", aabb(LID.extend(0.006), Vec3::new(x, f.eye.y, f.face - 0.019))));
        // Brows lift -0.012..+0.042 (with the left extra) and tilt their ends by ~0.025.
        let (lo, hi) = (f.brow_y - 0.015 - 0.012 - 0.025, f.brow_y + 0.015 + 0.042 + 0.025);
        face.push(("brow", (Vec3::new(x - 0.07, lo, f.face - 0.017), Vec3::new(x + 0.07, hi, f.face - 0.001))));
    }
    let top = f.mouth.x;
    face.push(("mouth", (Vec3::new(-0.085, top - MOUTH_OPEN - 0.02, f.mouth.y - 0.012), Vec3::new(0.085, top, f.mouth.y))));

    let mut out = Vec::new();
    for (i, (name, bone, size, at)) in worn.iter().enumerate() {
        let w = aabb(*size, *at);
        for (b, bs, ba, _, _) in &boxes {
            if same(*bone, *b) && flush(w, aabb(*bs, *ba)) {
                out.push(format!("{name}: flush with the body's {bs} box at {ba}"));
            }
        }
        for (other, ob, os, oa) in &worn[i + 1..] {
            if same(*bone, *ob) && flush(w, aabb(*os, *oa)) {
                out.push(format!("{name}: flush with {other}"));
            }
        }
        if *bone == Bone::Head {
            for (part, p) in &face {
                let over = w.0.x < p.1.x && w.1.x > p.0.x && w.0.y < p.1.y && w.1.y > p.0.y;
                if over && w.0.z > p.0.z - FACE_CLEAR && w.0.z < p.1.z + FACE_CLEAR {
                    out.push(format!("{name}: front at z {} meets the {part} (z {}..{})", w.0.z, p.0.z, p.1.z));
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod spawn_tests {
    use super::*;

    #[test]
    fn a_spawned_npc_keeps_its_post() {
        // An NPC that lost its post looked unguarded, so another spawned on top of it.
        let mut n = Npc::new(1, 0.3);
        n.post = Some(42);
        assert_eq!(clone_npc(&n).post, Some(42));
    }

    fn extras(l: &Looks) -> Vec<(String, Bone, Vec3, Vec3)> {
        l.extras
            .iter()
            .enumerate()
            .map(|(i, x)| {
                (format!("extra {i}"), Bone::of(x.on), Vec3::new(x.size.0, x.size.1, x.size.2), Vec3::new(x.at.0, x.at.1, x.at.2))
            })
            .collect()
    }

    #[test]
    fn foe_and_npc_extras_sit_clear_of_the_body() {
        // Helmets flickered against the brows (Ethan).
        let mut bad = Vec::new();
        for k in crate::combat::data::load(include_str!("../../../../assets/data/foes.ron")).unwrap() {
            bad.extend(clashes(k.looks.body, &extras(&k.looks)).into_iter().map(|c| format!("foes.ron {}: {c}", k.name)));
        }
        for k in super::super::data::load(include_str!("../../../../assets/data/npcs.ron")).unwrap() {
            bad.extend(clashes(k.looks.body, &extras(&k.looks)).into_iter().map(|c| format!("npcs.ron {}: {c}", k.name)));
        }
        assert!(bad.is_empty(), "{}", bad.join("\n"));
    }

    #[test]
    fn clashes_finds_a_helmet_on_the_brows() {
        let helm = ("helm".to_string(), Bone::Head, Vec3::new(0.50, 0.24, 0.46), Vec3::new(0.0, 0.36, 0.0));
        assert!(!clashes(Species::Human, &[helm]).is_empty());
        let clear = ("helm".to_string(), Bone::Head, Vec3::new(0.52, 0.24, 0.50), Vec3::new(0.0, 0.37, 0.0));
        assert!(clashes(Species::Human, &[clear]).is_empty());
    }
}

/// Torch light on a body: colour and strength at full level, matching
/// `TORCH_RGB * TORCH_STRENGTH` in voxel.wesl at the camera's exposure.
/// The colour a hurt body flashes (`Rig.flash`), and its glow.
const HURT_RED: LinearRgba = LinearRgba::rgb(0.9, 0.04, 0.03);
const HURT_GLOW: LinearRgba = LinearRgba::rgb(0.7, 0.02, 0.01);

const TORCH_GLOW: Vec3 = Vec3::new(2.2, 1.36, 0.66);

/// Light level 0..15 to brightness, as `level_brightness` in voxel.wesl.
pub fn level_brightness(level: u8) -> f32 {
    let x = (level as f32 / voxel::light::MAX as f32).clamp(0.0, 1.0);
    x / (4.0 - 3.0 * x)
}

/// Bodies take the terrain's light where their head is: their colours are
/// dimmed by the sky light (so sun and sky light fade in a cave like they
/// do on the walls) and torch light glows on them warm. Eased so walking
/// past a torch doesn't pop; materials change only when the light does.
fn match_light(
    time: Res<Time>,
    world: Res<crate::world::World>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut rigs: Query<(&GlobalTransform, &mut Rig), Without<crate::combat::Ghost>>,
) {
    let k = 1.0 - (-6.0 * time.delta_secs()).exp();
    for (tf, mut rig) in &mut rigs {
        if !rig.follows_light {
            continue;
        }
        let head = tf.translation() + Vec3::Y * 1.2 * tf.scale().y;
        let Some((sky, block)) = world.light_at(voxel::BlockPos::from_world(head.to_array())) else { continue };
        let want = Vec2::new(level_brightness(sky), level_brightness(block));
        let before = rig.lit;
        rig.lit = before + (want - before) * k;
        let red = rig.flash.clamp(0.0, 1.0);
        if (rig.lit - before).abs().max_element() < 0.0005 && (red - rig.flashed).abs() < 0.002 {
            continue; // settled: leave the materials alone
        }
        rig.flashed = red;
        let (s, t) = (rig.lit.x, rig.lit.y);
        for (h, base) in &rig.mats {
            let Some(mut m) = materials.get_mut(h) else { continue };
            let lit = LinearRgba::new(base.red * s, base.green * s, base.blue * s, base.alpha);
            m.base_color = Color::LinearRgba(lit.mix(&HURT_RED, red * 0.75).with_alpha(base.alpha));
            // The sky's shine on it fades too (0.5 is Bevy's default, which every part is built with).
            m.reflectance = 0.5 * s;
            let glow = LinearRgba::rgb(base.red * TORCH_GLOW.x * t, base.green * TORCH_GLOW.y * t, base.blue * TORCH_GLOW.z * t);
            // Glows red too, so the flash shows in the dark.
            m.emissive = glow.mix(&HURT_GLOW, red);
        }
    }
}

//! Overgrown astral islands (pure): big trees, hanging vines, bushes and ground
//! plants on the islands of a theme with `astral` flora in dungeons.ron (the
//! Hanging Wilds jungle).
//!
//! Everything is a pure function of the area's seed and the island, like the
//! rest of `astral`, so a tree whose crown crosses chunk borders is drawn the
//! same by every chunk.
//!
//! - Plain, flame and start islands get `trees` big trees (2x2 trunks with
//!   buttress roots, branches ending in leaf pads, a broad umbrella crown),
//!   kept off the middle (flame ring, start circle, house), the bridges, the
//!   barrels and each other.
//! - Boss islands get `giants` round the arena, between the pillars; their vines
//!   hang to head height over the arena floor, for swinging (and the boss).
//! - Vine strands (`Strand`) hang from under crowns and pads, and from the
//!   undersides near island edges into the void.
//! - `Area::open_spot` moves a spawn spot off any trunk.

use crate::astral::{Area, Isle, IsleKind, CIRCLE, FLAME_RADIUS, HOUSE_HALF};
use crate::delve::{Flora, FloraDef};
use crate::trees::Canvas;
use crate::util::{hash2, hash3, unit};

/// Strands over island ground end with their lowest block this far above the ground block
/// (feet stand at ground + 1, so the end hangs at about head height).
pub const STRAND_CLEAR: i32 = 3;

/// One big tree on an astral island.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tree {
    /// The trunk's corner block: the 2x2 trunk covers x..=x+1, z..=z+1.
    pub x: i32,
    pub z: i32,
    /// The ground block it stands on (the island's top).
    pub ground: i32,
    /// Trunk height above the ground block.
    pub height: i32,
    /// Crown radius.
    pub crown: i32,
    /// One of a boss island's giants.
    pub giant: bool,
    seed: u64,
}

impl Tree {
    /// The trunk's middle (x, z).
    pub fn middle(&self) -> [f32; 2] {
        [self.x as f32 + 1.0, self.z as f32 + 1.0]
    }

    /// The highest trunk block.
    pub fn top(&self) -> i32 {
        self.ground + self.height
    }

    /// Is the column within the trunk and its roots (plus `margin`)?
    pub fn blocks(&self, x: f32, z: f32, margin: f32) -> bool {
        let [mx, mz] = self.middle();
        (x - mx).abs() < 2.0 + margin && (z - mz).abs() < 2.0 + margin
    }

    /// The branches: (direction index into `DIRS`, height, length).
    fn branches(&self) -> Vec<(usize, i32, i32)> {
        let n = if self.giant { 4 } else { 2 + (self.seed >> 3) as usize % 2 };
        let first = (self.seed >> 7) as usize % 4;
        (0..n)
            .map(|k| {
                let h = hash3(self.seed ^ 0xB2A_1C4, k as i32, 0, 0);
                let at = self.ground + (self.height as f32 * (0.45 + 0.3 * unit(h))) as i32;
                let len = 3 + (h >> 20) as i32 % 3 + if self.giant { 2 } else { 0 };
                ((first + k) % 4, at, len)
            })
            .collect()
    }

    /// Is (dx, dz) from the trunk's middle in the crown's layer `layer` (0 = the bottom)?
    fn crown_has(&self, cx: i32, cz: i32, layer: i32) -> bool {
        let [mx, mz] = self.middle();
        let d = (cx as f32 + 0.5 - mx).hypot(cz as f32 + 0.5 - mz);
        let r = self.crown as f32 - [0.0, 0.5, 2.0, 4.0][layer.clamp(0, 3) as usize];
        if d > r || r < 0.5 {
            return false;
        }
        // A ragged rim.
        d < r - 1.2 || unit(hash3(self.seed ^ 0x000C_203E, cx, layer, cz)) < 0.6
    }
}

/// Branch directions (x, z).
const DIRS: [(i32, i32); 4] = [(1, 0), (0, 1), (-1, 0), (0, -1)];

/// A vine strand hanging from `top` down through `len` blocks at (x, z).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Strand {
    pub x: i32,
    pub z: i32,
    pub top: i32,
    pub len: i32,
}

impl Strand {
    /// Its lowest block.
    pub fn bottom(&self) -> i32 {
        self.top - self.len + 1
    }
}

impl Area {
    /// Is the column over the island's ground?
    pub fn over_ground(&self, isle: &Isle, x: f32, z: f32) -> bool {
        let (dx, dz) = (x - isle.x as f32 - 0.5, z - isle.z as f32 - 0.5);
        dx.hypot(dz) < self.edge(isle, dz.atan2(dx))
    }

    /// The big trees on an island.
    pub fn trees(&self, isle: &Isle, flora: &FloraDef) -> Vec<Tree> {
        let h = hash2(self.seed ^ 0x7EE5_A57A, isle.cell.0, isle.cell.1);
        let mut out: Vec<Tree> = Vec::new();
        let bridges: Vec<(f32, f32)> = self
            .neighbours(isle.cell)
            .iter()
            .map(|n| {
                let (dx, dz) = ((n.x - isle.x) as f32, (n.z - isle.z) as f32);
                let l = dx.hypot(dz).max(1.0);
                (dx / l, dz / l)
            })
            .collect();
        let barrels = self.barrels(isle);
        let house = self.house(isle).is_some();
        let prison = (isle.kind == IsleKind::Boss).then(|| self.prison(isle));
        let entry = (isle.kind == IsleKind::Start).then(|| self.entry());
        let fits = |t: &Tree, out: &[Tree]| {
            let [mx, mz] = t.middle();
            let (px, pz) = (mx - isle.x as f32 - 0.5, mz - isle.z as f32 - 0.5);
            let d = px.hypot(pz);
            let clear = match isle.kind {
                IsleKind::Start => CIRCLE as f32 + 6.0,
                IsleKind::Flame => FLAME_RADIUS + 4.5,
                IsleKind::Boss => 10.0,
                IsleKind::Plain => 3.5,
            };
            d > clear
                && (!house || px.abs().max(pz.abs()) > HOUSE_HALF as f32 + 3.5)
                && d + 1.5 < self.edge(isle, pz.atan2(px))
                // Off the bridges' landings.
                && bridges.iter().all(|&(ux, uz)| px * ux + pz * uz <= 0.0 || (px * uz - pz * ux).abs() > 3.5)
                && barrels.iter().all(|b| (b[0] as f32 + 0.5 - mx).hypot(b[2] as f32 + 0.5 - mz) > 3.0)
                && prison.is_none_or(|p| (p[0] - mx).hypot(p[2] - mz) > 7.0)
                && entry.is_none_or(|e| (e[0] - mx).hypot(e[2] - mz) > 4.0)
                && out.iter().all(|o| {
                    let [ox, oz] = o.middle();
                    (ox - mx).hypot(oz - mz) > ((o.crown + t.crown) as f32 * 0.5).max(6.0)
                })
        };
        let span = |(a, b): (i32, i32), k: u64| a + (k % (b - a + 1).max(1) as u64) as i32;
        if isle.kind == IsleKind::Boss {
            // Giants round the arena, between the pillars (`Area::boss_pillars`).
            for k in 0..flora.giants as i32 {
                let g = hash3(h, k, 1, 0);
                let a = k as f32 / flora.giants.max(1) as f32 * std::f32::consts::TAU + 0.2 + std::f32::consts::TAU / 16.0 + (unit(g) - 0.5) * 0.2;
                let s = isle.spot(a, (isle.radius as f32 - 8.0) / isle.radius as f32);
                let t = Tree {
                    x: s[0].floor() as i32 - 1,
                    z: s[2].floor() as i32 - 1,
                    ground: isle.top,
                    height: flora.height.1 + 4 + (g >> 12) as i32 % 5,
                    crown: flora.crown.1 + 2,
                    giant: true,
                    seed: g,
                };
                if fits(&t, &out) {
                    out.push(t);
                }
            }
            return out;
        }
        let size = (isle.radius as f32 / 16.0).clamp(0.6, 1.3);
        let want = ((span((flora.trees.0 as i32, flora.trees.1 as i32), h) as f32) * size).round() as usize;
        for k in 0..want as i32 * 10 {
            if out.len() >= want {
                break;
            }
            let g = hash3(h, k, 2, 0);
            let a = unit(g) * std::f32::consts::TAU;
            let s = isle.spot(a, 0.2 + 0.6 * unit(g.rotate_left(16)));
            let t = Tree {
                x: s[0].floor() as i32 - 1,
                z: s[2].floor() as i32 - 1,
                ground: isle.top,
                height: span(flora.height, g >> 24),
                crown: span(flora.crown, g >> 40),
                giant: false,
                seed: g,
            };
            if fits(&t, &out) {
                out.push(t);
            }
        }
        out
    }

    /// The vine strands of an island: from under its trees' crowns and pads, and from its underside's rim.
    pub fn strands(&self, isle: &Isle, flora: &FloraDef) -> Vec<Strand> {
        let mut out = Vec::new();
        for t in self.trees(isle, flora) {
            self.tree_strands(isle, &t, flora, &mut out);
        }
        out
    }

    /// How long a strand from `top` at (x, z) hangs: over ground it stops at head height
    /// (giants' always reach down that far), over the void it hangs its full length.
    #[allow(clippy::too_many_arguments)]
    fn strand(&self, isle: &Isle, x: i32, z: i32, top: i32, giant: bool, k: u64, flora: &FloraDef) -> Option<Strand> {
        let (lo, hi) = flora.vine_len;
        let mut len = lo + (k % (hi - lo + 1).max(1) as u64) as i32;
        if self.over_ground(isle, x as f32 + 0.5, z as f32 + 0.5) {
            let most = top - (isle.top + STRAND_CLEAR) + 1;
            len = if giant { most } else { len.min(most) };
        }
        (len >= 1).then_some(Strand { x, z, top, len })
    }

    fn tree_strands(&self, isle: &Isle, t: &Tree, flora: &FloraDef, out: &mut Vec<Strand>) {
        let top = t.top();
        let n = t.crown + 1;
        let [mx, mz] = t.middle();
        // Under the crown's bottom layer (at top - 1), more towards the rim.
        for cz in t.z - n..=t.z + 1 + n {
            for cx in t.x - n..=t.x + 1 + n {
                if t.blocks(cx as f32 + 0.5, cz as f32 + 0.5, -1.0) || !t.crown_has(cx, cz, 0) {
                    continue;
                }
                let d = (cx as f32 + 0.5 - mx).hypot(cz as f32 + 0.5 - mz) / t.crown as f32;
                let k = hash3(t.seed ^ 0x5_7A2D, cx, 0, cz);
                let chance = flora.vines * if d > 0.5 { 1.0 } else { 0.3 } * if t.giant { 1.4 } else { 1.0 };
                if unit(k) < chance
                    && let Some(s) = self.strand(isle, cx, cz, top - 2, t.giant, k >> 16, flora)
                {
                    out.push(s);
                }
            }
        }
        // Under the branch pads (the pad's bottom layer is a block above the branch).
        for (dir, at, len) in t.branches() {
            let (ex, ez) = pad_middle(t, dir, len);
            for dz in -3..=3 {
                for dx in -3..=3 {
                    let (cx, cz) = (ex + dx, ez + dz);
                    if !pad_has(t, dir, dx, dz, 0) || on_branch(t, dir, len, cx, cz) {
                        continue;
                    }
                    let k = hash3(t.seed ^ 0x9AD5, cx, at, cz);
                    if unit(k) < flora.vines * 0.8
                        && let Some(s) = self.strand(isle, cx, cz, at, t.giant, k >> 16, flora)
                    {
                        out.push(s);
                    }
                }
            }
        }
    }

    /// A spot like `Isle::spot`, turned round the island until it's clear of every trunk.
    pub fn open_spot(&self, isle: &Isle, flora: Option<&FloraDef>, angle: f32, along: f32) -> [f32; 3] {
        let first = isle.spot(angle, along);
        let Some(flora) = flora else { return first };
        let trees = self.trees(isle, flora);
        for k in 0..16 {
            let turn = (k + 1) / 2 * if k % 2 == 0 { 1 } else { -1 };
            let s = isle.spot(angle + turn as f32 * 0.3, along);
            if trees.iter().all(|t| !t.blocks(s[0], s[2], 1.0)) {
                return s;
            }
        }
        first
    }
}

/// Middle of a branch's leaf pad.
fn pad_middle(t: &Tree, dir: usize, len: i32) -> (i32, i32) {
    let (dx, dz) = DIRS[dir];
    // From the trunk's face: the 2x2 trunk spans x..=x+1.
    let (sx, sz) = (if dx > 0 { t.x + 1 } else { t.x }, if dz > 0 { t.z + 1 } else { t.z });
    let row = (t.seed >> (11 + dir)) as i32 & 1;
    let (bx, bz) = if dx != 0 { (sx + dx * len, t.z + row) } else { (t.x + row, sz + dz * len) };
    (bx, bz)
}

/// Is a cell on a branch's log run?
fn on_branch(t: &Tree, dir: usize, len: i32, x: i32, z: i32) -> bool {
    let (dx, dz) = DIRS[dir];
    let (ex, ez) = pad_middle(t, dir, len);
    (0..len).any(|i| (ex - dx * i, ez - dz * i) == (x, z))
}

/// Is (dx, dz) from a pad's middle in its layer (0 = bottom, radius 2.5; 1 = top, radius 1.5)?
fn pad_has(t: &Tree, dir: usize, dx: i32, dz: i32, layer: i32) -> bool {
    let r = if layer == 0 { 2.5 } else { 1.5 };
    let d = (dx as f32).hypot(dz as f32);
    d <= r && (d < r - 1.0 || unit(hash3(t.seed ^ 0x9AD, dx * 8 + dir as i32, layer, dz)) < 0.65)
}

impl crate::WorldGen {
    /// How far above and below the start island's top an overgrown area's blocks reach.
    pub(crate) fn overgrowth_reach(flora: &Flora) -> (i32, i32) {
        (flora.def.height.1 + 16, 44 + flora.def.vine_len.1)
    }

    /// How far sideways from an island's edge its trees reach.
    pub(crate) fn overgrowth_margin(flora: &Flora) -> i32 {
        flora.def.crown.1 + 10
    }

    /// Plants on the ground and vines hanging from the underside, for one column of an island.
    /// `bottom` is the underside's lowest block; `inner` 0 at the edge, 1 in the middle.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn overgrow_column(&self, c: &mut Canvas, area: &Area, flora: &Flora, isle: &Isle, x: i32, z: i32, bottom: i32, inner: f32) {
        let k = hash2(area.seed ^ 0x0F_1024, x, z);
        if inner < 0.3 && unit(k) < flora.def.under_vines {
            let (lo, hi) = flora.def.vine_len;
            let len = lo + ((k >> 20) % (hi - lo + 1).max(1) as u64) as i32;
            for j in 1..=len {
                c.fill(x, bottom - j, z, self.ids.vine[(k >> 40) as usize % 4]);
            }
        }
        if flora.plants.is_empty() || unit(k.rotate_left(8)) >= flora.def.plant_share {
            return;
        }
        let (dx, dz) = (x - isle.x, z - isle.z);
        let d = ((dx * dx + dz * dz) as f32).sqrt();
        let keep_clear = match isle.kind {
            IsleKind::Start => d < CIRCLE as f32 + 3.0,
            IsleKind::Flame => d < FLAME_RADIUS + 1.5,
            IsleKind::Plain => area.house(isle).is_some() && dx.abs() <= HOUSE_HALF + 1 && dz.abs() <= HOUSE_HALF + 1,
            IsleKind::Boss => {
                let p = area.prison(isle);
                (x as f32 + 0.5 - p[0]).abs() < 3.5 && (z as f32 + 0.5 - p[2]).abs() < 3.5
            }
        };
        if !keep_clear {
            c.fill(x, isle.top + 1, z, flora.plants[(k >> 30) as usize % flora.plants.len()]);
        }
    }

    /// An island's trees, their vines, and its bushes.
    pub(crate) fn draw_overgrowth(&self, c: &mut Canvas, area: &Area, flora: &Flora, isle: &Isle) {
        let trees = area.trees(isle, &flora.def);
        for t in &trees {
            self.draw_tree(c, flora, t);
        }
        let mut strands = Vec::new();
        for t in &trees {
            area.tree_strands(isle, t, &flora.def, &mut strands);
        }
        for s in strands {
            let vine = self.ids.vine[(hash3(area.seed, s.x, s.top, s.z) >> 9) as usize % 4];
            for y in s.bottom()..=s.top {
                c.fill(s.x, y, s.z, vine);
            }
        }
        // Bushes: leafy mounds, a few per tree, off the paths and the middle.
        let n = (trees.len() as f32 * flora.def.bushes).round() as i32 + 1;
        for k in 0..n * 3 {
            let h = hash3(area.seed ^ 0xB0_5E5, isle.cell.0, k, isle.cell.1);
            let s = isle.spot(unit(h) * std::f32::consts::TAU, 0.45 + 0.45 * unit(h.rotate_left(16)));
            let (bx, bz) = (s[0].floor() as i32, s[2].floor() as i32);
            if !area.over_ground(isle, bx as f32 + 0.5, bz as f32 + 0.5) || trees.iter().any(|t| t.blocks(s[0], s[2], 1.0)) {
                continue;
            }
            let near_bridge = area.neighbours(isle.cell).iter().any(|nb| {
                let (ux, uz) = ((nb.x - isle.x) as f32, (nb.z - isle.z) as f32);
                let l = ux.hypot(uz).max(1.0);
                let (px, pz) = (s[0] - isle.x as f32 - 0.5, s[2] - isle.z as f32 - 0.5);
                (px * ux + pz * uz) / l > 0.0 && ((px * uz - pz * ux) / l).abs() < 4.0
            });
            if near_bridge {
                continue;
            }
            let big = (h >> 30) & 1 == 1;
            let r = if big { 2 } else { 1 };
            for dz in -r..=r {
                for dx in -r..=r {
                    let d = dx * dx + dz * dz;
                    if d > r * r + 1 || (d > 1 && unit(hash3(h, dx, 0, dz)) > 0.6) {
                        continue;
                    }
                    c.fill(bx + dx, isle.top + 1, bz + dz, flora.leaves);
                    if big && d <= 1 {
                        c.fill(bx + dx, isle.top + 2, bz + dz, flora.leaves);
                    }
                }
            }
        }
    }

    fn draw_tree(&self, c: &mut Canvas, flora: &Flora, t: &Tree) {
        let top = t.top();
        for (dx, dz) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            for y in t.ground + 1..=top {
                c.put(t.x + dx, y, t.z + dz, flora.log);
            }
        }
        // Buttress roots flaring out at the foot.
        for (i, (dx, dz)) in [(-1, 0), (2, 1), (0, 2), (1, -1), (-1, 1), (2, 0), (1, 2), (0, -1)].into_iter().enumerate() {
            let hgt = ((t.seed >> (i * 2 + 8)) & 3) as i32 + if t.giant { 2 } else { 0 };
            if hgt == 0 {
                continue;
            }
            for y in t.ground + 1..=t.ground + hgt {
                c.put(t.x + dx, y, t.z + dz, flora.log);
            }
        }
        // Branches: a lying log run out from the trunk, ending in a leaf pad.
        for (dir, at, len) in t.branches() {
            let (dx, dz) = DIRS[dir];
            let (ex, ez) = pad_middle(t, dir, len);
            let log = if dx != 0 { flora.log_x } else { flora.log_z };
            for i in 0..len {
                c.put(ex - dx * i, at, ez - dz * i, log);
            }
            for layer in 0..2 {
                for pz in -3..=3 {
                    for px in -3..=3 {
                        if pad_has(t, dir, px, pz, layer) {
                            c.fill(ex + px, at + 1 + layer, ez + pz, flora.leaves);
                        }
                    }
                }
            }
        }
        // The crown: a broad umbrella on top of the trunk.
        let n = t.crown + 1;
        for layer in 0..4 {
            for cz in t.z - n..=t.z + 1 + n {
                for cx in t.x - n..=t.x + 1 + n {
                    if t.crown_has(cx, cz, layer) {
                        c.fill(cx, top - 1 + layer, cz, flora.leaves);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::astral::MAX_RING;

    fn flora() -> FloraDef {
        FloraDef {
            log: "jungle_log".into(),
            leaves: "jungle_leaves".into(),
            trees: (3, 5),
            giants: 5,
            height: (18, 26),
            crown: (5, 7),
            vines: 0.35,
            vine_len: (6, 16),
            under_vines: 0.1,
            plants: vec![],
            plant_share: 0.4,
            bushes: 1.5,
        }
    }

    fn isles(a: &Area) -> Vec<Isle> {
        (-MAX_RING..=MAX_RING).flat_map(|z| (-MAX_RING..=MAX_RING).map(move |x| (x, z))).filter_map(|(x, z)| a.isle(x, z)).collect()
    }

    #[test]
    fn trees_stand_on_their_island_clear_of_the_middle_and_each_other() {
        let f = flora();
        let a = Area::new(99, 1, 3, 0);
        let (mut plain, mut trees) = (0, 0);
        for isle in isles(&a) {
            let ts = a.trees(&isle, &f);
            if isle.kind == IsleKind::Plain {
                plain += 1;
                trees += ts.len();
            }
            for t in &ts {
                let [mx, mz] = t.middle();
                // All four trunk blocks on the ground.
                for (dx, dz) in [(0.5, 0.5), (1.5, 0.5), (0.5, 1.5), (1.5, 1.5)] {
                    assert!(a.over_ground(&isle, t.x as f32 + dx, t.z as f32 + dz), "{t:?} off {isle:?}");
                }
                let d = (mx - isle.x as f32 - 0.5).hypot(mz - isle.z as f32 - 0.5);
                assert!(d > 3.5, "{t:?} in the middle of {isle:?}");
                if let Some(f) = Area::flame(&isle) {
                    assert!((mx - f[0]).hypot(mz - f[2]) > FLAME_RADIUS + 3.0, "{t:?} in the flame's ring");
                }
                for b in a.barrels(&isle) {
                    assert!(!t.blocks(b[0] as f32 + 0.5, b[2] as f32 + 0.5, 0.0), "{t:?} on a barrel");
                }
            }
            for (i, t) in ts.iter().enumerate() {
                for o in &ts[i + 1..] {
                    let (p, q) = (t.middle(), o.middle());
                    assert!((p[0] - q[0]).hypot(p[1] - q[1]) > 6.0);
                }
            }
        }
        assert!(trees > plain * 2, "{trees} trees on {plain} plain islands");
    }

    #[test]
    fn the_arena_is_ringed_with_giants_whose_vines_reach_head_height() {
        let f = flora();
        for visit in 0..6 {
            let a = Area::new(7, 1, visit, 0);
            let boss = a.isle(a.sure_boss.0, a.sure_boss.1).unwrap();
            let giants = a.trees(&boss, &f);
            assert!(giants.len() >= 3 && giants.iter().all(|t| t.giant), "{} giants", giants.len());
            let mid = a.boss_spot(&boss);
            assert!(giants.iter().all(|t| !t.blocks(mid[0], mid[2], 4.0)), "the middle stays open");
            let strands = a.strands(&boss, &f);
            let over: Vec<_> = strands.iter().filter(|s| a.over_ground(&boss, s.x as f32 + 0.5, s.z as f32 + 0.5)).collect();
            assert!(over.len() >= 8, "{} strands over the arena", over.len());
            assert!(over.iter().all(|s| s.bottom() == boss.top + STRAND_CLEAR), "giants' vines end at head height");
        }
    }

    #[test]
    fn strands_never_reach_the_ground_and_hang_long_over_the_void() {
        let f = flora();
        let a = Area::new(5, 1, 1, 0);
        let mut void = 0;
        for isle in isles(&a) {
            for s in a.strands(&isle, &f) {
                assert!(s.len >= 1);
                if a.over_ground(&isle, s.x as f32 + 0.5, s.z as f32 + 0.5) {
                    assert!(s.bottom() >= isle.top + STRAND_CLEAR, "{s:?}");
                } else {
                    void += 1;
                    assert!(s.len >= f.vine_len.0);
                }
            }
        }
        assert!(void > 20, "{void} strands over the void");
    }

    #[test]
    fn spawn_spots_keep_off_the_trunks() {
        let f = flora();
        let a = Area::new(11, 1, 2, 0);
        for isle in isles(&a).into_iter().take(80) {
            let trees = a.trees(&isle, &f);
            for k in 0..12 {
                let s = a.open_spot(&isle, Some(&f), k as f32 * 0.52, 0.6);
                assert!(isle.covers(s[0], s[2], 0.0));
                assert!(trees.iter().all(|t| !t.blocks(s[0], s[2], 0.5)), "{s:?} in a trunk");
            }
        }
    }
}

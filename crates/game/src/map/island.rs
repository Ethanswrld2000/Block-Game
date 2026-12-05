//! Bram's map of the whole island (read at the map table): painted once from the
//! world generator, shown only where you have been (`Explored`), with an X on
//! every dungeon entrance so it leads you to them. Pure: no Bevy systems.

use bevy::math::Vec2;
use serde::{Deserialize, Serialize};
use worldgen::WorldGen;

/// Pixels across the island picture, and blocks per pixel.
pub const PIXELS: u32 = 384;
pub const STEP: i32 = 12;
/// Blocks across the island map (the main island is 4000 across, plus its coast and outer islands).
pub const SPAN: f32 = (PIXELS as i32 * STEP) as f32;
/// Blocks per explored cell (two map pixels), and cells across.
pub const CELL: i32 = STEP * 2;
pub const SIDE: usize = (PIXELS / 2) as usize;
/// How far round you the map fills in as you go (blocks).
pub const REVEAL: f32 = 72.0;
/// The colour of what you haven't seen yet: blank parchment.
pub const BLANK: [u8; 4] = [66, 58, 44, 255];

/// Which cells of the island you have been near, a bit each (saved to `explored.ron`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Explored {
    pub bits: Vec<u64>,
    /// Bumped whenever a cell is newly seen (not saved).
    #[serde(skip)]
    pub version: u32,
}

impl Default for Explored {
    fn default() -> Self {
        Self { bits: vec![0; (SIDE * SIDE).div_ceil(64)], version: 0 }
    }
}

impl Explored {
    /// The cell holding world point `at` (x, z), with the island's middle at `center`.
    pub fn cell(center: Vec2, at: Vec2) -> Option<usize> {
        let rel = at - center + Vec2::splat(SPAN / 2.0);
        let (cx, cz) = ((rel.x / CELL as f32).floor(), (rel.y / CELL as f32).floor());
        if cx < 0.0 || cz < 0.0 || cx >= SIDE as f32 || cz >= SIDE as f32 {
            return None;
        }
        Some(cz as usize * SIDE + cx as usize)
    }

    pub fn seen(&self, center: Vec2, at: Vec2) -> bool {
        Self::cell(center, at).is_some_and(|i| self.bits.get(i / 64).is_some_and(|w| w >> (i % 64) & 1 == 1))
    }

    /// Fill in every cell within `REVEAL` of `at`. True if any was new.
    pub fn mark_around(&mut self, center: Vec2, at: Vec2) -> bool {
        if self.bits.len() != (SIDE * SIDE).div_ceil(64) {
            *self = Self::default();
        }
        let mut new = false;
        let r = (REVEAL / CELL as f32).ceil() as i32;
        for dz in -r..=r {
            for dx in -r..=r {
                let p = at + Vec2::new(dx as f32, dz as f32) * CELL as f32;
                if p.distance(at) > REVEAL {
                    continue;
                }
                if let Some(i) = Self::cell(center, p) {
                    let bit = 1u64 << (i % 64);
                    if self.bits[i / 64] & bit == 0 {
                        self.bits[i / 64] |= bit;
                        new = true;
                    }
                }
            }
        }
        if new {
            self.version = self.version.wrapping_add(1);
        }
        new
    }
}

/// The world point (x, z) at the middle of a picture pixel.
pub fn pixel_world(center: Vec2, px: u32, py: u32) -> Vec2 {
    let half = SPAN / 2.0;
    center - Vec2::splat(half) + Vec2::new(px as f32, py as f32) * STEP as f32 + Vec2::splat(STEP as f32 / 2.0)
}

/// The whole island, every pixel painted (`PIXELS` x `PIXELS`, north up, RGBA).
pub fn paint(g: &WorldGen, center: Vec2) -> Vec<u8> {
    let mut out = Vec::with_capacity((PIXELS * PIXELS * 4) as usize);
    for py in 0..PIXELS {
        for px in 0..PIXELS {
            let at = pixel_world(center, px, py);
            out.extend_from_slice(&super::pixel(g, at.x as i32, at.y as i32));
        }
    }
    out
}

/// The painted island with only what you've explored showing; blank parchment elsewhere.
pub fn reveal(base: &[u8], explored: &Explored, center: Vec2) -> Vec<u8> {
    let mut out = base.to_vec();
    for py in 0..PIXELS {
        for px in 0..PIXELS {
            if !explored.seen(center, pixel_world(center, px, py)) {
                let i = ((py * PIXELS + px) * 4) as usize;
                out[i..i + 4].copy_from_slice(&BLANK);
            }
        }
    }
    out
}

/// A dungeon entrance to mark with an X: where (x, z), its name, and its place in the story.
#[derive(Debug, Clone, PartialEq)]
pub struct Cross {
    pub at: Vec2,
    pub name: String,
    pub chain: Option<u8>,
}

/// Every dungeon entrance on the map.
pub fn crosses(g: &WorldGen, center: Vec2) -> Vec<Cross> {
    let lo = center - Vec2::splat(SPAN / 2.0);
    let hi = center + Vec2::splat(SPAN / 2.0);
    let mut out: Vec<Cross> = g
        .dungeons_in(lo.x as i32, lo.y as i32, hi.x as i32, hi.y as i32)
        .iter()
        .map(|d| Cross { at: Vec2::new(d.gate[0] as f32, d.gate[2] as f32), name: d.name.clone(), chain: d.chain })
        .collect();
    out.dedup_by(|a, b| a.at == b.at);
    out
}

/// Ink for the marks drawn on the map.
pub const RED: [u8; 4] = [196, 28, 22, 255];
pub const INK: [u8; 4] = [24, 18, 12, 255];

/// Where world point `at` (x, z) falls on the picture, in pixels.
pub fn to_pixel(center: Vec2, at: Vec2) -> Vec2 {
    (at - center + Vec2::splat(SPAN / 2.0)) / STEP as f32
}

fn put(data: &mut [u8], x: i32, y: i32, c: [u8; 4]) {
    if x < 0 || y < 0 || x >= PIXELS as i32 || y >= PIXELS as i32 {
        return;
    }
    let i = ((y as u32 * PIXELS + x as u32) * 4) as usize;
    data[i..i + 4].copy_from_slice(&c);
}

/// A red X (arms `r` pixels) with a dark edge, centred on pixel `p`.
pub fn stamp_cross(data: &mut [u8], p: Vec2, r: i32) {
    let (cx, cy) = (p.x.floor() as i32, p.y.floor() as i32);
    for (edge, c) in [(1, INK), (0, RED)] {
        for d in -r..=r {
            for o in -edge..=edge {
                for (dx, dy) in [(d + o, d), (d, d + o), (d + o, -d), (d, -d + o)] {
                    put(data, cx + dx, cy + dy, c);
                }
            }
        }
    }
}

/// A round dot of `r` pixels with a dark edge.
pub fn stamp_dot(data: &mut [u8], p: Vec2, r: f32, c: [u8; 4]) {
    let (cx, cy) = (p.x.floor() as i32, p.y.floor() as i32);
    let n = r.ceil() as i32 + 1;
    for dy in -n..=n {
        for dx in -n..=n {
            let d = ((dx * dx + dy * dy) as f32).sqrt();
            if d <= r {
                put(data, cx + dx, cy + dy, c);
            } else if d <= r + 1.0 {
                put(data, cx + dx, cy + dy, INK);
            }
        }
    }
}

/// Story flag that puts story dungeon n on Bram's map (`map_reveal:2`, set by Messler's map cutscene).
pub const REVEAL_FLAG: &str = "map_reveal:";

/// The story dungeons marked on Bram's map: the Rotting Gate (1) from the start, then each one a
/// `map_reveal:n` flag has shown. Other dungeons aren't marked.
pub fn revealed(flags: &std::collections::BTreeSet<String>) -> Vec<u8> {
    let mut out = vec![1];
    out.extend(flags.iter().filter_map(|f| f.strip_prefix(REVEAL_FLAG)?.parse::<u8>().ok()).filter(|n| *n > 1));
    out
}

/// Whether this X shows on the map.
pub fn shows(c: &Cross, revealed: &[u8]) -> bool {
    c.chain.is_some_and(|n| revealed.contains(&n))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_are_drawn_where_they_belong() {
        let center = Vec2::new(40.0, -20.0);
        let mut data = vec![0u8; (PIXELS * PIXELS * 4) as usize];
        let at = to_pixel(center, center);
        assert_eq!(at, Vec2::splat(PIXELS as f32 / 2.0));
        stamp_cross(&mut data, at, 4);
        let i = ((at.y as u32 * PIXELS + at.x as u32) * 4) as usize;
        assert_eq!(&data[i..i + 4], &RED);
        // Off the edge does nothing (and doesn't panic).
        stamp_cross(&mut data, Vec2::new(-3.0, 1.0), 4);
        stamp_dot(&mut data, Vec2::new(PIXELS as f32 + 1.0, 5.0), 3.0, RED);
    }

    #[test]
    fn only_the_gate_until_messler_shows_the_next() {
        let mut flags = std::collections::BTreeSet::new();
        let cross = |chain| Cross { at: Vec2::ZERO, name: String::new(), chain };
        assert!(shows(&cross(Some(1)), &revealed(&flags)));
        assert!(!shows(&cross(Some(2)), &revealed(&flags)));
        assert!(!shows(&cross(None), &revealed(&flags)));
        flags.insert("map_reveal:2".to_string());
        assert!(shows(&cross(Some(2)), &revealed(&flags)));
        assert!(!shows(&cross(Some(3)), &revealed(&flags)));
    }

    #[test]
    fn the_map_fills_in_round_where_you_go() {
        let center = Vec2::new(100.0, -50.0);
        let mut e = Explored::default();
        let here = center + Vec2::new(300.0, 300.0);
        assert!(!e.seen(center, here));
        assert!(e.mark_around(center, here));
        assert!(e.seen(center, here));
        assert!(e.seen(center, here + Vec2::new(REVEAL - CELL as f32, 0.0)), "round you");
        assert!(!e.seen(center, here + Vec2::new(REVEAL * 3.0, 0.0)), "not far off");
        assert!(!e.mark_around(center, here), "nothing new the second time");
        // Off the map: nothing to mark.
        assert!(!e.mark_around(center, center + Vec2::splat(SPAN)));
        let text = ron::to_string(&e).unwrap();
        let back: Explored = ron::from_str(&text).unwrap();
        assert_eq!(back.bits, e.bits);
    }

    #[test]
    fn unexplored_pixels_are_blank() {
        let center = Vec2::ZERO;
        let base = vec![200u8; (PIXELS * PIXELS * 4) as usize];
        let mut e = Explored::default();
        e.mark_around(center, center);
        let shown = reveal(&base, &e, center);
        let mid = (((PIXELS / 2) * PIXELS + PIXELS / 2) * 4) as usize;
        assert_eq!(shown[mid], 200, "where you've been shows");
        assert_eq!(&shown[0..4], &BLANK, "the far corner is blank");
    }

    #[test]
    fn the_island_fits_on_the_map() {
        assert!(SPAN / 2.0 > worldgen::MAIN_RADIUS * 1.14, "coast wobble included");
    }
}

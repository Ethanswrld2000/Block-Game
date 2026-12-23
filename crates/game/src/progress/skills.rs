//! The ancestral trees (`assets/data/skills.ron`) and their rules. Plain Rust:
//! a server can check the same rules later.
//!
//! Three ancestors each grow a tree of skills in tiers 1-5 out from the middle
//! of one map. Ancestral souls are spent to learn a skill (its tier in souls
//! unless the data says otherwise). A skill can be learned once any skill in
//! its `after` list is; each tree's first skill always can. Nothing closes a
//! route off.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

/// Distance from the middle of the map to tier 1, and between tiers, in map units.
pub const TIER_ONE: f32 = 150.0;
pub const TIER_GAP: f32 = 165.0;
/// Sideways distance of one lane, in map units.
pub const LANE: f32 = 95.0;
pub const TOP_TIER: u32 = 5;

#[derive(Deserialize, Serialize, Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Spell {
    Levitation,
    Light,
    Warmth,
}

impl Spell {

    pub fn title(self) -> &'static str {
        match self {
            Spell::Levitation => "Levitation",
            Spell::Light => "Light",
            Spell::Warmth => "Warmth",
        }
    }
}

#[derive(Deserialize, Debug, Clone, Copy, PartialEq)]
pub enum Gives {
    Carry(f32),
    Air(f32),
    Cold(f32),
    Speed(f32),
    Jump(f32),
    Mining(f32),
    Damage(f32),
    Protection(f32),
    Stamina(f32),
    Focus(f32),
    FocusRegen(f32),
    Spell(Spell),
    LevitateCost(f32),
}

impl Gives {
    pub fn describe(&self) -> String {
        match *self {
            Gives::Carry(kg) => format!("+{kg:.0} kg carried"),
            Gives::Air(a) => format!("+{:.0}% breath in thin air", a * 100.0),
            Gives::Cold(c) => format!("shrug off {} of cold", crate::settings::temp_diff(c, 0, false)),
            Gives::Speed(s) => format!("+{:.0}% speed", s * 100.0),
            Gives::Jump(j) => format!("+{:.0}% jump height", j * 100.0),
            Gives::Mining(m) => format!("+{:.0}% mining speed", m * 100.0),
            Gives::Damage(d) => format!("+{:.0}% damage", d * 100.0),
            Gives::Protection(p) => format!("{:.0}% less damage taken", p * 100.0),
            Gives::Stamina(s) => format!("cuts tire you {:.0}% less", s * 100.0),
            Gives::Focus(f) => format!("+{f:.0} focus"),
            Gives::FocusRegen(r) => format!("+{r:.1} focus per second"),
            Gives::Spell(s) => format!("spell: {}", s.title()),
            Gives::LevitateCost(c) => format!("levitating costs {:.0}% less", c * 100.0),
        }
    }
}

#[derive(Deserialize, Debug, Clone)]
struct SkillSpec {
    id: String,
    title: String,
    tier: u32,
    #[serde(default)]
    lane: f32,
    #[serde(default)]
    after: Vec<String>,
    gives: Vec<Gives>,
    #[serde(default)]
    cost: Option<u32>,
    #[serde(default)]
    key: bool,
}

#[derive(Deserialize, Debug, Clone)]
struct AncestorSpec {
    name: String,
    title: String,
    about: String,
    colour: (f32, f32, f32),
    angle: f32,
    skills: Vec<SkillSpec>,
}

#[derive(Deserialize, Debug, Clone)]
struct TreeSpec {
    ancestors: Vec<AncestorSpec>,
}

#[derive(Debug, Clone)]
pub struct Ancestor {
    /// For the lineage story, later.
    #[allow(dead_code)]
    pub name: String,
    pub title: String,
    pub about: String,
    pub colour: (f32, f32, f32),
    /// Degrees from up, clockwise: the way its tree grows.
    pub angle: f32,
}

#[derive(Debug, Clone)]
pub struct Skill {
    pub id: String,
    pub title: String,
    pub ancestor: usize,
    pub tier: u32,
    pub lane: f32,
    /// Skills (indices) that open this one; empty = a tree's first skill.
    pub after: Vec<usize>,
    pub gives: Vec<Gives>,
    pub cost: u32,
    /// Drawn as a big stone.
    pub key: bool,
}

/// A skill, by its place in `Tree::skills`.
pub type Node = usize;

#[derive(bevy::prelude::Resource, Debug, Clone)]
pub struct Tree {
    pub ancestors: Vec<Ancestor>,
    pub skills: Vec<Skill>,
}

impl Tree {
    pub fn from_ron(text: &str) -> Result<Self, String> {
        let spec: TreeSpec = ron::from_str(text).map_err(|e| format!("skills.ron: {e}"))?;
        let mut ancestors = Vec::new();
        let mut skills = Vec::new();
        for (a, anc) in spec.ancestors.iter().enumerate() {
            ancestors.push(Ancestor { name: anc.name.clone(), title: anc.title.clone(), about: anc.about.clone(), colour: anc.colour, angle: anc.angle });
            for s in &anc.skills {
                if !(1..=TOP_TIER).contains(&s.tier) {
                    return Err(format!("skills.ron: '{}' is tier {}, not 1-{TOP_TIER}", s.id, s.tier));
                }
                if skills.iter().any(|k: &Skill| k.id == s.id) {
                    return Err(format!("skills.ron: two skills called '{}'", s.id));
                }
                skills.push(Skill {
                    id: s.id.clone(),
                    title: s.title.clone(),
                    ancestor: a,
                    tier: s.tier,
                    lane: s.lane,
                    after: Vec::new(),
                    gives: s.gives.clone(),
                    cost: s.cost.unwrap_or(s.tier),
                    key: s.key,
                });
            }
        }
        let mut i = 0;
        for anc in &spec.ancestors {
            for s in &anc.skills {
                for name in &s.after {
                    let j = skills.iter().position(|k| &k.id == name).ok_or_else(|| format!("skills.ron: '{}' comes after '{name}', which isn't a skill", s.id))?;
                    skills[i].after.push(j);
                }
                i += 1;
            }
        }
        Ok(Self { ancestors, skills })
    }

    pub fn nodes(&self) -> impl Iterator<Item = Node> + '_ {
        0..self.skills.len()
    }

    pub fn find(&self, id: &str) -> Option<Node> {
        self.skills.iter().position(|s| s.id == id)
    }

    pub fn title(&self, n: Node) -> &str {
        &self.skills[n].title
    }

    pub fn gives(&self, n: Node) -> &[Gives] {
        &self.skills[n].gives
    }

    /// Unit vectors: out along an ancestor's tree, and sideways (map y is down).
    fn axes(&self, ancestor: usize) -> ((f32, f32), (f32, f32)) {
        let a = self.ancestors[ancestor].angle.to_radians();
        ((a.sin(), -a.cos()), (a.cos(), a.sin()))
    }

    /// Where a skill sits on the map.
    pub fn pos(&self, n: Node) -> (f32, f32) {
        let s = &self.skills[n];
        let (out, side) = self.axes(s.ancestor);
        let r = TIER_ONE + (s.tier - 1) as f32 * TIER_GAP;
        (out.0 * r + side.0 * s.lane * LANE, out.1 * r + side.1 * s.lane * LANE)
    }

    /// Where an ancestor's name goes: past the top tier.
    pub fn label_pos(&self, ancestor: usize) -> (f32, f32) {
        let (out, _) = self.axes(ancestor);
        let r = TIER_ONE + TOP_TIER as f32 * TIER_GAP;
        (out.0 * r, out.1 * r)
    }

    /// Souls a skill costs, if what has been learned opens it.
    pub fn cost(&self, taken: &BTreeSet<String>, n: Node) -> Option<u32> {
        let s = &self.skills[n];
        (s.after.is_empty() || s.after.iter().any(|&j| taken.contains(&self.skills[j].id))).then_some(s.cost)
    }

    /// Souls it takes to learn every skill of every tree.
    #[cfg(test)]
    pub fn total_cost(&self) -> u32 {
        self.skills.iter().map(|s| s.cost).sum()
    }
}

/// What a character has learned (by skill id) and the souls left to spend.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Learned {
    pub taken: BTreeSet<String>,
    #[serde(alias = "points")]
    pub souls: u32,
}

impl Learned {
    pub fn has(&self, tree: &Tree, n: Node) -> bool {
        self.taken.contains(&tree.skills[n].id)
    }

    /// Why a skill can't be learned now, or its cost.
    pub fn check(&self, tree: &Tree, n: Node) -> Result<u32, &'static str> {
        if self.has(tree, n) {
            return Err("already learned");
        }
        let cost = tree.cost(&self.taken, n).ok_or("learn a skill linked to it first")?;
        if cost > self.souls {
            return Err("not enough ancestral souls");
        }
        Ok(cost)
    }

    pub fn take(&mut self, tree: &Tree, n: Node) -> Result<(), &'static str> {
        let cost = self.check(tree, n)?;
        self.souls -= cost;
        self.taken.insert(tree.skills[n].id.clone());
        Ok(())
    }

    /// Forget skills the tree no longer has; returns how many went (the
    /// caller gives their souls back).
    pub fn drop_unknown(&mut self, tree: &Tree) -> usize {
        let before = self.taken.len();
        self.taken.retain(|id| tree.find(id).is_some());
        before - self.taken.len()
    }

    /// Souls spent on what is learned now.
    pub fn spent(&self, tree: &Tree) -> u32 {
        self.taken.iter().filter_map(|id| tree.find(id)).map(|n| tree.skills[n].cost).sum()
    }

    /// Skills learned in one ancestor's tree.
    pub fn in_tree(&self, tree: &Tree, ancestor: usize) -> usize {
        self.taken.iter().filter_map(|id| tree.find(id)).filter(|&n| tree.skills[n].ancestor == ancestor).count()
    }

    pub fn perks(&self, tree: &Tree) -> Perks {
        let mut p = Perks::default();
        for n in self.taken.iter().filter_map(|id| tree.find(id)) {
            for g in tree.gives(n) {
                p.add(g);
            }
        }
        p
    }
}

/// Everything the learned skills add up to.
#[derive(bevy::prelude::Resource, Debug, Clone, Default, PartialEq)]
pub struct Perks {
    pub carry: f32,
    pub air: f32,
    pub cold: f32,
    pub speed: f32,
    pub jump: f32,
    pub mining: f32,
    pub damage: f32,
    pub protection: f32,
    pub stamina: f32,
    pub focus: f32,
    pub focus_regen: f32,
    pub levitate_cost: f32,
    pub spells: BTreeSet<Spell>,
}

/// Most damage skills keep off, and most Fatigue they save per cut.
pub const MAX_PROTECTION: f32 = 0.6;
pub const MAX_STAMINA: f32 = 0.75;

impl Perks {
    fn add(&mut self, g: &Gives) {
        match *g {
            Gives::Carry(v) => self.carry += v,
            Gives::Air(v) => self.air += v,
            Gives::Cold(v) => self.cold += v,
            Gives::Speed(v) => self.speed += v,
            Gives::Jump(v) => self.jump += v,
            Gives::Mining(v) => self.mining += v,
            Gives::Damage(v) => self.damage += v,
            Gives::Protection(v) => self.protection += v,
            Gives::Stamina(v) => self.stamina += v,
            Gives::Focus(v) => self.focus += v,
            Gives::FocusRegen(v) => self.focus_regen += v,
            Gives::LevitateCost(v) => self.levitate_cost += v,
            Gives::Spell(s) => {
                self.spells.insert(s);
            }
        }
    }

    /// Thin air, made up for in part (water stays water).
    pub fn breathe(&self, air: f32) -> f32 {
        if air <= 0.0 { 0.0 } else { (air + (1.0 - air) * self.air.min(0.9)).min(1.0) }
    }

    /// Felt temperature with cold shrugged off (heat is untouched).
    pub fn feel(&self, feels: f32, comfortable: f32) -> f32 {
        if feels >= comfortable { feels } else { (feels + self.cold).min(comfortable) }
    }

    /// Carried weight as it feels with a bigger capacity.
    pub fn carried(&self, kg: f32, capacity: f32) -> f32 {
        kg * capacity / (capacity + self.carry)
    }

    /// Damage taken after skills.
    pub fn guarded(&self, amount: f32) -> f32 {
        amount * (1.0 - self.protection.clamp(0.0, MAX_PROTECTION))
    }

    /// Fatigue a cut costs after skills.
    pub fn tiring(&self, cost: f32) -> f32 {
        cost * (1.0 - self.stamina.clamp(0.0, MAX_STAMINA))
    }

    /// Multiplies jump speed so the jump is `1 + jump` times as high.
    pub fn jump_speed(&self) -> f32 {
        (1.0 + self.jump.max(0.0)).sqrt()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree() -> Tree {
        Tree::from_ron(include_str!("../../../../assets/data/skills.ron")).unwrap()
    }

    #[test]
    fn three_ancestors_five_tiers() {
        let t = tree();
        assert_eq!(t.ancestors.len(), 3);
        for a in 0..t.ancestors.len() {
            let tiers: BTreeSet<u32> = t.skills.iter().filter(|s| s.ancestor == a).map(|s| s.tier).collect();
            assert_eq!(tiers, (1..=TOP_TIER).collect());
            // Exactly one starting skill per tree.
            assert_eq!(t.skills.iter().filter(|s| s.ancestor == a && s.after.is_empty()).count(), 1);
        }
    }

    #[test]
    fn first_skill_then_links() {
        let t = tree();
        let spark = t.find("mg_spark").unwrap();
        let rising = t.find("mg_rising").unwrap();
        let mut l = Learned { souls: 1, ..default() };
        assert_eq!(l.check(&t, rising), Err("learn a skill linked to it first"));
        l.take(&t, spark).unwrap();
        assert_eq!(l.souls, 0);
        assert_eq!(l.check(&t, rising), Err("not enough ancestral souls"));
        l.souls = 1;
        l.take(&t, rising).unwrap();
        assert!(l.perks(&t).spells.contains(&Spell::Levitation));
        assert_eq!(l.in_tree(&t, 0), 2);
    }

    #[test]
    fn every_skill_can_be_learned_and_nothing_closes() {
        let t = tree();
        let mut l = Learned { souls: t.total_cost(), ..default() };
        loop {
            let before = l.taken.len();
            for n in t.nodes() {
                let _ = l.take(&t, n);
            }
            if l.taken.len() == before {
                break;
            }
        }
        assert_eq!(l.taken.len(), t.skills.len());
        assert_eq!(l.souls, 0);
        assert_eq!(l.spent(&t), t.total_cost());
        let p = l.perks(&t);
        assert!(p.levitate_cost <= 0.8 + 1e-4);
        assert!(p.guarded(10.0) >= 10.0 * (1.0 - MAX_PROTECTION) - 1e-4);
    }

    #[test]
    fn skills_do_not_overlap_on_the_map() {
        let t = tree();
        for a in t.nodes() {
            for b in t.nodes().filter(|&b| b > a) {
                let (pa, pb) = (t.pos(a), t.pos(b));
                let d = ((pa.0 - pb.0).powi(2) + (pa.1 - pb.1).powi(2)).sqrt();
                assert!(d > 50.0, "{} and {} are {d:.0} apart", t.skills[a].id, t.skills[b].id);
            }
        }
    }

    #[test]
    fn perks_add_up() {
        let t = tree();
        let mut l = Learned { souls: 5, ..default() };
        l.take(&t, t.find("rk_oath").unwrap()).unwrap();
        l.take(&t, t.find("rk_shoulders").unwrap()).unwrap();
        let p = l.perks(&t);
        assert_eq!(p.carry, 5.0);
        assert!((p.guarded(100.0) - 96.0).abs() < 1e-3);
        assert_eq!(p.feel(20.0, 8.0), 20.0);
        assert_eq!(p.breathe(0.0), 0.0);
        assert!((Perks { jump: 0.44, ..default() }.jump_speed() - 1.2).abs() < 1e-4);
    }

    #[test]
    fn unknown_skills_are_dropped() {
        let t = tree();
        let mut l = Learned { taken: ["mg_spark".to_string(), "gone".to_string()].into(), souls: 0 };
        assert_eq!(l.drop_unknown(&t), 1);
        assert_eq!(l.spent(&t), 1);
    }

    fn default<T: Default>() -> T {
        T::default()
    }
}

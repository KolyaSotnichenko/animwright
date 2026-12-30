//! Finds out how a creature is built: which joints are its legs, spine, tail or wings, and where its
//! front is. Works from the shape of the skeleton and the skin, because many models name their
//! joints `Bone.001` and so on. Names help when they say something.

use std::collections::{BTreeSet, HashMap};

use glam::{DMat3, DVec3};
use serde::{Deserialize, Serialize};

use crate::biped::read_name;
use crate::object::Drive;
use crate::rig::Character;
use crate::skeleton::Joints;
use crate::{Error, Result};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PartKind {
    /// Stands on the ground: a pose places the foot and the engine bends the joints.
    Leg,
    /// Bends as a whole from base to tip: a spine, neck, tail, jaw or the body of a snake.
    Chain,
    /// Like a chain, but the same numbers mean the mirrored turn on the other side: a wing, fin or arm.
    Wing,
    /// Objects only: a stiff part that slides, turns and grows about its pivot.
    #[default]
    Rigid,
    /// Objects only: links that travel along a line, such as the treads of a tank or a conveyor.
    Track,
}

/// A `[[part]]` of `character.toml`, for objects, and for creatures whose build the engine does not recognise.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Part {
    /// What clips call it. Mirrored parts end in `_l` and `_r`.
    pub name: String,
    #[serde(default)]
    pub kind: PartKind,
    /// The model's joints, from the base to the tip. In an object: the nodes that move together, or the
    /// links of a track in their order. `Link_*` means all that start so,
    /// and `Wheel#2` the second of several with one name. The node called `name` if left out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bones: Vec<String>,
    /// Leg only: whether the last bone is a foot that lies on the ground. Guessed from its height if left out.
    pub foot: Option<bool>,
    /// Leg only: a joint after the foot that stays on the ground when the heel lifts.
    pub toes: Option<String>,
    // Everything below is for objects.
    /// The part that carries this one. What the model says if left out.
    pub parent: Option<String>,
    /// `[left, forward, up]` in model units: what the part turns about. Its own origin if left out.
    pub pivot: Option<[f64; 3]>,
    /// Without `slide`, `turn`, `size` and `aim` the part moves freely.
    pub slide: Option<Drive>,
    pub turn: Option<Drive>,
    pub size: Option<Drive>,
    /// A part that this one keeps pointing at, as a piston rod does.
    pub aim: Option<String>,
    /// Parts that this one is allowed to pass through.
    pub through: Option<Vec<String>>,
    /// Track only: the points that the links travel through. The links' own places if left out.
    pub path: Option<Vec<[f64; 3]>>,
    /// Track only: whether the end leads back to the start. True without `path`.
    pub closed: Option<bool>,
    /// Not of the file: a node that only the motions of files move, which no pose can set.
    #[serde(skip)]
    pub still: bool,
}

/// A part in terms of the model's nodes.
#[derive(Debug, Clone)]
pub(crate) struct Limb {
    pub name: String,
    pub kind: PartKind,
    pub nodes: Vec<usize>,
    /// The node of the root or of an earlier part that carries it.
    pub parent: usize,
    pub foot: Option<bool>,
    pub toes: Option<usize>,
}

pub(crate) struct Anatomy {
    pub root: usize,
    /// Every part after the one that carries it.
    pub limbs: Vec<Limb>,
    /// Joints that hang from nothing, with the bone that they move along with.
    pub follows: HashMap<usize, usize>,
    /// Joints that the root itself hangs from in the model.
    pub above_root: Vec<usize>,
    /// Turns the model so that it faces glTF's +Z.
    pub facing: DMat3,
}

/// Everything known about the model before its parts are.
struct Body<'a> {
    joints: &'a Joints<'a>,
    /// Joints that move some of the skin, directly or through others.
    alive: BTreeSet<usize>,
    /// Facing +Z, with the middle of the body at x = 0 and the lowest point at y = 0.
    at: HashMap<usize, DVec3>,
    skin: HashMap<usize, Vec<DVec3>>,
    /// Joints in the middle of the body, without those that only lead to a limb.
    central: BTreeSet<usize>,
    /// The longest side of the body.
    size: f64,
    height: f64,
}

const HEAD_WORDS: [&str; 10] = ["head", "neck", "face", "nose", "jaw", "mouth", "skull", "snout", "beak", "antenna"];
const JAW_WORDS: [&str; 3] = ["jaw", "mouth", "beak"];
const TAIL_WORDS: [&str; 3] = ["tail", "abdomen", "stinger"];
/// Small parts that are posed as details of a face or a hand, not as limbs.
const DETAIL_WORDS: [&str; 10] = ["eye", "brow", "lid", "lip", "cheek", "finger", "thumb", "index", "pinky", "tongue"];

fn says(name: &str, words: &[&str]) -> bool {
    let name = name.to_lowercase();
    words.iter().any(|w| name.contains(w))
}

/// `at` and `skin` are in glTF's space with the model upright. `skin` lists the points that each joint moves most.
pub(crate) fn find(
    joints: &Joints,
    at: &HashMap<usize, DVec3>,
    skin: &HashMap<usize, Vec<DVec3>>,
    character: &Character,
) -> Result<Anatomy> {
    let alive: BTreeSet<usize> = skin.keys().flat_map(|j| joints.line(*j)).filter(|j| joints.all.contains(j)).collect();
    if alive.is_empty() {
        return Err(Error::Invalid("no joint of the model moves its skin".into()));
    }
    let (facing, middle) = facing(joints, &alive, at, skin, character.forward)?;
    let turned = |p: &DVec3| facing * *p - DVec3::X * middle;
    let points: Vec<DVec3> = skin.values().flatten().map(turned).collect();
    let low = points.iter().copied().reduce(DVec3::min).unwrap_or_default();
    let high = points.iter().copied().reduce(DVec3::max).unwrap_or_default();
    let place = |p: &DVec3| turned(p) - DVec3::Y * low.y;
    let mut body = Body {
        central: BTreeSet::new(),
        joints,
        alive,
        at: at.iter().map(|(j, p)| (*j, place(p))).collect(),
        skin: skin.iter().map(|(j, all)| (*j, all.iter().map(place).collect())).collect(),
        size: (high - low).max_element(),
        height: high.y - low.y,
    };
    body.complete_pairs();
    let near = |j: &usize| body.at[j].x.abs() < body.size * 0.015;
    // A joint in the middle whose offspring is all on one side is the start of a limb.
    let one_sided = |j: &usize| {
        let below: Vec<f64> =
            body.alive.iter().filter(|c| joints.line(**c).skip(1).any(|p| p == *j)).map(|c| body.at[c].x).collect();
        let off = || below.iter().filter(|x| x.abs() >= body.size * 0.015);
        off().count() > 0
            && (off().all(|x| *x > 0.0) || off().all(|x| *x < 0.0))
            && !body.alive.iter().any(|c| {
                c != j && near(c) && joints.line(*c).skip(1).any(|p| p == *j) && below.len() > off().count() * 2
            })
    };
    // A neck or a tail may curve to the side at rest. It has no equal on the other side, unlike a limb.
    let mut order: Vec<usize> = body.alive.iter().copied().collect();
    order.sort_by_key(|j| joints.line(*j).count());
    let mut central = BTreeSet::new();
    for joint in order {
        let parent = body.parent(joint);
        let goes_on = parent.is_none_or(|p| central.contains(&p));
        let bends = body.children(joint).count() > 0 || parent.is_some_and(|p| !near(&p));
        if near(&joint) && !one_sided(&joint) || goes_on && bends && !body.has_equal(joint) {
            central.insert(joint);
        }
    }
    body.central = central;
    let (root, limbs) = if character.part.is_empty() { body.guess(character)? } else { body.given(character)? };
    let follows = body.orphans(root, &limbs);
    let above_root = joints.line(root).skip(1).collect();
    Ok(Anatomy { root, limbs, follows, above_root, facing })
}

/// Finds the front, and where the middle of the body then is on the left-right axis.
fn facing(
    joints: &Joints,
    alive: &BTreeSet<usize>,
    at: &HashMap<usize, DVec3>,
    skin: &HashMap<usize, Vec<DVec3>>,
    given: Option<Forward>,
) -> Result<(DMat3, f64)> {
    let points: Vec<DVec3> = skin.values().flatten().copied().collect();
    let some = |count: usize| points.iter().copied().step_by(points.len().div_ceil(count)).collect::<Vec<_>>();
    // A coarse model matches its reflection only if every point may be the match.
    let (sample, others) = (some(400), some(20_000));
    // How badly the body matches its own reflection, for the best place of the mirror.
    let mirror = |axis: DVec3| {
        let along = |p: &DVec3| p.dot(axis);
        let mean = points.iter().map(along).sum::<f64>() / points.len() as f64;
        let low = points.iter().map(along).fold(f64::INFINITY, f64::min);
        let high = points.iter().map(along).fold(f64::NEG_INFINITY, f64::max);
        [mean, (low + high) / 2.0, 0.0]
            .into_iter()
            .map(|middle| {
                let off = |p: &DVec3| {
                    let reflected = *p + axis * 2.0 * (middle - along(p));
                    others.iter().map(|q| q.distance_squared(reflected)).fold(f64::INFINITY, f64::min).sqrt()
                };
                (sample.iter().map(off).sum::<f64>(), middle)
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .unwrap_or_default()
    };
    let forward = match given {
        Some(forward) => forward.axis(),
        None => {
            let axis = if mirror(DVec3::X).0 <= mirror(DVec3::Z).0 { DVec3::Z } else { DVec3::X };
            axis * front(joints, alive, at, skin, axis, mirror(DVec3::Y.cross(axis)).1)
        }
    };
    let left = DVec3::Y.cross(forward);
    let turn = DMat3::from_cols(left, DVec3::Y, forward).transpose();
    Ok((turn, mirror(left).1))
}

/// +1 when the head is at the positive end of the axis, otherwise -1.
fn front(
    joints: &Joints,
    alive: &BTreeSet<usize>,
    at: &HashMap<usize, DVec3>,
    skin: &HashMap<usize, Vec<DVec3>>,
    axis: DVec3,
    middle: f64,
) -> f64 {
    // Names that tell left from right are the surest sign.
    let left = DVec3::Y.cross(axis);
    let sides: f64 =
        alive.iter().filter_map(|j| read_name(joints.names[*j]).1.map(|side| at[j].dot(left) * side.sign())).sum();
    if sides != 0.0 {
        return sides.signum();
    }
    let mean = |words: &[&str]| {
        let named = alive.iter().filter(|j| says(joints.names[**j], words));
        let all: Vec<f64> = named.flat_map(|j| skin.get(j).into_iter().flatten()).map(|p| p.dot(axis)).collect();
        (!all.is_empty()).then(|| all.iter().sum::<f64>() / all.len() as f64)
    };
    let points: Vec<DVec3> = skin.values().flatten().copied().collect();
    let low = points.iter().map(|p| p.dot(axis)).fold(f64::INFINITY, f64::min);
    let high = points.iter().map(|p| p.dot(axis)).fold(f64::NEG_INFINITY, f64::max);
    let halfway = (low + high) / 2.0;
    let named = match (mean(&HEAD_WORDS), mean(&TAIL_WORDS)) {
        (Some(head), Some(tail)) => head - tail,
        (Some(head), None) => head - halfway,
        (None, Some(tail)) => halfway - tail,
        (None, None) => 0.0,
    };
    if named != 0.0 {
        return named.signum();
    }
    // Insects have feelers and jaws in front, so more joints than behind.
    let floor = points.iter().map(|p| p.y).fold(f64::INFINITY, f64::min);
    let top = points.iter().map(|p| p.y).fold(f64::NEG_INFINITY, f64::max);
    let is_tip = |j: &usize| !alive.iter().any(|c| joints.parents[*c] == Some(*j));
    let tips: Vec<usize> = alive.iter().copied().filter(is_tip).collect();
    let feet: Vec<f64> =
        tips.iter().filter(|j| at[j].y < floor + (top - floor) * 0.15).map(|j| at[j].dot(axis)).collect();
    if feet.len() >= 6 {
        let center = feet.iter().sum::<f64>() / feet.len() as f64;
        let ahead: f64 = tips.iter().map(|j| (at[j].dot(axis) - center).signum()).sum();
        if ahead != 0.0 {
            return ahead.signum();
        }
    }
    // A head is thick in every direction. Tails are thin, and tail fins and feathers are flat.
    let width = points.iter().map(|p| p.dot(left)).fold(f64::NEG_INFINITY, f64::max) - middle;
    let mut ends: Vec<(f64, f64)> = tips
        .iter()
        .filter(|j| (at[j].dot(left) - middle).abs() < width.max(top - floor) * 0.05)
        .filter_map(|j| {
            let own = skin.get(j).filter(|s| s.len() > 2)?;
            let place = own.iter().map(|p| p.dot(axis)).sum::<f64>() / own.len() as f64;
            let size = own.iter().copied().reduce(DVec3::max)? - own.iter().copied().reduce(DVec3::min)?;
            Some((place, size.min_element()))
        })
        .collect();
    ends.sort_by(|a, b| a.0.total_cmp(&b.0));
    match (ends.first(), ends.last()) {
        (Some(back), Some(front)) if back.1 > front.1 => -1.0,
        _ => 1.0,
    }
}

/// Where the model's own file has its front.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Forward {
    #[serde(rename = "+x")]
    PlusX,
    #[serde(rename = "-x")]
    MinusX,
    #[serde(rename = "+z")]
    PlusZ,
    #[serde(rename = "-z")]
    MinusZ,
}

impl Forward {
    /// The one of the four that is closest to a direction.
    pub(crate) fn nearest(way: DVec3) -> Self {
        let all = [Forward::PlusZ, Forward::PlusX, Forward::MinusZ, Forward::MinusX];
        all.into_iter().max_by(|a, b| a.axis().dot(way).total_cmp(&b.axis().dot(way))).unwrap_or(Forward::PlusZ)
    }

    pub(crate) fn axis(self) -> DVec3 {
        match self {
            Forward::PlusX => DVec3::X,
            Forward::MinusX => DVec3::NEG_X,
            Forward::PlusZ => DVec3::Z,
            Forward::MinusZ => DVec3::NEG_Z,
        }
    }
}

/// A line of joints beside the middle of the body.
struct Branch {
    nodes: Vec<usize>,
    /// The joint in the middle of the body that it hangs from.
    from: Option<usize>,
    side: f64,
    /// Number of the branch on the other side.
    twin: Option<usize>,
}

impl Body<'_> {
    /// Whether this joint, or what hangs from it, has a counterpart on the other side of the body.
    fn has_equal(&self, joint: usize) -> bool {
        let below = |j: usize| self.alive.iter().filter(move |c| self.joints.line(**c).any(|p| p == j));
        let aside = |j: &usize| self.at[j].x.abs() >= self.size * 0.015;
        let equal = |j: usize| {
            let image = self.at[&j] * DVec3::new(-1.0, 1.0, 1.0);
            let depth = self.joints.line(j).count();
            self.alive.iter().any(|other| {
                self.at[other].x * self.at[&j].x < 0.0
                    && aside(other)
                    && self.joints.line(*other).count() == depth
                    && below(*other).count().abs_diff(below(j).count()) <= 1
                    && self.at[other].distance(image) < self.size * 0.25
            })
        };
        below(joint).any(|j| read_name(self.name(*j)).1.is_some() || (aside(j) && equal(*j)))
    }

    /// Adds joints that move no skin when their mirror image on the other side does, so that both
    /// limbs of a pair have the same joints.
    fn complete_pairs(&mut self) {
        let mut idle: Vec<usize> = self.joints.all.iter().copied().filter(|j| !self.alive.contains(j)).collect();
        idle.sort_by_key(|j| self.joints.line(*j).count());
        for joint in idle {
            let Some(place) = self.at.get(&joint).copied() else { continue };
            let image = place * DVec3::new(-1.0, 1.0, 1.0);
            let aside = place.x.abs() > self.size * 0.015;
            let hangs = self.joints.line(joint).nth(1).is_some_and(|p| self.alive.contains(&p));
            if aside && hangs && self.alive.iter().any(|j| self.at[j].distance(image) < self.size * 0.01) {
                self.alive.insert(joint);
            }
        }
    }

    fn name(&self, joint: usize) -> &str {
        self.joints.names[joint]
    }

    fn parent(&self, joint: usize) -> Option<usize> {
        self.joints.line(joint).skip(1).find(|p| self.alive.contains(p))
    }

    fn children(&self, joint: usize) -> impl Iterator<Item = usize> {
        self.alive.iter().copied().filter(move |c| self.parent(*c) == Some(joint))
    }

    fn central(&self, joint: usize) -> bool {
        self.central.contains(&joint)
    }

    fn has_skin(&self, joint: usize) -> bool {
        self.skin.get(&joint).is_some_and(|s| !s.is_empty())
    }

    fn lowest(&self, joint: usize) -> f64 {
        self.skin.get(&joint).into_iter().flatten().map(|p| p.y).fold(self.at[&joint].y, f64::min)
    }

    /// The way down from a joint to the tip that is furthest along the bones. `from` comes first.
    fn longest(&self, from: usize, allowed: &dyn Fn(usize) -> bool) -> Vec<usize> {
        let length = |path: &[usize]| path.windows(2).map(|w| self.at[&w[0]].distance(self.at[&w[1]])).sum::<f64>();
        let mut best = vec![from];
        for child in self.children(from).filter(|c| allowed(*c)) {
            let mut path = vec![from];
            path.extend(self.longest(child, allowed));
            if length(&path) > length(&best) || best.len() == 1 {
                best = path;
            }
        }
        best
    }

    fn given(&self, character: &Character) -> Result<(usize, Vec<Limb>)> {
        let node = |name: &str| {
            let found = self.joints.all.iter().copied().find(|j| self.name(*j) == name);
            found.ok_or_else(|| Error::Invalid(format!("[[part]]: the model has no bone \"{name}\"")))
        };
        let root = match &character.root {
            Some(name) => node(name)?,
            None => return Err(Error::Invalid("[[part]] needs root = \"...\", the bone that carries the body".into())),
        };
        let mut waiting = Vec::new();
        let mut taken = vec![root];
        for part in &character.part {
            if matches!(part.kind, PartKind::Rigid | PartKind::Track) || part.bones.is_empty() {
                return Err(Error::Invalid(format!(
                    "part \"{}\": a part of a creature needs bones, and kind = \"leg\", \"chain\" or \"wing\"",
                    part.name
                )));
            }
            let nodes = part.bones.iter().map(|b| node(b)).collect::<Result<Vec<_>>>()?;
            let toes = part.toes.as_deref().map(node).transpose()?;
            let place = format!("[[part]] {}", part.name);
            if nodes.len() < if part.kind == PartKind::Leg { 2 } else { 1 } {
                return Err(Error::Invalid(format!("{place}: needs more bones")));
            }
            if part.name.is_empty()
                || part.name == "body"
                || character.part.iter().filter(|p| p.name == part.name).count() > 1
            {
                return Err(Error::Invalid(format!(
                    "{place}: every part needs a name of its own, and \"body\" is taken"
                )));
            }
            for joint in nodes.iter().chain(&toes) {
                if taken.contains(joint) {
                    return Err(Error::Invalid(format!("{place}: \"{}\" is used twice", self.name(*joint))));
                }
                taken.push(*joint);
            }
            let limb = Limb { name: part.name.clone(), kind: part.kind, nodes, parent: root, foot: part.foot, toes };
            waiting.push(limb);
        }
        // Each part hangs from the closest part above it in the skeleton.
        let owner: HashMap<usize, usize> =
            waiting.iter().enumerate().flat_map(|(i, l)| l.nodes.iter().map(move |n| (*n, i))).collect();
        for limb in &mut waiting {
            limb.parent = self
                .joints
                .line(limb.nodes[0])
                .skip(1)
                .find(|j| *j == root || (owner.contains_key(j) && !limb.nodes.contains(j)))
                .unwrap_or(root);
        }
        let mut limbs: Vec<Limb> = Vec::new();
        while !waiting.is_empty() {
            let ready = |l: &Limb| l.parent == root || limbs.iter().any(|d| d.nodes.contains(&l.parent));
            let next = waiting.iter().position(ready).unwrap_or(0);
            limbs.push(waiting.remove(next));
        }
        Ok((root, limbs))
    }

    fn guess(&self, character: &Character) -> Result<(usize, Vec<Limb>)> {
        let branches = self.branches();
        let is_leg: Vec<bool> = branches.iter().map(|b| self.stands(b)).collect();
        let legs = || branches.iter().zip(&is_leg).filter(|(_, l)| **l).map(|(b, _)| b);
        let root = match &character.root {
            Some(name) => self
                .alive
                .iter()
                .copied()
                .find(|j| self.name(*j) == name)
                .ok_or_else(|| Error::Invalid(format!("root: the model has no bone \"{name}\"")))?,
            None => self.root(&legs().collect::<Vec<_>>())?,
        };
        let upright = legs().count() <= 2 && self.stands_tall();

        let mut limbs = self.trunk(root, &branches, &is_leg, upright);
        let trunk: Vec<usize> = std::iter::once(root).chain(limbs.iter().flat_map(|l| l.nodes.clone())).collect();
        let spine: Vec<usize> = limbs.iter().find(|l| l.name == "spine").map(|l| l.nodes.clone()).unwrap_or_default();

        let head: Vec<usize> = limbs.iter().find(|l| l.name == "head").map(|l| l.nodes.clone()).unwrap_or_default();
        let leads_to = |b: &Branch, nodes: &[usize]| self.joints.line(b.nodes[0]).skip(1).any(|j| nodes.contains(&j));

        let mut pairs: Vec<(usize, Option<usize>)> = Vec::new();
        for (i, branch) in branches.iter().enumerate() {
            match branch.twin {
                Some(twin) if twin < i => {}
                twin => pairs.push((i, twin)),
            }
        }
        // From front to back.
        let base = |i: usize| self.at[&branches[i].nodes[0]];
        pairs.sort_by(|a, b| base(b.0).z.total_cmp(&base(a.0).z));
        let mut names = Names::default();
        limbs.iter().for_each(|l| names.taken.push(l.name.clone()));
        let leg_pairs = pairs.iter().filter(|p| is_leg[p.0]).count();
        let groups: Vec<(String, (usize, Option<usize>))> = {
            let mut leg = 0;
            pairs
                .into_iter()
                .map(|pair| {
                    let base = if is_leg[pair.0] {
                        leg += 1;
                        match (leg_pairs, leg) {
                            (1, _) => "leg".to_owned(),
                            (2, 1) => "leg_front".to_owned(),
                            (2, _) => "leg_back".to_owned(),
                            _ => format!("leg_{leg}"),
                        }
                    } else {
                        self.wing_name(&branches[pair.0], leg_pairs > 0, leads_to(&branches[pair.0], &head))
                    };
                    (base, pair)
                })
                .collect()
        };
        for (base, (one, other)) in groups {
            let base = names.free(&base);
            for i in std::iter::once(one).chain(other) {
                let branch = &branches[i];
                let suffix = if branch.side > 0.0 { "l" } else { "r" };
                let kind = if is_leg[i] { PartKind::Leg } else { PartKind::Wing };
                let nodes = if is_leg[i] { self.without_stub(&branch.nodes) } else { branch.nodes.clone() };
                let (nodes, toes) = if is_leg[i] { self.split_toes(nodes) } else { (nodes, None) };
                let start = self.at[&nodes[0]];
                let source = branch.from.filter(|f| trunk.contains(f));
                let source = source.or_else(|| self.joints.line(nodes[0]).skip(1).find(|j| trunk.contains(j)));
                let near = |all: &[usize]| {
                    let away = |j: &usize| self.at[j].distance(start);
                    all.iter().copied().min_by(|a, b| away(a).total_cmp(&away(b)))
                };
                // Some models hang the front legs from the root although the chest carries them.
                let along = |p: DVec3| if upright { p.y } else { p.z };
                let carried = spine.iter().copied().rfind(|j| along(self.at[j]) <= along(start) + self.size * 0.03);
                let parent = match source {
                    Some(s) if s != root => s,
                    Some(_) => carried.unwrap_or(root),
                    None => carried.or_else(|| near(&trunk)).unwrap_or(root),
                };
                limbs.push(Limb { name: format!("{base}_{suffix}"), kind, nodes, parent, foot: None, toes });
            }
        }
        Ok((root, limbs))
    }

    /// Lines of joints that leave the middle of the body, with their mirror twins.
    fn branches(&self) -> Vec<Branch> {
        let starts = self.alive.iter().copied().filter(|j| {
            !self.central(*j)
                && !says(self.name(*j), &DETAIL_WORDS)
                && self.joints.line(*j).skip(1).filter(|p| self.alive.contains(p)).all(|p| self.central(p))
        });
        let mut out: Vec<Branch> = starts
            .map(|start| Branch {
                nodes: self.longest(start, &|j| !says(self.name(j), &DETAIL_WORDS)),
                from: self.parent(start),
                side: self.longest(start, &|_| true).iter().map(|j| self.at[j].x).sum::<f64>().signum(),
                twin: None,
            })
            .collect();
        // Some models keep the feet apart from the legs, at the root. A foot belongs under its leg.
        let is_foot = |b: &Branch| b.nodes.len() == 1 && self.at[&b.nodes[0]].y < self.height * 0.12;
        let (feet, mut limbs): (Vec<Branch>, Vec<Branch>) = out.drain(..).partition(is_foot);
        for foot in feet {
            let place = self.at[&foot.nodes[0]];
            let end = |b: &Branch| self.at[&b.nodes[b.nodes.len() - 1]];
            let away = |b: &Branch| end(b).distance(place);
            let leg = limbs
                .iter_mut()
                .filter(|b| b.side == foot.side && b.nodes.len() > 1 && end(b).y > place.y)
                .min_by(|a, b| away(a).total_cmp(&away(b)));
            match leg {
                Some(leg) if away(leg) < self.height * 0.6 => leg.nodes.extend(foot.nodes),
                _ => limbs.push(foot),
            }
        }
        for i in 0..limbs.len() {
            if limbs[i].twin.is_some() {
                continue;
            }
            let mirrored = self.at[&limbs[i].nodes[0]] * DVec3::new(-1.0, 1.0, 1.0);
            let away = |b: &Branch| self.at[&b.nodes[0]].distance(mirrored);
            let twin = (0..limbs.len())
                .filter(|j| limbs[*j].side != limbs[i].side && limbs[*j].twin.is_none())
                .filter(|j| away(&limbs[*j]) < self.size * 0.08)
                .min_by(|a, b| away(&limbs[*a]).total_cmp(&away(&limbs[*b])));
            if let Some(j) = twin {
                limbs[i].twin = Some(j);
                limbs[j].twin = Some(i);
            }
        }
        // What only one hand holds is not a part of the arm.
        for i in 0..limbs.len() {
            let Some(twin) = limbs[i].twin.filter(|t| limbs[*t].nodes.len() < limbs[i].nodes.len()) else { continue };
            let count = limbs[twin].nodes.len();
            let image = |j: usize| self.at[&j] * DVec3::new(-1.0, 1.0, 1.0);
            let same = |k: usize| self.at[&limbs[twin].nodes[k]].distance(image(limbs[i].nodes[k])) < self.size * 0.08;
            if (0..count).all(same) {
                limbs[i].nodes.truncate(count);
            }
        }
        // A single joint beside the middle is an ornament, unless the body stands on it.
        let keep: Vec<bool> = limbs.iter().map(|b| b.twin.is_some() || self.stands(b)).collect();
        let place: Vec<usize> = keep.iter().scan(0, |n, k| Some(std::mem::replace(n, *n + usize::from(*k)))).collect();
        let mut out: Vec<Branch> = limbs.into_iter().zip(&keep).filter(|(_, k)| **k).map(|(b, _)| b).collect();
        out.iter_mut().for_each(|b| b.twin = b.twin.map(|t| place[t]));
        out
    }

    /// Whether the branch reaches the ground and has joints to bend.
    fn stands(&self, branch: &Branch) -> bool {
        let low = branch.nodes.iter().map(|j| self.lowest(*j)).fold(f64::INFINITY, f64::min);
        let last = self.lowest(branch.nodes[branch.nodes.len() - 1]);
        let base = self.at[&branch.nodes[0]].y;
        branch.nodes.len() > 1
            && low < self.height * 0.08
            && last < low + self.height * 0.05
            && base > self.height * 0.1
    }

    /// Takes the toes off a leg whose foot lies on the ground behind them.
    fn split_toes(&self, mut nodes: Vec<usize>) -> (Vec<usize>, Option<usize>) {
        let &[_, _, .., foot, toes] = &nodes[..] else { return (nodes, None) };
        let name = self.name(toes).to_lowercase();
        let named = name.contains("toe") || name.contains("ball");
        let flat = self.lowest(foot) < self.lowest(toes) + self.height * 0.03;
        let ahead = self.at[&toes].z > self.at[&foot].z;
        if ahead && (flat || named) && self.at[&foot].y < self.at[&nodes[0]].y * 0.4 {
            nodes.pop();
            return (nodes, Some(toes));
        }
        (nodes, None)
    }

    /// Leaves out a short bone that only leads sideways from the middle of the body to the leg.
    fn without_stub(&self, nodes: &[usize]) -> Vec<usize> {
        if nodes.len() < 3 {
            return nodes.to_vec();
        }
        let step = |i: usize| self.at[&nodes[i + 1]] - self.at[&nodes[i]];
        let total: f64 = (0..nodes.len() - 1).map(|i| step(i).length()).sum();
        let first = step(0);
        let sideways = first.x.abs() > first.length() * 0.8 && first.angle_between(step(1)) > 0.7;
        if sideways && first.length() < total * 0.3 { nodes[1..].to_vec() } else { nodes.to_vec() }
    }

    /// Whether the middle of the body goes up rather than forward.
    fn stands_tall(&self) -> bool {
        let spread = |of: &dyn Fn(DVec3) -> f64| {
            let all = || self.central.iter().filter(|j| self.has_skin(**j)).map(|j| of(self.at[j]));
            all().fold(f64::NEG_INFINITY, f64::max) - all().fold(f64::INFINITY, f64::min)
        };
        spread(&|p| p.y) > spread(&|p| p.z) * 0.8
    }

    fn root(&self, legs: &[&Branch]) -> Result<usize> {
        let central: Vec<usize> = self.alive.iter().copied().filter(|j| self.central(*j)).collect();
        if !legs.is_empty() {
            // The deepest joint in the middle of the body that carries all the legs.
            let carries = |j: usize| legs.iter().all(|b| self.joints.line(b.nodes[0]).any(|p| p == j));
            let deep = |j: &usize| self.joints.line(*j).count();
            if let Some(joint) = central.iter().copied().filter(|j| carries(*j)).max_by_key(deep) {
                return Ok(joint);
            }
            let middle = legs.iter().map(|b| self.at[&b.nodes[0]]).sum::<DVec3>() / legs.len() as f64
                * DVec3::new(0.0, 1.0, 1.0);
            let away = |j: &usize| self.at[j].distance(middle);
            // Of those about as close, the one that moves the most is the body.
            let closest = central.iter().map(away).fold(f64::INFINITY, f64::min) + self.size * 0.1;
            let near = central
                .iter()
                .copied()
                .filter(|j| away(j) <= closest)
                .max_by_key(|j| self.skin.get(j).map_or(0, Vec::len));
            return near.ok_or_else(|| Error::Invalid(NO_MIDDLE.into()));
        }
        // Without legs the front third leads and the rest of the body follows it.
        let own: Vec<usize> = central.iter().copied().filter(|j| self.has_skin(*j)).collect();
        if self.stands_tall() {
            let low = own.into_iter().min_by_key(|j| self.joints.line(*j).count());
            return low.ok_or_else(|| Error::Invalid(NO_MIDDLE.into()));
        }
        let z = |j: &usize| self.at[j].z;
        let low = own.iter().map(z).fold(f64::INFINITY, f64::min);
        let high = own.iter().map(z).fold(f64::NEG_INFINITY, f64::max);
        let wanted = high - (high - low) * 0.3;
        let away = |j: &usize| (z(j) - wanted).abs();
        own.into_iter().min_by(|a, b| away(a).total_cmp(&away(b))).ok_or_else(|| Error::Invalid(NO_MIDDLE.into()))
    }

    /// Splits what runs along the middle of the body into a spine, neck, head, tail and the rest.
    fn trunk(&self, root: usize, branches: &[Branch], is_leg: &[bool], upright: bool) -> Vec<Limb> {
        let taken: BTreeSet<usize> = branches.iter().flat_map(|b| b.nodes.iter().copied()).collect();
        let allowed = |j: usize| self.central(j) && !taken.contains(&j) && !says(self.name(j), &DETAIL_WORDS);
        let mut paths: Vec<(usize, Vec<usize>)> = Vec::new();
        let mut queue: Vec<usize> = vec![root];
        let mut used: BTreeSet<usize> = BTreeSet::from([root]);
        // Models that hang everything from the tip of the tail or from the head are walked backwards from the root.
        let mut above: Vec<usize> =
            self.joints.line(root).skip(1).filter(|j| self.has_skin(*j) && allowed(*j)).collect();
        if !above.is_empty() {
            let top = self.joints.line(root).filter(|j| allowed(*j)).last().unwrap_or(root);
            // From the top the body may go on downwards, away from the root.
            let on = |j: usize| allowed(j) && j != root && !above.contains(&j);
            let further = self.longest(top, &on);
            above.extend(&further[1..]);
            used.extend(&above);
            queue.extend(&above);
            paths.push((root, above));
        }
        // Joints that hang from nothing start lines of their own.
        let tops: Vec<usize> = self
            .alive
            .iter()
            .copied()
            .filter(|j| allowed(*j) && self.parent(*j).is_none() && !self.joints.line(root).any(|p| p == *j))
            .collect();
        for top in tops {
            let path = self.longest(top, &allowed);
            if path.len() > 1 || self.sticks_out(top) {
                used.extend(&path);
                queue.extend(&path);
                paths.push((root, path));
            }
        }
        while let Some(from) = queue.pop() {
            for child in self.children(from).collect::<Vec<_>>() {
                if used.contains(&child) || !allowed(child) {
                    continue;
                }
                let path = self.longest(child, &allowed);
                used.extend(&path);
                queue.extend(&path);
                paths.push((from, path));
            }
        }

        let z = |j: &usize| self.at[j].z;
        let along = |p: DVec3| if upright { p.y } else { p.z };
        let named = |path: &[usize], words: &[&str]| path.iter().any(|j| says(self.name(*j), words));
        let from_root = |i: &usize| paths[*i].0 == root;
        let all: Vec<usize> = (0..paths.len()).filter(from_root).collect();
        let front = |i: &usize| paths[*i].1.iter().map(|j| along(self.at[j])).fold(f64::NEG_INFINITY, f64::max);
        let head = all.iter().copied().find(|i| named(&paths[*i].1, &["head", "skull"])).or_else(|| {
            all.iter()
                .copied()
                .filter(|i| front(i) > along(self.at[&root]) && !named(&paths[*i].1, &TAIL_WORDS))
                .max_by(|a, b| front(a).total_cmp(&front(b)))
        });
        let back = |i: &usize| paths[*i].1.iter().map(z).fold(f64::INFINITY, f64::min);
        let tail =
            all.iter().copied().filter(|i| Some(*i) != head).find(|i| named(&paths[*i].1, &["tail"])).or_else(|| {
                all.iter()
                    .copied()
                    .filter(|i| Some(*i) != head && back(i) < z(&root) - self.size * 0.03)
                    .min_by(|a, b| back(a).total_cmp(&back(b)))
            });

        let mut limbs: Vec<Limb> = Vec::new();
        let mut names = Names::default();
        let mut add = |name: &str, nodes: &[usize], parent: usize| {
            if nodes.is_empty() {
                return parent;
            }
            limbs.push(Limb {
                name: names.free(name),
                kind: PartKind::Chain,
                nodes: nodes.to_vec(),
                parent,
                foot: None,
                toes: None,
            });
            nodes[nodes.len() - 1]
        };
        // Order matters: a part must come after the one that carries it.
        let order =
            head.into_iter().chain(tail).chain((0..paths.len()).filter(|i| Some(*i) != head && Some(*i) != tail));
        for i in order {
            let (from, path) = &paths[i];
            if Some(i) == head {
                let bases = branches
                    .iter()
                    .filter(|b| b.nodes.len() > 1 || is_leg.iter().all(|l| !l))
                    .map(|b| (b.from, along(self.at[&b.nodes[0]])));
                let last_limb = bases.clone().map(|b| b.1).fold(f64::NEG_INFINITY, f64::max);
                let carried = |j: &usize| bases.clone().any(|(from, _)| from == Some(*j));
                let last = path.iter().rposition(|j| says(self.name(*j), &["head", "skull"])).unwrap_or(path.len() - 1);
                let trunk = path[..last]
                    .iter()
                    .rposition(carried)
                    .or_else(|| path[..last].iter().rposition(|j| along(self.at[j]) <= last_limb + self.size * 0.03))
                    .map_or(0, |i| i + 1);
                let parent = add("spine", &path[..trunk], *from);
                let parent = add("neck", &path[trunk..last], parent);
                let parent = add("head", &path[last..=last], parent);
                // The line may go on through the mouth.
                let is_jaw = |j: &usize| says(self.name(*j), &JAW_WORDS) && self.has_skin(*j);
                if let Some(start) = path[last + 1..].iter().position(is_jaw) {
                    add("jaw", &path[last + 1 + start..], parent);
                }
                continue;
            }
            if Some(i) == tail {
                // The rump before the tail is not part of it, if the names tell them apart.
                let is_tail = |j: &usize| says(self.name(*j), &["tail"]);
                let start = path.iter().position(is_tail).filter(|s| path[*s..].iter().all(is_tail)).unwrap_or(0);
                let path = self.beyond_root(root, &path[start..]);
                add(&self.chain_name(&path, "tail"), &path, *from);
                continue;
            }
            let path = self.beyond_root(root, path);
            let low = head.is_some_and(|h| paths[h].1.contains(from)) && self.at[&path[0]].y < self.at[from].y;
            // A lone joint without skin of its own moves nothing worth posing.
            if path.iter().any(|j| self.has_skin(*j)) {
                add(&self.chain_name(&path, if low { "jaw" } else { "part" }), &path, *from);
            }
        }
        // A part may hang from a joint that ended up in no part.
        let claimed: BTreeSet<usize> =
            std::iter::once(root).chain(limbs.iter().flat_map(|l| l.nodes.iter().copied())).collect();
        for limb in &mut limbs {
            limb.parent = self.joints.line(limb.parent).find(|j| claimed.contains(j)).unwrap_or(root);
        }
        limbs
    }

    /// Whether the skin of a joint reaches out of everything around it, unlike an eye or a jewel.
    fn sticks_out(&self, joint: usize) -> bool {
        let Some(own) = self.skin.get(&joint).filter(|s| !s.is_empty()) else { return false };
        let middle = own.iter().sum::<DVec3>() / own.len() as f64;
        !self.skin.iter().filter(|(j, s)| **j != joint && !s.is_empty()).any(|(_, skin)| {
            let low = skin.iter().copied().reduce(DVec3::min).unwrap_or_default() - self.size * 0.02;
            let high = skin.iter().copied().reduce(DVec3::max).unwrap_or_default() + self.size * 0.02;
            middle.cmpge(low).all() && middle.cmple(high).all()
        })
    }

    /// Without the joints that sit at the root itself, unless there are no others.
    fn beyond_root(&self, root: usize, path: &[usize]) -> Vec<usize> {
        let legs_at = self.at[&root];
        let near = |j: &usize| (self.at[j] - legs_at).with_y(0.0).length() < self.size * 0.03;
        let start = path.iter().position(|j| !near(j)).unwrap_or(0);
        path[start..].to_vec()
    }

    /// The model's own word for the part when it has one.
    fn chain_name(&self, path: &[usize], otherwise: &str) -> String {
        if path.iter().any(|j| says(self.name(*j), &["tail"])) {
            return "tail".into();
        }
        let name = self.name(path[path.len() - 1]);
        word(name).unwrap_or_else(|| otherwise.to_owned())
    }

    fn wing_name(&self, branch: &Branch, has_legs: bool, on_head: bool) -> String {
        let all = || branch.nodes.iter().map(|j| self.name(*j));
        for (words, name) in [
            (&["wing"][..], "wing"),
            (&["fin"][..], "fin"),
            (&["antenna", "feeler"][..], "antenna"),
            (&["ear"][..], "ear"),
            (&["horn"][..], "horn"),
            (&["mandible", "fang"][..], "fang"),
            (&["arm", "hand", "claw", "pincer"][..], "arm"),
        ] {
            if all().any(|n| says(n, words) && !(name == "ear" && says(n, &["rear", "forearm"]))) {
                return name.into();
            }
        }
        if on_head && has_legs {
            return if branch.nodes.len() > 1 { "antenna" } else { "ear" }.into();
        }
        let tip = self.at[&branch.nodes[branch.nodes.len() - 1]];
        let reach = tip.distance(self.at[&branch.nodes[0]]);
        match (branch.nodes.len(), has_legs) {
            (1, true) => "side".into(),
            (_, true) if reach > self.size * 0.15 => "wing".into(),
            (_, true) => "side".into(),
            (_, false) => "fin".into(),
        }
    }

    /// Joints that no part carries move with the closest bone. Eyes are often made this way.
    fn orphans(&self, root: usize, limbs: &[Limb]) -> HashMap<usize, usize> {
        let claimed: Vec<usize> = std::iter::once(root).chain(limbs.iter().flat_map(|l| l.nodes.clone())).collect();
        self.alive
            .iter()
            .copied()
            .filter(|j| self.has_skin(*j) && self.joints.line(*j).all(|p| !claimed.contains(&p)))
            .map(|j| {
                let skin = self.skin.get(&j).filter(|s| !s.is_empty());
                let place = skin.map_or(self.at[&j], |s| s.iter().sum::<DVec3>() / s.len() as f64);
                // The bone whose skin is closest, because joints can be far from what they move.
                let away = |b: &usize| {
                    let own = self.skin.get(b).into_iter().flatten().chain([&self.at[b]]);
                    own.map(|p| p.distance_squared(place)).fold(f64::INFINITY, f64::min)
                };
                let near = claimed.iter().copied().min_by(|a, b| away(a).total_cmp(&away(b))).unwrap_or(root);
                (j, near)
            })
            .collect()
    }
}

const NO_MIDDLE: &str =
    "cannot tell how this creature is built. Name its root and its [[part]]s in character.toml, the guide shows how";

/// `"b_Tail03_014"` is `"tail"`. None when nothing but a number is left.
fn word(name: &str) -> Option<String> {
    let lower = name.to_lowercase();
    let found = lower
        .split(|c: char| !c.is_alphabetic())
        .filter(|w| w.len() > 2 && !["bone", "joint", "def", "jnt", "armature", "root", "body"].contains(w))
        .max_by_key(|w| w.len())?;
    Some(found.to_owned())
}

#[derive(Default)]
struct Names {
    taken: Vec<String>,
}

impl Names {
    fn free(&mut self, name: &str) -> String {
        let mut out = name.to_owned();
        let mut number = 2;
        while self.taken.contains(&out) {
            out = format!("{name}_{number}");
            number += 1;
        }
        self.taken.push(out.clone());
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Joints as (name, parent, place), each with a little skin around it.
    fn build(joints: &[(&str, &str, [f64; 3])]) -> Vec<(String, Vec<String>)> {
        let index = |name: &str| joints.iter().position(|j| j.0 == name);
        let names: Vec<&str> = joints.iter().map(|j| j.0).collect();
        let parents: Vec<Option<usize>> = joints.iter().map(|j| index(j.1)).collect();
        let all: BTreeSet<usize> = (0..joints.len()).collect();
        let at: HashMap<usize, DVec3> = joints.iter().enumerate().map(|(i, j)| (i, j.2.into())).collect();
        let around = [DVec3::X, DVec3::Y, DVec3::Z, DVec3::NEG_X, DVec3::NEG_Y, DVec3::NEG_Z];
        let skin = at.iter().map(|(i, p)| (*i, around.iter().map(|d| *p + *d * 0.03).collect())).collect();
        let known = Joints { names: names.clone(), parents: &parents, all: &all };
        let found = find(&known, &at, &skin, &Character::default()).unwrap();
        let name = |i: &usize| names[*i].to_owned();
        found.limbs.iter().map(|l| (l.name.clone(), l.nodes.iter().map(name).collect())).collect()
    }

    fn part(limbs: &[(String, Vec<String>)], name: &str) -> String {
        limbs.iter().find(|l| l.0 == name).map(|l| l.1.join(" ")).unwrap_or_default()
    }

    #[test]
    fn a_neck_that_curves_to_the_side_is_whole() {
        let bird = build(&[
            ("Hips", "", [0.0, 1.0, 0.0]),
            ("Chest", "Hips", [0.0, 1.05, 0.3]),
            ("Neck.01", "Chest", [0.0, 1.1, 0.5]),
            ("Neck.02", "Neck.01", [0.02, 1.25, 0.6]),
            ("Neck.03", "Neck.02", [0.05, 1.4, 0.65]),
            ("Neck.04", "Neck.03", [0.07, 1.55, 0.67]),
            ("Neck.05", "Neck.04", [0.05, 1.7, 0.68]),
            ("Head", "Neck.05", [0.02, 1.85, 0.7]),
            ("Jaw", "Head", [0.02, 1.8, 0.78]),
            ("Tail", "Hips", [0.0, 1.05, -0.4]),
            ("Wing.L", "Chest", [0.2, 1.1, 0.2]),
            ("Wing.R", "Chest", [-0.2, 1.1, 0.2]),
            ("Tip.L", "Wing.L", [0.3, 1.0, -0.2]),
            ("Tip.R", "Wing.R", [-0.3, 1.0, -0.2]),
            ("Thigh.L", "Hips", [0.15, 0.9, 0.0]),
            ("Thigh.R", "Hips", [-0.15, 0.9, 0.0]),
            ("Shin.L", "Thigh.L", [0.15, 0.5, 0.1]),
            ("Shin.R", "Thigh.R", [-0.15, 0.5, 0.1]),
            ("Foot.L", "Shin.L", [0.15, 0.03, 0.0]),
            ("Foot.R", "Shin.R", [-0.15, 0.03, 0.0]),
        ]);
        assert_eq!(part(&bird, "neck"), "Neck.01 Neck.02 Neck.03 Neck.04 Neck.05", "{bird:?}");
        assert_eq!(part(&bird, "head"), "Head", "{bird:?}");
        assert_eq!(part(&bird, "jaw"), "Jaw", "{bird:?}");
        assert_eq!(part(&bird, "leg_l"), "Thigh.L Shin.L Foot.L", "{bird:?}");
    }

    #[test]
    fn a_curled_tail_is_found_and_a_held_thing_is_not_an_arm() {
        // Without words for left and right, as in models with numbered joints.
        let monkey = build(&[
            ("Hips", "", [0.0, 0.6, 0.0]),
            ("Spine", "Hips", [0.0, 0.8, 0.0]),
            ("Chest", "Spine", [0.0, 1.0, 0.0]),
            ("Neck", "Chest", [0.0, 1.15, 0.0]),
            ("Head", "Neck", [0.0, 1.25, 0.05]),
            ("Tail.01", "Hips", [0.005, 0.58, -0.12]),
            ("Tail.02", "Tail.01", [0.03, 0.55, -0.25]),
            ("Tail.03", "Tail.02", [0.1, 0.55, -0.35]),
            ("Tail.04", "Tail.03", [0.2, 0.6, -0.4]),
            ("Tail.05", "Tail.04", [0.3, 0.7, -0.4]),
            ("arm1", "Chest", [0.15, 1.05, 0.0]),
            ("arm2", "Chest", [-0.15, 1.05, 0.0]),
            ("elbow1", "arm1", [0.4, 1.05, 0.0]),
            ("elbow2", "arm2", [-0.4, 1.05, 0.0]),
            ("hand1", "elbow1", [0.65, 1.05, 0.0]),
            ("hand2", "elbow2", [-0.65, 1.05, 0.0]),
            ("Peel", "hand1", [0.75, 1.05, 0.02]),
            ("leg1", "Hips", [0.1, 0.55, 0.0]),
            ("leg2", "Hips", [-0.1, 0.55, 0.0]),
            ("knee1", "leg1", [0.1, 0.3, 0.05]),
            ("knee2", "leg2", [-0.1, 0.3, 0.05]),
            ("foot1", "knee1", [0.1, 0.03, 0.0]),
            ("foot2", "knee2", [-0.1, 0.03, 0.0]),
        ]);
        assert_eq!(part(&monkey, "tail"), "Tail.01 Tail.02 Tail.03 Tail.04 Tail.05", "{monkey:?}");
        assert_eq!(part(&monkey, "arm_l"), "arm1 elbow1 hand1", "{monkey:?}");
        assert_eq!(part(&monkey, "arm_r"), "arm2 elbow2 hand2", "{monkey:?}");
        assert_eq!(part(&monkey, "leg_r"), "leg2 knee2 foot2", "{monkey:?}");
    }
}

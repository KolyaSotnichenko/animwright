//! Fingers: too thin for the cubes of the whole body, so each hand gets cubes of its own.

use std::collections::VecDeque;

use anyhow::{Result, bail};
use glam::Vec3;
use rayon::prelude::*;

use crate::bind::{self, Gate, Weights, line_distance};
use crate::file::{Kind, RigFile};
use crate::joints::{Bone, Mark};
use crate::limbs::{self, Limb};
use crate::model::{Model, Surface};
use crate::stubs::{Stub, stubs};
use crate::volume::Volume;

/// From the thumb to the little finger, as Unreal's mannequin calls them. The last one is what a
/// mitten has besides its thumb.
pub const DIGITS: [&str; 6] = ["thumb", "index", "middle", "ring", "pinky", "fingers"];
const MITTEN: usize = 5;
/// Where a finger bends, in shares of the way from its knuckle to its tip.
const BENDS: [f32; 2] = [0.45, 0.74];
const THUMB_BENDS: [f32; 2] = [0.4, 0.72];
/// The part of a finger that lies in the palm, in shares of the part that sticks out.
const HIDDEN: f32 = 0.3;
/// The shortest finger and the usual one, in shares of the longest.
const SHORTEST: f32 = 0.6;
const USUAL: f32 = 0.85;
/// What leaves the palm before this share of the way to the farthest knuckle is no finger.
const HEEL: f32 = 0.4;
/// A finger ends where what is around it is this many times wider.
const WIDER: f32 = 1.8;
/// A stubby hand has fingers this long at most, in shares of their width: the usual one, and any.
const STUBBY: [f32; 2] = [2.4, 3.2];
/// The fingers of one stubby hand are alike: none is this many times wider than the usual one, or narrower.
const ALIKE: f32 = 1.6;
/// A tip this near the edge of where the hand was looked at, in shares of how far that is, may be
/// cut off. The hand is then looked at again, this many times as far.
const NEAR_EDGE: f32 = 0.9;
const WIDE_HAND: f32 = 1.3;
/// The longest nail, in shares of how far the hand may reach.
const NAIL: f32 = 0.12;
/// How far the borders between the bones of a finger are evened out, in shares of its length.
const BLUR: f32 = 0.05;

/// A finger: its knuckle, its two bends and its tip.
#[derive(Debug, Clone, PartialEq)]
pub struct Finger {
    pub digit: usize,
    pub at: [Vec3; 4],
}

impl Finger {
    fn mirrored(&self) -> Self {
        Self { digit: self.digit, at: self.at.map(|p| p.with_x(-p.x)) }
    }

    pub fn describe(&self, side: &str, model: &Model) -> String {
        let at = self.at.map(|p| {
            let [left, forward, up] = model.percent(p);
            format!("[{left:.1}, {forward:.1}, {up:.1}]")
        });
        format!("{}_{side} = [{}]", DIGITS[self.digit], at.join(", "))
    }
}

/// A hand that got no fingers, and why.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Whole {
    /// `l` or `r`.
    pub side: &'static str,
    pub why: Why,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Why {
    /// Nothing stands apart, as on a mitten, a fist or a stump.
    NotFound,
    /// There is no surface at the wrist to look at.
    NoHand,
    /// The rig file gives it no fingers.
    AsSaid,
    /// What was found tore the skin when it closed.
    Torn,
}

impl Whole {
    pub fn describe(&self) -> String {
        let hand = format!("hand_{}", self.side);
        match self.why {
            Why::NotFound => {
                format!("{hand}: no separate fingers found, it moves as a whole; mark them in [fingers] if it has some")
            }
            Why::NoHand => {
                format!("{hand}: no surface of a hand found at its wrist, it moves as a whole; check the joint {hand}")
            }
            Why::AsSaid => format!("{hand}: it moves as a whole, as [fingers] says"),
            Why::Torn => format!(
                "{hand}: the fingers found on it tore the skin, it moves as a whole; write them in [fingers] if it has some"
            ),
        }
    }
}

/// The fingers of the left and of the right hand, and the hands that they were looked for in.
#[derive(Default)]
pub struct Hands {
    pub fingers: [Vec<Finger>; 2],
    hands: [Option<Hand>; 2],
    /// Whether the file marks a finger of this hand. Whoever did that has seen it.
    pub given: [bool; 2],
    /// The hands without any finger.
    pub whole: Vec<Whole>,
}

/// Those that the file marks, and the others as they are found in the model. `loose` tells which
/// points of the model hang on chains of their own, such as a sleeve, and are nothing of a hand.
pub fn all(file: &RigFile, model: &Model, marks: &[Mark], loose: &(dyn Fn(usize) -> bool + Sync)) -> Result<Hands> {
    let mut given: [Vec<Finger>; 2] = Default::default();
    let mut left_out: [Vec<usize>; 2] = Default::default();
    let mut stiff = [false; 2];
    for (name, at) in &file.fingers {
        let known = name.rsplit_once('_').and_then(|(digit, side)| {
            let side = ["l", "r"].iter().position(|s| *s == side)?;
            Some((DIGITS.iter().position(|d| *d == digit), side)).filter(|(d, _)| d.is_some() || digit == "hand")
        });
        let place = |p: &[f64; 3]| model.place(p[0], p[1], p[2]);
        match (known, at.as_slice()) {
            (Some((None, side)), []) => stiff[side] = true,
            (Some((Some(digit), side)), []) => left_out[side].push(digit),
            (Some((Some(digit), side)), [a, b, c, d]) => {
                given[side].push(Finger { digit, at: [a, b, c, d].map(place) });
            }
            (Some(_), _) => bail!("fingers: {name} needs four places, its knuckle, two bends and its tip, or none"),
            (None, _) => bail!("fingers: \"{name}\" is not one of {}, with _l or _r", DIGITS.join(", ")),
        }
    }
    if file.kind != Kind::Biped {
        if !file.fingers.is_empty() {
            bail!("only a two-legged body has [fingers]. Mark those of a creature as joints");
        }
        return Ok(Hands::default());
    }
    let of = |name: String| marks.iter().find(|m| m.name == name).map(|m| m.at);
    let found = |side: usize| {
        let suffix = ["l", "r"][side];
        let ends = of(format!("lower_arm_{suffix}")).zip(of(format!("hand_{suffix}")));
        let Some((elbow, wrist)) = ends.filter(|_| !stiff[side]) else { return (None, Vec::new()) };
        let look = |wider: f32| {
            let hand = Hand::new(model, |name| file.rigid.contains_key(name), loose, elbow, wrist, wider);
            let fingers = hand.as_ref().map(Hand::fingers).unwrap_or_default();
            (hand, fingers)
        };
        let (hand, fingers) = look(1.0);
        // A large hand on a short arm may end beyond where it was looked at, with its tips cut off.
        let cut_off = |h: &Hand| fingers.iter().any(|f| f.at[3].distance(h.wrist) > h.reach * NEAR_EDGE);
        if hand.as_ref().is_some_and(cut_off) { look(WIDE_HAND) } else { (hand, fingers) }
    };
    let (left, right) = rayon::join(|| found(0), || found(1));
    let mut out = [left.1.clone(), right.1.clone()];
    // Most bodies are alike on both sides, so the better seen hand helps the other one.
    for (side, (hand, own), other) in [(0, &left, &right.1), (1, &right, &left.1)] {
        let mirrored: Vec<Finger> = other.iter().map(Finger::mirrored).collect();
        let fits = |hand: &Hand| mirrored.iter().flat_map(|f| &f.at[1..]).all(|p| hand.volume.is_solid(*p));
        if other.len() > own.len() && hand.as_ref().is_some_and(fits) {
            out[side] = mirrored;
        }
    }
    let by_hand = [!given[0].is_empty(), !given[1].is_empty()];
    for (side, out) in out.iter_mut().enumerate() {
        let own = |f: &Finger| left_out[side].contains(&f.digit) || given[side].iter().any(|g| g.digit == f.digit);
        out.retain(|f| !own(f));
        out.append(&mut given[side]);
        out.sort_by_key(|f| f.digit);
    }
    let hands = [left.0, right.0];
    let whole = ["l", "r"]
        .into_iter()
        .enumerate()
        .filter(|(side, _)| out[*side].is_empty())
        .map(|(side, name)| {
            let why = if stiff[side] || !left_out[side].is_empty() {
                Why::AsSaid
            } else if hands[side].is_none() {
                Why::NoHand
            } else {
                Why::NotFound
            };
            Whole { side: name, why }
        })
        .collect();
    Ok(Hands { fingers: out, hands, given: by_hand, whole })
}

/// Adds the bones of the fingers. They come last, and `share` gives them their skin.
pub fn bones(fingers: &[Vec<Finger>; 2], bones: &mut Vec<Bone>) {
    for (side, fingers) in ["l", "r"].iter().zip(fingers) {
        let Some(hand) = bones.iter().position(|b| b.name == format!("hand_{side}")) else { continue };
        for finger in fingers {
            for k in 0..3 {
                let parent = if k == 0 { hand } else { bones.len() - 1 };
                let name = format!("{}_{:02}_{side}", DIGITS[finger.digit], k + 1);
                bones.push(Bone { name, parent: Some(parent), at: finger.at[k], lines: Vec::new() });
            }
        }
    }
}

/// Shares out the skin that a hand moves among the hand and its fingers.
pub fn share(hands: &Hands, bones: &[Bone], points: &[Vec3], weights: &mut [Vec<f32>]) {
    for ((side, fingers), hand) in ["l", "r"].iter().zip(&hands.fingers).zip(&hands.hands) {
        let own = |name: &str| bones.iter().position(|b| b.name == name);
        let (Some(hand), Some(palm)) = (hand, own(&format!("hand_{side}"))) else { continue };
        if fingers.is_empty() {
            continue;
        }
        let moved: Vec<usize> = (0..points.len()).filter(|i| weights[palm][*i] > 0.0).collect();
        let near: Vec<Vec3> = moved.iter().map(|i| points[*i]).collect();
        let shares = hand.shares(fingers, &near);
        let names = fingers.iter().flat_map(|f| (1..=3).map(|k| format!("{}_{k:02}_{side}", DIGITS[f.digit])));
        for (name, share) in names.zip(&shares[1..]) {
            let Some(bone) = own(&name) else { continue };
            moved.iter().zip(share).for_each(|(i, s)| weights[bone][*i] = weights[palm][*i] * s);
        }
        moved.iter().zip(&shares[0]).for_each(|(i, s)| weights[palm][*i] *= s);
    }
}

/// Whether a bone is one of the fingers of a side, `l` or `r`.
pub fn is_finger(name: &str, side: &str) -> bool {
    let mut words = name.split('_');
    DIGITS.contains(&words.next().unwrap_or_default()) && words.nth(1) == Some(side) && words.next().is_none()
}

/// Gives the skin of the fingers of one side back to their hand and forgets their bones.
pub fn fold<'a>(side: &str, bones: &mut Vec<Bone>, weights: impl Iterator<Item = &'a mut Weights>) {
    let Some(hand) = bones.iter().position(|b| b.name == format!("hand_{side}")) else { return };
    let mut now = Vec::new();
    let mut kept: Vec<Bone> = Vec::new();
    for bone in bones.drain(..) {
        if is_finger(&bone.name, side) {
            now.push(hand as u16);
        } else {
            now.push(kept.len() as u16);
            // A bone comes after its parent, and nothing hangs from a finger but the finger.
            kept.push(Bone { parent: bone.parent.map(|p| now[p] as usize), ..bone });
        }
    }
    *bones = kept;
    for weights in weights {
        let mut sums: Vec<(u16, f32)> = Vec::new();
        for (bone, weight) in weights.iter().map(|(b, w)| (now[*b as usize], *w)).filter(|w| w.1 > 0.0) {
            match sums.iter_mut().find(|s| s.0 == bone) {
                Some(sum) => sum.1 += weight,
                None => sums.push((bone, weight)),
            }
        }
        *weights = std::array::from_fn(|i| sums.get(i).copied().unwrap_or((0, 0.0)));
    }
}

/// The surface around one hand, in small cubes.
struct Hand {
    wrist: Vec3,
    /// From the elbow to the wrist.
    ahead: Vec3,
    volume: Volume,
    /// How far from the wrist the hand may reach.
    reach: f32,
}

impl Hand {
    fn new(
        model: &Model,
        skip: impl Fn(&str) -> bool,
        loose: &dyn Fn(usize) -> bool,
        elbow: Vec3,
        wrist: Vec3,
        wider: f32,
    ) -> Option<Self> {
        let ahead = (wrist - elbow).normalize_or_zero();
        let reach = (wrist.distance(elbow) * 1.2).clamp(model.height * 0.1, model.height * 0.22) * wider;
        let own = |p: Vec3| p.distance(wrist) < reach && (p - wrist).dot(ahead) > -reach * 0.15;
        let mut base = 0;
        let starts = model.parts.iter().map(|part| {
            base += part.points.len();
            base - part.points.len()
        });
        let parts: Vec<Surface> = model
            .parts
            .iter()
            .zip(starts)
            .filter(|(part, _)| !skip(&part.name))
            .map(|(part, base)| {
                let inside = |t: &&[u32; 3]| {
                    t.iter().any(|i| own(part.points[*i as usize])) && !t.iter().any(|i| loose(base + *i as usize))
                };
                part.piece(part.triangles.iter().filter(inside))
            })
            .filter(|part| !part.triangles.is_empty())
            .collect();
        if parts.is_empty() {
            return None;
        }
        let hand = |parts: &[Surface]| {
            let volume = Volume::of(&parts.iter().collect::<Vec<_>>());
            Self { wrist, ahead, volume, reach }
        };
        let mut rough = hand(&parts);
        let all = rough.volume.solid.iter().filter(|s| **s).count();
        rough.keep_connected();
        let kept = rough.volume.solid.iter().filter(|s| **s).count();
        if kept * 10 > all * 9 {
            return Some(rough);
        }
        // A thigh beside the hand would only make the cubes larger.
        let parts: Vec<Surface> = parts
            .iter()
            .map(|part| {
                part.piece(
                    part.triangles.iter().filter(|t| t.iter().any(|i| beside(&rough.volume, part.points[*i as usize]))),
                )
            })
            .filter(|part| !part.triangles.is_empty())
            .collect();
        if parts.is_empty() {
            return None;
        }
        let mut fine = hand(&parts);
        fine.keep_connected();
        Some(fine)
    }

    /// Forgets everything that does not hang together with the wrist.
    fn keep_connected(&mut self) {
        let reach = self.reach;
        let volume = &mut self.volume;
        let far = |i: &usize| volume.center(volume.at(*i)).distance_squared(self.wrist);
        let solid = (0..volume.solid.len()).filter(|i| volume.solid[*i]);
        let Some(start) = solid.min_by(|a, b| far(a).total_cmp(&far(b))).filter(|i| far(i) < (reach * 0.3).powi(2))
        else {
            return;
        };
        let mut kept = vec![false; volume.solid.len()];
        kept[start] = true;
        let mut open = VecDeque::from([start]);
        // A volume has an empty margin, so the walk never leaves it. If it ever had none, there would be
        // nothing beyond its border.
        while let Some(i) = open.pop_front() {
            for stride in volume.strides() {
                for n in [i.wrapping_sub(stride), i + stride] {
                    if volume.solid.get(n) == Some(&true) && !kept[n] {
                        kept[n] = true;
                        open.push_back(n);
                    }
                }
            }
        }
        volume.solid = kept;
    }

    /// How much of each point the palm moves, and then the three bones of every finger.
    fn shares(&self, fingers: &[Finger], points: &[Vec3]) -> Vec<Vec<f32>> {
        let long = fingers.iter().map(|f| f.at[0].distance(f.at[3])).fold(0.0, f32::max);
        let bone = |lines| Bone { name: String::new(), parent: None, at: self.wrist, lines };
        let mut palm = vec![(self.wrist - self.ahead * long * 0.5, self.wrist)];
        palm.extend(fingers.iter().filter(|f| f.digit != 0).map(|f| (self.wrist, f.at[0])));
        let mut bones = vec![bone(palm)];
        bones.extend(fingers.iter().flat_map(|f| f.at.windows(2)).map(|w| bone(vec![(w[0], w[1])])));
        // The finger to which a place belongs, where the fingers stand free of the palm.
        let free = |p: Vec3| {
            let far = |f: &Finger| {
                let web = f.at[0].lerp(f.at[1], 0.6);
                [(web, f.at[1]), (f.at[1], f.at[2]), (f.at[2], f.at[3])].map(|l| line_distance(p, l))
            };
            let nearest = |f: &Finger| far(f).into_iter().fold(f32::INFINITY, f32::min);
            let i = (0..fingers.len()).min_by(|a, b| nearest(&fingers[*a]).total_cmp(&nearest(&fingers[*b])))?;
            let web = fingers[i].at[0].lerp(fingers[i].at[1], 0.6);
            ((p - web).dot(fingers[i].at[3] - web) > 0.0).then_some(i)
        };
        let of_cube: Vec<Option<usize>> = (0..self.volume.solid.len())
            .into_par_iter()
            .map(|i| if self.volume.solid[i] { free(self.volume.center(self.volume.at(i))) } else { None })
            .collect();
        let of_point: Vec<Option<usize>> = points.par_iter().map(|p| free(*p)).collect();
        let apart = |a: Option<usize>, b: Option<usize>| a.zip(b).is_some_and(|(a, b)| a != b);
        let gate = Gate {
            passes: &|a, b| !apart(of_cube[a.0], of_cube[b.0]),
            feels: &|point, cube| !apart(of_point[point], of_cube[cube.0]),
        };
        let (names, heat) = bind::warm(&self.volume, &bones, long * BLUR, points, &gate, &|| ());
        let mut out = vec![vec![0.0; points.len()]; bones.len()];
        names.iter().zip(heat).for_each(|(b, h)| out[*b as usize] = h);
        for (i, p) in points.iter().enumerate() {
            // What only floats beside the hand follows it as one thing.
            if !beside(&self.volume, *p) {
                out.iter_mut().for_each(|w| w[i] = 0.0);
            }
            let sum: f32 = out.iter().map(|w| w[i]).sum();
            if sum > 1e-3 {
                out.iter_mut().for_each(|w| w[i] /= sum);
            } else {
                out[0][i] = 1.0;
            }
        }
        out
    }

    fn fingers(&self) -> Vec<Finger> {
        let solid = self.volume.core.iter().zip(&self.volume.solid).map(|(core, solid)| *core && *solid).collect();
        let lean = Self { volume: Volume { solid, core: Vec::new(), ..self.volume }, ..*self };
        let (lean, full) = rayon::join(|| lean.find(self), || self.find(self));
        let reach = |all: &[Finger]| all.iter().map(|f| (f.at[3] - f.at[0]).dot(self.ahead)).sum::<f32>();
        // As many fingers as there are, and among equals those that point away from the arm.
        let limbs = if (lean.len(), reach(&lean)) > (full.len(), reach(&full)) { lean } else { full };
        let lean = self.volume.core.iter().zip(&self.volume.solid).map(|(core, solid)| *core && *solid).collect();
        let lean = Self { volume: Volume { solid: lean, core: Vec::new(), ..self.volume }, ..*self };
        let (lean, full) = rayon::join(|| lean.find_stubby(self), || self.find_stubby(self));
        let (stubby, width) = if lean.0.len() > full.0.len() { lean } else { full };
        // Fingers that are too short to be limbs are missed, or one is taken for several. So a hand that
        // is stubby is better seen as such, unless that would lose fingers that are really apart.
        let twice = |(i, a): (usize, &Finger)| limbs[..i].iter().any(|b| a.at[3].distance(b.at[3]) < width);
        if !stubby.is_empty() && (stubby.len() >= limbs.len() || limbs.iter().enumerate().any(twice)) {
            stubby
        } else {
            limbs
        }
    }

    /// The fingers of a hand whose fingers are all short and thick, and how wide they are. None for
    /// any other hand. A thumb and one other thing are a mitten, which is found as a limb.
    fn find_stubby(&self, whole: &Self) -> (Vec<Finger>, f32) {
        let mut found: Vec<Stub> = stubs(&self.volume, self.wrist, self.ahead, self.reach);
        let stick = |s: &Stub| {
            let half = s.tip.distance(s.middle);
            let long = half + s.middle.distance(s.web);
            let way =
                vec![(s.tip, 0.0), (s.middle, half), (s.web, long), (self.wrist, long + s.web.distance(self.wrist))];
            Stick { way, long, thick: s.width / 2.0 }
        };
        found.retain(|s| whole.has(&stick(s)));
        let farthest = found.iter().map(|s| s.web.distance(self.wrist)).fold(0.0, f32::max);
        found.retain(|s| s.web.distance(self.wrist) > farthest * HEEL);
        let usual = |of: fn(&Stub) -> f32| {
            let mut all: Vec<f32> = found.iter().map(of).collect();
            all.sort_by(f32::total_cmp);
            all.get(all.len() / 2).copied().unwrap_or(0.0)
        };
        let (width, ratio) = (usual(|s| s.width), usual(|s| s.long / s.width));
        let alike = |s: &Stub| s.width < width * ALIKE && s.width * ALIKE > width && s.long < s.width * STUBBY[1];
        if !(3..=5).contains(&found.len()) || ratio > STUBBY[0] || !found.iter().all(alike) {
            return (Vec::new(), 0.0);
        }
        (self.name(found.iter().map(stick).collect()), width)
    }

    /// `whole` is the same hand with its skin.
    fn find(&self, whole: &Self) -> Vec<Finger> {
        let depth = limbs::depth(&self.volume);
        let limbs = limbs::limbs(&self.volume, &depth);
        let mut found: Vec<Stick> =
            (0..limbs.len()).filter_map(|i| self.stick(&limbs, i)).filter(|s| whole.has(s)).collect();
        // Even a thumb leaves the palm well beyond the heel of the hand.
        let far = |s: &Stick| s.web().distance(self.wrist);
        let farthest = found.iter().map(far).fold(0.0, f32::max);
        found.retain(|s| far(s) > farthest * HEEL);
        self.name(found)
    }

    /// Whether a stick grows out of the palm. Only flesh lies between a knuckle and the wrist, but air
    /// between the wrist and the hem of a sleeve or a thing in the hand. At the wrist itself a hand may
    /// be open, inside its sleeve.
    fn has(&self, stick: &Stick) -> bool {
        const STEPS: usize = 40;
        let (web, palm) = (stick.web(), self.wrist + self.ahead * self.volume.cell);
        let inside = |i: &usize| beside(&self.volume, web.lerp(palm, *i as f32 / STEPS as f32 * 0.6));
        (0..=STEPS).filter(inside).count() * 5 >= STEPS * 4
    }

    /// The part of a limb that is as thin as its tip.
    fn stick(&self, limbs: &[Limb], limb: usize) -> Option<Stick> {
        let way = limbs::inwards(limbs, limb);
        let mut arc = vec![0.0];
        way.windows(2).for_each(|w| arc.push(arc[arc.len() - 1] + w[0].0.distance(w[1].0)));
        let cell = self.volume.cell;
        let long = |i: usize| arc[i] / cell;
        let mut sizes: Vec<f32> = Vec::new();
        let mut web = 0;
        // Between the knuckles the hand is no thicker than a finger, but much wider.
        for i in (0..way.len()).filter(|i| long(*i) > way[*i].1 / cell) {
            let around = |step: isize| way[i.saturating_add_signed(step).min(way.len() - 1)].0;
            let size = self.section(way[i].0, (around(-6) - around(6)).normalize_or(self.ahead), way[i].1 * 4.0);
            let mut sorted = sizes.clone();
            sorted.sort_by(f32::total_cmp);
            let usual = sorted.get(sorted.len() / 2).copied().unwrap_or(size);
            if sizes.len() > 8 && size > usual * WIDER {
                let round = std::f32::consts::PI * (way[i].1 / cell).powi(2);
                if size > round * WIDER || arc[i] > self.reach * NAIL {
                    break;
                }
                // It is still one finger, only thicker than its nail.
                sizes.clear();
            }
            sizes.push(size);
            web = i;
        }
        let mut thick: Vec<f32> = way[..=web].iter().map(|w| w.1).collect();
        thick.sort_by(f32::total_cmp);
        let thick = thick[thick.len() / 2];
        let long = arc[web];
        let out = (way[0].0 - way[web].0).dot(self.ahead);
        if (way[0].0 - self.wrist).dot(self.ahead) < 0.0 || out < long * 0.15 || long < thick * 2.5 {
            return None;
        }
        let way = way.into_iter().map(|w| w.0).zip(arc).collect();
        Some(Stick { way, long, thick })
    }

    /// How much is solid around a place, in the plane across a direction.
    fn section(&self, at: Vec3, along: Vec3, reach: f32) -> f32 {
        let (u, v) = along.any_orthonormal_pair();
        let cell = self.volume.cell;
        let side = (reach / cell).ceil().clamp(2.0, 60.0) as i32;
        let wide = (side * 2 + 1) as usize;
        let mut seen = vec![false; wide * wide];
        let mut open = vec![(0, 0)];
        let mut count = 0;
        while let Some((i, j)) = open.pop() {
            if i * i + j * j > side * side {
                continue;
            }
            let place = (i + side) as usize * wide + (j + side) as usize;
            if seen[place] || !self.volume.is_solid(at + (u * i as f32 + v * j as f32) * cell) {
                continue;
            }
            seen[place] = true;
            count += 1;
            open.extend([(i + 1, j), (i - 1, j), (i, j + 1), (i, j - 1)]);
        }
        count as f32
    }

    fn name(&self, mut found: Vec<Stick>) -> Vec<Finger> {
        found.sort_by(|a, b| b.long.total_cmp(&a.long));
        found.truncate(5);
        let along = |p: Vec3| (p - self.wrist).dot(self.ahead);
        let Some(thumb) = (0..found.len()).min_by(|a, b| along(found[*a].web()).total_cmp(&along(found[*b].web())))
        else {
            return Vec::new();
        };
        // One stick alone could be anything.
        if found.len() < 2 {
            return Vec::new();
        }
        let thumb = found.remove(thumb);
        if let [mitten] = found.as_slice() {
            return vec![thumb.finger(0), mitten.finger(MITTEN)];
        }
        let mean = found.iter().map(|f| f.web()).sum::<Vec3>() / found.len() as f32;
        let ahead = (mean - self.wrist).normalize_or(self.ahead);
        // From the thumb to the little finger.
        let across =
            found.iter().max_by(|a, b| a.web().distance(thumb.web()).total_cmp(&b.web().distance(thumb.web())));
        let across = across.map_or(Vec3::Y, |far| far.web() - thumb.web());
        let across = (across - ahead * across.dot(ahead)).normalize_or_zero();
        found.sort_by(|a, b| a.web().dot(across).total_cmp(&b.web().dot(across)));
        self.lengthen(&mut found);
        let mut out = vec![thumb.finger(0)];
        out.extend(found.iter().enumerate().map(|(i, f)| f.finger(i + 1)));
        out
    }

    /// Fingers that touch each other look short, because only their ends stand free, and so does one
    /// with a long nail.
    fn lengthen(&self, found: &mut [Stick]) {
        let longest = found.iter().map(|s| s.long).fold(0.0, f32::max);
        for stick in found.iter_mut().filter(|s| s.long < longest * SHORTEST) {
            stick.long = longest * USUAL;
        }
    }
}

/// Whether a place is in a solid cube or right beside one.
fn beside(volume: &Volume, p: Vec3) -> bool {
    let near = [-1.0, 0.0, 1.0];
    let solid = |x, y, z| volume.is_solid(p + Vec3::new(x, y, z) * volume.cell);
    near.iter().any(|x| near.iter().any(|y| near.iter().any(|z| solid(*x, *y, *z))))
}

/// What sticks out of a palm.
#[derive(Debug, Clone)]
struct Stick {
    /// Its middle line from the tip through the palm, and how far each place is from the tip.
    way: Vec<(Vec3, f32)>,
    /// From the tip to where it leaves the palm.
    long: f32,
    thick: f32,
}

impl Stick {
    fn place(&self, far: f32) -> Vec3 {
        self.way.iter().find(|w| w.1 >= far).unwrap_or(&self.way[self.way.len() - 1]).0
    }

    fn web(&self) -> Vec3 {
        self.place(self.long)
    }

    fn finger(&self, digit: usize) -> Finger {
        let (tip, middle, web) = (self.way[0].0, self.place(self.long * 0.5), self.web());
        let knuckle = web + (web - middle).normalize_or_zero() * self.long * HIDDEN;
        let limb = Limb { parent: None, line: vec![knuckle, web, middle, tip], radius: vec![self.thick; 4] };
        let bends = if digit == 0 { THUMB_BENDS } else { BENDS };
        Finger { digit, at: [knuckle, limb.along(bends[0]), limb.along(bends[1]), tip] }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folded_hand_gets_the_skin_of_its_fingers() {
        let bone = |name: &str, parent| Bone { name: name.into(), parent, at: Vec3::ZERO, lines: Vec::new() };
        let mut bones = vec![
            bone("lowerarm_l", None),
            bone("hand_l", Some(0)),
            bone("thumb_01_l", Some(1)),
            bone("thumb_02_l", Some(2)),
            bone("hand_r", None),
            bone("thumb_01_r", Some(4)),
        ];
        let mut weights: Vec<Weights> = vec![
            [(2, 0.5), (3, 0.25), (1, 0.25), (0, 0.0)],
            [(0, 0.5), (3, 0.5), (0, 0.0), (0, 0.0)],
            [(5, 0.75), (4, 0.25), (0, 0.0), (0, 0.0)],
        ];
        fold("l", &mut bones, weights.iter_mut());
        let names: Vec<(&str, Option<usize>)> = bones.iter().map(|b| (b.name.as_str(), b.parent)).collect();
        assert_eq!(names, [("lowerarm_l", None), ("hand_l", Some(0)), ("hand_r", None), ("thumb_01_r", Some(2))]);
        let none = (0, 0.0);
        assert_eq!(weights[0], [(1, 1.0), none, none, none]);
        assert_eq!(weights[1], [(0, 0.5), (1, 0.5), none, none]);
        assert_eq!(weights[2], [(3, 0.75), (2, 0.25), none, none]);
    }
}

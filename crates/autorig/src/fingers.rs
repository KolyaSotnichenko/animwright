//! Fingers: too thin for the cubes of the whole body, so each hand gets cubes of its own.

use std::collections::VecDeque;

use anyhow::{Result, bail};
use glam::Vec3;
use rayon::prelude::*;

use crate::bind::{self, Gate, Weights, line_distance};
use crate::digits;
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
pub const BENDS: [f32; 2] = [0.45, 0.74];
pub const THUMB_BENDS: [f32; 2] = [0.4, 0.72];
/// Ends of fingers that touch are told apart when they reach at least this share of the way of the
/// farthest one, and they are carried back to this share of it, the thumb to less.
const END: f32 = 0.82;
/// What is said of an end that stands out too little to be a finger of its own.
const PROUDLESS: &str = "sticks out less than 0.8 of its width";
/// Three fingers side by side span this many widths at most.
const THREE: f32 = 3.0;
/// Neighbouring ends are this many widths apart at most.
const WIDEST: f32 = 2.2;
/// And two that are this far apart have a finger between them that was not seen.
const MISSING: std::ops::Range<f32> = 1.7..2.9;
const KNUCKLE_LINE: f32 = 0.55;
const THUMB_BASE: f32 = 0.3;
/// The part of a finger that lies in the palm, in shares of the part that sticks out.
const HIDDEN: f32 = 0.3;
/// A finger whose way turns more than this many degrees near its root is taken to go on straight.
const TURNS: f32 = 20.0;
/// The shortest finger and the usual one, in shares of the longest.
const SHORTEST: f32 = 0.6;
const USUAL: f32 = 0.85;
/// A knuckle is this share of the way from the wrist to the tip of its finger at most, and this share
/// of the way of the farthest knuckle at least. Fingers that are stubby or grown together stand free
/// only near their tips, which would put their knuckles there.
const KNUCKLES: [f32; 2] = [0.55, 0.85];
/// And no knuckle is nearer to the wrist than this share of the way to its own tip.
const DEEPEST: f32 = 0.42;
/// A thumb leaves the palm before this share of the way of the other knuckles, or points this many
/// degrees away from them.
const THUMB_APART: (f32, f32) = (0.78, 30.0);
/// A finger of the row whose tip comes less than this share of the way of the longest one, and that
/// is thinner than this share of the middle one, is something else.
const JUNK: (f32, f32) = (0.65, 0.75);
/// What is thinner than this share of the usual finger of the hand is no finger.
const THIN: f32 = 0.7;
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
/// A finger is at most this many times farther to one side of its middle line than to another.
const ROUND: i32 = 3;
/// How far the borders between the bones of a finger are evened out, in shares of its length.
const BLUR: f32 = 0.05;
/// How wide the way from one finger to the next is where they touch, in parts of the distance between
/// their bones.
const GROOVE: f32 = 0.15;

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
    /// The fingers that are pieces of their own.
    own: [Vec<digits::Own>; 2],
    hands: [Option<Hand>; 2],
    /// Whether the file marks a finger of this hand. Whoever did that has seen it.
    pub given: [bool; 2],
    /// The hands without any finger.
    pub whole: Vec<Whole>,
    /// Whether what was taken for fingers lies inside a block, on each side.
    pub block: [bool; 2],
    /// Whether the fingers of a side were told apart by their round ends alone, as those that touch are.
    grooved: [bool; 2],
    /// What was seen of each hand, and why it was taken or not.
    pub why: [Vec<String>; 2],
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
        let Some((elbow, wrist)) = ends.filter(|_| !stiff[side]) else { return (None, Vec::new(), Vec::new(), false) };
        let look = |wider: f32| {
            let hand = Hand::new(model, |name| file.rigid.contains_key(name), loose, elbow, wrist, wider);
            let (fingers, seen, cut) = hand.as_ref().map(Hand::fingers).unwrap_or_default();
            let why = hand.as_ref().map(|h| h.explain(model.height, &seen, &fingers)).unwrap_or_default();
            (hand, fingers, why, cut)
        };
        let (hand, fingers, why, cut) = look(1.0);
        // A large hand on a short arm may end beyond where it was looked at, with its tips cut off.
        let cut_off = |h: &Hand| fingers.iter().any(|f| f.at[3].distance(h.wrist) > h.reach * NEAR_EDGE);
        if hand.as_ref().is_some_and(cut_off) { look(WIDE_HAND) } else { (hand, fingers, why, cut) }
    };
    let (left, right) = rayon::join(|| found(0), || found(1));
    let mut out = [left.1.clone(), right.1.clone()];
    let mut grooved = [left.3, right.3];
    // Most bodies are alike on both sides, so the better seen hand helps the other one.
    for (side, (hand, own, ..), other) in [(0, &left, &right.1), (1, &right, &left.1)] {
        let mirrored: Vec<Finger> = other.iter().map(Finger::mirrored).collect();
        let fits = |hand: &Hand| mirrored.iter().flat_map(|f| &f.at[1..]).all(|p| hand.volume.is_solid(*p));
        if other.len() > own.len() && hand.as_ref().is_some_and(fits) {
            out[side] = mirrored;
            grooved[side] = [left.3, right.3][1 - side];
        }
    }
    let by_hand = [!given[0].is_empty(), !given[1].is_empty()];
    // A finger that is a piece of its own says itself where it is. What the file marks stays.
    let own = std::array::from_fn(|side| {
        let wrist = of(format!("hand_{}", ["l", "r"][side]));
        match wrist {
            Some(wrist) if !by_hand[side] => {
                digits::take(model, &|name| file.rigid.contains_key(name), wrist, &mut out[side])
            }
            _ => Vec::new(),
        }
    });
    for (side, out) in out.iter_mut().enumerate() {
        let own = |f: &Finger| left_out[side].contains(&f.digit) || given[side].iter().any(|g| g.digit == f.digit);
        out.retain(|f| !own(f));
        out.append(&mut given[side]);
        out.sort_by_key(|f| f.digit);
    }
    let hands = [left.0, right.0];
    let block = std::array::from_fn(|side| hands[side].as_ref().is_some_and(|h| !h.stand_apart(&out[side])));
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
    Ok(Hands { fingers: out, own, hands, given: by_hand, whole, block, grooved, why: [left.2, right.2] })
}

impl Hands {
    /// The fingers that are pieces of their own: the name of each, such as `index_l`, and its points.
    pub fn pieces(&self) -> Vec<(String, &[usize])> {
        let named = ["l", "r"].into_iter().zip(&self.own);
        named
            .flat_map(|(side, own)| own.iter().map(move |o| (format!("{}_{side}", DIGITS[o.digit]), &o.points[..])))
            .collect()
    }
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
    for (((side, fingers), hand), grooved) in ["l", "r"].iter().zip(&hands.fingers).zip(&hands.hands).zip(hands.grooved)
    {
        let own = |name: &str| bones.iter().position(|b| b.name == name);
        let (Some(hand), Some(palm)) = (hand, own(&format!("hand_{side}"))) else { continue };
        if fingers.is_empty() {
            continue;
        }
        let moved: Vec<usize> = (0..points.len()).filter(|i| weights[palm][*i] > 0.0).collect();
        let near: Vec<Vec3> = moved.iter().map(|i| points[*i]).collect();
        let shares = hand.shares(fingers, &near, grooved);
        let names = fingers.iter().flat_map(|f| (1..=3).map(|k| format!("{}_{k:02}_{side}", DIGITS[f.digit])));
        for (name, share) in names.zip(&shares[1..]) {
            let Some(bone) = own(&name) else { continue };
            moved.iter().zip(share).for_each(|(i, s)| weights[bone][*i] = weights[palm][*i] * s);
        }
        moved.iter().zip(&shares[0]).for_each(|(i, s)| weights[palm][*i] *= s);
    }
    share_own(hands, bones, points, weights);
}

/// A finger that is a piece of its own is moved by its own bones and at its root by the hand, and its
/// bones move nothing else.
fn share_own(hands: &Hands, bones: &[Bone], points: &[Vec3], weights: &mut [Vec<f32>]) {
    for ((side, fingers), own) in ["l", "r"].iter().zip(&hands.fingers).zip(&hands.own) {
        let index = |name: String| bones.iter().position(|b| b.name == name);
        let Some(palm) = index(format!("hand_{side}")) else { continue };
        for piece in own {
            let chain = (1..=3).filter_map(|k| index(format!("{}_{k:02}_{side}", DIGITS[piece.digit])));
            for bone in chain {
                for i in 0..points.len() {
                    weights[palm][i] += std::mem::take(&mut weights[bone][i]);
                }
            }
        }
        for piece in own {
            let Some(finger) = fingers.iter().find(|f| f.digit == piece.digit) else { continue };
            let chain: Vec<usize> =
                (1..=3).filter_map(|k| index(format!("{}_{k:02}_{side}", DIGITS[piece.digit]))).collect();
            if chain.len() != 3 {
                continue;
            }
            for i in &piece.points {
                let shares = digits::shares(finger, piece.bones, points[*i]);
                weights.iter_mut().for_each(|w| w[*i] = 0.0);
                weights[palm][*i] = shares[0];
                chain.iter().zip(&shares[1..]).for_each(|(bone, s)| weights[*bone][*i] = *s);
            }
        }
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
    fn shares(&self, fingers: &[Finger], points: &[Vec3], grooved: bool) -> Vec<Vec<f32>> {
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
        if grooved {
            self.part_along_grooves(fingers, points, &of_point, &mut out);
        }
        out
    }

    /// Where two fingers of the row touch, their skin goes over from one to the other across the
    /// groove between them. Left to the nearer bone, each point there would take its own side.
    fn part_along_grooves(&self, fingers: &[Finger], points: &[Vec3], of: &[Option<usize>], shares: &mut [Vec<f32>]) {
        let spot = |f: &Finger, p: Vec3| {
            let along = f.at.windows(2).map(|w| {
                let way = w[1] - w[0];
                w[0] + way * ((p - w[0]).dot(way) / way.length_squared().max(1e-12)).clamp(0.0, 1.0)
            });
            along.min_by(|a, b| a.distance_squared(p).total_cmp(&b.distance_squared(p))).unwrap_or(f.at[0])
        };
        for (i, (p, own)) in points.iter().zip(of).enumerate() {
            let Some(a) = own.filter(|a| fingers[*a].digit != 0) else { continue };
            let near = spot(&fingers[a], *p);
            let next = (0..fingers.len())
                .filter(|b| *b != a && fingers[*b].digit != 0)
                .map(|b| (b, spot(&fingers[b], *p)))
                .min_by(|x, y| x.1.distance_squared(*p).total_cmp(&y.1.distance_squared(*p)));
            let Some((b, other)) = next else { continue };
            let gap = near.distance(other);
            let nearer = other.distance(*p) - near.distance(*p);
            // Only where there is flesh all the way between them. Fingers with air between stay apart.
            let joined = (1..8).all(|k| self.volume.is_solid(near.lerp(other, k as f32 / 8.0)));
            if nearer >= gap * GROOVE || !joined {
                continue;
            }
            let t = (0.5 + nearer / (gap * GROOVE * 2.0).max(1e-9)).clamp(0.0, 1.0);
            let kept = t * t * (3.0 - 2.0 * t);
            for k in 0..3 {
                let (from, to) = (1 + 3 * a + k, 1 + 3 * b + k);
                let all = shares[from][i] + shares[to][i];
                shares[from][i] = all * kept;
                shares[to][i] = all * (1.0 - kept);
            }
        }
    }

    fn fingers(&self) -> (Vec<Finger>, Vec<Seen>, bool) {
        let solid = self.volume.core.iter().zip(&self.volume.solid).map(|(core, solid)| *core && *solid).collect();
        let lean = Self { volume: Volume { solid, core: Vec::new(), ..self.volume }, ..*self };
        let (lean_limbs, full_limbs) = rayon::join(|| lean.find(self), || self.find(self));
        let reach = |all: &[Finger]| all.iter().map(|f| (f.at[3] - f.at[0]).dot(self.ahead)).sum::<f32>();
        let lean_plain = self.name_plain(lean_limbs.taken.clone());
        let full_plain = self.name_plain(full_limbs.taken.clone());
        // As many fingers as there are, and among equals those that point away from the arm.
        let (limbs, plain) = if (lean_plain.len(), reach(&lean_plain)) > (full_plain.len(), reach(&full_plain)) {
            (lean_limbs, lean_plain)
        } else {
            (full_limbs, full_plain)
        };
        let mut seen = limbs.seen;
        // What is found as limbs stays as it is, unless it is plainly wrong. Five such fingers need no
        // second look, which takes long.
        let plausible = self.is_plausible(&plain, &limbs.taken);
        if plausible && plain.len() == 5 {
            return (plain, seen, false);
        }
        let (lean_stubs, full_stubs) = rayon::join(|| lean.find_stubby(self), || self.find_stubby(self));
        let (stubby, width) = if lean_stubs.0.taken.len() > full_stubs.0.taken.len() { lean_stubs } else { full_stubs };
        let mut spare = limbs.spare;
        spare.extend(stubby.spare);
        seen.extend(stubby.seen);
        // Fingers that are too short to be limbs are missed, or one is taken for several. So a hand that
        // is stubby is better seen as such, unless that would lose fingers that are really apart.
        let tips: Vec<Vec3> = plain.iter().map(|f| f.at[3]).collect();
        let twice = tips.iter().enumerate().any(|(i, a)| tips[..i].iter().any(|b| a.distance(*b) < width));
        let fingers = if !stubby.taken.is_empty() && (stubby.taken.len() >= plain.len() || twice) {
            self.name(stubby.taken, &spare)
        } else if plausible {
            plain
        } else {
            self.name(limbs.taken, &spare)
        };
        // Fingers that touch all along are one block, of which only the round ends stand apart.
        let row = |all: &[Finger]| all.iter().filter(|f| f.digit != 0).count();
        // Three that stand out well are what there is.
        if row(&fingers) < 4
            && let Some((cut, fused)) = self.cut(&seen)
            && row(&cut) > row(&fingers)
            && (row(&fingers) < 3 || fused)
        {
            return (cut, seen, true);
        }
        // What a mitten has besides its thumb reaches beyond it. Otherwise it is one block with a bump.
        let along = |f: &Finger| (f.at[3] - self.wrist).dot(self.ahead);
        let fingers = match fingers.as_slice() {
            [thumb, mitten] if mitten.digit == MITTEN && along(mitten) < along(thumb) => Vec::new(),
            _ => fingers,
        };
        (fingers, seen, false)
    }

    /// Three or four fingers, and the thumb, from the round ends that stand side by side at the far
    /// end of a hand. Each is carried back from its end to where the fingers would leave the palm.
    fn cut(&self, seen: &[Seen]) -> Option<(Vec<Finger>, bool)> {
        let along = |p: Vec3| (p - self.wrist).dot(self.ahead);
        let tip = |s: &Seen| s.stick.way[0].0;
        let ahead: Vec<&Seen> = seen.iter().filter(|s| along(tip(s)) > 0.0).collect();
        let far = ahead.iter().map(|s| along(tip(s))).fold(0.0, f32::max);
        let at_the_end: Vec<&&Seen> = ahead.iter().filter(|s| along(tip(s)) > far * END).collect();
        let mut widths: Vec<f32> = at_the_end.iter().map(|s| s.stick.thick * 2.0).collect();
        widths.sort_by(f32::total_cmp);
        let width = *widths.get(widths.len() / 2)?;
        // One end may have been seen more than once.
        let mut ends: Vec<Vec3> = Vec::new();
        // Whether one of them stands out too little to be a finger of its own.
        let mut fused = false;
        let mut alike: Vec<&&&Seen> =
            at_the_end.iter().filter(|s| (width * 0.6..width * 1.4).contains(&(s.stick.thick * 2.0))).collect();
        alike.sort_by(|a, b| along(tip(b)).total_cmp(&along(tip(a))));
        for s in alike {
            if ends.iter().all(|e| e.distance(tip(s)) > width * 0.7) {
                fused |= s.fate == PROUDLESS;
                ends.push(tip(s));
            }
        }
        // From the front of the hand to its back, side by side.
        let front = self.front();
        ends.sort_by(|a, b| b.dot(front).total_cmp(&a.dot(front)));
        let gap = |a: Vec3, b: Vec3| (a - b).dot(front) / width;
        if !(3..=4).contains(&ends.len()) || !ends.windows(2).all(|w| (0.6..MISSING.end).contains(&gap(w[0], w[1]))) {
            return None;
        }
        // Where two ends are two widths apart, a finger that shows no end of its own stands between them.
        let missing: Vec<(usize, Vec3)> = (1..ends.len())
            .filter(|i| MISSING.contains(&gap(ends[i - 1], ends[*i])))
            .filter_map(|i| Some((i, self.end_at((ends[i - 1] + ends[i]) / 2.0, width)?)))
            .collect();
        let filled = !missing.is_empty() && ends.len() + missing.len() <= 4;
        if filled {
            for (i, end) in missing.into_iter().rev() {
                ends.insert(i, end);
                fused = true;
            }
        } else if !ends.windows(2).all(|w| gap(w[0], w[1]) <= WIDEST) {
            return None;
        }
        // Three ends this far apart are those of four fingers, two of which were seen as one.
        if !filled
            && let [first, middle, last] = ends[..]
            && (first - last).dot(front) > width * THREE
        {
            ends = vec![first, first.lerp(middle, 2.0 / 3.0), middle.lerp(last, 1.0 / 3.0), last];
        }
        let aside = |p: Vec3| p - self.wrist - self.ahead * along(p);
        let finger = |digit: usize, from: Vec3, tip: Vec3| {
            let line = Limb { parent: None, line: vec![from, tip], radius: vec![0.0; 2] };
            let bends = if digit == 0 { THUMB_BENDS } else { BENDS };
            Finger { digit, at: [from, line.along(bends[0]), line.along(bends[1]), tip] }
        };
        let base = |tip: Vec3, share: f32, inward: f32| self.wrist + self.ahead * far * share + aside(tip) * inward;
        let mut out = Vec::new();
        // The thumb ends short of the others, in front of them.
        let first = ends[0].dot(front);
        let thumb = ahead
            .iter()
            .filter(|s| (far * 0.35..far * END).contains(&along(tip(s))))
            .filter(|s| tip(s).dot(front) > first && s.stick.thick * 2.0 > width * 0.6)
            .max_by(|a, b| tip(a).dot(front).total_cmp(&tip(b).dot(front)));
        // Without a thumb these may as well be the knuckles of a fist.
        out.push(finger(0, base(tip(thumb?), THUMB_BASE, 0.35), tip(thumb?)));
        out.extend(ends.iter().enumerate().map(|(i, end)| finger(i + 1, base(*end, KNUCKLE_LINE, 0.9), *end)));
        Some((out, fused))
    }

    /// Where a finger that is at `at` across the hand ends, if there is flesh at all there.
    fn end_at(&self, at: Vec3, width: f32) -> Option<Vec3> {
        let step = self.volume.cell / 2.0;
        let from = at - self.ahead * width;
        let inside = |i: &u32| self.volume.is_solid(from + self.ahead * step * *i as f32);
        let last = (0..(width * 2.0 / step) as u32).take_while(inside).last()?;
        Some(from + self.ahead * step * last as f32)
    }

    /// The fingers of a hand whose fingers are all short and thick, and how wide they are. None for
    /// any other hand. A thumb and one other thing are a mitten, which is found as a limb.
    fn find_stubby(&self, whole: &Self) -> (Found, f32) {
        let stubs: Vec<Stub> = stubs(&self.volume, self.wrist, self.ahead, self.reach);
        let stick = |s: &Stub| {
            let half = s.tip.distance(s.middle);
            let long = half + s.middle.distance(s.web);
            let way =
                vec![(s.tip, 0.0), (s.middle, half), (s.web, long), (self.wrist, long + s.web.distance(self.wrist))];
            Stick { way, long, thick: s.width / 2.0 }
        };
        let mut out = Found::default();
        let mut found = Vec::new();
        for s in stubs {
            let stick = stick(&s);
            if !whole.has(&stick) {
                out.note("stub", stick, "air between it and the wrist");
            } else if !s.stands {
                out.note("stub", stick.clone(), PROUDLESS);
                out.spare.push(stick);
            } else {
                found.push(s);
            }
        }
        let farthest = found.iter().map(|s| s.web.distance(self.wrist)).fold(0.0, f32::max);
        for s in found.extract_if(.., |s| s.web.distance(self.wrist) <= farthest * HEEL) {
            out.note("stub", stick(&s), "leaves at the heel of the hand");
            out.spare.push(stick(&s));
        }
        let usual = |of: fn(&Stub) -> f32| {
            let mut all: Vec<f32> = found.iter().map(of).collect();
            all.sort_by(f32::total_cmp);
            all.get(all.len() / 2).copied().unwrap_or(0.0)
        };
        let (width, ratio) = (usual(|s| s.width), usual(|s| s.long / s.width));
        let alike = |s: &Stub| s.width < width * ALIKE && s.width * ALIKE > width && s.long < s.width * STUBBY[1];
        let few = !(3..=5).contains(&found.len());
        let long = ratio > STUBBY[0];
        let odd = !found.iter().all(alike);
        let why = match (few, long, odd) {
            (true, ..) => "not 3 to 5 stubs",
            (_, true, _) => "the usual one is over 2.4 widths long, not stubby",
            (.., true) => "they are not alike in width or length",
            _ => "",
        };
        for s in &found {
            out.note("stub", stick(s), if why.is_empty() { "taken" } else { why });
        }
        if why.is_empty() {
            out.taken = found.iter().map(stick).collect();
        } else {
            out.spare.extend(found.iter().map(stick));
        }
        (out, width)
    }

    /// `whole` is the same hand with its skin.
    fn find(&self, whole: &Self) -> Found {
        let depth = limbs::depth(&self.volume);
        let limbs = limbs::limbs(&self.volume, &depth);
        let mut out = Found::default();
        for (stick, fault) in (0..limbs.len()).map(|i| self.stick(&limbs, i)) {
            if !whole.has(&stick) {
                out.note("limb", stick, "air between it and the wrist");
            } else if let Some(fault) = fault {
                out.note("limb", stick.clone(), fault);
                out.spare.push(stick);
            } else {
                out.taken.push(stick);
            }
        }
        // Even a thumb leaves the palm well beyond the heel of the hand.
        let far = |s: &Stick| s.web().distance(self.wrist);
        let farthest = out.taken.iter().map(far).fold(0.0, f32::max);
        for stick in out.taken.extract_if(.., |s| far(s) <= farthest * HEEL).collect::<Vec<_>>() {
            out.note("limb", stick.clone(), "leaves at the heel of the hand");
            out.spare.push(stick);
        }
        for stick in out.taken.clone() {
            out.note("limb", stick, "taken");
        }
        out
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
    fn stick(&self, limbs: &[Limb], limb: usize) -> (Stick, Option<&'static str>) {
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
        let fault = if (way[0].0 - self.wrist).dot(self.ahead) < 0.0 {
            Some("its tip is behind the wrist")
        } else if out < long * 0.15 {
            Some("points across the arm or back")
        } else if long < thick * 2.5 {
            Some("too short for its width")
        } else {
            None
        };
        let way = way.into_iter().map(|w| w.0).zip(arc).collect();
        (Stick { way, long, thick }, fault)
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

    /// Whether most of these have air around them near their tips, as fingers do. What is taken for
    /// fingers inside the block of a mitten has much more of the block to one side than to the other.
    fn stand_apart(&self, fingers: &[Finger]) -> bool {
        let cell = self.volume.cell;
        let free = |f: &&Finger| {
            let along = (f.at[3] - f.at[1]).normalize_or(self.ahead);
            let (u, v) = along.any_orthonormal_pair();
            // How far the flesh goes from a place of the finger, in eight directions across it.
            let reach = (0..8).map(|k| {
                let turn = k as f32 * std::f32::consts::FRAC_PI_4;
                let way = u * turn.cos() + v * turn.sin();
                (1..60).find(|i| !self.volume.is_solid(f.at[2] + way * *i as f32 * cell)).unwrap_or(60)
            });
            let (near, far) = reach.fold((60, 0), |(near, far), d| (near.min(d), far.max(d)));
            far <= near * ROUND
        };
        fingers.iter().filter(free).count() * 2 >= fingers.len()
    }

    /// Whether these fingers, which are limbs of their own, can be what they are called: none of them
    /// a short thin thing among the longer ones, and the one that is called thumb not a finger of the row.
    fn is_plausible(&self, fingers: &[Finger], sticks: &[Stick]) -> bool {
        let Some((thumb, row)) = fingers.split_first() else { return false };
        // A mitten and its thumb.
        if row.len() < 2 {
            return true;
        }
        // A corner of the palm in the row is both short and thin beside the fingers there.
        let stick = |f: &Finger| sticks.iter().find(|s| s.way[0].0 == f.at[3]).map_or(0.0, |s| s.thick);
        let mut thick: Vec<f32> = row.iter().map(stick).collect();
        thick.sort_by(f32::total_cmp);
        let far = |f: &Finger| f.at[3].distance(self.wrist);
        let longest = row.iter().map(far).fold(0.0, f32::max);
        // A thumb is thick, so the same holds for the one that is called so.
        let junk = fingers.iter().any(|f| far(f) < longest * JUNK.0 && stick(f) < thick[thick.len() / 2] * JUNK.1);
        let way = |f: &Finger| (f.at[3] - f.at[0]).normalize_or(self.ahead);
        let aside = way(thumb).angle_between(row.iter().map(way).sum::<Vec3>().normalize_or(self.ahead));
        let tips = row.iter().map(|f| f.at[3]).sum::<Vec3>() / row.len() as f32;
        let behind = (thumb.at[3] - tips).dot(self.front()) < 0.0;
        // Five have a thumb among them. Of fewer, it has to point aside from the rest.
        let thumbs = aside.to_degrees() > THUMB_APART.1;
        !junk && (thumbs || !behind && fingers.len() == 5)
    }

    /// The side of the hand that the body's front is on, or its top when the arm points to the front.
    fn front(&self) -> Vec3 {
        let front = if self.ahead.z.abs() < 0.9 { Vec3::Z } else { Vec3::Y };
        (front - self.ahead * front.dot(self.ahead)).normalize_or_zero()
    }

    /// Which finger each stick is, for a hand that gives no reason to doubt it: the one that leaves the
    /// palm nearest the wrist is the thumb.
    fn name_plain(&self, mut found: Vec<Stick>) -> Vec<Finger> {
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
            return vec![thumb.finger(0, false), mitten.finger(MITTEN, false)];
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
        let mut out = vec![thumb.finger(0, false)];
        out.extend(found.iter().enumerate().map(|(i, f)| f.finger(i + 1, false)));
        out
    }

    /// Which finger each stick is. `spare` were not taken, and one of them may still be the thumb.
    fn name(&self, mut found: Vec<Stick>, spare: &[Stick]) -> Vec<Finger> {
        found.sort_by(|a, b| b.long.total_cmp(&a.long));
        // A corner of the palm is much thinner than the fingers beside it.
        let mut thick: Vec<f32> = found.iter().take(4).map(|s| s.thick).collect();
        thick.sort_by(f32::total_cmp);
        let usual = thick.get(thick.len() / 2).copied().unwrap_or(0.0);
        found.retain(|s| s.thick >= usual * THIN);
        found.truncate(5);
        // One stick alone could be anything.
        if found.len() < 2 {
            return Vec::new();
        }
        let along = |s: &Stick| (s.web() - self.wrist).dot(self.ahead);
        let nearest = (0..found.len()).min_by(|a, b| along(&found[*a]).total_cmp(&along(&found[*b]))).unwrap_or(0);
        let thumb = found.remove(nearest);
        let mean = |all: &[Stick], of: &dyn Fn(&Stick) -> Vec3| all.iter().map(of).sum::<Vec3>() / all.len() as f32;
        let way = |s: &Stick| (s.way[0].0 - s.web()).normalize_or(self.ahead);
        let aside = way(&thumb).angle_between(mean(&found, &way).normalize_or(self.ahead)).to_degrees();
        let mut usual: Vec<f32> = found.iter().map(along).collect();
        usual.sort_by(f32::total_cmp);
        // Of two one is the thumb of a mitten. Of five it may stand in the row, at the front of it. Else
        // it has to look like a thumb.
        let side = self.front();
        // What leaves early at the back of the hand is the little finger, seen too deep.
        let behind = (thumb.way[0].0 - mean(&found, &|s| s.way[0].0)).dot(side) < 0.0;
        let looks = along(&thumb) < usual[usual.len() / 2] * THUMB_APART.0 || aside > THUMB_APART.1;
        let is_thumb = found.len() == 1 || aside > THUMB_APART.1 * 1.5 || !behind && (looks || found.len() == 4);
        let thumb = if is_thumb {
            Some(thumb)
        } else {
            found.push(thumb);
            // Four fingers stand in a row, so a fifth one in it is something else.
            if found.len() == 5 {
                found.sort_by(|a, b| b.long.total_cmp(&a.long));
                found.truncate(4);
            }
            self.spare_thumb(&found, spare)
        };
        if let (Some(thumb), [mitten]) = (&thumb, found.as_slice()) {
            return vec![thumb.finger(0, true), mitten.finger(MITTEN, true)];
        }
        let ahead = (mean(&found, &Stick::web) - self.wrist).normalize_or(self.ahead);
        // From the thumb to the little finger. Without a thumb, it is on the side that the body's front
        // is, as on an arm that hangs or is held out with the palm down.
        let across = match &thumb {
            Some(thumb) => {
                let from = |s: &Stick| s.web().distance(thumb.web());
                let far = found.iter().max_by(|a, b| from(a).total_cmp(&from(b)));
                far.map_or(Vec3::Y, |far| far.web() - thumb.web())
            }
            None => -self.front(),
        };
        let across = (across - ahead * across.dot(ahead)).normalize_or_zero();
        found.sort_by(|a, b| a.web().dot(across).total_cmp(&b.web().dot(across)));
        self.lengthen(&mut found);
        let mut out: Vec<Finger> = found.iter().enumerate().map(|(i, f)| f.finger(i + 1, true)).collect();
        self.place_knuckles(&mut out);
        out.splice(0..0, thumb.map(|t| t.finger(0, true)));
        out
    }

    /// What sticks out of the palm before the other fingers, towards the front, though it was not sure
    /// enough to be taken on its own.
    fn spare_thumb(&self, row: &[Stick], spare: &[Stick]) -> Option<Stick> {
        let along = |p: Vec3| (p - self.wrist).dot(self.ahead);
        let middle = row.iter().map(|s| s.web()).sum::<Vec3>() / row.len() as f32;
        let side = self.front();
        let apart = |s: &Stick| {
            row.iter().all(|r| {
                let near = r.way.iter().take_while(|w| w.1 <= r.long).map(|w| w.0.distance(s.way[0].0));
                near.fold(f32::INFINITY, f32::min) > r.thick * 1.5
            })
        };
        let fits = |s: &&Stick| {
            along(s.web()) < along(middle) * THUMB_APART.0
                && along(s.way[0].0) > along(middle) * 0.3
                && (s.way[0].0 - middle).dot(side) > 0.0
                && s.long >= s.thick * 0.7
                && apart(s)
        };
        spare.iter().filter(fits).max_by(|a, b| a.long.total_cmp(&b.long)).cloned()
    }

    /// Moves knuckles that are too far out, or too deep, along their fingers.
    fn place_knuckles(&self, row: &mut [Finger]) {
        let along = |p: Vec3| (p - self.wrist).dot(self.ahead);
        let farthest = row.iter().map(|f| along(f.at[0]).min(along(f.at[3]) * KNUCKLES[0])).fold(0.0, f32::max);
        for finger in row {
            let [knuckle, first, _, tip] = finger.at;
            let (from, to) = (along(knuckle), along(tip));
            let wanted = from.max(farthest * KNUCKLES[1]).max(to * DEEPEST).min(to * KNUCKLES[0]);
            if (wanted - from).abs() < self.volume.cell || to - from < self.volume.cell {
                continue;
            }
            let knuckle = if wanted > from {
                knuckle.lerp(tip, (wanted - from) / (to - from))
            } else {
                knuckle + (knuckle - first).normalize_or(-self.ahead) * (from - wanted)
            };
            let line = Limb { parent: None, line: vec![knuckle, first, finger.at[2], tip], radius: vec![0.0; 4] };
            finger.at = [knuckle, line.along(BENDS[0]), line.along(BENDS[1]), tip];
        }
    }

    /// What was looked at and what became of it, in percent of the height, for someone who sees the
    /// model when this cannot.
    fn explain(&self, height: f32, seen: &[Seen], fingers: &[Finger]) -> Vec<String> {
        let share = |v: f32| v / height * 100.0;
        let size = self.volume.size.map(|s| share(s as f32 * self.volume.cell));
        let [x, y, z] = size;
        let mut out = vec![format!(
            "cubes {:.2}% in a box {x:.0} x {y:.0} x {z:.0}%, looked {:.1}% from the wrist; fingers taken: {}",
            share(self.volume.cell),
            share(self.reach),
            fingers.iter().map(|f| DIGITS[f.digit]).collect::<Vec<_>>().join(" "),
        )];
        let mut said = Vec::new();
        for s in seen {
            let stick = &s.stick;
            let tip = stick.way[0].0;
            let used = fingers.iter().any(|f| f.at[3] == tip);
            let fate = match s.fate {
                "taken" if !used => "left out, it is thinner or shorter than the others or stands where no finger does",
                fate if used && fate != "taken" => "not sure on its own, taken as the thumb",
                fate => fate,
            };
            let line = format!(
                "{} long {:.1} wide {:.1}, {:.0} deg off the arm, leaves the palm {:.1} along it, tip {:.1} along and {:.1} to the front: {}",
                s.finder,
                share(stick.long),
                share(stick.thick * 2.0),
                (tip - stick.web()).angle_between(self.ahead).to_degrees(),
                share((stick.web() - self.wrist).dot(self.ahead)),
                share((tip - self.wrist).dot(self.ahead)),
                share((tip - self.wrist).z),
                fate,
            );
            // The two ways of filling a hand see most things alike.
            if !said.contains(&line) {
                said.push(line);
            }
        }
        out.extend(said.into_iter().take(24));
        out.push(format!(
            "rules: five limbs with a thumb aside or in front and no short thin one among them are used as found; otherwise: a limb is taken if longer than 1.25 widths and more than 9 deg forward; stubs are taken if 3 to 5, alike within {ALIKE}x, at most {} widths long and usually {}; anything must leave the palm beyond {HEEL} of the farthest knuckle; thinner than {THIN} of the usual finger is none; a thumb leaves before {} of the others or {} deg aside, on the front side",
            STUBBY[1], STUBBY[0], THUMB_APART.0, THUMB_APART.1,
        ));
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

/// Something seen on a hand, and what became of it.
struct Seen {
    finder: &'static str,
    stick: Stick,
    fate: &'static str,
}

/// What one way of looking found on a hand.
#[derive(Default)]
struct Found {
    taken: Vec<Stick>,
    /// Not sure enough, but one of them may be a thumb.
    spare: Vec<Stick>,
    seen: Vec<Seen>,
}

impl Found {
    fn note(&mut self, finder: &'static str, stick: Stick, fate: &'static str) {
        self.seen.push(Seen { finder, stick, fate });
    }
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

    /// `straighten` is for fingers that may be grown together at their roots.
    fn finger(&self, digit: usize, straighten: bool) -> Finger {
        let (tip, middle, mut web) = (self.way[0].0, self.place(self.long * 0.5), self.web());
        // Where fingers are grown together, the way inwards turns towards the middle of them all. The
        // finger itself goes on straight.
        let straight = (middle - tip).normalize_or_zero();
        if straighten && (web - middle).angle_between(straight).to_degrees() > TURNS {
            web = middle + straight * web.distance(middle);
        }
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

    /// A hand as it was measured, which saw three of its four fingers: no end of its own was found
    /// between the first finger and the next. Each tip is its share of the way of the farthest one,
    /// its place to the front and its width, both in usual widths, and whether a limb or a stub saw it.
    fn measured(width: f32, far: f32, tips: &[(f32, f32, f32, &'static str)], air: Option<f32>) -> (Hand, Vec<Seen>) {
        let cell = width / 8.0;
        let (origin, size) = (Vec3::new(-far * 0.1, -width, -width * 4.0), [1.3 * far, 2.0 * width, 9.0 * width]);
        let size = size.map(|s| (s / cell).ceil() as usize);
        let mut volume = Volume { origin, cell, size, solid: vec![false; size.iter().product()], core: Vec::new() };
        for i in 0..volume.solid.len() {
            let p = volume.center(volume.at(i));
            let hole = air.is_some_and(|z| (p.z / width - z).abs() < 0.3 && p.x > far * 0.5);
            volume.solid[i] =
                p.x < far * 0.97 && p.y.abs() < width * 0.5 && (-2.5..2.5).contains(&(p.z / width)) && !hole;
        }
        let hand = Hand { wrist: Vec3::ZERO, ahead: Vec3::X, volume, reach: far * 1.3 };
        let seen = tips.iter().map(|(share, front, thick, finder)| {
            let tip = Vec3::new(share * far, 0.0, front * width);
            let way = vec![(tip, 0.0), (Vec3::ZERO, tip.length())];
            Seen { finder, stick: Stick { way, long: width * 2.0, thick: thick * width / 2.0 }, fate: "taken" }
        });
        (hand, seen.collect())
    }

    const ONE: [(f32, f32, f32, &str); 6] = [
        (1.0, 1.95, 1.23, "limb"),
        (0.993, 1.84, 0.85, "stub"),
        (0.987, -0.65, 1.0, "stub"),
        (0.929, -1.99, 0.91, "stub"),
        (0.639, 3.26, 1.12, "stub"),
        (0.3, 0.0, 1.0, "stub"),
    ];
    const TWO: [(f32, f32, f32, &str); 5] = [
        (1.0, 2.06, 1.34, "limb"),
        (0.988, 1.99, 0.94, "stub"),
        (0.986, -0.72, 1.0, "stub"),
        (0.919, -2.17, 1.0, "stub"),
        (0.621, 3.58, 1.23, "stub"),
    ];

    /// Where two fingers touch, their skin goes over from one to the other once, and alike all the
    /// way along the groove, not now one and now the other from point to point.
    #[test]
    fn touching_fingers_part_along_their_groove() {
        let (width, far) = (0.0313, 0.1865);
        let (hand, seen) = measured(width, far, &ONE, None);
        let (fingers, _) = hand.cut(&seen).expect("no fingers");
        // The share of each finger of the row at a place on top of the hand.
        let of = |points: &[Vec3]| -> Vec<Vec<f32>> {
            let shares = hand.shares(&fingers, points, true);
            let one = |i: usize| (1..5).map(|f| (0..3).map(|k| shares[1 + 3 * f + k][i]).sum()).collect();
            (0..points.len()).map(one).collect()
        };
        for pair in fingers[1..].windows(2) {
            let groove = (pair[0].at[3].z + pair[1].at[3].z) / 2.0;
            // Along the groove, a hair to this side and to that in turn, as vertices of a mesh lie.
            let along: Vec<Vec3> = (0..24)
                .map(|i| {
                    let aside = if i % 2 == 0 { 0.01 } else { -0.01 };
                    Vec3::new(far * (0.82 + i as f32 * 0.006), width * 0.5, groove + aside * width)
                })
                .collect();
            let found = of(&along);
            for two in found.windows(2) {
                let apart: f32 = two[0].iter().zip(&two[1]).map(|(a, b)| (a - b).abs()).sum::<f32>() / 2.0;
                assert!(apart < 0.2, "from one point to the next {two:?}");
            }
        }
    }

    #[test]
    fn a_finger_without_an_end_of_its_own_is_found_in_its_gap() {
        for (width, far, tips) in [(0.0313, 0.1865, &ONE[..]), (0.0284, 0.1804, &TWO[..])] {
            let (hand, seen) = measured(width, far, tips, None);
            let (fingers, _) = hand.cut(&seen).expect("no fingers");
            let digits: Vec<usize> = fingers.iter().map(|f| f.digit).collect();
            assert_eq!(digits, [0, 1, 2, 3, 4]);
            let across: Vec<f32> = fingers[1..].iter().map(|f| f.at[3].z / width).collect();
            assert!(across.windows(2).all(|w| (1.1..1.7).contains(&(w[0] - w[1]))), "{across:?}");
            assert!(fingers[2].at[3].x > far * 0.9, "{:?}", fingers[2]);
        }
    }

    #[test]
    fn no_finger_is_put_into_the_air() {
        // The same hand with air where the finger would be. The gap is then too wide for neighbours.
        let (hand, seen) = measured(0.0313, 0.1865, &ONE, Some(0.65));
        assert!(hand.cut(&seen).is_none());
    }
}

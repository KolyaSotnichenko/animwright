//! Fingers: too thin for the cubes of the whole body, so each hand gets cubes of its own.

use std::collections::VecDeque;

use anyhow::{Result, bail};
use glam::Vec3;
use rayon::prelude::*;

use crate::bind::{self, Gate, line_distance};
use crate::file::{Kind, RigFile};
use crate::joints::{Bone, Mark};
use crate::limbs::{self, Limb};
use crate::model::{Model, Surface};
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

/// The fingers of the left and of the right hand: those that the file marks, and the others as they
/// are found in the model.
pub fn all(file: &RigFile, model: &Model, marks: &[Mark]) -> Result<[Vec<Finger>; 2]> {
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
        return Ok(given);
    }
    let of = |name: String| marks.iter().find(|m| m.name == name).map(|m| m.at);
    let found = |side: usize| {
        let suffix = ["l", "r"][side];
        let ends = of(format!("lower_arm_{suffix}")).zip(of(format!("hand_{suffix}")));
        let hand = ends
            .filter(|_| !stiff[side])
            .and_then(|(elbow, wrist)| Hand::new(model, |name| file.rigid.contains_key(name), elbow, wrist));
        let fingers = hand.as_ref().map(Hand::fingers).unwrap_or_default();
        (hand, fingers)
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
    for (side, out) in out.iter_mut().enumerate() {
        let own = |f: &Finger| left_out[side].contains(&f.digit) || given[side].iter().any(|g| g.digit == f.digit);
        out.retain(|f| !own(f));
        out.append(&mut given[side]);
        out.sort_by_key(|f| f.digit);
    }
    Ok(out)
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
pub fn share(
    file: &RigFile,
    model: &Model,
    marks: &[Mark],
    fingers: &[Vec<Finger>; 2],
    bones: &[Bone],
    points: &[Vec3],
    weights: &mut [Vec<f32>],
) {
    for (side, fingers) in ["l", "r"].iter().zip(fingers).filter(|(_, f)| !f.is_empty()) {
        let of = |name: &str| marks.iter().find(|m| m.name == format!("{name}_{side}")).map(|m| m.at);
        let own = |name: &str| bones.iter().position(|b| b.name == name);
        let (Some((elbow, wrist)), Some(palm)) = (of("lower_arm").zip(of("hand")), own(&format!("hand_{side}"))) else {
            continue;
        };
        let Some(hand) = Hand::new(model, |name| file.rigid.contains_key(name), elbow, wrist) else { continue };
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

/// The surface around one hand, in small cubes.
pub struct Hand {
    pub wrist: Vec3,
    /// From the elbow to the wrist.
    pub ahead: Vec3,
    pub volume: Volume,
    /// How far from the wrist the hand may reach.
    reach: f32,
}

impl Hand {
    pub fn new(model: &Model, skip: impl Fn(&str) -> bool, elbow: Vec3, wrist: Vec3) -> Option<Self> {
        let ahead = (wrist - elbow).normalize_or_zero();
        let reach = wrist.distance(elbow).clamp(model.height * 0.1, model.height * 0.2);
        let own = |p: Vec3| p.distance(wrist) < reach && (p - wrist).dot(ahead) > -reach * 0.15;
        let near = |part: &&Surface| !skip(&part.name);
        let parts: Vec<Surface> = model
            .parts
            .iter()
            .filter(near)
            .map(|part| {
                let inside = |t: &&[u32; 3]| t.iter().any(|i| own(part.points[*i as usize]));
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
        let volume = &rough.volume;
        let cubes = |p: Vec3| {
            (-1..=1).any(|x| {
                (-1..=1).any(|y| {
                    (-1..=1).any(|z| volume.is_solid(p + Vec3::new(x as f32, y as f32, z as f32) * volume.cell))
                })
            })
        };
        let parts: Vec<Surface> = parts
            .iter()
            .map(|part| part.piece(part.triangles.iter().filter(|t| t.iter().any(|i| cubes(part.points[*i as usize])))))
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
        while let Some(i) = open.pop_front() {
            for stride in volume.strides() {
                for n in [i - stride, i + stride] {
                    if volume.solid[n] && !kept[n] {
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
        for i in 0..points.len() {
            let sum: f32 = out.iter().map(|w| w[i]).sum();
            if sum > 1e-3 {
                out.iter_mut().for_each(|w| w[i] /= sum);
            } else {
                out[0][i] = 1.0;
            }
        }
        out
    }

    pub fn fingers(&self) -> Vec<Finger> {
        let solid = self.volume.core.iter().zip(&self.volume.solid).map(|(core, solid)| *core && *solid).collect();
        let lean = Self { volume: Volume { solid, core: Vec::new(), ..self.volume }, ..*self };
        let (lean, full) = rayon::join(|| lean.find(), || self.find());
        let reach = |all: &[Finger]| all.iter().map(|f| (f.at[3] - f.at[0]).dot(self.ahead)).sum::<f32>();
        // As many fingers as there are, and among equals those that point away from the arm.
        if (lean.len(), reach(&lean)) > (full.len(), reach(&full)) { lean } else { full }
    }

    fn find(&self) -> Vec<Finger> {
        let depth = limbs::depth(&self.volume);
        let limbs = limbs::limbs(&self.volume, &depth);
        let found: Vec<Stick> = (0..limbs.len()).filter_map(|i| self.stick(&limbs, i)).collect();
        self.name(found)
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
            if sizes.len() > 8 && size > usual * 1.8 {
                break;
            }
            sizes.push(size);
            web = i;
        }
        let long = arc[web];
        let place = |a: f32| way[arc.iter().position(|v| *v >= a).unwrap_or(arc.len() - 1)].0;
        let mut thick: Vec<f32> = way[..=web].iter().map(|w| w.1).collect();
        thick.sort_by(f32::total_cmp);
        let thick = thick[thick.len() / 2];
        let out = (way[0].0 - way[web].0).dot(self.ahead);
        if (way[0].0 - self.wrist).dot(self.ahead) < 0.0 || out < long * 0.15 || long < thick * 2.5 {
            return None;
        }
        Some(Stick { tip: way[0].0, web: way[web].0, middle: place(long * 0.5), high: place(long * 0.75), long, thick })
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
        let Some(thumb) = (0..found.len()).min_by(|a, b| along(found[*a].web).total_cmp(&along(found[*b].web))) else {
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
        let mean = found.iter().map(|f| f.web).sum::<Vec3>() / found.len().max(1) as f32;
        let ahead = (mean - self.wrist).normalize_or(self.ahead);
        // From the thumb to the little finger.
        let across = found.iter().max_by(|a, b| a.web.distance(thumb.web).total_cmp(&b.web.distance(thumb.web)));
        let across = across.map_or(Vec3::Y, |far| far.web - thumb.web);
        let across = (across - ahead * across.dot(ahead)).normalize_or_zero();
        found.sort_by(|a, b| a.web.dot(across).total_cmp(&b.web.dot(across)));
        self.lengthen(&mut found);
        let mut out = vec![thumb.finger(0)];
        out.extend(found.iter().enumerate().map(|(i, f)| f.finger(i + 1)));
        out
    }

    /// Fingers that touch each other look short, because only their ends stand free.
    fn lengthen(&self, found: &mut [Stick]) {
        let Some(longest) = found.iter().max_by(|a, b| a.long.total_cmp(&b.long)).cloned() else { return };
        let inwards = (longest.web - longest.tip).normalize_or_zero();
        for stick in found.iter_mut().filter(|s| s.long < longest.long * SHORTEST) {
            let missing = longest.long * USUAL - stick.long;
            stick.web += inwards * missing;
            stick.long = longest.long * USUAL;
            stick.middle = stick.web.lerp(stick.tip, 0.5);
            stick.high = stick.web.lerp(stick.tip, 0.25);
        }
    }
}

/// What sticks out of a palm.
#[derive(Debug, Clone)]
struct Stick {
    tip: Vec3,
    web: Vec3,
    middle: Vec3,
    high: Vec3,
    long: f32,
    thick: f32,
}

impl Stick {
    fn finger(&self, digit: usize) -> Finger {
        let into = (self.web - self.middle).normalize_or_zero();
        let knuckle = self.web + into * self.long * HIDDEN;
        let line = [knuckle, self.web, self.high, self.middle, self.tip];
        let line = [line[0], line[1], line[3], line[4]];
        let limb = Limb { parent: None, line: line.to_vec(), radius: vec![self.thick; 4] };
        let bends = if digit == 0 { THUMB_BENDS } else { BENDS };
        Finger { digit, at: [knuckle, limb.along(bends[0]), limb.along(bends[1]), self.tip] }
    }
}

//! Regions of the skin that do not move like the skin beside them, in a model that is made in one piece.
//!
//! Whoever rigs the model draws strokes over its pictures. From them each region grows over the
//! surface until it meets another one; a change of colour makes the way longer, so borders settle on
//! seams of the clothes. A region can get chains of bones, drawn in the same way.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet, VecDeque};

use anyhow::{Context, Result, bail};
use glam::Vec3;
use rayon::prelude::*;

use crate::bind::{Skin, line_distance};
use crate::draw::{Frame, Painter};
use crate::file::{Region, RigFile, Side, Soft, Stroke};
use crate::joints::{Bone, result_name};
use crate::model::{Model, bounds};
use crate::volume::Volume;

pub const BODY: &str = "body";
const NONE: u8 = u8::MAX;
/// So much difference of colour, of 255, makes a way twice as long.
const COLOR: f32 = 12.0;
/// How far from its root a region still belongs to what it hangs on, in parts of the height.
const FADE: f32 = 0.05;
/// How far around its root a region without chains is joined to the body, in parts of the height.
const JOINT: f32 = 0.08;

/// A chain that goes so much nearer or farther between two of its places is on two layers.
const JUMP: f32 = 0.1;
/// A stroke that suddenly is so much nearer or farther has left its part, in parts of the height.
const LAYER: f32 = 0.03;

/// How a region is attached and moved. Kept beside the regions of the file, in their order.
struct Own {
    /// Bones that hold it, as places in the skeleton.
    on: Vec<u16>,
    root: Option<Root>,
    weave: Option<Weave>,
}

/// A line over a picture, which goes through the whole depth of the body.
struct Root {
    toward: Vec3,
    line: Vec<Vec3>,
}

impl Root {
    fn new(stroke: &Stroke, model: &Model) -> Result<Self> {
        check_stroke(stroke)?;
        let line = along(&stroke.at, 0.5).into_iter().map(|at| stroke.from.place(at, model.height)).collect();
        Ok(Self { toward: stroke.from.axes()[2], line })
    }

    fn distance(&self, p: Vec3) -> f32 {
        let flat = p - self.toward * p.dot(self.toward);
        self.line.iter().map(|l| l.distance(flat)).fold(f32::INFINITY, f32::min)
    }
}

/// Chains of bones over a region.
struct Weave {
    chains: Vec<Vec<Vec3>>,
    /// Length of a bone, for each chain.
    step: Vec<f32>,
    /// How far from its start the region gradually lets go of what holds it.
    fade: f32,
}

/// Where a point is on one of the chains.
struct Spot {
    chain: usize,
    share: f32,
    /// Counted in bones from the start.
    row: f32,
}

pub struct Regions {
    /// Region of each point of the model, in the order of its surfaces.
    pub of_point: Vec<u8>,
    of_cube: Vec<u8>,
    own: Vec<Own>,
    pub body: u8,
    pub notes: Vec<String>,
}

impl Regions {
    /// None when the file names no regions. `bones` is the skeleton of the joints alone.
    pub fn new(
        file: &RigFile,
        model: &Model,
        volume: &Volume,
        painter: &Painter,
        bones: &[Bone],
    ) -> Result<Option<Self>> {
        if file.regions.is_empty() {
            return Ok(None);
        }
        let body = validate(file)?;
        let mut notes = Vec::new();
        let mut eye = Eye::new(model);
        let mut seeds: Vec<(usize, u8)> = Vec::new();
        let mut slips: Vec<(f32, String)> = Vec::new();
        for (r, region) in file.regions.iter().enumerate() {
            for stroke in &region.paint {
                let (hits, slip) = eye.see(stroke)?;
                let start = stroke.at[0];
                let who = format!("{}: the stroke from the {} at {start:?}", region.name, name(stroke.from));
                if hits.is_empty() {
                    notes.push(format!("{who} misses the model"));
                } else if let Some((slip, painted)) = slip {
                    let [left, forward, up] = model.percent(eye.points[slip]).map(f64::round);
                    let share = painted * 100.0;
                    let text = format!("{who} paints {share:.0}%, passes over left {left} forward {forward} up {up}");
                    slips.push((painted, text));
                }
                seeds.extend(hits.into_iter().map(|p| (p, r as u8)));
            }
            if !seeds.iter().any(|s| s.1 == r as u8) {
                bail!("region {}: none of its strokes touches the model", region.name);
            }
        }
        if !slips.is_empty() {
            // The one that paints least most likely starts on the wrong part.
            slips.sort_by(|a, b| a.0.total_cmp(&b.0));
            notes.push(
                "these strokes paint less than half of their length, because the rest lies nearer or farther than \
                 their start. That is fine for strands of hair, and wrong when the start is on another part:"
                    .into(),
            );
            notes.extend(slips.into_iter().map(|s| s.1));
        }
        let skin = Skin::new(model);
        let mut of_point = grow(model, &skin, &painter.colors(), &seeds);
        let of_cube = cubes(model, volume, &mut of_point);

        let mut own = Vec::new();
        for (r, region) in file.regions.iter().enumerate() {
            let on = region.on.iter().map(|joint| bone(file, bones, joint, &region.name)).collect::<Result<_>>()?;
            let weave = match region.chains.as_slice() {
                [] => None,
                _ => Some(weave(region, r as u8, model, volume, &of_cube, &mut notes)?),
            };
            let root = region.root.as_ref().map(|stroke| Root::new(stroke, model)).transpose()?;
            own.push(Own { on, root, weave });
        }
        Ok(Some(Self { of_point, of_cube, own, body, notes }))
    }

    /// Lines of the chains, to be drawn.
    pub fn lines(&self) -> Vec<(Vec3, Vec3)> {
        let chains = self.own.iter().filter_map(|o| o.weave.as_ref()).flat_map(|w| &w.chains);
        chains.flat_map(|c| c.windows(2).map(|w| (w[0], w[1]))).collect()
    }

    /// One line about each region, in the order of the file.
    pub fn describe(&self, file: &RigFile, height: f32) -> Vec<String> {
        let count = |r: usize| self.of_point.iter().filter(|p| **p == r as u8).count();
        let about = |(r, region): (usize, &Region)| {
            let share = count(r) as f32 / self.of_point.len().max(1) as f32 * 100.0;
            let mut out = format!("{:<13} {share:>5.1}% of the points", region.name);
            if let Some(weave) = &self.own[r].weave {
                let long = weave.step.iter().zip(&weave.chains).map(|(s, c)| s * c.len() as f32 / height * 100.0);
                let long: Vec<String> = long.map(|l| format!("{l:.0}")).collect();
                out.push_str(&format!(", {} chain(s), long {}", weave.chains.len(), long.join(" ")));
            }
            out
        };
        file.regions.iter().enumerate().map(about).collect()
    }

    /// Between which regions triangles are left out, and how many, the most first.
    pub fn parted(&self, file: &RigFile, model: &Model, cut: &[Vec<bool>]) -> Vec<String> {
        let mut pairs: HashMap<(u8, u8), usize> = HashMap::new();
        let mut base = 0;
        for (part, cut) in model.parts.iter().zip(cut) {
            for (t, _) in part.triangles.iter().zip(cut).filter(|(_, cut)| **cut) {
                let of = t.map(|i| self.of_point[base + i as usize]);
                let (low, high) = (of[0].min(of[1]).min(of[2]), of[0].max(of[1]).max(of[2]));
                *pairs.entry((low, high)).or_default() += 1;
            }
            base += part.points.len();
        }
        let mut pairs: Vec<_> = pairs.into_iter().collect();
        pairs.sort_by_key(|(pair, count)| (Reverse(*count), *pair));
        let name = |r: u8| &file.regions[r as usize].name;
        pairs.into_iter().map(|((a, b), count)| format!("{} and {} {count}", name(a), name(b))).collect()
    }

    fn woven(&self, r: u8) -> bool {
        self.own.get(r as usize).is_some_and(|o| o.weave.is_some())
    }

    /// Whether two regions without chains are one body at a place.
    fn joined(&self, a: u8, b: u8, at: Vec3, height: f32) -> bool {
        if a == b {
            return true;
        }
        let other = if a == self.body {
            b
        } else if b == self.body {
            a
        } else {
            return false;
        };
        self.own[other as usize].root.as_ref().is_none_or(|root| root.distance(at) < height * JOINT)
    }

    /// Whether heat may pass between two cubes. `bones` are the bones whose lines go through them:
    /// a bone is often hidden in a sleeve and still has to warm the hand.
    pub fn passes(&self, volume: &Volume, height: f32, a: (usize, Option<u16>), b: (usize, Option<u16>)) -> bool {
        let takes =
            |bone: u16, r: u8| r == self.body || r != NONE && !self.woven(r) && self.own[r as usize].on.contains(&bone);
        let (left, right) = (self.of_cube[a.0], self.of_cube[b.0]);
        match (a.1, b.1) {
            (Some(_), Some(_)) => true,
            (Some(bone), None) => takes(bone, right),
            (None, Some(bone)) => takes(bone, left),
            (None, None) => {
                left != NONE
                    && right != NONE
                    && !self.woven(left)
                    && !self.woven(right)
                    && (left == right || self.joined(left, right, volume.center(volume.at(a.0)), height))
            }
        }
    }

    /// Whether the skin of a point may feel the heat of a cube.
    pub fn feels(&self, point: usize, cube: usize, bone: Option<u16>) -> bool {
        let own = self.of_point[point];
        match bone {
            Some(bone) => own == self.body || !self.woven(own) && self.own[own as usize].on.contains(&bone),
            None => self.of_cube[cube] == own && !self.woven(own),
        }
    }

    pub fn is_woven(&self, point: usize) -> bool {
        self.woven(self.of_point[point])
    }

    /// The bones that may move a point, when not all of them.
    pub fn only(&self, point: usize) -> Option<&[u16]> {
        let own = self.of_point[point];
        (own != self.body).then(|| self.own[own as usize].on.as_slice())
    }

    /// Adds the chains and the soft places to the skeleton. Their bones hold no heat.
    pub fn bones(&self, file: &RigFile, bones: &mut Vec<Bone>) {
        for (region, own) in file.regions.iter().zip(&self.own) {
            for (c, chain) in own.weave.iter().flat_map(|w| &w.chains).enumerate() {
                let mut parent = own.on[0] as usize;
                for (i, at) in chain.iter().enumerate() {
                    let name = format!("{}_{}_{}", region.name, c + 1, i + 1);
                    bones.push(Bone { name, parent: Some(parent), at: *at, lines: Vec::new() });
                    parent = bones.len() - 1;
                }
            }
        }
    }

    /// Gives the skin of the chains to their bones. `weights` has a list of points for every bone.
    pub fn hang(&self, file: &RigFile, bones: &[Bone], points: &[Vec3], weights: &mut [Vec<f32>]) {
        for (r, (region, own)) in file.regions.iter().zip(&self.own).enumerate() {
            let Some(weave) = &own.weave else { continue };
            let first = bones.iter().position(|b| b.name == format!("{}_1_1", region.name)).unwrap_or(0);
            let count = weave.chains[0].len();
            let loose = region.loose.unwrap_or(1.0).clamp(0.0, 1.0) as f32;
            let mine: Vec<usize> = (0..points.len()).filter(|i| self.of_point[*i] == r as u8).collect();
            let shares: Vec<Vec<(usize, f32)>> = mine
                .par_iter()
                .map(|i| {
                    let spots = weave.sample(points[*i]);
                    let own_share = loose * smooth(weave.way(&spots) / weave.fade);
                    let mut out = hold(bones, &own.on, points[*i], 1.0 - own_share);
                    for spot in spots {
                        // Bone k moves what is between k and k + 1, and the borders are soft.
                        let at = (spot.row - 0.5).clamp(0.0, count as f32 - 1.0);
                        let low = at.floor() as usize;
                        for (k, w) in [(low, 1.0 - at.fract()), ((low + 1).min(count - 1), at.fract())] {
                            out.push((first + spot.chain * count + k, own_share * spot.share * w));
                        }
                    }
                    out
                })
                .collect();
            weights.iter_mut().for_each(|w| mine.iter().for_each(|i| w[*i] = 0.0));
            for (i, shares) in mine.iter().zip(shares) {
                shares.into_iter().for_each(|(b, w)| weights[b][*i] += w);
            }
        }
    }

    /// Whether the skin is one across an edge between two regions, and not only stuck together.
    pub fn grown_together(&self, points: &[Vec3], a: usize, b: usize, height: f32) -> bool {
        let (left, right) = (self.of_point[a], self.of_point[b]);
        match (self.woven(left), self.woven(right)) {
            _ if left == right => true,
            (true, true) => false,
            (false, false) => self.joined(left, right, points[a], height),
            (one, _) => {
                let (r, at) = if one { (left, points[a]) } else { (right, points[b]) };
                let weave = self.own[r as usize].weave.as_ref().expect("it is woven");
                weave.way(&weave.sample(at)) < weave.fade
            }
        }
    }
}

impl Weave {
    /// Which chains a point follows, the nearest most of all.
    fn sample(&self, p: Vec3) -> Vec<Spot> {
        let on = |(chain, (joints, step)): (usize, (&Vec<Vec3>, &f32))| {
            // The last bone goes on for as long as the others.
            let last = joints[joints.len() - 1];
            let tip = last + (last - joints[joints.len() - 2]).normalize_or(Vec3::NEG_Y) * *step;
            let ends = joints.iter().skip(1).chain([&tip]);
            let mut best = (f32::INFINITY, 0.0);
            for (k, (a, b)) in joints.iter().zip(ends).enumerate() {
                let along = *b - *a;
                let t = ((p - *a).dot(along) / along.length_squared().max(1e-12)).clamp(0.0, 1.0);
                let far = p.distance(*a + along * t);
                if far < best.0 {
                    best = (far, k as f32 + t);
                }
            }
            Spot { chain, share: best.0.max(self.fade * 0.1).powi(-4), row: best.1 }
        };
        let mut spots: Vec<Spot> = self.chains.iter().zip(&self.step).enumerate().map(on).collect();
        let sum: f32 = spots.iter().map(|s| s.share).sum();
        spots.iter_mut().for_each(|s| s.share /= sum);
        spots
    }

    /// How far a point is from the start of the chains.
    fn way(&self, spots: &[Spot]) -> f32 {
        spots.iter().map(|s| s.share * s.row * self.step[s.chain]).sum()
    }
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Shares `amount` between bones, the nearest first.
fn hold(bones: &[Bone], on: &[u16], p: Vec3, amount: f32) -> Vec<(usize, f32)> {
    let near = |b: &u16| {
        let lines = bones[*b as usize].lines.iter().map(|l| line_distance(p, *l));
        1.0 / f64::from(lines.fold(f32::INFINITY, f32::min).max(1e-5)).powi(6)
    };
    let all: Vec<f64> = on.iter().map(near).collect();
    let sum: f64 = all.iter().sum();
    if sum <= 0.0 {
        return vec![(on[0] as usize, amount)];
    }
    on.iter().zip(all).map(|(b, w)| (*b as usize, (w / sum) as f32 * amount)).collect()
}

/// Checks what the file says about regions. Returns which one is the body.
fn validate(file: &RigFile) -> Result<u8> {
    if file.regions.len() > 100 {
        bail!("{} regions are too many", file.regions.len());
    }
    for region in &file.regions {
        let name = &region.name;
        if region.paint.is_empty() {
            bail!("region {name}: paint is empty, draw at least one stroke over it");
        }
        if name == BODY {
            if !region.chains.is_empty() || !region.on.is_empty() || region.root.is_some() {
                bail!("region body is moved by all joints: it has only a name and paint");
            }
            continue;
        }
        if region.on.is_empty() {
            bail!("region {name}: on must name the joint that holds it");
        }
        if region.chains.is_empty() {
            continue;
        }
        if region.root.is_some() {
            bail!("region {name}: root is for a part without chains, a chain starts where it is attached");
        }
        if region.chains.iter().any(|c| c.at.len() < 2) {
            bail!("region {name}: draw each chain as a line, from where it is attached to its tip");
        }
        if region.chains.len() > 24 || !(2..=24).contains(&region.bones.unwrap_or(4)) {
            bail!("region {name}: use up to 24 chains, of 2 to 24 bones each");
        }
    }
    let body = file.regions.iter().position(|r| r.name == BODY);
    body.map(|b| b as u8).context(
        "there is no region named body: paint what the joints move, or the other regions would take all of the skin",
    )
}

/// Names of regions and soft places become names of bones.
pub fn check_names(file: &RigFile, bones: &[Bone]) -> Result<()> {
    let mut seen: HashSet<&str> = HashSet::new();
    let names = file.regions.iter().map(|r| &r.name).chain(file.soft.iter().map(|s| &s.name));
    for name in names {
        if name.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || c == '_') {
            bail!("\"{name}\" cannot be a name: use letters, digits and _");
        }
        let taken = file.joints.contains_key(name) || bones.iter().any(|b| b.name == *name);
        if !seen.insert(name) || taken {
            bail!("the name {name} is used twice");
        }
    }
    Ok(())
}

pub fn bone(file: &RigFile, bones: &[Bone], joint: &str, who: &str) -> Result<u16> {
    let name = result_name(file, joint);
    let found = bones.iter().position(|b| b.name == name).map(|b| b as u16);
    found.with_context(|| format!("{who}: on names {joint}, which is not a joint of this file"))
}

fn name(side: Side) -> &'static str {
    match side {
        Side::Front => "front",
        Side::Back => "back",
        Side::Left => "left",
        Side::Right => "right",
        Side::Top => "top",
        Side::Bottom => "bottom",
    }
}

fn check_stroke(stroke: &Stroke) -> Result<()> {
    let bad = |v: &f64| !v.is_finite() || v.abs() > 1000.0;
    if stroke.at.is_empty() || stroke.at.iter().flatten().chain(stroke.cut.iter()).any(bad) {
        bail!("a stroke needs places such as at = [[0, 90], [2, 60]]");
    }
    Ok(())
}

/// Finds the skin that is seen at a place of a picture.
struct Eye<'a> {
    model: &'a Model,
    points: Vec<Vec3>,
    seen: HashMap<(Side, u64), Vec<u32>>,
}

/// Pixels of the pictures that strokes are looked up in.
const FINE: usize = 1400;

impl<'a> Eye<'a> {
    fn new(model: &'a Model) -> Self {
        let points = model.parts.iter().flat_map(|p| p.points.iter().copied()).collect();
        Self { model, points, seen: HashMap::new() }
    }

    fn frame(&self, side: Side) -> Frame {
        let (low, high) = bounds(self.points.iter());
        Frame { axes: side.axes(), center: (low + high) / 2.0, size: (high - low).max_element() * 1.02 }
    }

    /// The points of the skin under a stroke. It stays on the layer where it starts: where something else
    /// comes in front, or the part ends and one behind it shows, nothing is painted. Also returns a point
    /// that was passed over, if most were.
    fn see(&mut self, stroke: &Stroke) -> Result<(Vec<usize>, Option<Slip>)> {
        check_stroke(stroke)?;
        let frame = self.frame(stroke.from);
        let key = (stroke.from, stroke.cut.map_or(u64::MAX, f64::to_bits));
        if !self.seen.contains_key(&key) {
            let seen = self.draw(&frame, stroke.from.limit(stroke.cut, self.model, &frame));
            self.seen.insert(key, seen);
        }
        let seen = &self.seen[&key];
        let (mut out, mut passed) = (Vec::new(), Vec::new());
        let mut nearest: Option<(usize, usize)> = None;
        for place in along(&stroke.at, 0.1) {
            let [x, y, _] = frame.at(stroke.from.place(place, self.model.height));
            let [x, y] = [x, y].map(|v| (v * FINE as f64).floor());
            let inside = |v: f64| (0.0..FINE as f64).contains(&v);
            if inside(x) && inside(y) {
                let hit = seen[y as usize * FINE + x as usize];
                if hit != u32::MAX && out.last() != Some(&(hit as usize)) {
                    let jump = |last: &usize| (self.points[*last] - self.points[hit as usize]).dot(frame.axes[2]).abs();
                    if out.last().is_some_and(|last| jump(last) > self.model.height * LAYER) {
                        passed.push(hit as usize);
                    } else {
                        out.push(hit as usize);
                    }
                }
                // Hair is full of gaps, and a stroke that lies in one means the lock beside it.
                let wide = (0.015 * f64::from(self.model.height / frame.size) * FINE as f64) as i64;
                for (dx, dy) in (-wide..=wide).flat_map(|x| (-wide..=wide).map(move |y| (x, y))) {
                    if hit != u32::MAX || !out.is_empty() {
                        break;
                    }
                    let (x, y, far) = (x as i64 + dx, y as i64 + dy, (dx * dx + dy * dy) as usize);
                    let inside = |v: i64| (0..FINE as i64).contains(&v);
                    if inside(x) && inside(y) && nearest.is_none_or(|n| far < n.0) {
                        let hit = seen[y as usize * FINE + x as usize];
                        nearest = if hit == u32::MAX { nearest } else { Some((far, hit as usize)) };
                    }
                }
            }
        }
        if out.is_empty() {
            out.extend(nearest.map(|n| n.1));
        }
        let painted = out.len() as f32 / (out.len() + passed.len()).max(1) as f32;
        let slip = passed.get(passed.len() / 2).filter(|_| painted < 0.5).map(|p| (*p, painted));
        Ok((out, slip))
    }

    fn draw(&self, frame: &Frame, limit: f64) -> Vec<u32> {
        let mut depth = vec![f64::NEG_INFINITY; FINE * FINE];
        let mut seen = vec![u32::MAX; FINE * FINE];
        let mut base = 0;
        for part in &self.model.parts {
            for t in &part.triangles {
                let corners = t.map(|i| frame.at(part.points[i as usize]));
                animwright_view::fill(corners, FINE, |i, z, w| {
                    if z > depth[i] && z <= limit {
                        depth[i] = z;
                        let nearest = (0..3).max_by(|a, b| w[*a].total_cmp(&w[*b])).unwrap_or(0);
                        seen[i] = base + t[nearest];
                    }
                });
            }
            base += part.points.len() as u32;
        }
        seen
    }
}

/// A point that a stroke passes over without painting it, and the share of the stroke that does paint.
type Slip = (usize, f32);

/// A queue that gives the shortest way first.
type Queue<T> = BinaryHeap<Reverse<(Way, T)>>;

#[derive(PartialEq, Clone, Copy)]
struct Way(f32);
impl Eq for Way {}
impl PartialOrd for Way {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Way {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.0.total_cmp(&other.0)
    }
}

/// Grows all regions at once along the surface. Pieces that no region reaches stay without one.
fn grow(model: &Model, skin: &Skin, colors: &[[f32; 3]], seeds: &[(usize, u8)]) -> Vec<u8> {
    let points: Vec<Vec3> = model.parts.iter().flat_map(|p| p.points.iter().copied()).collect();
    let beside = skin.beside();
    let mut label = vec![NONE; points.len()];
    let mut way = vec![f32::INFINITY; points.len()];
    let mut open: Queue<(u32, u8)> = BinaryHeap::new();
    for (p, r) in seeds {
        let p = skin.first[*p];
        way[p] = 0.0;
        // A later stroke covers an earlier one.
        label[p] = *r;
        open.push(Reverse((Way(0.0), (p as u32, *r))));
    }
    while let Some(Reverse((Way(far), (p, r)))) = open.pop() {
        let p = p as usize;
        if far > way[p] || label[p] != r {
            continue;
        }
        for n in beside.of(p) {
            let n = *n as usize;
            let change: f32 = (0..3).map(|k| (colors[p][k] - colors[n][k]).powi(2)).sum::<f32>().sqrt();
            let next = far + points[p].distance(points[n]) * (1.0 + change / COLOR) + model.height * 1e-6;
            if next < way[n] {
                way[n] = next;
                label[n] = r;
                open.push(Reverse((Way(next), (n as u32, r))));
            }
        }
    }
    (0..points.len()).map(|i| label[skin.first[i]]).collect()
}

/// The region of every cube, inside the model and around it. Loose pieces take the region that is nearest.
fn cubes(model: &Model, volume: &Volume, of_point: &mut [u8]) -> Vec<u8> {
    let mut of_cube = vec![NONE; volume.solid.len()];
    // The region that covers most of a cube wins, without a list of all that are in it.
    let mut lead = vec![0u16; volume.solid.len()];
    let mut base = 0;
    for part in &model.parts {
        for t in &part.triangles {
            let own = t.map(|i| of_point[base + i as usize]);
            if own.contains(&NONE) {
                continue;
            }
            let [a, b, c] = t.map(|i| part.points[i as usize]);
            let longest = a.distance(b).max(a.distance(c)).max(b.distance(c));
            let steps = (longest / volume.cell * 2.0).ceil().max(1.0) as usize;
            for i in 0..=steps {
                for j in 0..=steps - i {
                    let (u, v) = (i as f32 / steps as f32, j as f32 / steps as f32);
                    let Some(cube) = volume.cube(a + (b - a) * u + (c - a) * v) else { continue };
                    let cube = volume.index(cube);
                    let near = if u > 0.5 { own[1] } else { own[if v > 0.5 { 2 } else { 0 }] };
                    if of_cube[cube] == near {
                        lead[cube] = lead[cube].saturating_add(1);
                    } else if lead[cube] == 0 {
                        (of_cube[cube], lead[cube]) = (near, 1);
                    } else {
                        lead[cube] -= 1;
                    }
                }
            }
        }
        base += part.points.len();
    }
    let mut open: VecDeque<usize> = (0..of_cube.len()).filter(|i| of_cube[*i] != NONE).collect();
    while let Some(i) = open.pop_front() {
        for (axis, stride) in volume.strides().into_iter().enumerate() {
            let c = volume.at(i)[axis];
            let next = [(c > 0).then(|| i - stride), (c + 1 < volume.size[axis]).then(|| i + stride)];
            for n in next.into_iter().flatten() {
                if of_cube[n] == NONE {
                    of_cube[n] = of_cube[i];
                    open.push_back(n);
                }
            }
        }
    }
    // A loose piece is not torn between regions: most of its points decide.
    let skin = Skin::new(model);
    let piece = skin.pieces();
    let points: Vec<Vec3> = model.parts.iter().flat_map(|p| p.points.iter().copied()).collect();
    let mut votes: HashMap<usize, HashMap<u8, usize>> = HashMap::new();
    let clamp = |p: Vec3| {
        let c = ((p - volume.origin) / volume.cell).floor();
        volume.index(std::array::from_fn(|k| (c[k].max(0.0) as usize).min(volume.size[k] - 1)))
    };
    for i in (0..points.len()).filter(|i| of_point[*i] == NONE) {
        *votes.entry(piece[i]).or_default().entry(of_cube[clamp(points[i])]).or_default() += 1;
    }
    for i in 0..points.len() {
        if of_point[i] == NONE
            && let Some(best) = votes[&piece[i]].iter().max_by_key(|(r, n)| (**n, Reverse(**r)))
        {
            of_point[i] = *best.0;
        }
    }
    of_cube
}

/// Lays the chains of a region through the middle of what is under their strokes.
fn weave(
    region: &Region,
    r: u8,
    model: &Model,
    volume: &Volume,
    of_cube: &[u8],
    notes: &mut Vec<String>,
) -> Result<Weave> {
    let count = region.bones.unwrap_or(4);
    let (mut chains, mut step) = (Vec::new(), Vec::new());
    for (c, stroke) in region.chains.iter().enumerate() {
        check_stroke(stroke)?;
        let mut line: Vec<Vec3> = Vec::new();
        for place in along(&stroke.at, 0.5) {
            line.extend(middle(stroke, place, r, model, volume, of_cube));
        }
        if line.len() < 2 {
            bail!("region {}: chain {} does not lie over it", region.name, c + 1);
        }
        let toward = stroke.from.axes()[2];
        let jump = |w: &&[Vec3]| (w[1] - w[0]).dot(toward).abs();
        if let Some(w) =
            line.windows(2).max_by(|a, b| jump(a).total_cmp(&jump(b))).filter(|w| jump(w) > model.height * JUMP)
        {
            let [left, forward, up] = model.percent(w[1]).map(f64::round);
            notes.push(format!(
                "{}: chain {} jumps to another layer at left {left} forward {forward} up {up}. Either something there \
                 has the wrong region, or draw it from another side or with `cut`",
                region.name,
                c + 1
            ));
        }
        // Folds and gaps between locks move the middle back and forth, which must not bend the bones.
        for _ in 0..line.len().min(12) {
            let old = line.clone();
            for i in 1..line.len() - 1 {
                line[i] = (old[i - 1] + old[i] * 2.0 + old[i + 1]) / 4.0;
            }
        }
        let long: f32 = line.windows(2).map(|w| w[0].distance(w[1])).sum();
        let one = long / count as f32;
        if one < model.height * 0.002 {
            bail!("region {}: chain {} is too short for {count} bones", region.name, c + 1);
        }
        let mut joints = vec![line[0]];
        let mut gone = 0.0;
        for pair in line.windows(2) {
            let far = pair[0].distance(pair[1]);
            while joints.len() < count && gone + far >= one * joints.len() as f32 {
                joints.push(pair[0].lerp(pair[1], (one * joints.len() as f32 - gone) / far.max(1e-9)));
            }
            gone += far;
        }
        chains.push(joints);
        step.push(one);
    }
    let shortest = step.iter().copied().fold(f32::INFINITY, f32::min);
    Ok(Weave { chains, step, fade: (shortest * 0.6).min(model.height * FADE) })
}

/// Places along a stroke, `step` percent apart.
fn along(at: &[[f64; 2]], step: f64) -> Vec<[f64; 2]> {
    let mut out = vec![at[0]];
    for pair in at.windows(2) {
        let [a, b] = [pair[0], pair[1]];
        let steps = ((b[0] - a[0]).hypot(b[1] - a[1]) / step).ceil().max(1.0) as usize;
        let t = (1..=steps).map(|i| i as f64 / steps as f64);
        out.extend(t.map(|t| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]));
    }
    out
}

/// The middle of the first layer of a region under a place of a picture. What covers it does not matter.
fn middle(stroke: &Stroke, at: [f64; 2], r: u8, model: &Model, volume: &Volume, of_cube: &[u8]) -> Option<Vec3> {
    let toward = stroke.from.axes()[2];
    let axis = toward.abs().max_position();
    let mut p = stroke.from.place(at, model.height);
    p[axis] = volume.origin[axis] + volume.cell * 0.5;
    let start = volume.cube(p)?;
    let limit = stroke.cut.map_or(f32::INFINITY, |c| c as f32 / 100.0 * model.height * toward[axis]);
    let (mut first, mut last) = (None, 0.0);
    for i in 0..volume.size[axis] {
        let mut c = start;
        c[axis] = if toward[axis] > 0.0 { volume.size[axis] - 1 - i } else { i };
        let depth = volume.center(c)[axis];
        if depth * toward[axis] > limit {
            continue;
        }
        let cube = volume.index(c);
        let inside = of_cube[cube] == r && volume.solid[cube];
        match (inside, first) {
            (true, None) => (first, last) = (Some(depth), depth),
            (true, Some(_)) => last = depth,
            (false, Some(_)) => break,
            (false, None) => {}
        }
    }
    p[axis] = (first? + last) / 2.0;
    Some(p)
}

/// Adds the bones of soft places, and gives them their share of the skin.
pub fn soften(
    file: &RigFile,
    model: &Model,
    regions: Option<&Regions>,
    bones: &[Bone],
    points: &[Vec3],
    weights: &mut [Vec<f32>],
) -> Result<()> {
    for soft in &file.soft {
        let on = bone(file, bones, &soft.on, &soft.name)?;
        let own = bones.iter().position(|b| b.name == format!("{}_1", soft.name)).unwrap_or(0);
        let loose = soft.loose.unwrap_or(0.95).clamp(0.0, 1.0) as f32;
        let belongs = |i: usize| regions.is_none_or(|r| !r.is_woven(i) && r.only(i).is_none_or(|b| b.contains(&on)));
        let share: Vec<(usize, f32)> = (0..points.len())
            .into_par_iter()
            .filter(|i| belongs(*i))
            .map(|i| (i, soft_share(soft, model, points[i]) * loose))
            .filter(|s| s.1 > 0.0)
            .collect();
        weights.par_iter_mut().for_each(|w| share.iter().for_each(|(i, s)| w[*i] *= 1.0 - s));
        share.iter().for_each(|(i, s)| weights[own][*i] += s);
    }
    Ok(())
}

fn soft_share(soft: &Soft, model: &Model, p: Vec3) -> f32 {
    let from = p - model.place(soft.left, soft.forward, soft.up);
    let size = model.place(soft.size[0], soft.size[1], soft.size[2]);
    smooth((1.0 - (from / size).length()) / 0.85)
}

/// The bone of a soft place goes from inside the body out through the middle of its skin.
pub fn soft_bones(file: &RigFile, model: &Model, bones: &mut Vec<Bone>) -> Result<()> {
    for soft in &file.soft {
        if soft.size.iter().any(|s| !(*s > 0.0 && s.is_finite())) {
            bail!("soft {}: size must be above zero", soft.name);
        }
        let parent = bone(file, bones, &soft.on, &soft.name)? as usize;
        let mut out = Vec3::ZERO;
        for part in &model.parts {
            for t in &part.triangles {
                let [a, b, c] = t.map(|i| part.points[i as usize]);
                out += (b - a).cross(c - a) * soft_share(soft, model, (a + b + c) / 3.0);
            }
        }
        let center = model.place(soft.left, soft.forward, soft.up);
        if out == Vec3::ZERO {
            bail!("soft {}: there is no skin around its middle", soft.name);
        }
        let out = out.normalize_or(Vec3::Z);
        let reach = (out * model.place(soft.size[0], soft.size[1], soft.size[2])).length();
        for (i, by) in [-0.5, 0.5].into_iter().enumerate() {
            let name = format!("{}_{}", soft.name, i + 1);
            let parent = if i == 0 { parent } else { bones.len() - 1 };
            bones.push(Bone { name, parent: Some(parent), at: center + out * reach * by, lines: Vec::new() });
        }
    }
    Ok(())
}

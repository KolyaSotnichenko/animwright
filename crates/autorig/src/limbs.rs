//! Finds what sticks out of a body of any shape: legs, arms, tails, wings, horns.
//!
//! The way from the thickest place of the body to its farthest tip, kept in the
//! middle of what it passes through, is the first limb. What lies around it is
//! done, and the farthest tip of the rest gives the next one.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use glam::Vec3;

use crate::volume::Volume;

/// A limb is at least this long, in shares of the diagonal of the model.
const SHORT: f32 = 0.045;
/// No body has more limbs worth a bone, but fur and spikes have many tips.
const MOST: usize = 24;
/// How much dearer a step through empty space is. Parts of a model often hang in the air beside each other.
const GAP: f32 = 400.0;
/// The same for the distance from the lines, which should not grow much over a joint of a robot.
const AIR: f32 = 10.0;
/// How much nearer to the other lines a step along a limb leads at least.
const APART: f32 = 0.6;
/// The most that a limb is thick, in shares of the way from its tip.
const SLIM: f32 = 0.45;
/// How much thinner than a head its neck is at least.
const NECK: f32 = 0.85;

/// The middle line of one limb, from the line that it leaves to its tip.
#[derive(Debug, Clone)]
pub struct Limb {
    /// The limb that it grows from. The first one has none.
    pub parent: Option<usize>,
    pub line: Vec<Vec3>,
    /// Half of the thickness at every point of the line.
    pub radius: Vec<f32>,
}

impl Limb {
    pub fn tip(&self) -> Vec3 {
        self.line[self.line.len() - 1]
    }

    /// The place at a share of the length, from the root of the limb to its tip.
    pub fn along(&self, share: f32) -> Vec3 {
        let mut left = self.length() * share.clamp(0.0, 1.0);
        for pair in self.line.windows(2) {
            let step = pair[0].distance(pair[1]);
            if left <= step {
                return pair[0].lerp(pair[1], left / step.max(1e-9));
            }
            left -= step;
        }
        self.tip()
    }

    pub fn length(&self) -> f32 {
        self.line.windows(2).map(|p| p[0].distance(p[1])).sum()
    }
}

pub fn limbs(volume: &Volume, depth: &[f32]) -> Vec<Limb> {
    let Some(root) = (0..depth.len()).max_by(|a, b| depth[*a].total_cmp(&depth[*b])) else { return Vec::new() };
    let ways = Ways::new(volume, depth, root);
    let size = volume.diagonal() / volume.cell;
    let solid: Vec<usize> = (0..depth.len()).filter(|i| depth[*i] > 0.0).collect();

    // How far every cube is from the lines so far, on a way inside the body.
    let mut away = vec![f32::INFINITY; depth.len()];
    spread(volume, depth, &mut away, &[root]);
    let mut refused = vec![false; depth.len()];
    // Which limb passes through a cube.
    let mut owner = vec![usize::MAX; depth.len()];
    let mut limbs: Vec<Limb> = Vec::new();
    for _ in 0..MOST * 8 {
        let open = solid.iter().copied().filter(|i| !refused[*i]);
        let Some(tip) = open.max_by(|a, b| away[*a].total_cmp(&away[*b])) else { break };
        if away[tip] < SHORT * size || limbs.len() == MOST {
            break;
        }
        let mut path = vec![tip];
        let mut at = tip;
        while owner[at] == usize::MAX && at != root {
            at = ways.back[at];
            path.push(at);
        }
        path.reverse();
        let start = path[0];
        // The limb is judged by its outer part: how the way goes from its tip towards the lines so far.
        let way = |i: usize| ways.far[tip] - ways.far[i];
        let part = away[tip] * 0.6;
        let inner =
            path.iter().copied().filter(|i| way(*i) <= part).min_by(|a, b| way(*b).total_cmp(&way(*a))).unwrap_or(tip);
        // A wing, a cape and a skirt are one sheet: a way in it runs beside another one, while a leg leads
        // straight to the body.
        let beside = away[tip] - away[inner] < way(inner) * APART;
        // Under a mere bulge the body is as thick as the way is long, and it only gets thicker. A head has a neck.
        let thick = path.iter().any(|i| way(*i) <= part && way(*i) > part * 0.5 && depth[*i] > way(*i) * SLIM);
        let mut most = 0f32;
        let neck = path.iter().rev().any(|i| {
            most = most.max(depth[*i]);
            depth[*i] < most * NECK
        });
        let bulge = thick && !neck;
        let out = way(start) - depth[start];
        if !limbs.is_empty() && (beside || bulge || out < SHORT * size) {
            let reach = away[tip] * 0.5;
            let c = volume.center(volume.at(tip));
            let near = |i: &&usize| volume.center(volume.at(**i)).distance(c) < reach * volume.cell;
            solid.iter().filter(near).for_each(|i| refused[*i] = true);
            refused[tip] = true;
            continue;
        }
        let parent = Some(owner[start]).filter(|o| *o != usize::MAX);
        for i in path.iter().filter(|i| owner[**i] == usize::MAX).copied().collect::<Vec<_>>() {
            owner[i] = limbs.len();
        }
        spread(volume, depth, &mut away, &path);
        let line = smooth(path.iter().map(|i| volume.center(volume.at(*i))).collect());
        let radius = path.iter().map(|i| depth[*i] * volume.cell).collect();
        limbs.push(Limb { parent, line, radius });
    }
    limbs
}

/// The way from the tip of a limb to the root of the body, with the thickness (as a radius) at every point.
pub fn inwards(limbs: &[Limb], limb: usize) -> Vec<(Vec3, f32)> {
    let mut way: Vec<(Vec3, f32)> = Vec::new();
    let mut at = Some(limb);
    while let Some(limb) = at.map(|i| &limbs[i]) {
        // The next limb goes on where this one leaves it.
        let near = |p: Vec3| {
            let by = |i: &usize| limb.line[*i].distance_squared(p);
            (0..limb.line.len()).min_by(|a, b| by(a).total_cmp(&by(b))).unwrap()
        };
        let from = way.last().map_or(limb.line.len(), |last| near(last.0));
        way.extend((0..from).rev().map(|i| (limb.line[i], limb.radius[i])));
        at = limb.parent;
    }
    way
}

/// The 26 steps to the cubes around one, with their lengths.
fn around() -> impl Iterator<Item = ([i32; 3], f32)> {
    (0..27)
        .map(|i| [i % 3 - 1, i / 3 % 3 - 1, i / 9 - 1])
        .filter(|s| *s != [0, 0, 0])
        .map(|s| (s, (s.iter().map(|v| v * v).sum::<i32>() as f32).sqrt()))
}

fn beside(volume: &Volume, c: [usize; 3], step: [i32; 3]) -> Option<usize> {
    let mut next = [0; 3];
    for k in 0..3 {
        next[k] = c[k].checked_add_signed(step[k] as isize).filter(|v| *v < volume.size[k])?;
    }
    Some(volume.index(next))
}

/// Brings the distances up to date after a new line. Most stay as they are, so this gets quicker with every line.
fn spread(volume: &Volume, depth: &[f32], away: &mut [f32], line: &[usize]) {
    let around: Vec<_> = around().collect();
    let mut open = BinaryHeap::new();
    for i in line {
        away[*i] = 0.0;
        open.push(Reverse((Order(0.0), *i)));
    }
    let mut left = depth.iter().zip(away.iter()).filter(|(d, a)| **d > 0.0 && a.is_infinite()).count();
    while let Some(Reverse((Order(so_far), i))) = open.pop() {
        if so_far > away[i] {
            continue;
        }
        let c = volume.at(i);
        for (step, length) in &around {
            let Some(to) = beside(volume, c, *step) else { continue };
            // Only the first line looks for parts that hang in the air, while there are some.
            if depth[to] == 0.0 && left == 0 {
                continue;
            }
            let sum = so_far + if depth[to] > 0.0 { *length } else { length * AIR };
            if sum < away[to] {
                left -= usize::from(away[to].is_infinite() && depth[to] > 0.0);
                away[to] = sum;
                open.push(Reverse((Order(sum), to)));
            }
        }
    }
}

/// The way through the cubes has corners, the limb has none.
fn smooth(mut line: Vec<Vec3>) -> Vec<Vec3> {
    for _ in 0..4 {
        let old = line.clone();
        for i in 1..line.len().saturating_sub(1) {
            line[i] = (old[i - 1] + old[i] * 2.0 + old[i + 1]) / 4.0;
        }
    }
    line
}

/// Distance of every solid cube from the skin, in cubes. Zero outside.
pub fn depth(volume: &Volume) -> Vec<f32> {
    let far = 1e12f32;
    let mut out: Vec<f32> = volume.solid.iter().map(|s| if *s { far } else { 0.0 }).collect();
    let strides = volume.strides();
    // The squared distance, one axis after the other (Felzenszwalb and Huttenlocher).
    for axis in 0..3 {
        let n = volume.size[axis];
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        let mut line = vec![0f32; n];
        let mut place = vec![0usize; n];
        let mut border = vec![0f32; n + 1];
        for i in 0..volume.size[u] {
            for j in 0..volume.size[v] {
                let start = i * strides[u] + j * strides[v];
                (0..n).for_each(|k| line[k] = out[start + k * strides[axis]]);
                let mut last = 0;
                place[0] = 0;
                (border[0], border[1]) = (f32::NEG_INFINITY, f32::INFINITY);
                for q in 1..n {
                    let meet = |p: usize| {
                        ((line[q] + (q * q) as f32) - (line[p] + (p * p) as f32)) / (2.0 * (q as f32 - p as f32))
                    };
                    let mut s = meet(place[last]);
                    while s <= border[last] {
                        last -= 1;
                        s = meet(place[last]);
                    }
                    last += 1;
                    place[last] = q;
                    (border[last], border[last + 1]) = (s, f32::INFINITY);
                }
                last = 0;
                for q in 0..n {
                    while border[last + 1] < q as f32 {
                        last += 1;
                    }
                    let away = q as f32 - place[last] as f32;
                    out[start + q * strides[axis]] = away * away + line[place[last]];
                }
            }
        }
    }
    out.iter_mut().for_each(|d| *d = d.sqrt());
    out
}

/// The way from every cube to the root that stays in the middle of the body.
struct Ways {
    back: Vec<usize>,
    /// Length of the way, in cubes.
    far: Vec<f32>,
}

impl Ways {
    fn new(volume: &Volume, depth: &[f32], root: usize) -> Self {
        let count = depth.len();
        let mut cost = vec![f32::INFINITY; count];
        let mut ways = Self { back: vec![root; count], far: vec![0.0; count] };
        cost[root] = 0.0;
        let mut open = BinaryHeap::from([Reverse((Order(0.0), root))]);
        let around: Vec<_> = around().collect();
        // The empty space around the body is large and needs no ways.
        let mut left = depth.iter().filter(|d| **d > 0.0).count();
        while let Some(Reverse((Order(so_far), i))) = open.pop() {
            if so_far > cost[i] {
                continue;
            }
            left -= usize::from(depth[i] > 0.0);
            if left == 0 {
                break;
            }
            let c = volume.at(i);
            for (step, length) in &around {
                let Some(to) = beside(volume, c, *step) else { continue };
                let price = if depth[to] > 0.0 { 1.0 / (depth[to] * depth[to]) } else { GAP };
                let sum = so_far + price * length;
                if sum < cost[to] {
                    cost[to] = sum;
                    ways.back[to] = i;
                    ways.far[to] = ways.far[i] + length;
                    open.push(Reverse((Order(sum), to)));
                }
            }
        }
        ways
    }
}

#[derive(PartialEq)]
struct Order(f32);

impl Eq for Order {}

impl PartialOrd for Order {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Order {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.0.total_cmp(&other.0)
    }
}

//! Decides which bones move each point of the surface.
//!
//! Every bone is a warm wire inside the solid body and the others are cold.
//! Where the heat settles is how much the bone moves that place. Heat travels
//! through the body only, so a hand beside a leg does not pull on it.

use std::sync::atomic::{AtomicUsize, Ordering};

use crate::dress::Dress;
use animwright_core::shell::Layers;
use anyhow::Result;
use glam::Vec3;
use rayon::prelude::*;

use crate::file::{Kind, RigFile};
use crate::fingers::{self, Hands};
use crate::joints::Bone;
use crate::model::Model;
use crate::region::{Regions, soften};
use crate::volume::Volume;

/// Up to four bones of one point. The weights add up to one.
pub type Weights = [(u16, f32); 4];

const ROUNDS: usize = 220;
/// How far the borders between bones are evened out, in parts of the height.
pub const BLUR: f32 = 0.014;
/// How far above the hip sockets the legs still move the skin, in parts of the height.
const BELT: f32 = 0.05;
const NOBODY: u16 = u16::MAX;

pub struct Binding {
    /// Weights for every point of every surface of the model, in order.
    pub weights: Vec<Vec<Weights>>,
    /// Triangles that only stick two parts together which now move apart. Empty when there are none.
    pub cut: Cut,
}

/// For every surface and each of its triangles, whether it is left out.
pub type Cut = Vec<Vec<bool>>;

pub fn bind(
    file: &RigFile,
    model: &Model,
    volume: &Volume,
    bones: &[Bone],
    regions: Option<&Regions>,
    (hands, layers): (&Hands, &Layers),
    progress: &(dyn Fn(f32) + Sync),
) -> Result<Binding> {
    let points: Vec<Vec3> = model.parts.iter().flat_map(|p| p.points.iter().copied()).collect();
    let done = AtomicUsize::new(0);
    let count = bones.iter().filter(|b| !b.lines.is_empty()).count().max(1);
    let one_more = || progress((done.fetch_add(1, Ordering::Relaxed) + 1) as f32 / (count + 1) as f32);
    let mut skin = Skin::new(model);
    skin.sew(model, |name| file.rigid.contains_key(name));
    let gate = Gate {
        passes: &|a, b| regions.is_none_or(|r| r.passes(volume, model.height, a, b)),
        feels: &|point, cube| regions.is_none_or(|r| r.feels(point, cube.0, cube.1)),
    };
    let (names, mut heat) = warm(volume, bones, model.height * BLUR, &points, &gate, &one_more);
    if file.kind == Kind::Biped {
        free_the_belt(model.height, bones, &points, &names, &mut heat);
        keep_the_trunk(volume, bones, &points, &names, &mut heat);
    }
    if let Some(regions) = regions {
        stay_inside(regions, bones, &points, &names, &mut heat);
    }
    // From here on every bone has its list, in the order of the skeleton.
    let mut by_bone = vec![Vec::new(); bones.len()];
    names.iter().zip(heat).for_each(|(b, h)| by_bone[*b as usize] = h);
    by_bone.iter_mut().filter(|h| h.is_empty()).for_each(|h| *h = vec![0.0; points.len()]);
    if let Some(regions) = regions {
        regions.hang(file, bones, &points, &mut by_bone);
        knit(regions, model.height, &skin, &points, &mut by_bone);
    }
    fingers::share(hands, bones, &points, &mut by_bone);
    soften(file, model, regions, bones, &points, &mut by_bone)?;
    let finish = |by_bone: &[Vec<f32>], follows: &[bool]| {
        let mut weights: Vec<Weights> = (0..points.len())
            .into_par_iter()
            .map(|i| strongest(by_bone.iter().enumerate().map(|(b, at)| (b as u16, at[skin.first[i]]))))
            .collect();
        stiffen(file, model, bones, &skin, regions, follows, &mut weights);
        weights
    };
    let split = |weights: &[Weights]| -> Vec<Vec<Weights>> {
        let mut rest = weights;
        let own = |p: &crate::model::Surface| {
            let (own, after) = rest.split_at(p.points.len());
            rest = after;
            own.to_vec()
        };
        model.parts.iter().map(own).collect()
    };
    let plain = finish(&by_bone, &vec![false; points.len()]);
    let cut = regions.map(|r| welds(r, model, &points, &plain)).unwrap_or_default();
    let dress = Dress { file, model, bones, regions, layers, points: &points, first: &skin.first, cut: &cut };
    let weights = dress.choose(by_bone, plain, &finish, &split);
    let weights = dress.finish(weights, &split);
    let weights = split(&weights);
    progress(1.0);
    Ok(Binding { weights, cut })
}

/// A cube and the bone that runs through it.
pub type Held = (usize, Option<u16>);

/// What keeps the heat of one part away from another.
pub struct Gate<'a> {
    /// Whether heat goes from one cube to the next.
    pub passes: &'a (dyn Fn(Held, Held) -> bool + Sync),
    /// Whether a point takes the heat of a cube beside it.
    pub feels: &'a (dyn Fn(usize, Held) -> bool + Sync),
}

/// How warm each bone that has lines makes every point, with the borders between them evened out over `blur`.
pub fn warm(
    volume: &Volume,
    bones: &[Bone],
    blur: f32,
    points: &[Vec3],
    gate: &Gate,
    one_more: &(dyn Fn() + Sync),
) -> (Vec<u16>, Vec<Vec<f32>>) {
    let mut volume_solid = volume.solid.clone();
    let mut owner = vec![NOBODY; volume_solid.len()];
    let step = volume.cell * 0.4;
    for (b, bone) in bones.iter().enumerate() {
        for (from, to) in &bone.lines {
            let steps = (from.distance(*to) / step).ceil().max(1.0) as usize;
            for i in 0..=steps {
                let t = i as f32 / steps as f32;
                // The end of a line is the next joint, which belongs to the next bone.
                // A joint marked far outside the body leads its bone to the border, and the walks
                // from cube to cube rely on nothing being there.
                if let Some(c) = volume.cube(from.lerp(*to, t)).filter(|c| volume.inner(*c)) {
                    let i = volume.index(c);
                    volume_solid[i] = true;
                    if owner[i] == NOBODY || t < 0.98 {
                        owner[i] = b as u16;
                    }
                }
            }
        }
    }
    let holder = |i: usize| (i, Some(owner[i]).filter(|o| *o != NOBODY));
    let passes = |a: usize, b: usize| (gate.passes)(holder(a), holder(b));
    let reached = reached(volume, &volume_solid, &owner, &passes);

    let strides = volume.strides();
    let free: Vec<usize> = (0..volume_solid.len()).filter(|i| reached[*i] && owner[*i] == NOBODY).collect();
    let neighbours = |i: &usize| {
        let mut out = [u32::MAX; 6];
        for (axis, stride) in strides.iter().enumerate() {
            for (k, n) in [i - stride, i + stride].into_iter().enumerate() {
                if reached[n] && passes(*i, n) {
                    out[axis * 2 + k] = n as u32;
                }
            }
        }
        out
    };
    let beside: Vec<[u32; 6]> = free.par_iter().map(neighbours).collect();
    let all: Vec<usize> = (0..volume_solid.len()).filter(|i| reached[*i]).collect();
    let all_beside: Vec<[u32; 6]> = all.par_iter().map(neighbours).collect();
    // One step moves heat by a cube along a random side six times out of seven.
    let blurs = ((blur / volume.cell).powi(2) * 3.5).ceil() as usize;
    let start: Vec<u16> = free.par_iter().map(|i| nearest(bones, volume.center(volume.at(*i)))).collect();

    // Corners of the cubes around each point, shared by all bones.
    let samples: Vec<Vec<(usize, f32)>> = points
        .par_iter()
        .enumerate()
        .map(|(i, p)| around(volume, |c| reached[c] && (gate.feels)(i, holder(c)), *p))
        .collect();
    let heat: Vec<(u16, Vec<f32>)> = (0..bones.len() as u16)
        .into_par_iter()
        .filter(|b| !bones[*b as usize].lines.is_empty())
        .map(|b| {
            let mut heat = vec![0f32; volume_solid.len()];
            owner.iter().zip(&mut heat).filter(|(o, _)| **o == b).for_each(|(_, h)| *h = 1.0);
            free.iter().zip(&start).filter(|(_, n)| **n == b).for_each(|(i, _)| heat[*i] = 1.0);
            for round in 0..ROUNDS {
                let push = if round < 10 { 1.2 } else { 1.75 };
                let mut change = 0f32;
                for (i, beside) in free.iter().zip(&beside) {
                    let (mut sum, mut count) = (0.0, 0.0);
                    for n in beside.iter().filter(|n| **n != u32::MAX) {
                        sum += heat[*n as usize];
                        count += 1.0;
                    }
                    let by = (sum / f32::max(count, 1.0) - heat[*i]) * push;
                    heat[*i] += by;
                    change = change.max(by.abs());
                }
                if change < 5e-4 {
                    break;
                }
            }
            // The settled heat has sharp borders where bones meet, which would tear when the bones part.
            for _ in 0..blurs {
                let even = |(i, beside): (&usize, &[u32; 6])| {
                    let near = beside.iter().filter(|n| **n != u32::MAX);
                    let (sum, count) = near.fold((0.0, 0.0), |(s, c), n| (s + heat[*n as usize], c + 1.0));
                    (heat[*i] + sum) / (1.0 + count)
                };
                let next: Vec<f32> = all.iter().zip(&all_beside).map(even).collect();
                all.iter().zip(next).for_each(|(i, v)| heat[*i] = v);
            }
            let at = samples.iter().map(|s| s.iter().map(|(i, w)| heat[*i] * w).sum::<f32>().clamp(0.0, 1.0)).collect();
            one_more();
            (b, at)
        })
        .collect();

    let names: Vec<u16> = heat.iter().map(|h| h.0).collect();
    let mut heat: Vec<Vec<f32>> = heat.into_iter().map(|h| h.1).collect();
    // A loose thing that touches no bone follows the nearest one.
    for (i, _) in samples.iter().enumerate().filter(|(_, s)| s.is_empty()) {
        let bone = nearest(bones, points[i]);
        names.iter().zip(&mut heat).filter(|(b, _)| **b == bone).for_each(|(_, h)| h[i] = 1.0);
    }
    (names, heat)
}

/// Skin of a region without chains follows only the joints that hold the region.
fn stay_inside(regions: &Regions, bones: &[Bone], points: &[Vec3], names: &[u16], heat: &mut [Vec<f32>]) {
    for (i, p) in points.iter().enumerate() {
        let Some(only) = regions.only(i) else { continue };
        let mut sum = 0.0;
        for (name, heat) in names.iter().zip(heat.iter_mut()) {
            if only.contains(name) {
                sum += heat[i];
            } else {
                heat[i] = 0.0;
            }
        }
        if sum < 1e-3 {
            let far = |b: u16| {
                let lines = bones[b as usize].lines.iter().map(|l| line_distance(*p, *l));
                lines.fold(f32::INFINITY, f32::min)
            };
            let nearest = only.iter().min_by(|a, b| far(**a).total_cmp(&far(**b)));
            names.iter().zip(heat.iter_mut()).filter(|(b, _)| Some(*b) == nearest).for_each(|(_, h)| h[i] = 1.0);
        }
    }
}

/// How far the weights are evened out where a region grows out of its neighbour, in parts of the height.
const KNIT: f32 = 0.014;

/// Evens out the weights along the skin where a region is attached, and nowhere else.
fn knit(regions: &Regions, height: f32, skin: &Skin, points: &[Vec3], weights: &mut [Vec<f32>]) {
    let crosses = |(a, b): &&(u32, u32)| regions.of_point[*a as usize] != regions.of_point[*b as usize];
    let (seams, plain): (Vec<_>, Vec<_>) = skin.edges.par_iter().partition(|e| crosses(e));
    let one = |(a, b): &(u32, u32)| regions.grown_together(points, *a as usize, *b as usize, height);
    let seams: Vec<(u32, u32)> = seams.into_par_iter().filter(one).collect();
    if seams.is_empty() {
        return;
    }
    let mean = seams.iter().map(|(a, b)| points[*a as usize].distance(points[*b as usize])).sum::<f32>();
    let mean = (mean / seams.len() as f32).max(height * 1e-4);
    // Each round spreads a weight by about eight tenths of an edge.
    let rounds = (height * KNIT / mean / 0.8).powi(2).ceil().clamp(1.0, 80.0) as usize;
    let mut near: Vec<u32> = seams.iter().flat_map(|(a, b)| [*a, *b]).collect();
    let mut edges = plain;
    edges.extend(seams);
    let beside = Beside::new(points.len(), &edges);
    let mut at = vec![u32::MAX; points.len()];
    near.sort_unstable();
    near.dedup();
    near.iter().enumerate().for_each(|(k, p)| at[*p as usize] = k as u32);
    // Three times the spread is as far as anything is felt.
    let mut from = 0;
    for _ in 0..((rounds as f32).sqrt() * 2.5).ceil() as usize {
        let ring = near.len();
        for k in from..ring {
            for n in beside.of(near[k] as usize) {
                if at[*n as usize] == u32::MAX {
                    at[*n as usize] = near.len() as u32;
                    near.push(*n);
                }
            }
        }
        from = ring;
    }
    weights.par_iter_mut().for_each(|w| {
        if near.iter().all(|p| w[*p as usize] == 0.0) {
            return;
        }
        for _ in 0..rounds {
            let even = |p: &u32| {
                let all = beside.of(*p as usize);
                // The outermost ring stays as it is, so the change ends softly.
                if all.is_empty() || at[*p as usize] >= from as u32 {
                    return w[*p as usize];
                }
                let sum: f32 = all.iter().map(|n| w[*n as usize]).sum();
                0.35 * w[*p as usize] + 0.65 * sum / all.len() as f32
            };
            let next: Vec<f32> = near.iter().map(even).collect();
            near.iter().zip(next).for_each(|(p, v)| w[*p as usize] = v);
        }
    });
}

/// The triangles between two parts that only touch, where the parts now move apart.
fn welds(regions: &Regions, model: &Model, points: &[Vec3], weights: &[Weights]) -> Cut {
    let differ = |a: usize, b: usize| {
        let of = |w: &Weights, bone: u16| w.iter().filter(|o| o.0 == bone).map(|o| o.1).sum::<f32>();
        let all = weights[a].iter().chain(&weights[b]).map(|w| w.0);
        let mut bones: Vec<u16> = all.collect();
        bones.sort_unstable();
        bones.dedup();
        bones.into_iter().map(|bone| (of(&weights[a], bone) - of(&weights[b], bone)).abs()).sum::<f32>()
    };
    let mut base = 0;
    let mut cut = Vec::new();
    for part in &model.parts {
        let weld = |t: &[u32; 3]| {
            let [a, b, c] = t.map(|i| base + i as usize);
            [(a, b), (b, c), (c, a)].into_iter().any(|(a, b)| {
                regions.of_point[a] != regions.of_point[b]
                    && !regions.grown_together(points, a, b, model.height)
                    && differ(a, b) > 0.5
            })
        };
        cut.push(part.triangles.par_iter().map(weld).collect());
        base += part.points.len();
    }
    cut
}

pub fn strongest(all: impl Iterator<Item = (u16, f32)>) -> Weights {
    // One more than there is room for.
    let mut best = [(0, 0.0); 5];
    for (bone, weight) in all {
        if weight > best[4].1 {
            best[4] = (bone, weight);
            best.sort_by(|a, b| b.1.total_cmp(&a.1));
        }
    }
    let [a, b, c, d, fifth] = best;
    let mut best: Weights = [a, b, c, d];
    // What is too weak to matter, or has no room, fades out before it goes. A sudden end would be a
    // step in the skin, and where a fifth bone takes the place of the fourth, a tear.
    let floor = (best[0].1 * 0.03).max(fifth.1);
    if floor < best[0].1 {
        let kept = |w: f32| w * ((w - floor) / floor.max(1e-9)).clamp(0.0, 1.0);
        best.iter_mut().for_each(|w| *w = if w.1 > floor { (w.0, kept(w.1)) } else { (0, 0.0) });
    }
    let sum: f32 = best.iter().map(|w| w.1).sum();
    best.iter_mut().for_each(|w| w.1 /= sum.max(1e-9));
    if sum <= 0.0 {
        best[0].1 = 1.0;
    }
    best
}

pub fn line_distance(p: Vec3, (a, b): (Vec3, Vec3)) -> f32 {
    let along = b - a;
    let t = ((p - a).dot(along) / along.length_squared().max(1e-12)).clamp(0.0, 1.0);
    p.distance(a + along * t)
}

fn nearest(bones: &[Bone], p: Vec3) -> u16 {
    let far = |b: &Bone| b.lines.iter().map(|l| line_distance(p, *l)).fold(f32::INFINITY, f32::min);
    (0..bones.len()).min_by(|a, b| far(&bones[*a]).total_cmp(&far(&bones[*b]))).unwrap_or(0) as u16
}

/// The solid cubes that are connected to some bone.
fn reached(volume: &Volume, solid: &[bool], owner: &[u16], passes: &dyn Fn(usize, usize) -> bool) -> Vec<bool> {
    let mut reached = vec![false; solid.len()];
    let mut open: Vec<usize> = (0..solid.len()).filter(|i| owner[*i] != NOBODY).collect();
    open.iter().for_each(|i| reached[*i] = true);
    while let Some(i) = open.pop() {
        for stride in volume.strides() {
            for n in [i - stride, i + stride] {
                if solid[n] && !reached[n] && passes(i, n) {
                    reached[n] = true;
                    open.push(n);
                }
            }
        }
    }
    reached
}

/// The reached cubes around a point, with how close each is.
fn around(volume: &Volume, takes: impl Fn(usize) -> bool, p: Vec3) -> Vec<(usize, f32)> {
    let at = (p - volume.origin) / volume.cell - 0.5;
    let low = at.floor();
    let part = at - low;
    let mut out = Vec::with_capacity(8);
    for corner in 0..8 {
        let bit = |k: usize| corner >> k & 1;
        let c: [usize; 3] = std::array::from_fn(|k| (low[k] as usize) + bit(k));
        let weight: f32 = (0..3).map(|k| if bit(k) == 1 { part[k] } else { 1.0 - part[k] }).product();
        // Rigid things are not part of the volume and may reach outside it.
        if low.min_element() < 0.0 || (0..3).any(|k| c[k] >= volume.size[k]) {
            continue;
        }
        let i = volume.index(c);
        if weight > 0.0 && takes(i) {
            out.push((i, weight));
        }
    }
    let sum: f32 = out.iter().map(|o| o.1).sum();
    out.iter_mut().for_each(|o| o.1 /= sum);
    out
}

/// What is above the hip sockets belongs to the pelvis. The heat of the legs reaches the belt too,
/// and in a squat they would pull its two sides down and leave a notch in the middle.
fn free_the_belt(height: f32, bones: &[Bone], points: &[Vec3], names: &[u16], heat: &mut [Vec<f32>]) {
    let of = |name: &str| names.iter().position(|b| bones[*b as usize].name == name);
    let Some(pelvis) = of("pelvis") else { return };
    for thigh in [of("thigh_l"), of("thigh_r")].into_iter().flatten() {
        let socket = bones[names[thigh] as usize].at.y;
        for (i, p) in points.iter().enumerate() {
            let above = ((p.y - socket) / (height * BELT)).clamp(0.0, 1.0);
            let moved = heat[thigh][i] * above * above * (3.0 - 2.0 * above);
            heat[thigh][i] -= moved;
            heat[pelvis][i] += moved;
        }
    }
}

/// From how many radii of the arm away from it, and over how many, the trunk stops being moved by it,
/// and the same before or behind it.
const OFF_THE_ARM: (f32, f32) = (1.3, 1.0);
const DEEP: (f32, f32) = (1.2, 0.8);

/// Heat spreads through a short wide trunk from every end at once, so the hips and the arms reach
/// the chest. The trunk goes with the spine: what is level with its upper half is not the pelvis',
/// and what lies well before or behind an arm by its start is neither the arm's nor the shoulder's.
/// What is taken from a bone goes to the spine at that height.
fn keep_the_trunk(volume: &Volume, bones: &[Bone], points: &[Vec3], names: &[u16], heat: &mut [Vec<f32>]) {
    let of = |name: &str| names.iter().position(|b| bones[*b as usize].name == name);
    let at = |name: &str| bones.iter().find(|b| b.name == name).map(|b| b.at);
    let (Some(pelvis), Some(first), Some(second), Some(third)) =
        (of("pelvis"), of("spine_01"), of("spine_02"), of("spine_03"))
    else {
        return;
    };
    let spine = [first, second, third].map(|k| (k, bones[names[k] as usize].at.y));
    let Some(neck) = at("neck_01") else { return };
    // The middles of the three bones of the spine, between which what is moved is shared out.
    let middles = [(spine[0].1 + spine[1].1) / 2.0, (spine[1].1 + spine[2].1) / 2.0, (spine[2].1 + neck.y) / 2.0];
    let give = |heat: &mut [Vec<f32>], i: usize, y: f32, amount: f32| {
        let k = usize::from(y > middles[1]);
        let t = ((y - middles[k]) / (middles[k + 1] - middles[k]).max(1e-6)).clamp(0.0, 1.0);
        heat[spine[k].0][i] += amount * (1.0 - t);
        heat[spine[k + 1].0][i] += amount * t;
    };
    let step = |t: f32| {
        let t = t.clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    // All this is for a trunk about as deep as it is long. Any other keeps its heat as it is.
    let depth = stoutness(volume, bones);
    let stout = step((depth - STOUT.0) / STOUT.1);
    if stout <= 0.0 {
        return;
    }
    for (i, p) in points.iter().enumerate() {
        let moved = stout * heat[pelvis][i] * step((p.y - spine[0].1) / (spine[1].1 - spine[0].1).max(1e-6));
        heat[pelvis][i] -= moved;
        give(heat, i, p.y, moved);
    }
    let (Some(ahead), Some(hips), Some(left), Some(right)) =
        (forward(bones), at("pelvis"), at("upperarm_l"), at("upperarm_r"))
    else {
        return;
    };
    let shoulders = (left, right);
    let Some(head) = at("head") else { return };
    let half = depth * hips.distance((left + right) / 2.0);
    for side in ["l", "r"] {
        let named = |bone: &str| format!("{bone}_{side}");
        let (Some(root), Some(elbow), Some(collar)) =
            (at(&named("upperarm")), at(&named("lowerarm")), at(&named("clavicle")))
        else {
            continue;
        };
        let way = (elbow - root).normalize_or_zero();
        let across = if side == "l" { shoulders.0 - shoulders.1 } else { shoulders.1 - shoulders.0 };
        let outwards = across.normalize_or_zero();
        let (long, radius) = (root.distance(elbow), thickness(volume, elbow, way).max(1e-6));
        let limbs = ["upperarm", "lowerarm", "hand", "clavicle"].map(|b| of(&named(b)));
        for (i, p) in points.iter().enumerate().filter(|(_, p)| p.y < head.y) {
            // Only by the start of the arm and behind it. Further out, what hangs about it goes with it.
            let start = step((0.6 * long - (*p - root).dot(way)) / (0.3 * long));
            if start <= 0.0 {
                continue;
            }
            // Well off the arm, and before or behind it, which a cap or a pad round it is not. What
            // is out past the elbow is carried, not the trunk.
            let out = (*p - hips).dot(outwards);
            // Nor is what stands well before or behind the trunk itself.
            let near = step((1.5 * half - (*p - hips).dot(ahead).abs()) / radius);
            let within = step(((elbow - hips).dot(outwards) - out) / radius);
            let deep = step(((*p - root).dot(ahead).abs() / radius - DEEP.0) / DEEP.1);
            for (k, limb) in limbs.iter().enumerate() {
                let Some(limb) = *limb else { continue };
                // The collar bone runs through the trunk, so it is measured from its own line.
                let from = line_distance(*p, if k == 3 { (collar, root) } else { (root, elbow) });
                let off = step((from / radius - OFF_THE_ARM.0) / OFF_THE_ARM.1);
                let below = step((head.y - p.y) / radius);
                let moved = stout * heat[limb][i] * start * off * deep * within * below * near;
                heat[limb][i] -= moved;
                // Above the neck it is the head's, which has its share of the point already.
                give(heat, i, p.y, moved * step((head.y - p.y) / (head.y - neck.y).max(1e-6)));
            }
        }
    }
}

/// Across both the way up and the way from shoulder to shoulder.
fn forward(bones: &[Bone]) -> Option<Vec3> {
    let at = |name: &str| bones.iter().find(|b| b.name == name).map(|b| b.at);
    let (hips, left, right) = (at("pelvis")?, at("upperarm_l")?, at("upperarm_r")?);
    Some((left - right).cross((left + right) / 2.0 - hips).normalize_or(Vec3::Z))
}

/// From which depth of the trunk, in parts of its length, the above begins, and over how much more.
const STOUT: (f32, f32) = (0.52, 0.08);

/// Half the depth of the trunk for every unit of the way from the hips up to the shoulders.
fn stoutness(volume: &Volume, bones: &[Bone]) -> f32 {
    let at = |name: &str| bones.iter().find(|b| b.name == name).map(|b| b.at);
    let (Some(hips), Some(left), Some(right)) = (at("pelvis"), at("upperarm_l"), at("upperarm_r")) else {
        return 0.0;
    };
    let shoulders = (left + right) / 2.0;
    let middle = hips.lerp(shoulders, 0.6);
    let Some(forward) = forward(bones) else { return 0.0 };
    // The furthest thing there is, so that a shirt with nothing under it counts as well.
    let long = hips.distance(shoulders).max(1e-6);
    let reach = |way: Vec3| {
        let steps = (long / (volume.cell * 0.5)).ceil() as usize;
        let far = (1..=steps).rev().find(|s| volume.is_solid(middle + way * (*s as f32 * volume.cell * 0.5)));
        far.map_or(0.0, |s| s as f32 * volume.cell * 0.5)
    };
    // Both sides together, so that it does not matter where between them the joints were marked.
    (reach(forward) + reach(-forward)) / 2.0 / long
}

/// How thick a limb is around a joint: the middle one of the ways out of it, across the limb.
fn thickness(volume: &Volume, joint: Vec3, way: Vec3) -> f32 {
    let side = way.any_orthonormal_vector();
    let other = way.cross(side);
    let mut far: Vec<f32> = (0..12)
        .map(|k| {
            let turn = k as f32 / 12.0 * std::f32::consts::TAU;
            let out = side * turn.cos() + other * turn.sin();
            let mut steps = 1;
            while steps < 400 && volume.is_solid(joint + out * (steps as f32 * volume.cell * 0.5)) {
                steps += 1;
            }
            steps as f32 * volume.cell * 0.5
        })
        .collect();
    far.sort_by(f32::total_cmp);
    far[far.len() / 2]
}

/// Borders this near to each other are one seam, in parts of the height.
const SEAM: f32 = 0.002;
/// Only meshes this far across at least are sewn, so that a badge stays a thing of its own.
const LARGE: f32 = 0.1;

/// The surface as one skin, whatever pieces the file cuts it into.
pub struct Skin {
    /// For every point, the first one in the same place. The file lists a point again at every seam.
    pub first: Vec<usize>,
    edges: Vec<(u32, u32)>,
}

/// The neighbours of every point.
pub struct Beside {
    start: Vec<u32>,
    all: Vec<u32>,
}

impl Beside {
    fn new(points: usize, edges: &[(u32, u32)]) -> Self {
        let mut start = vec![0u32; points + 1];
        edges.iter().flat_map(|e| [e.0, e.1]).for_each(|p| start[p as usize + 1] += 1);
        (0..points).for_each(|i| start[i + 1] += start[i]);
        let mut next = start.clone();
        let mut all = vec![0; edges.len() * 2];
        for (a, b) in edges.iter().flat_map(|(a, b)| [(*a, *b), (*b, *a)]) {
            all[next[a as usize] as usize] = b;
            next[a as usize] += 1;
        }
        Self { start, all }
    }

    pub fn of(&self, point: usize) -> &[u32] {
        &self.all[self.start[point] as usize..self.start[point + 1] as usize]
    }
}

impl Skin {
    pub fn beside(&self) -> Beside {
        Beside::new(self.first.len(), &self.edges)
    }

    /// A number for every point, the same for all that are connected.
    pub fn pieces(&self) -> Vec<usize> {
        let mut group: Vec<usize> = self.first.clone();
        fn find(group: &mut [usize], mut i: usize) -> usize {
            while group[i] != i {
                group[i] = group[group[i]];
                i = group[i];
            }
            i
        }
        for (from, to) in &self.edges {
            let (a, b) = (find(&mut group, *from as usize), find(&mut group, *to as usize));
            group[a] = b;
        }
        (0..group.len()).map(|i| find(&mut group, i)).collect()
    }

    /// Makes one place of two where the open borders of two large meshes run a hair beside each other,
    /// as a sleeve begins at a shirt. Then both move alike and are smoothed as one.
    fn sew(&mut self, model: &Model, rigid: impl Fn(&str) -> bool) {
        let points: Vec<Vec3> = model.parts.iter().flat_map(|p| p.points.iter().copied()).collect();
        let near = model.height * SEAM;
        let (mut held, mut sides) = (Vec::new(), std::collections::HashMap::<(usize, usize), usize>::new());
        let mut base = 0;
        for part in &model.parts {
            held.resize(held.len() + part.points.len(), rigid(&part.name));
            for t in &part.triangles {
                let [a, b, c] = t.map(|i| self.first[base + i as usize]);
                for (a, b) in [(a, b), (b, c), (c, a)] {
                    *sides.entry((a.min(b), a.max(b))).or_default() += 1;
                }
            }
            base += part.points.len();
        }
        // The pieces, and how far across each is.
        let piece = self.pieces();
        let mut bounds = std::collections::HashMap::<usize, (Vec3, Vec3)>::new();
        for i in 0..points.len() {
            let p = points[i];
            let own = bounds.entry(piece[self.first[i]]).or_insert((p, p));
            *own = (own.0.min(p), own.1.max(p));
        }
        let across = |p: usize| bounds.get(&piece[p]).map_or(0.0, |(low, high)| low.distance(*high));
        let open = sides.into_iter().filter(|s| s.1 == 1).flat_map(|((a, b), _)| [a, b]);
        let mut border: Vec<usize> = open.filter(|p| !held[*p] && across(*p) >= model.height * LARGE).collect();
        // The larger piece leads, so what begins at it follows it.
        border.sort_by(|a, b| across(*b).total_cmp(&across(*a)).then(piece[*a].cmp(&piece[*b])).then(a.cmp(b)));
        border.dedup();
        let cube = |p: Vec3| (p / near).floor().as_ivec3();
        let mut cubes = std::collections::HashMap::<[i32; 3], Vec<usize>>::new();
        let mut to: Vec<usize> = (0..points.len()).collect();
        for &p in &border {
            let around = (0..27).map(|k| cube(points[p]) + glam::IVec3::new(k % 3 - 1, k / 3 % 3 - 1, k / 9 - 1));
            let others = around.flat_map(|c| cubes.get(&c.to_array()).into_iter().flatten().copied());
            let close = others.filter(|q| piece[*q] != piece[p] && points[p].distance(points[*q]) <= near);
            let far = |q: &usize| points[p].distance(points[*q]);
            match close.min_by(|a, b| far(a).total_cmp(&far(b)).then(a.cmp(b))) {
                Some(q) => to[p] = to[q],
                None => cubes.entry(cube(points[p]).to_array()).or_default().push(p),
            }
        }
        self.first.iter_mut().for_each(|p| *p = to[*p]);
        for pair in &mut self.edges {
            let (a, b) = (to[pair.0 as usize] as u32, to[pair.1 as usize] as u32);
            *pair = (a.min(b), a.max(b));
        }
        self.edges.retain(|p| p.0 != p.1);
        self.edges.sort_unstable();
        self.edges.dedup();
    }

    pub fn new(model: &Model) -> Self {
        let mut same = std::collections::HashMap::new();
        let grain = model.height * 1e-4;
        let points: Vec<Vec3> = model.parts.iter().flat_map(|p| p.points.iter().copied()).collect();
        let key = |p: &Vec3| (p / grain).round().to_array().map(|v| v as i32);
        let first: Vec<usize> = points.iter().enumerate().map(|(i, p)| *same.entry(key(p)).or_insert(i)).collect();
        let mut pairs = Vec::new();
        let mut base = 0;
        for part in &model.parts {
            for t in &part.triangles {
                let [a, b, c] = t.map(|i| first[base + i as usize] as u32);
                pairs.extend([(a, b), (b, c), (c, a)].map(|(a, b)| (a.min(b), a.max(b))).iter().filter(|p| p.0 != p.1));
            }
            base += part.points.len();
        }
        pairs.sort_unstable();
        pairs.dedup();
        Self { first, edges: pairs }
    }
}

/// The share of one bone at which a small separate piece moves as one hard thing with it.
pub const HARD: f32 = 0.75;

/// Separate small pieces, such as a buckle or an eye, move as one hard thing.
fn stiffen(
    file: &RigFile,
    model: &Model,
    bones: &[Bone],
    skin: &Skin,
    regions: Option<&Regions>,
    follows: &[bool],
    weights: &mut [Weights],
) {
    let mut fixed = vec![None; weights.len()];
    let mut base = 0;
    for part in &model.parts {
        if let Some(bone) = file.rigid.get(&part.name).and_then(|n| bone_of(file, bones, n)) {
            fixed[base..base + part.points.len()].fill(Some(bone as u16));
        }
        base += part.points.len();
    }
    let mut pieces: std::collections::HashMap<usize, Vec<usize>> = std::collections::HashMap::new();
    for (i, piece) in skin.pieces().into_iter().enumerate() {
        pieces.entry(piece).or_default().push(i);
    }
    let largest = pieces.values().map(Vec::len).max().unwrap_or(0);
    let points: Vec<Vec3> = model.parts.iter().flat_map(|p| p.points.iter().copied()).collect();
    let size = |piece: &[usize]| {
        let all = piece.iter().map(|i| points[*i]);
        let (low, high) = all.fold((Vec3::MAX, Vec3::MIN), |(a, b), p| (a.min(p), b.max(p)));
        low.distance(high)
    };
    // A loose lock of hair bends with its chain.
    let bends = |piece: &[usize]| regions.is_some_and(|r| piece.iter().any(|i| r.is_woven(*i)));
    // What goes with the body under it already has its weights.
    let worn = |piece: &[usize]| piece.iter().any(|i| follows[skin.first[*i]]);
    for piece in pieces.values().filter(|p| !bends(p) && !worn(p)) {
        let mut sums = vec![0f32; bones.len()];
        piece.iter().flat_map(|i| weights[*i]).for_each(|(b, w)| sums[b as usize] += w / piece.len() as f32);
        let (bone, share) =
            sums.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).map(|(b, s)| (b as u16, *s)).unwrap_or_default();
        if share > HARD && piece.len() * 4 < largest {
            piece.iter().for_each(|i| weights[*i] = one(bone));
        } else if piece.len() * 4 < largest && size(piece) < model.height * 0.1 {
            // A badge between two bones follows both, but every point of it in the same way.
            let shared = strongest(sums.iter().enumerate().map(|(b, s)| (b as u16, *s)));
            piece.iter().for_each(|i| weights[*i] = shared);
        }
    }
    for (weights, bone) in weights.iter_mut().zip(fixed) {
        if let Some(bone) = bone {
            *weights = one(bone);
        }
    }
}

fn one(bone: u16) -> Weights {
    [(bone, 1.0), (0, 0.0), (0, 0.0), (0, 0.0)]
}

/// The bone of the result that a joint of the rig file became.
pub fn bone_of(file: &RigFile, bones: &[Bone], joint: &str) -> Option<usize> {
    let name = crate::joints::result_name(file, joint);
    bones.iter().position(|b| b.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fifth_bone_does_not_tear_the_skin() {
        // Two bones of nearly the same weight exchange their places.
        let at = |t: f32| strongest([(0, 0.45), (1, 0.2), (2, 0.15), (3, 0.1 + t), (4, 0.1 - t)].into_iter());
        let of = |w: &Weights, bone: u16| w.iter().filter(|w| w.0 == bone).map(|w| w.1).sum::<f32>();
        let (before, after) = (at(-0.001), at(0.001));
        for bone in 0..5 {
            assert!((of(&before, bone) - of(&after, bone)).abs() < 0.02, "{before:?} {after:?}");
        }
    }

    #[test]
    fn a_weak_bone_fades_out() {
        let weak =
            |w: f32| strongest([(0, 1.0 - w), (1, w)].into_iter()).iter().find(|b| b.0 == 1).map_or(0.0, |b| b.1);
        let weights: Vec<f32> = (0..100).map(|i| weak(i as f32 * 0.001)).collect();
        assert!(weights.windows(2).all(|w| (w[1] - w[0]).abs() < 0.005), "{weights:?}");
    }
}

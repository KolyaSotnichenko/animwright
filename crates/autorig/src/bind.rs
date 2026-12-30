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
    let (islands, rims) = (skin.pieces(), rims(model, &skin.first));
    skin.sew(model, |name| file.rigid.contains_key(name));
    let gate = Gate {
        passes: &|a, b| regions.is_none_or(|r| r.passes(volume, model.height, a, b)),
        feels: &|point, cube| regions.is_none_or(|r| r.feels(point, cube.0, cube.1)),
    };
    let (names, mut heat) = warm(volume, bones, model.height * BLUR, &points, &gate, &one_more);
    if file.kind == Kind::Biped {
        free_the_belt(model.height, bones, &points, &names, &mut heat);
        // Where hair or cloth on bones of their own hangs.
        let chains = file.regions.iter().filter(|r| !r.chains.is_empty()).map(|r| format!("{}_", r.name));
        let hung: Vec<Vec3> =
            chains.flat_map(|n| bones.iter().filter(move |b| b.name.starts_with(&n)).map(|b| b.at)).collect();
        keep_the_trunk(volume, bones, &points, &names, (&skin, &islands, &rims), &hung, &mut heat);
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

/// From how many radii of the arm away from it, and over how many, the trunk stops being moved by it.
const OFF_THE_ARM: (f32, f32) = (1.3, 1.0);

/// From which half depth of the trunk, for every unit from the hips up to the shoulders, the below
/// is done, and over how much more in full. People with usual bodies have less than a third.
const STOUT: (f32, f32) = (0.34, 0.06);

/// Heat spreads through a short wide trunk from every end at once, so the hips and the arms reach
/// the chest. The trunk goes with the spine: what is off an arm where it leaves the trunk is neither
/// the arm's nor the shoulder's, and which bone of the spine moves a point goes by its height.
fn keep_the_trunk(
    volume: &Volume,
    bones: &[Bone],
    points: &[Vec3],
    names: &[u16],
    // With the seams between pieces sewn, and the pieces and their open rims as they were before.
    (skin, islands, rims): (&Skin, &[usize], &[bool]),
    hung: &[Vec3],
    heat: &mut [Vec<f32>],
) {
    let of = |name: &str| names.iter().position(|b| bones[*b as usize].name == name);
    let at = |name: &str| bones.iter().find(|b| b.name == name).map(|b| b.at);
    let (Some(pelvis), Some(first), Some(second), Some(third)) =
        (of("pelvis"), of("spine_01"), of("spine_02"), of("spine_03"))
    else {
        return;
    };
    let chain = [pelvis, first, second, third];
    let at_bone = |k: usize| bones[names[k] as usize].at.y;
    let (Some(neck), Some(head), Some(hips)) = (at("neck_01"), at("head"), at("pelvis")) else { return };
    let step = |t: f32| {
        let t = t.clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let mut arms = Vec::new();
    for side in ["l", "r"] {
        let named = |bone: &str| at(&format!("{bone}_{side}"));
        let (Some(root), Some(elbow), Some(wrist), Some(collar)) =
            (named("upperarm"), named("lowerarm"), named("hand"), named("clavicle"))
        else {
            return;
        };
        let way = (elbow - root).normalize_or_zero();
        let long = root.distance(elbow);
        let radius = thickness(volume, elbow, way).max(1e-6);
        // Where the arm leaves the trunk: the first place from its start where it is as thin as an arm.
        let thin = |k: &usize| thickness(volume, root + way * (long * *k as f32 / 40.0), way) < radius * 1.4;
        let hole = root + way * (long * (0..=20).find(thin).unwrap_or(20) as f32 / 40.0);
        let limbs = ["upperarm", "lowerarm", "hand", "clavicle"].map(|b| of(&format!("{b}_{side}")));
        arms.push((root, elbow, wrist, collar, hole, radius, limbs));
    }
    // Only for a trunk that is about as deep as it is long. In a slimmer one each bone of the spine
    // is nearest to its own stretch of the skin, and heat is right as it is.
    let gate = step((stoutness(volume, bones) - STOUT.0) / STOUT.1);
    if gate <= 0.0 {
        return;
    }
    let pieces = skin.pieces();
    let trunk = trunk_pieces(volume, points, &pieces, (hips, neck, head), &arms);
    // Which of them go down an arm to its elbow, as a whole body or a shirt with its sleeves does.
    let mut armed = std::collections::HashSet::new();
    for (i, p) in points.iter().enumerate() {
        let down = arms.iter().any(|(root, elbow, _, _, _, radius, _)| {
            let way = (*elbow - *root).normalize_or_zero();
            (*p - *root).dot(way) > root.distance(*elbow) * 0.9
                && line_distance(*p, (*root, *elbow + way * *radius * 3.0)) < *radius * 2.0
        });
        if down {
            armed.insert(pieces[skin.first[i]]);
        }
    }
    // The height of one bone of the spine, and the middles of the pelvis and the three.
    let span = ((neck.y - hips.y) / 4.0).max(1e-6);
    let joints = [hips.y, at_bone(first), at_bone(second), at_bone(third), neck.y];
    let mut middles: [f32; 4] = std::array::from_fn(|k| (joints[k] + joints[k + 1]) / 2.0);
    // The pelvis' own end is where the legs take over, so that the hips and what is round them, the
    // top of the trousers and a belt, turn as evenly as the chest.
    if let Some(socket) = at("thigh_l") {
        middles[0] = middles[0].min(socket.y);
    }
    for (i, p) in points.iter().enumerate() {
        let piece = pieces[skin.first[i]];
        if !trunk.contains(&piece) {
            continue;
        }
        let mut taken = 0.0;
        let take = |heat: &mut [Vec<f32>], bone: Option<usize>, share: f32| {
            let Some(bone) = bone else { return 0.0 };
            let moved = gate * share * heat[bone][i];
            heat[bone][i] -= moved;
            moved
        };
        for (root, elbow, wrist, collar, hole, radius, limbs) in &arms {
            let [upper, lower, hand, clavicle] = *limbs;
            // A bone beyond the elbow does not move the trunk. In a whole body it does where the arm is.
            let along = (*p - *root).dot(*elbow - *root) / root.distance_squared(*elbow).max(1e-12);
            let inboard = if armed.contains(&piece) { step((0.9 - along) / 0.3) } else { 1.0 };
            if let Some(upper) = upper {
                heat[upper][i] += take(heat, lower, inboard) + take(heat, hand, inboard);
            }
            // What is out past the elbow is carried, not the trunk.
            let outwards = (*root - hips).with_y(0.0).normalize_or_zero();
            let within = step(((*elbow - hips).dot(outwards) - (*p - hips).dot(outwards)) / radius);
            let arm = line_distance(*p, (*hole, *elbow)).min(line_distance(*p, (*elbow, *wrist)));
            let off = |from: f32| step((from / radius - OFF_THE_ARM.0) / OFF_THE_ARM.1) * within;
            taken += take(heat, upper, off(arm));
            // The collar bone runs through the trunk, so it is measured from its own line.
            taken += take(heat, clavicle, off(arm.min(line_distance(*p, (*collar, *root)))));
        }
        // The head and the neck stop at the collar.
        let below = step((neck.y + span * 0.5 - p.y) / (span * 0.5));
        taken += take(heat, of("head"), below) + take(heat, of("neck_01"), below);
        // Which of the pelvis and the spine moves a point goes by its height alone, since heat leaves
        // it with the one whose joints are far apart. Between two middles the two share it, so every
        // ring turns a little more than the one below, and alike all round.
        let all = taken + chain.iter().map(|b| heat[*b][i]).sum::<f32>();
        let k = middles.iter().rposition(|m| p.y >= *m).unwrap_or(0).min(2);
        let t = ((p.y - middles[k]) / (middles[k + 1] - middles[k]).max(1e-6)).clamp(0.0, 1.0);
        // Behind hair or cloth that hangs, what keeps it out of the body reads each bone's skin as one
        // flat wall, which shares by height would spoil. There they stay as heat made them.
        let beside = |from: Vec3| {
            let on = hips.lerp(neck, ((from.y - hips.y) / (neck.y - hips.y).max(1e-6)).clamp(0.0, 1.0));
            (from - on).with_y(0.0).normalize_or_zero()
        };
        let (low, high) = hung.iter().fold((f32::MAX, f32::MIN), |(l, h), c| (l.min(c.y), h.max(c.y)));
        let level = step((p.y - low) / span + 1.0) * step((high - p.y) / span + 1.0);
        // All of it only well round on the other side.
        let facing = hung.iter().map(|c| beside(*p).dot(beside(*c))).fold(-1.0, f32::max);
        let by_height = gate * (1.0 - step(facing / 0.6 + 1.0) * level);
        for (j, bone) in chain.iter().enumerate() {
            let share = if j == k {
                1.0 - t
            } else if j == k + 1 {
                t
            } else {
                0.0
            };
            // What was taken goes to the spine in full, the rest as far as the body is stout.
            let now = heat[*bone][i] + taken * share;
            heat[*bone][i] = now + by_height * (all * share - now);
        }
    }
    let limbs: Vec<usize> = arms.iter().flat_map(|a| a.6[..3].iter().flatten().copied()).collect();
    let upper: Vec<[usize; 1]> = arms.iter().filter_map(|a| a.6[0].map(|u| [u])).collect();
    let [left, right] = upper[..] else { return };
    let spine = |y: f32| hips.lerp(neck, ((y - hips.y) / (neck.y - hips.y).max(1e-6)).clamp(0.0, 1.0));
    let sleeves =
        sleeves(points, (islands, rims), &trunk_round(points, islands, spine, (hips, neck, head)), spine, &arms);
    for sleeve in sleeves {
        let upper = if sleeve.arm == 0 { left[0] } else { right[0] };
        let short = arms[sleeve.arm].5;
        for (i, under, out) in sleeve.points {
            // Where it comes out of the shirt both move alike, and a little farther out it is the
            // arm's alone.
            let arm = step(out / short);
            let all = |i: usize| heat.iter().map(|h| h[i]).sum::<f32>().max(1e-9);
            let (own, theirs) = (all(i), all(skin.first[under]));
            let others: f32 = (0..heat.len()).filter(|b| !limbs.contains(b)).map(|b| heat[b][i]).sum();
            for (b, bone) in heat.iter_mut().enumerate() {
                let mut away = if limbs.contains(&b) { bone[i] } else { 0.0 };
                away += if b == upper { others } else { 0.0 };
                let now = bone[skin.first[under]] / theirs * (1.0 - arm) + away / own * arm;
                bone[i] += gate * (now - bone[i]);
            }
        }
    }
}

/// A sleeve: the arm it is of, and for each of its points the point of the shirt nearest to it and
/// how far out of the shirt it is.
struct Sleeve {
    arm: usize,
    points: Vec<(usize, usize, f32)>,
}

/// The points of the pieces that go round the spine, a few thousand of them at most.
fn trunk_round(
    points: &[Vec3],
    islands: &[usize],
    spine: impl Fn(f32) -> Vec3,
    (hips, neck, head): (Vec3, Vec3, Vec3),
) -> Vec<usize> {
    let mut of = std::collections::BTreeMap::<usize, Vec<usize>>::new();
    (0..points.len()).for_each(|i| of.entry(islands[i]).or_default().push(i));
    let goes = |all: &Vec<usize>| {
        let quarter = |p: Vec3| usize::from(p.x > spine(p.y).x) + 2 * usize::from(p.z > spine(p.y).z);
        let beside = all.iter().map(|i| points[*i]).filter(|p| p.y > hips.y && p.y < neck.y);
        beside.fold(0u8, |q, p| q | 1 << quarter(p)) == 15
            && all.iter().filter(|i| points[**i].y < head.y).count() * 2 > all.len()
    };
    let all: Vec<usize> = of.into_values().filter(goes).flatten().collect();
    let each = all.len().div_ceil(4000).max(1);
    all.into_iter().step_by(each).collect()
}

/// The points at an open edge: one that only one triangle has.
fn rims(model: &Model, first: &[usize]) -> Vec<bool> {
    let mut edges = std::collections::HashMap::<(usize, usize), usize>::new();
    let mut base = 0;
    for part in &model.parts {
        for t in &part.triangles {
            let [a, b, c] = t.map(|i| first[base + i as usize]);
            for (a, b) in [(a, b), (b, c), (c, a)] {
                *edges.entry((a.min(b), a.max(b))).or_default() += 1;
            }
        }
        base += part.points.len();
    }
    let mut out = vec![false; first.len()];
    edges.into_iter().filter(|e| e.1 == 1).for_each(|((a, b), _)| (out[a], out[b]) = (true, true));
    (0..first.len()).map(|i| out[first[i]]).collect()
}

/// The open tubes round an arm that begin inside the shirt and come out of it.
fn sleeves(
    points: &[Vec3],
    (islands, rims): (&[usize], &[bool]),
    trunk: &[usize],
    spine: impl Fn(f32) -> Vec3,
    arms: &[Arm],
) -> Vec<Sleeve> {
    let mut of = std::collections::BTreeMap::<usize, Vec<usize>>::new();
    (0..points.len()).for_each(|i| of.entry(islands[i]).or_default().push(i));
    let across = |p: Vec3| {
        let from = p - spine(p.y);
        (from.x.hypot(from.z), from.x.atan2(from.z))
    };
    let ring: Vec<(usize, f32, f32, f32)> =
        trunk.iter().map(|i| (*i, points[*i].y, across(points[*i]).0, across(points[*i]).1)).collect();
    let in_trunk: std::collections::HashSet<usize> = trunk.iter().map(|i| islands[*i]).collect();
    let mut out = Vec::new();
    for (island, all) in of.iter().filter(|(island, _)| !in_trunk.contains(island)) {
        debug_assert!(!all.is_empty(), "{island}");
        let found = arms.iter().enumerate().find(|(_, (root, elbow, ..))| {
            let way = (*elbow - *root).normalize_or_zero();
            let (side, long) = (way.any_orthonormal_vector(), root.distance(*elbow));
            let other = way.cross(side);
            let quarters = all.iter().filter_map(|i| {
                let from = points[*i] - *root;
                let along = from.dot(way);
                let aside = from - way * along;
                let near = along > 0.0 && along < long && aside.length() < long;
                near.then(|| usize::from(aside.dot(side) > 0.0) + 2 * usize::from(aside.dot(other) > 0.0))
            });
            quarters.fold(0u8, |q, k| q | 1 << k) == 15
        });
        let Some((arm, _)) = found else { continue };
        // Out of the shirt as far as it is farther from the spine than the shirt at its height and
        // on its side.
        let shirt = |i: &usize| {
            let p = points[*i];
            let (far, turn) = across(p);
            let beside = |r: &&(usize, f32, f32, f32)| {
                let turned =
                    (r.3 - turn + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
                (r.1 - p.y).hypot(turned * r.2)
            };
            let side = ring.iter().min_by(|a, b| beside(a).total_cmp(&beside(b)))?;
            let near = ring
                .iter()
                .min_by(|a, b| points[a.0].distance_squared(p).total_cmp(&points[b.0].distance_squared(p)))?;
            Some((*i, near.0, far - side.2))
        };
        let found: Vec<(usize, usize, f32)> = all.iter().filter_map(shirt).collect();
        let radius = arms[arm].5;
        // It is a tube round the arm with a rim inside the shirt and one outside, which an arm, a
        // helmet or a cape is not.
        let (root, elbow) = (arms[arm].0, arms[arm].1);
        let way = (elbow - root).normalize_or_zero();
        let close = |i: &usize| {
            let from = points[*i] - root;
            (from - way * from.dot(way)).length() < radius * 2.5
        };
        if found.iter().any(|f| rims[f.0] && f.2 < 0.0)
            && found.iter().any(|f| rims[f.0] && f.2 > radius)
            && all.iter().filter(|i| close(i)).count() * 5 >= all.len() * 4
        {
            out.push(Sleeve { arm, points: found });
        }
    }
    out
}

/// An arm: its root, elbow and wrist, the root of its collar bone, where it leaves the trunk, how
/// thick it is, and the bones that move it.
type Arm = (Vec3, Vec3, Vec3, Vec3, Vec3, f32, [Option<usize>; 4]);

/// The pieces of the trunk: those that go round the spine, and those that lie on the trunk and have
/// nothing about an arm. What hangs on an arm or is held by one is not among them.
fn trunk_pieces(
    volume: &Volume,
    points: &[Vec3],
    pieces: &[usize],
    (hips, neck, head): (Vec3, Vec3, Vec3),
    arms: &[Arm],
) -> std::collections::HashSet<usize> {
    let mut of = std::collections::BTreeMap::<usize, Vec<Vec3>>::new();
    points.iter().zip(pieces).for_each(|(p, piece)| of.entry(*piece).or_default().push(*p));
    let height = head.y - hips.y;
    // Where the spine is at a height.
    let spine = |y: f32| hips.lerp(neck, ((y - hips.y) / (neck.y - hips.y).max(1e-6)).clamp(0.0, 1.0));
    let step = volume.cell * 0.5;
    let reaches = |p: Vec3| {
        let to = spine(p.y).with_y(p.y);
        let long = p.distance(to);
        let mut gap = 0.0;
        (0..=(long / step) as usize).all(|k| {
            gap = if volume.is_solid(p.lerp(to, k as f32 * step / long.max(1e-6))) { 0.0 } else { gap + step };
            gap <= height * 0.08
        })
    };
    let round = |all: &[Vec3]| {
        let beside = |p: &&Vec3| p.y > hips.y && p.y < neck.y;
        let quarter = |p: &Vec3| usize::from(p.x > spine(p.y).x) + 2 * usize::from(p.z > spine(p.y).z);
        let quarters = all.iter().filter(beside).fold(0u8, |q, p| q | 1 << quarter(p));
        quarters == 15 && all.iter().filter(|p| p.y < head.y).count() * 2 > all.len()
    };
    let armed = |all: &[Vec3]| {
        arms.iter().any(|(_, elbow, wrist, _, hole, radius, _)| {
            all.iter().any(|p| {
                line_distance(*p, (*hole, *elbow)).min(line_distance(*p, (*elbow, *wrist))) < radius * OFF_THE_ARM.0
            })
        })
    };
    // What only lies on the trunk is a small thing on it, such as a badge. A cape that hangs from the
    // shoulders is not the trunk, nor is anything of a head.
    let small = |all: &[Vec3]| {
        let (low, high) = all.iter().fold((Vec3::MAX, Vec3::MIN), |(l, h), p| (l.min(*p), h.max(*p)));
        low.distance(high) < (neck.y - hips.y) * 0.5 && low.y + high.y < neck.y * 2.0
    };
    let on = |all: &[Vec3]| all.iter().filter(|p| reaches(**p)).count() * 5 >= all.len() * 4;
    of.into_iter()
        .filter(|(_, all)| round(all) || small(all) && !armed(all) && on(all))
        .map(|(piece, _)| piece)
        .collect()
}

fn forward(bones: &[Bone]) -> Option<Vec3> {
    let at = |name: &str| bones.iter().find(|b| b.name == name).map(|b| b.at);
    let (hips, left, right) = (at("pelvis")?, at("upperarm_l")?, at("upperarm_r")?);
    Some((left - right).cross((left + right) / 2.0 - hips).normalize_or(Vec3::Z))
}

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

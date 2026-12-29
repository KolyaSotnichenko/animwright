//! Decides which bones move each point of the surface.
//!
//! Every bone is a warm wire inside the solid body and the others are cold.
//! Where the heat settles is how much the bone moves that place. Heat travels
//! through the body only, so a hand beside a leg does not pull on it.

use std::sync::atomic::{AtomicUsize, Ordering};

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
const BLUR: f32 = 0.014;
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
    // A dressed model is warmed a second time, without its clothes. What is small, such as a brow,
    // joins nothing, and that time is saved.
    let across = |shell: Vec<Vec3>| {
        let first = shell.first().copied().unwrap_or_default();
        let (low, high) = shell.iter().fold((first, first), |(a, b), p| (a.min(*p), b.max(*p)));
        low.distance(high) >= model.height * BRIDGES
    };
    let wide: Vec<bool> = layers.shells().map(|s| across(s.map(|p| points[p.0]).collect())).collect();
    let passes = if wide.contains(&true) { 2 } else { 1 };
    let one_more = || progress((done.fetch_add(1, Ordering::Relaxed) + 1) as f32 / (count * passes + 1) as f32);
    let skin = Skin::new(model);
    let solve = |volume: &Volume| -> Result<Vec<Vec<f32>>> {
        let gate = Gate {
            passes: &|a, b| regions.is_none_or(|r| r.passes(volume, model.height, a, b)),
            feels: &|point, cube| regions.is_none_or(|r| r.feels(point, cube.0, cube.1)),
        };
        let (names, mut heat) = warm(volume, bones, model.height * BLUR, &points, &gate, &one_more);
        if file.kind == Kind::Biped {
            free_the_belt(model.height, bones, &points, &names, &mut heat);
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
        Ok(by_bone)
    };
    let mut by_bone = solve(volume)?;
    let worn = followers(layers, regions, bones, &by_bone);
    let mut follows = vec![false; points.len()];
    if worn.contains(&true) {
        // Clothes join up in the voxels what is apart on the body, an arm and the side for one, and
        // heat then crosses over. The body keeps of its weights what it would also have unclothed.
        if wide.iter().zip(&worn).any(|(wide, worn)| *wide && *worn) {
            let bare = solve(&without(file, model, &layers.triangles_of(&worn)))?;
            for (p, _) in layers.under(&worn).iter().enumerate().filter(|p| *p.1) {
                unbridge(p, &mut by_bone, &bare);
            }
        }
        follows = follow(layers, &worn, &mut by_bone);
    }
    let mut weights: Vec<Weights> = (0..points.len())
        .into_par_iter()
        .map(|i| strongest(by_bone.iter().enumerate().map(|(b, at)| (b as u16, at[skin.first[i]]))))
        .collect();
    stiffen(file, model, bones, &skin, regions, &follows, &mut weights);
    let cut = regions.map(|r| welds(r, model, &points, &weights)).unwrap_or_default();
    let mut rest = weights.as_slice();
    let split = |p: &crate::model::Surface| {
        let (own, after) = rest.split_at(p.points.len());
        rest = after;
        own.to_vec()
    };
    let weights = model.parts.iter().map(split).collect();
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
                if let Some(c) = volume.cube(from.lerp(*to, t)) {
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

/// How far across a shell is, in parts of the height, before it can join parts of the body.
const BRIDGES: f32 = 0.2;

/// Takes from a point under clothes what only the clothes gave it: of every bone it keeps the lesser
/// of the two shares, with clothes and without them. A body that is open under its clothes leaks
/// heat without them, and that is not taken up either.
fn unbridge(p: usize, dressed: &mut [Vec<f32>], bare: &[Vec<f32>]) {
    let all = |w: &[Vec<f32>]| w.iter().map(|w| w[p]).sum::<f32>();
    let (of_dressed, of_bare) = (all(dressed), all(bare));
    if of_dressed <= 0.0 || of_bare <= 0.0 {
        return;
    }
    let less: Vec<f32> = dressed.iter().zip(bare).map(|(d, b)| (d[p] / of_dressed).min(b[p] / of_bare)).collect();
    let kept: f32 = less.iter().sum();
    // Two answers with next to nothing in common say nothing together.
    if kept > 0.2 {
        dressed.iter_mut().zip(less).for_each(|(w, less)| w[p] = less / kept * of_dressed);
    }
}

/// The model's voxels without the worn triangles, which are counted through all its surfaces.
fn without(file: &RigFile, model: &Model, worn: &[bool]) -> Volume {
    let mut at = 0;
    let bare: Vec<_> = model
        .parts
        .iter()
        .map(|part| {
            let mut bare = part.clone();
            let kept = part.triangles.iter().zip(&worn[at..]).filter(|t| !*t.1);
            bare.triangles = kept.map(|t| *t.0).collect();
            at += part.triangles.len();
            bare
        })
        .filter(|p| !file.rigid.contains_key(&p.name) && !p.triangles.is_empty())
        .collect();
    Volume::of(&bare.iter().collect::<Vec<_>>())
}

/// Which shells take the weights of the body under them. A shell that is a marked region of its own,
/// or has fingers of its own, keeps its weights.
fn followers(layers: &Layers, regions: Option<&Regions>, bones: &[Bone], weights: &[Vec<f32>]) -> Vec<bool> {
    let digits: Vec<bool> = bones.iter().map(|b| ["l", "r"].iter().any(|s| fingers::is_finger(&b.name, s))).collect();
    let marked = |p: usize| regions.is_some_and(|r| r.is_woven(p) || r.only(p).is_some());
    // What heat already gives nearly to one bone, such as a shield or an ear, is a hard thing and
    // stays so. Of the body under it, it would only get a part of the arm or the neck beside it.
    let hard = |under: &[(usize, _, _)]| {
        let mut sums = vec![0f32; bones.len()];
        for (p, ..) in under {
            let own = strongest(weights.iter().enumerate().map(|(b, w)| (b as u16, w[*p])));
            own.iter().for_each(|(b, w)| sums[*b as usize] += w);
        }
        sums.into_iter().fold(0.0, f32::max) > HARD * under.len() as f32
    };
    layers
        .shells()
        .map(|shell| {
            let under: Vec<_> = shell.collect();
            let fingered: f32 = under
                .iter()
                .map(|(p, ..)| weights.iter().zip(&digits).filter(|d| *d.1).map(|d| d.0[*p]).sum::<f32>())
                .sum();
            !(hard(&under) || under.iter().any(|(p, ..)| marked(*p)) || fingered > under.len() as f32 * 0.3)
        })
        .collect()
}

/// Gives every one of those shells the weights of the body under it, so that the two move as one.
/// Returns which points follow.
fn follow(layers: &Layers, worn: &[bool], weights: &mut [Vec<f32>]) -> Vec<bool> {
    let mut follows = vec![false; weights.first().map_or(0, Vec::len)];
    let near = layers.near();
    let mut beside = Vec::new();
    for ((shell, edges), _) in layers.shells().zip(layers.edges()).zip(worn).filter(|s| *s.1) {
        for (p, place, far) in shell {
            // What hangs away from the body goes over to its own weights without a step.
            let share = (2.0 - far / near).clamp(0.0, 1.0);
            if share <= 0.0 {
                continue;
            }
            follows[p] = true;
            for bone in weights.iter_mut() {
                let body: f32 = place.iter().map(|(corner, w)| bone[*corner] * w).sum();
                bone[p] += (body - bone[p]) * share;
            }
        }
        beside.extend(edges);
    }
    // Shells whose borders are together, such as a sleeve and a shirt, have to agree as well.
    beside.extend(layers.joins().filter(|(a, b)| a != b && follows[*a] && follows[*b]));
    even_out(&beside, weights);
    follows
}

/// The nearest place under a shell jumps where two parts of the body meet, such as a neck and a
/// shoulder. Each point meets its neighbours halfway, once: further spreading takes a shell off a
/// body that it is to move with.
fn even_out(edges: &[(usize, usize)], weights: &mut [Vec<f32>]) {
    let mut beside: std::collections::BTreeMap<usize, Vec<usize>> = Default::default();
    for (a, b) in edges {
        beside.entry(*a).or_default().push(*b);
        beside.entry(*b).or_default().push(*a);
    }
    weights.par_iter_mut().for_each(|w| {
        let even = |(p, all): (&usize, &Vec<usize>)| {
            0.5 * w[*p] + 0.5 * all.iter().map(|n| w[*n]).sum::<f32>() / all.len() as f32
        };
        let next: Vec<f32> = beside.iter().map(even).collect();
        beside.keys().zip(next).for_each(|(p, v)| w[*p] = v);
    });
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

/// The share of one bone at which a small separate piece moves as one hard thing with it, and the
/// same for a wide one that follows the body under it.
const HARD: f32 = 0.75;
const HARD_SHELL: f32 = 0.8;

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
    // A collar or a belt on a part of the body that bends has to bend with it, so more of it has to
    // belong to one bone before it is made hard.
    let wraps = |piece: &[usize]| piece.iter().any(|i| follows[skin.first[*i]]) && size(piece) >= model.height * 0.1;
    let hard = |piece: &[usize]| if wraps(piece) { HARD_SHELL } else { HARD };
    for piece in pieces.values().filter(|p| !bends(p)) {
        let mut sums = vec![0f32; bones.len()];
        piece.iter().flat_map(|i| weights[*i]).for_each(|(b, w)| sums[b as usize] += w / piece.len() as f32);
        let (bone, share) =
            sums.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).map(|(b, s)| (b as u16, *s)).unwrap_or_default();
        if share > hard(piece) && piece.len() * 4 < largest {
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

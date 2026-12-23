//! Decides which bones move each point of the surface.
//!
//! Every bone is a warm wire inside the solid body and the others are cold.
//! Where the heat settles is how much the bone moves that place. Heat travels
//! through the body only, so a hand beside a leg does not pull on it.

use std::sync::atomic::{AtomicUsize, Ordering};

use glam::Vec3;
use rayon::prelude::*;

use crate::file::RigFile;
use crate::joints::Bone;
use crate::model::Model;
use crate::volume::Volume;

/// Up to four bones of one point. The weights add up to one.
pub type Weights = [(u16, f32); 4];

const ROUNDS: usize = 220;
const NOBODY: u16 = u16::MAX;

/// Weights for every point of every surface of the model, in order.
pub fn bind(
    file: &RigFile,
    model: &Model,
    volume: &Volume,
    bones: &[Bone],
    progress: &(dyn Fn(f32) + Sync),
) -> Vec<Vec<Weights>> {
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
    let reached = reached(volume, &volume_solid, &owner);

    let strides = volume.strides();
    let free: Vec<usize> = (0..volume_solid.len()).filter(|i| reached[*i] && owner[*i] == NOBODY).collect();
    let beside: Vec<[u32; 6]> = free
        .par_iter()
        .map(|i| {
            let mut out = [u32::MAX; 6];
            for (axis, stride) in strides.iter().enumerate() {
                for (k, n) in [i - stride, i + stride].into_iter().enumerate() {
                    if reached[n] {
                        out[axis * 2 + k] = n as u32;
                    }
                }
            }
            out
        })
        .collect();
    let start: Vec<u16> = free.par_iter().map(|i| nearest(bones, volume.center(cube_of(volume, *i)))).collect();

    // Corners of the cubes around each point, shared by all bones.
    let points: Vec<Vec3> = model.parts.iter().flat_map(|p| p.points.iter().copied()).collect();
    let samples: Vec<Vec<(usize, f32)>> = points.par_iter().map(|p| around(volume, &reached, *p)).collect();
    let done = AtomicUsize::new(0);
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
            let at = samples.iter().map(|s| s.iter().map(|(i, w)| heat[*i] * w).sum::<f32>().clamp(0.0, 1.0)).collect();
            progress((done.fetch_add(1, Ordering::Relaxed) + 1) as f32 / bones.len() as f32);
            (b, at)
        })
        .collect();

    let mut weights: Vec<Weights> = (0..points.len())
        .into_par_iter()
        .map(|i| {
            if samples[i].is_empty() {
                // A loose thing that touches no bone follows the nearest one.
                return [(nearest(bones, points[i]), 1.0), (0, 0.0), (0, 0.0), (0, 0.0)];
            }
            strongest(heat.iter().map(|(b, at)| (*b, at[i])))
        })
        .collect();
    stiffen(file, model, bones, &mut weights);
    let mut rest = weights.as_slice();
    let split = |p: &crate::model::Surface| {
        let (own, after) = rest.split_at(p.points.len());
        rest = after;
        own.to_vec()
    };
    let out = model.parts.iter().map(split).collect();
    progress(1.0);
    out
}

fn cube_of(volume: &Volume, i: usize) -> [usize; 3] {
    let [x, y, _] = volume.size;
    [i % x, i / x % y, i / (x * y)]
}

fn strongest(all: impl Iterator<Item = (u16, f32)>) -> Weights {
    let mut best: Weights = [(0, 0.0); 4];
    for (bone, weight) in all {
        if weight > best[3].1 {
            best[3] = (bone, weight);
            best.sort_by(|a, b| b.1.total_cmp(&a.1));
        }
    }
    let floor = best[0].1 * 0.03;
    best.iter_mut().filter(|w| w.1 < floor).for_each(|w| *w = (0, 0.0));
    let sum: f32 = best.iter().map(|w| w.1).sum();
    best.iter_mut().for_each(|w| w.1 /= sum.max(1e-9));
    if sum <= 0.0 {
        best[0].1 = 1.0;
    }
    best
}

fn line_distance(p: Vec3, (a, b): (Vec3, Vec3)) -> f32 {
    let along = b - a;
    let t = ((p - a).dot(along) / along.length_squared().max(1e-12)).clamp(0.0, 1.0);
    p.distance(a + along * t)
}

fn nearest(bones: &[Bone], p: Vec3) -> u16 {
    let far = |b: &Bone| b.lines.iter().map(|l| line_distance(p, *l)).fold(f32::INFINITY, f32::min);
    (0..bones.len()).min_by(|a, b| far(&bones[*a]).total_cmp(&far(&bones[*b]))).unwrap_or(0) as u16
}

/// The solid cubes that are connected to some bone.
fn reached(volume: &Volume, solid: &[bool], owner: &[u16]) -> Vec<bool> {
    let mut reached = vec![false; solid.len()];
    let mut open: Vec<usize> = (0..solid.len()).filter(|i| owner[*i] != NOBODY).collect();
    open.iter().for_each(|i| reached[*i] = true);
    while let Some(i) = open.pop() {
        for stride in volume.strides() {
            for n in [i - stride, i + stride] {
                if solid[n] && !reached[n] {
                    reached[n] = true;
                    open.push(n);
                }
            }
        }
    }
    reached
}

/// The reached cubes around a point, with how close each is.
fn around(volume: &Volume, reached: &[bool], p: Vec3) -> Vec<(usize, f32)> {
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
        if reached[i] && weight > 0.0 {
            out.push((i, weight));
        }
    }
    let sum: f32 = out.iter().map(|o| o.1).sum();
    out.iter_mut().for_each(|o| o.1 /= sum);
    out
}

/// Separate small pieces, such as a buckle or an eye, move as one hard thing.
fn stiffen(file: &RigFile, model: &Model, bones: &[Bone], weights: &mut [Weights]) {
    let mut base = 0;
    let mut group: Vec<usize> = (0..weights.len()).collect();
    fn find(group: &mut [usize], mut i: usize) -> usize {
        while group[i] != i {
            group[i] = group[group[i]];
            i = group[i];
        }
        i
    }
    let mut same = std::collections::HashMap::new();
    let grain = model.height * 1e-4;
    let mut fixed = vec![None; weights.len()];
    for part in &model.parts {
        for (i, p) in part.points.iter().enumerate() {
            // Points in one place are one point, however many times the file lists it.
            let key = (p / grain).round().to_array().map(|v| v as i32);
            let first = *same.entry(key).or_insert(base + i);
            let (a, b) = (find(&mut group, first), find(&mut group, base + i));
            group[a] = b;
        }
        for t in &part.triangles {
            for k in 1..3 {
                let (a, b) = (find(&mut group, base + t[0] as usize), find(&mut group, base + t[k] as usize));
                group[a] = b;
            }
        }
        if let Some(bone) = file.rigid.get(&part.name).and_then(|n| bone_of(file, bones, n)) {
            fixed[base..base + part.points.len()].fill(Some(bone as u16));
        }
        base += part.points.len();
    }
    let mut pieces: std::collections::HashMap<usize, Vec<usize>> = std::collections::HashMap::new();
    for i in 0..weights.len() {
        let root = find(&mut group, i);
        pieces.entry(root).or_default().push(i);
    }
    let largest = pieces.values().map(Vec::len).max().unwrap_or(0);
    for piece in pieces.values() {
        let mut sums = vec![0f32; bones.len()];
        piece.iter().flat_map(|i| weights[*i]).for_each(|(b, w)| sums[b as usize] += w / piece.len() as f32);
        let (bone, share) =
            sums.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).map(|(b, s)| (b as u16, *s)).unwrap_or_default();
        if share > 0.75 && piece.len() * 4 < largest {
            piece.iter().for_each(|i| weights[*i] = one(bone));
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

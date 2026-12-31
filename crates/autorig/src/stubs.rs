//! Short thick fingers, as cartoons have them. They are too stubby to be limbs of their own, but they
//! stand apart: going from the fingertips towards the wrist, each is its own island until it meets
//! another one or the palm.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use glam::Vec3;

use crate::volume::Volume;

/// A step to the side, a diagonal of a face and one of a cube, in hundredths of a cube.
const STEPS: [u32; 3] = [100, 141, 173];
/// What stands out by less than this share of its width is a bump or a corner of the palm.
const PROUD: f32 = 0.8;
/// And by less than this share of how far the hand may reach, a fold or a nail.
const LEAST: f32 = 0.05;

/// Something that stands out of the hand.
pub struct Stub {
    pub tip: Vec3,
    pub middle: Vec3,
    /// Where it meets the rest of the hand.
    pub web: Vec3,
    /// How far it stands out, and how wide it is.
    pub long: f32,
    pub width: f32,
    /// Whether it stands out far enough for its width to be a finger.
    pub stands: bool,
}

/// An island of cubes, the farthest from the wrist first.
struct Island {
    top: u32,
    cubes: Vec<usize>,
    /// Others have joined it, so it is the palm and no longer one finger.
    palm: bool,
}

/// What stands out of the hand in `volume`, going away from the wrist.
pub fn stubs(volume: &Volume, wrist: Vec3, ahead: Vec3, reach: f32) -> Vec<Stub> {
    let strides = volume.strides().map(|s| s as isize);
    let mut around = Vec::with_capacity(26);
    for i in 0..27isize {
        let [x, y, z] = [i % 3 - 1, i / 3 % 3 - 1, i / 9 - 1];
        let sides = x.abs() + y.abs() + z.abs();
        if sides > 0 {
            around.push((x * strides[0] + y * strides[1] + z * strides[2], STEPS[sides as usize - 1]));
        }
    }
    let solid = &volume.solid;
    let at = |i: usize| volume.center(volume.at(i));
    let along = |i: usize| (at(i) - wrist).dot(ahead);
    // How far every cube is from the wrist, on a way inside the hand.
    let mut far = vec![u32::MAX; solid.len()];
    let mut open = BinaryHeap::new();
    for i in (0..solid.len()).filter(|i| solid[*i]) {
        if along(i).abs() < volume.cell && at(i).distance(wrist) < reach * 0.45 {
            far[i] = 0;
            open.push(Reverse((0, i)));
        }
    }
    while let Some(Reverse((so_far, i))) = open.pop() {
        if so_far > far[i] {
            continue;
        }
        for (stride, step) in &around {
            let n = i.wrapping_add_signed(*stride);
            if solid.get(n) == Some(&true) && so_far + step < far[n] && along(n) > 0.0 {
                far[n] = so_far + step;
                open.push(Reverse((far[n], n)));
            }
        }
    }
    let mut order: Vec<usize> = (0..solid.len()).filter(|i| far[*i] != u32::MAX).collect();
    order.sort_by_key(|i| Reverse(far[*i]));

    let mut out = Vec::new();
    let mut of = vec![usize::MAX; solid.len()];
    let mut islands: Vec<Island> = Vec::new();
    let mut joined: Vec<usize> = Vec::new();
    fn root(joined: &mut [usize], mut i: usize) -> usize {
        while joined[i] != i {
            joined[i] = joined[joined[i]];
            i = joined[i];
        }
        i
    }
    let cells = |d: u32| d as f32 / STEPS[0] as f32;
    let width = |island: &Island, level: u32| {
        let long = cells(island.top - level).max(1.0);
        2.0 * (island.cubes.len() as f32 / long / std::f32::consts::PI).sqrt()
    };
    let stands_out = |island: &Island, level: u32| {
        let long = cells(island.top - level);
        long >= width(island, level) * PROUD && long * volume.cell >= reach * LEAST
    };
    for i in order {
        let level = far[i];
        let mut near: Vec<usize> = Vec::new();
        for (stride, _) in &around {
            let n = i.wrapping_add_signed(*stride);
            if of.get(n).is_some_and(|o| *o != usize::MAX) {
                let island = root(&mut joined, of[n]);
                if !near.contains(&island) {
                    near.push(island);
                }
            }
        }
        // The one that started farthest takes in the others.
        near.sort_by_key(|k| Reverse(islands[*k].top));
        let Some(&keep) = near.first() else {
            of[i] = islands.len();
            joined.push(islands.len());
            islands.push(Island { top: level, cubes: vec![i], palm: false });
            continue;
        };
        let big = |k: &&usize| islands[**k].palm || stands_out(&islands[**k], level);
        let meet = near.iter().filter(big).count() >= 2;
        for (order, &k) in near.iter().enumerate() {
            let island = &islands[k];
            let stands = stands_out(island, level);
            // What stands out ends where it meets another one. A bump ends wherever it is taken in.
            let ends = !island.palm && if stands { meet } else { order > 0 };
            if !ends || cells(island.top - level) < 3.0 {
                continue;
            }
            let middle = island.top - (island.top - level) / 2;
            let mean = |from: u32, to: u32| {
                let some = island.cubes.iter().filter(|c| far[**c] >= from && far[**c] <= to);
                let (sum, count) = some.fold((Vec3::ZERO, 0), |(s, n), c| (s + at(*c), n + 1));
                (count > 0).then(|| sum / count as f32)
            };
            let tip = mean(island.top.saturating_sub(2 * STEPS[0]), island.top);
            let web = mean(level, level + 3 * STEPS[0]);
            let half = mean(middle.saturating_sub(2 * STEPS[0]), middle + 2 * STEPS[0]);
            if let (Some(tip), Some(middle), Some(web)) = (tip, half, web) {
                let long = cells(island.top - level) * volume.cell;
                out.push(Stub { tip, middle, web, long, width: width(island, level) * volume.cell, stands });
            }
        }
        if meet {
            islands[keep].palm = true;
        }
        for &k in &near[1..] {
            joined[k] = keep;
            let cubes = std::mem::take(&mut islands[k].cubes);
            islands[keep].palm |= islands[k].palm;
            islands[keep].cubes.extend(cubes);
        }
        of[i] = keep;
        islands[keep].cubes.push(i);
    }
    out
}

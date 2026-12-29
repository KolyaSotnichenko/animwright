//! Fingers that are pieces of their own, each a mesh or an island of one. The piece itself says
//! where its bones run, and it moves with them and with the hand at its root, with nothing else.

use std::collections::HashMap;

use glam::Vec3;

use crate::fingers::{BENDS, Finger, THUMB_BENDS};
use crate::model::Model;

/// A finger is taken to be at least this long when its piece is looked for, in parts of the height.
const SHORT: f32 = 0.035;
/// Such a piece is longer than this share of its width.
const LONG: f32 = 0.9;
/// And what has at least this many such fingers is made of them.
const ENOUGH: usize = 3;
/// The knuckle lies this far along the piece from the end that is in the palm.
const KNUCKLE: f32 = 0.12;
/// Where the second joint of a short thumb is.
const SWINGS: f32 = 0.15;
/// Over this share of the way from there the hand lets go of the finger.
const ROOT: f32 = 0.3;
/// Pieces shorter than so many widths bend once, and shorter than so many twice.
const BONES: [f32; 2] = [1.8, 3.0];

/// The piece that one finger is.
pub struct Own {
    pub digit: usize,
    /// Its points, counted through all surfaces of the model.
    pub points: Vec<usize>,
    /// How many of the three bones move it.
    pub bones: usize,
}

/// The connected pieces of the model, as lists of places in the list of all points.
fn islands(model: &Model, skip: &dyn Fn(&str) -> bool) -> Vec<Vec<usize>> {
    let grain = model.height * 1e-4;
    let mut same = HashMap::new();
    let mut group = Vec::new();
    let mut base = 0;
    fn find(group: &mut [usize], mut i: usize) -> usize {
        while group[i] != i {
            group[i] = group[group[i]];
            i = group[i];
        }
        i
    }
    for part in &model.parts {
        for p in &part.points {
            let i = group.len();
            let key = (*p / grain).round().to_array().map(|v| v as i32);
            group.push(*same.entry(key).or_insert(i));
        }
        if !skip(&part.name) {
            for t in &part.triangles {
                let [a, b, c] = t.map(|i| base + i as usize);
                for (a, b) in [(a, b), (b, c)] {
                    let (a, b) = (find(&mut group, a), find(&mut group, b));
                    group[a] = b;
                }
            }
        }
        base += part.points.len();
    }
    let mut out = std::collections::BTreeMap::<usize, Vec<usize>>::new();
    for i in 0..group.len() {
        out.entry(find(&mut group, i)).or_default().push(i);
    }
    out.into_values().collect()
}

/// The direction in which a set of points is longest.
fn axis(points: &[Vec3], middle: Vec3, from: Vec3) -> Vec3 {
    let mut way = from;
    for _ in 0..30 {
        let next: Vec3 = points.iter().map(|p| (*p - middle) * (*p - middle).dot(way)).sum();
        way = next.normalize_or(way);
    }
    way
}

/// Finds the piece of each finger of one hand, and lays the bones of those fingers along them. None
/// when the hand is one skin.
pub fn take(model: &Model, skip: &dyn Fn(&str) -> bool, wrist: Vec3, fingers: &mut [Finger]) -> Vec<Own> {
    let points: Vec<Vec3> = model.parts.iter().flat_map(|p| p.points.iter().copied()).collect();
    let islands = islands(model, skip);
    let largest = islands.iter().map(Vec::len).max().unwrap_or(0);
    let mut taken = vec![false; islands.len()];
    let mut found = Vec::new();
    for (n, finger) in fingers.iter().enumerate() {
        let [knuckle, _, _, tip] = finger.at;
        // What was found of a short thumb may be a small part of it.
        let long = knuckle.distance(tip).max(model.height * SHORT);
        // The piece that the tip of the finger is in: all of it on this side of the wrist and no
        // longer than a finger.
        let fits = |island: &[usize]| {
            island.len() < largest
                && island.iter().all(|p| points[*p].distance(tip) < long * 1.6)
                && island.iter().all(|p| points[*p].distance(wrist) > long * 0.15)
        };
        let near = |island: &[usize]| island.iter().map(|p| points[*p].distance(tip)).fold(f32::INFINITY, f32::min);
        let best = (0..islands.len())
            .filter(|i| !taken[*i] && islands[*i].len() >= 8 && fits(&islands[*i]))
            .map(|i| (i, near(&islands[i])))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .filter(|b| b.1 < long * 0.35);
        let Some((i, _)) = best else { continue };
        let own: Vec<Vec3> = islands[i].iter().map(|p| points[*p]).collect();
        let middle = own.iter().sum::<Vec3>() / own.len() as f32;
        let mut way = axis(&own, middle, (tip - knuckle).normalize_or(Vec3::X));
        if way.dot(tip - wrist) < 0.0 {
            way = -way;
        }
        let along = |p: &Vec3| (*p - middle).dot(way);
        let (from, to) = own.iter().map(along).fold((f32::MAX, f32::MIN), |(l, h), a| (l.min(a), h.max(a)));
        let mut thick: Vec<f32> = own.iter().map(|p| (*p - middle).reject_from(way).length()).collect();
        thick.sort_by(f32::total_cmp);
        let width = thick[thick.len() / 2] * 2.0;
        if to - from < width * LONG {
            continue;
        }
        taken[i] = true;
        let bones = match (to - from) / width.max(1e-6) {
            r if r < BONES[0] => 1,
            r if r < BONES[1] => 2,
            _ => 3,
        };
        found.push((n, i, bones, middle + way * from, middle + way * to));
    }
    if found.len() < ENOUGH {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (n, i, bones, base, tip) in found {
        let finger = &mut fingers[n];
        let knuckle = base.lerp(tip, KNUCKLE);
        let bends = if finger.digit == 0 { THUMB_BENDS } else { BENDS };
        // A short thumb turns little at its root in a fist and much at its next joint, so that joint
        // goes to the root.
        let first = if finger.digit == 0 && bones < 3 { SWINGS } else { bends[0] };
        finger.at = [knuckle, knuckle.lerp(tip, first), knuckle.lerp(tip, bends[1]), tip];
        out.push(Own { digit: finger.digit, points: islands[i].clone(), bones });
    }
    out
}

/// How much of a point of the piece of this finger the hand has, and each of its three bones.
pub fn shares(finger: &Finger, bones: usize, p: Vec3) -> [f32; 4] {
    let [knuckle, first, second, tip] = finger.at;
    let way = tip - knuckle;
    let along = (p - knuckle).dot(way) / way.length_squared().max(1e-12);
    let smooth = |t: f32| {
        let t = t.clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    // From the root, where it is all hand, over the knuckle into the finger.
    let held = smooth((along + KNUCKLE) / (ROOT + KNUCKLE));
    let beyond = |joint: Vec3, has: bool| {
        let at = (joint - knuckle).dot(way) / way.length_squared().max(1e-12);
        if has { smooth((along - at) / 0.25 + 0.5) } else { 0.0 }
    };
    let (two, three) = (beyond(first, bones > 1), beyond(second, bones > 2));
    [1.0 - held, held * (1.0 - two), held * two * (1.0 - three), held * two * three]
}

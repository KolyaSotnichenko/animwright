//! Fingers that are pieces of their own, each a mesh or an island of one. The piece itself says
//! where its bones run, and it moves with them and with the hand at its root, with nothing else.

use std::collections::HashMap;

use animwright_core::shell;
use glam::Vec3;

use crate::fingers::{BENDS, Finger, THUMB_BENDS};
use crate::model::Model;

/// A finger is taken to be at least this long when its piece is looked for, in parts of the height.
const SHORT: f32 = 0.035;
/// Such a piece is longer than this share of its width.
const LONG: f32 = 0.9;
/// And what has at least this many such fingers is made of them.
const ENOUGH: usize = 3;
/// A finger's piece comes this near to the tip that was found, and covers at least this share of
/// the finger on its way there, both in shares of the finger from its knuckle. A nail, the cap of a
/// tip or the last segment of a finger does not.
const REACHES: f32 = 0.85;
const COVERS: f32 = 0.5;
/// The pieces that a finger grows from come this near to the wrist, in shares of the way from there
/// to the farthest knuckle.
const PALM: f32 = 0.6;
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

/// A piece that may be one finger.
struct Candidate {
    bones: usize,
    /// Its ends, the one in the palm first.
    ends: (Vec3, Vec3),
}

/// The triangles of a piece, by their corners.
fn triangles(model: &Model, of: &[usize]) -> Vec<[Vec3; 3]> {
    let points: Vec<Vec3> = model.parts.iter().flat_map(|p| p.points.iter().copied()).collect();
    let mut own = vec![false; points.len()];
    of.iter().for_each(|i| own[*i] = true);
    let mut out = Vec::new();
    let mut base = 0;
    for part in &model.parts {
        let all = part.triangles.iter().map(|t| t.map(|i| base + i as usize));
        out.extend(all.filter(|t| own[t[0]]).map(|t| t.map(|i| points[i])));
        base += part.points.len();
    }
    out
}

/// Whether the piece is the finger itself, not a thing on it or a part of it: it reaches the tip,
/// covers most of the finger, grows from a palm at its root and lies on no palm farther out.
/// `palm` are the triangles of the pieces that reach the wrist.
fn finger_of(own: &[Vec3], [knuckle, tip]: [Vec3; 2], palm: &[[Vec3; 3]], wrist: Vec3) -> Option<Candidate> {
    let middle = own.iter().sum::<Vec3>() / own.len() as f32;
    let mut way = axis(own, middle, (tip - knuckle).normalize_or(Vec3::X));
    if way.dot(tip - wrist) < 0.0 {
        way = -way;
    }
    let along = |p: &Vec3| (*p - middle).dot(way);
    let (from, to) = own.iter().map(along).fold((f32::MAX, f32::MIN), |(l, h), a| (l.min(a), h.max(a)));
    let mut thick: Vec<f32> = own.iter().map(|p| (*p - middle).reject_from(way).length()).collect();
    thick.sort_by(f32::total_cmp);
    let width = thick[thick.len() / 2] * 2.0;
    if to - from < width * LONG {
        return None;
    }
    let length = tip - knuckle;
    let at = |p: Vec3| (p - knuckle).dot(length) / length.length_squared().max(1e-12);
    let (begins, ends) = (at(middle + way * from), at(middle + way * to));
    if ends < REACHES || ends.min(1.0) - begins.max(0.0) < COVERS {
        return None;
    }
    // Only what is near the piece can touch it.
    let reach = Vec3::splat(width);
    let span = |all: &[Vec3]| all.iter().fold((Vec3::MAX, Vec3::MIN), |(l, h), p| (l.min(*p), h.max(*p)));
    let (low, high) = span(own);
    let near: Vec<&[Vec3; 3]> = palm
        .iter()
        .filter(|t| {
            let (from, to) = span(*t);
            to.cmpge(low - reach).all() && from.cmple(high + reach).all()
        })
        .collect();
    let touches = |p: &Vec3, far: f32| {
        near.iter().any(|[a, b, c]| {
            let share = shell::nearest(*p, *a, *b, *c);
            p.distance(*a * share[0] + *b * share[1] + *c * share[2]) <= far
        })
    };
    let half = (from + to) / 2.0;
    let rooted = own.iter().filter(|p| along(p) <= half).any(|p| touches(p, width * 0.75));
    let outer: Vec<&Vec3> = own.iter().filter(|p| along(p) > half + (to - half) * 0.3).collect();
    let lies = outer.iter().filter(|p| touches(p, width * 0.35)).count() * 2 > outer.len();
    let bones = match (to - from) / width.max(1e-6) {
        r if r < BONES[0] => 1,
        r if r < BONES[1] => 2,
        _ => 3,
    };
    (rooted && !lies).then_some(Candidate { bones, ends: (middle + way * from, middle + way * to) })
}

/// Finds the piece of each finger of one hand, and lays the bones of those fingers along them. None
/// when the hand is one skin, also one with nails on it or with segments of its own: those are
/// left as they were found.
pub fn take(model: &Model, skip: &dyn Fn(&str) -> bool, wrist: Vec3, fingers: &mut [Finger]) -> Vec<Own> {
    let points: Vec<Vec3> = model.parts.iter().flat_map(|p| p.points.iter().copied()).collect();
    let islands = islands(model, skip);
    let largest = islands.iter().map(Vec::len).max().unwrap_or(0);
    // How near each comes to the wrist.
    let from_wrist: Vec<f32> = islands
        .iter()
        .map(|all| all.iter().map(|p| points[*p].distance(wrist)).fold(f32::INFINITY, f32::min))
        .collect();
    let knuckles = fingers.iter().map(|f| f.at[0].distance(wrist)).fold(0.0, f32::max);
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
        let mut candidates: Vec<(usize, f32)> = (0..islands.len())
            .filter(|i| !taken[*i] && islands[*i].len() >= 8 && fits(&islands[*i]))
            .map(|i| (i, near(&islands[i])))
            .filter(|b| b.1 < long * 0.35)
            .collect();
        if candidates.is_empty() {
            continue;
        }
        candidates.sort_by(|a, b| a.1.total_cmp(&b.1));
        let palm: Vec<usize> = (0..islands.len())
            .filter(|i| from_wrist[*i] < knuckles * PALM && !candidates.iter().any(|c| c.0 == *i))
            .flat_map(|i| islands[i].iter().copied())
            .collect();
        let palm = triangles(model, &palm);
        let best = candidates.iter().find_map(|(i, _)| {
            let own: Vec<Vec3> = islands[*i].iter().map(|p| points[*p]).collect();
            Some((*i, finger_of(&own, [knuckle, tip], &palm, wrist)?))
        });
        let Some((i, candidate)) = best else { continue };
        taken[i] = true;
        found.push((n, i, candidate.bones, candidate.ends.0, candidate.ends.1));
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

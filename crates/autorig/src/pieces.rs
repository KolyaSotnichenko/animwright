//! Pieces that are not joined to the rest, whether each is a mesh of its own or an island of one.
//!
//! Small things that are stacked or hang together, such as a badge with what is pinned on it or a
//! net, are far from every bone and each gets other weights of the body under it, so they sink in,
//! are pressed flat and come apart. Each such cluster moves as one thing with one place.

use animwright_core::shell;
use glam::Vec3;
use rayon::prelude::*;

use crate::bind::{Weights, strongest};
use crate::dress::Dress;
use crate::fingers;

/// A piece this far across at most is small, in parts of the height.
const SMALL: f32 = 0.12;
/// Surfaces this near touch.
const TOUCH: f32 = 0.004;
/// One small piece lies on another when this share of the surface of the smaller one touches it.
const LYING: f32 = 0.15;
/// A strand has less surface than this share of the square of how far across it is. Strands hang
/// together by touching alone, as those of a net do.
const STRAND: f32 = 0.8;
/// What lies on something adds little to it: together they are this much across at most, in shares
/// of the larger one.
const COMPACT: f32 = 1.5;
/// A piece is tucked under others when they cover this share of it, this far out at most.
const COVERED: f32 = 0.6;
const OVER: f32 = 0.03;
/// But what grows to more than this is no one thing.
const LARGE: f32 = 0.25;
/// And a cluster farther than this from everything else stays as it is.
const FREE: f32 = 0.07;
/// Weights that differ from those under the cluster by no more than this share move nearly alike.
const NEARLY: f32 = 0.25;

type Box3 = (Vec3, Vec3);

fn bounds(points: &[Vec3], of: &[usize]) -> Box3 {
    let all = of.iter().map(|p| points[*p]);
    all.fold((Vec3::MAX, Vec3::MIN), |(l, h), p| (l.min(p), h.max(p)))
}

/// The surface of a piece: its triangles, the places on it that stand for equal shares of them, and
/// how large it is.
struct Skin {
    triangles: Vec<[Vec3; 3]>,
    places: Vec<(Vec3, Vec3, f32)>,
    area: f32,
}

impl Skin {
    fn new(triangles: Vec<[Vec3; 3]>) -> Self {
        let mut places = Vec::new();
        for [a, b, c] in &triangles {
            let normal = (*b - *a).cross(*c - *a);
            let (middle, area) = ((*a + *b + *c) / 3.0, normal.length() / 2.0);
            let spread = [middle, middle.lerp(*a, 0.6), middle.lerp(*b, 0.6), middle.lerp(*c, 0.6)];
            places.extend(spread.map(|p| (p, normal.normalize_or_zero(), area / 4.0)));
        }
        let area = places.iter().map(|p| p.2).sum();
        Self { triangles, places, area }
    }

    fn touches(&self, p: Vec3, near: f32) -> bool {
        self.triangles.iter().any(|[a, b, c]| {
            let share = shell::nearest(p, *a, *b, *c);
            p.distance_squared(*a * share[0] + *b * share[1] + *c * share[2]) <= near * near
        })
    }

    /// The share of this surface that touches the other.
    fn on(&self, other: &Self, near: f32) -> f32 {
        let touching: f32 = self.places.iter().filter(|p| other.touches(p.0, near)).map(|p| p.2).sum();
        touching / self.area.max(1e-12)
    }

    /// The share of this surface that has another in front of it, seen from the bones.
    fn covered(&self, by: &[Vec<[Vec3; 3]>], lines: &[(Vec3, Vec3)], far: f32) -> f32 {
        let outward = |p: Vec3| {
            let on = |(a, b): &(Vec3, Vec3)| {
                let along = *b - *a;
                *a + along * ((p - *a).dot(along) / along.length_squared().max(1e-12)).clamp(0.0, 1.0)
            };
            let nearest = lines.iter().map(on).min_by(|a, b| p.distance_squared(*a).total_cmp(&p.distance_squared(*b)));
            nearest.map_or(Vec3::ZERO, |n| (p - n).normalize_or_zero())
        };
        // Only the side that looks away from the bones says whether something lies over it.
        let outer: Vec<_> =
            self.places.iter().map(|p| (p, outward(p.0))).filter(|(p, way)| p.1.dot(*way).abs() > 0.5).collect();
        // Only what comes within reach is looked through, for a model may have very many triangles.
        let span = |of: &mut dyn Iterator<Item = Vec3>| {
            of.fold((Vec3::MAX, Vec3::MIN), |(low, high), p| (low.min(p), high.max(p)))
        };
        let (low, high) = span(&mut self.places.iter().map(|p| p.0));
        let (low, high) = (low - Vec3::splat(far * 1.1), high + Vec3::splat(far * 1.1));
        let within = |t: &&[Vec3; 3]| {
            let (from, to) = span(&mut t.iter().copied());
            to.cmpge(low).all() && from.cmple(high).all()
        };
        let by: Vec<&[Vec3; 3]> = by.iter().flatten().filter(within).collect();
        let under = |p: Vec3, way: Vec3| by.iter().any(|t| ray(p + way * far * 0.02, way, t).is_some_and(|d| d < far));
        let all: f32 = outer.iter().map(|o| o.0.2).sum();
        let covered: f32 = outer.iter().filter(|(p, way)| under(p.0, *way)).map(|o| o.0.2).sum();
        covered / all.max(1e-12)
    }
}

/// How far along a ray a triangle is.
fn ray(from: Vec3, way: Vec3, [a, b, c]: &[Vec3; 3]) -> Option<f32> {
    let (one, two) = (*b - *a, *c - *a);
    let across = way.cross(two);
    let det = one.dot(across);
    if det.abs() < 1e-12 {
        return None;
    }
    let to = from - *a;
    let u = to.dot(across) / det;
    let again = to.cross(one);
    let v = way.dot(again) / det;
    let far = two.dot(again) / det;
    (u >= 0.0 && v >= 0.0 && u + v <= 1.0 && far > 0.0).then_some(far)
}

/// The triangles of every group of points.
fn surfaces(dress: &Dress, group: &[usize], count: usize) -> Vec<Vec<[Vec3; 3]>> {
    let mut out = vec![Vec::new(); count];
    let mut base = 0;
    for part in &dress.model.parts {
        for t in &part.triangles {
            let t = t.map(|i| dress.first[base + i as usize]);
            if group[t[0]] < count {
                out[group[t[0]]].push(t.map(|i| dress.points[i]));
            }
        }
        base += part.points.len();
    }
    out
}

fn lines(dress: &Dress) -> Vec<(Vec3, Vec3)> {
    dress.bones.iter().flat_map(|b| b.lines.iter().copied()).collect()
}

/// Which of these pieces, each given by its points, are small and mostly tucked under larger ones.
pub fn tucked(dress: &Dress, pieces: &[Vec<usize>]) -> Vec<bool> {
    let height = dress.model.height;
    let small = |of: &[usize]| {
        let (low, high) = bounds(dress.points, of);
        low.distance(high) < height * SMALL
    };
    let groups = |all: &mut dyn Iterator<Item = (usize, &[usize])>, count: usize| {
        let mut group = vec![usize::MAX; dress.points.len()];
        all.for_each(|(k, of)| of.iter().for_each(|p| group[*p] = k));
        surfaces(dress, &group, count)
    };
    let mut own = pieces.iter().enumerate().filter(|(_, of)| small(of)).map(|(k, of)| (k, of.as_slice()));
    let own = groups(&mut own, pieces.len());
    let mut large = dress.layers.islands().filter(|of| !small(of)).map(|of| (0, of));
    let large = groups(&mut large, 1);
    let lines = lines(dress);
    let one = |triangles: Vec<[Vec3; 3]>| {
        !triangles.is_empty() && Skin::new(triangles).covered(&large, &lines, height * OVER) >= COVERED
    };
    own.into_par_iter().map(one).collect()
}

/// Gives every cluster of small loose pieces the weights of one place of what is under it, and
/// returns the points of each cluster that it moved so.
pub fn pin(dress: &Dress, weights: &mut [Weights]) -> Vec<Vec<usize>> {
    let (model, points, layers) = (dress.model, dress.points, dress.layers);
    let height = model.height;
    let lines = lines(dress);
    let through = |(low, high): Box3| {
        lines.iter().any(|(a, b)| {
            (0..=50).any(|i| {
                let p = a.lerp(*b, i as f32 / 50.0);
                p.cmpge(low).all() && p.cmple(high).all()
            })
        })
    };
    let hand = |b: u16| {
        let name = dress.bones[usize::from(b)].name.as_str();
        name.starts_with("hand_") || ["l", "r"].iter().any(|side| fingers::is_finger(name, side))
    };
    let marked = |p: usize| dress.regions.is_some_and(|r| r.is_woven(p) || r.only(p).is_some());
    let islands: Vec<&[usize]> = layers.islands().collect();
    let boxes: Vec<Box3> = islands.iter().map(|i| bounds(points, i)).collect();
    let mut island = vec![usize::MAX; points.len()];
    islands.iter().enumerate().for_each(|(i, all)| all.iter().for_each(|p| island[*p] = i));
    let triangles = surfaces(dress, &island, islands.len());
    let across = |i: usize| boxes[i].0.distance(boxes[i].1);
    // What can lie over something, or under something.
    let large: Vec<Vec<[Vec3; 3]>> =
        (0..islands.len()).filter(|i| across(*i) >= height * SMALL).map(|i| triangles[i].clone()).collect();
    // What is loose and small, and no part of the body that a bone runs through. What is tucked under
    // a garment is no thing that lies on it.
    let loose: Vec<usize> = (1..islands.len())
        .filter(|i| {
            let of_a_hand: f32 = islands[*i].iter().flat_map(|p| weights[*p]).filter(|w| hand(w.0)).map(|w| w.1).sum();
            across(*i) < height * SMALL
                && of_a_hand < islands[*i].len() as f32 * 0.3
                && !islands[*i].iter().any(|p| marked(*p))
                && !through(boxes[*i])
        })
        .collect();
    let small: Vec<(usize, Skin)> = loose
        .into_par_iter()
        .map(|i| (i, Skin::new(triangles[i].clone())))
        .filter(|(_, skin)| skin.covered(&large, &lines, height * OVER) < COVERED)
        .collect();
    let near = height * TOUCH;
    let strand = |k: usize| small[k].1.area < across(small[k].0).powi(2) * STRAND;
    let mut pairs: Vec<(bool, f32, usize, usize)> = Vec::new();
    for a in 0..small.len() {
        for b in a + 1..small.len() {
            let ((low, high), (other_low, other_high)) = (boxes[small[a].0], boxes[small[b].0]);
            let margin = Vec3::splat(near);
            if !((high + margin).cmpge(other_low).all() && (low - margin).cmple(other_high).all()) {
                continue;
            }
            let (less, more) = if small[a].1.area < small[b].1.area { (a, b) } else { (b, a) };
            let lying = small[less].1.on(&small[more].1, near);
            let hangs = (strand(a) || strand(b)) && (lying > 0.0 || small[more].1.on(&small[less].1, near) > 0.0);
            if hangs || lying >= LYING {
                pairs.push((hangs, lying, a, b));
            }
        }
    }
    // What hangs together first, and then from the closest contact on.
    pairs.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.total_cmp(&a.1)));
    let mut cluster: Vec<usize> = (0..small.len()).collect();
    fn find(cluster: &mut [usize], mut i: usize) -> usize {
        while cluster[i] != i {
            cluster[i] = cluster[cluster[i]];
            i = cluster[i];
        }
        i
    }
    // How far each cluster reaches, and how far across its largest piece is.
    let mut reach: Vec<(Box3, f32)> = small.iter().map(|(i, _)| (boxes[*i], across(*i))).collect();
    for (hangs, _, a, b) in pairs {
        let (a, b) = (find(&mut cluster, a), find(&mut cluster, b));
        if a == b {
            continue;
        }
        let ((one, first), (two, second)) = (reach[a], reach[b]);
        let both = (one.0.min(two.0), one.1.max(two.1));
        let largest = first.max(second);
        if !hangs && both.0.distance(both.1) > largest * COMPACT {
            continue;
        }
        cluster[a] = b;
        reach[b] = (both, largest);
    }
    let mut clusters = std::collections::BTreeMap::<usize, Vec<usize>>::new();
    for i in 0..small.len() {
        clusters.entry(find(&mut cluster, i)).or_default().push(i);
    }
    let mut own = vec![false; islands.len()];
    small.iter().for_each(|(i, _)| own[*i] = true);
    // What the clusters sit on, as a whole and piece by piece, each sorted once. No place beyond
    // reach counts.
    let near_enough = height * FREE + near;
    let rest = layers.surface(near_enough, &|i| !own[i]);
    let mut apart = std::collections::HashMap::new();
    let mut place = vec![None; points.len()];
    let mut moved = Vec::new();
    for members in clusters.values() {
        let all: Vec<usize> = members.iter().flat_map(|k| islands[small[*k].0].iter().copied()).collect();
        let (low, high) = bounds(points, &all);
        if low.distance(high) > height * LARGE {
            continue;
        }
        // What it sits on is the piece that is nearest to most of the places where it is attached,
        // and the place is the one right behind the middle of those.
        let samples: Vec<Vec3> = members.iter().flat_map(|k| small[*k].1.places.iter().map(|p| p.0)).collect();
        let step = samples.len().div_ceil(200).max(1);
        let spots: Vec<(Vec3, usize, f32)> = samples
            .par_iter()
            .step_by(step)
            .filter_map(|p| rest.spot(*p).map(|(corners, far)| (*p, island[corners[0].0], far)))
            .collect();
        let Some(closest) = spots.iter().map(|s| s.2).min_by(f32::total_cmp) else { continue };
        if closest > height * FREE {
            continue;
        }
        let attached: Vec<_> = spots.iter().filter(|s| s.2 <= closest + near).collect();
        let votes = |i: usize| attached.iter().filter(|s| s.1 == i).count();
        let Some(under) = attached.iter().map(|s| s.1).max_by_key(|i| (votes(*i), std::cmp::Reverse(*i))) else {
            continue;
        };
        let held: Vec<Vec3> = attached.iter().filter(|s| s.1 == under).map(|s| s.0).collect();
        let middle = held.iter().sum::<Vec3>() / held.len() as f32;
        let support = apart.entry(under).or_insert_with(|| layers.surface(near_enough, &|i| i == under));
        // The middle of what is held around a bend may be farther off than any one of its places.
        let nearest = || held.iter().min_by(|a, b| a.distance_squared(middle).total_cmp(&b.distance_squared(middle)));
        let Some((spot, _)) = support.spot(middle).or_else(|| support.spot(*nearest()?)) else { continue };
        let mut sums = vec![0.0; dress.bones.len()];
        for (corner, share) in spot {
            weights[dress.first[corner]].iter().for_each(|(b, w)| sums[usize::from(*b)] += w * share);
        }
        let one = strongest(sums.into_iter().enumerate().map(|(b, w)| (b as u16, w)));
        // What already moves nearly as the place under it does, such as an eye in a head, stays.
        // What lies on a hand is its skin, or moves finely with it.
        if one.iter().filter(|w| hand(w.0)).map(|w| w.1).sum::<f32>() > 0.3 {
            continue;
        }
        // Half the sum of the differences, as both add up to one.
        let differs = |w: &Weights, from: &Weights| {
            let has = |bone: u16| w.iter().filter(|w| w.0 == bone).map(|w| w.1).sum::<f32>();
            from.iter().map(|o| (o.1 - has(o.0)).max(0.0)).sum::<f32>()
        };
        let first = weights[all[0]];
        // What is stacked has to be one hard thing, or one part of it comes through another.
        let slack = if members.len() > 1 { 0.01 } else { NEARLY };
        if all.iter().all(|p| differs(&weights[*p], &one) <= NEARLY && differs(&weights[*p], &first) <= slack) {
            continue;
        }
        all.iter().for_each(|p| place[*p] = Some(one));
        moved.push(all);
    }
    for (weights, first) in weights.iter_mut().zip(dress.first) {
        if let Some(one) = place[*first] {
            *weights = one;
        }
    }
    moved
}

//! Pieces that are not joined to the rest, whether each is a mesh of its own or an island of one.
//!
//! Small things that are stacked or hang together, such as a badge with what is pinned on it or a
//! net, are far from every bone and each gets other weights of the body under it, so they sink in,
//! are pressed flat and come apart. Each such cluster moves as one thing with one place.

use glam::Vec3;

use crate::bind::{Weights, strongest};
use crate::dress::Dress;
use crate::fingers;

/// A piece this far across at most is small, in parts of the height.
const SMALL: f32 = 0.12;
/// Small pieces whose boxes are this near belong together.
const TOGETHER: f32 = 0.004;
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

/// Gives every cluster of small loose pieces the weights of one place of what is under it.
pub fn pin(dress: &Dress, weights: &mut [Weights]) {
    let (model, points, layers) = (dress.model, dress.points, dress.layers);
    let height = model.height;
    let lines: Vec<(Vec3, Vec3)> = dress.bones.iter().flat_map(|b| b.lines.iter().copied()).collect();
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
    // What is loose and small, and no part of the body that a bone runs through.
    let small: Vec<usize> = (1..islands.len())
        .filter(|i| {
            let (low, high) = boxes[*i];
            let of_a_hand: f32 = islands[*i].iter().flat_map(|p| weights[*p]).filter(|w| hand(w.0)).map(|w| w.1).sum();
            low.distance(high) < height * SMALL
                && of_a_hand < islands[*i].len() as f32 * 0.3
                && !islands[*i].iter().any(|p| marked(*p))
                && !through(boxes[*i])
        })
        .collect();
    let mut cluster: Vec<usize> = (0..small.len()).collect();
    fn find(cluster: &mut [usize], mut i: usize) -> usize {
        while cluster[i] != i {
            cluster[i] = cluster[cluster[i]];
            i = cluster[i];
        }
        i
    }
    let near = Vec3::splat(height * TOGETHER);
    for a in 0..small.len() {
        for b in a + 1..small.len() {
            let ((low, high), (other_low, other_high)) = (boxes[small[a]], boxes[small[b]]);
            if (high + near).cmpge(other_low - near).all() && (low - near).cmple(other_high + near).all() {
                let (a, b) = (find(&mut cluster, a), find(&mut cluster, b));
                cluster[a] = b;
            }
        }
    }
    let mut clusters = std::collections::BTreeMap::<usize, Vec<usize>>::new();
    for (i, island) in small.iter().enumerate() {
        clusters.entry(find(&mut cluster, i)).or_default().push(*island);
    }
    let mut own = vec![false; islands.len()];
    small.iter().for_each(|i| own[*i] = true);
    let mut place = vec![None; points.len()];
    for members in clusters.values() {
        let all: Vec<usize> = members.iter().flat_map(|i| islands[*i].iter().copied()).collect();
        let (low, high) = bounds(points, &all);
        if low.distance(high) > height * LARGE {
            continue;
        }
        // The place of the rest that is nearest to the middle of the cluster, or, for what hangs,
        // the one where it is nearest to the cluster at all.
        let on = |i: usize| !own[i];
        let middle = all.iter().map(|p| points[*p]).sum::<Vec3>() / all.len() as f32;
        let step = all.len().div_ceil(40);
        let touching = all.iter().step_by(step).filter_map(|p| layers.spot(points[*p], &on));
        let Some(contact) = touching.min_by(|a, b| a.1.total_cmp(&b.1)) else { continue };
        let Some(under) = layers.spot(middle, &on) else { continue };
        if contact.1 > height * FREE {
            continue;
        }
        let spot = if under.1 <= contact.1 + low.distance(high) / 2.0 { under.0 } else { contact.0 };
        let mut sums = vec![0.0; dress.bones.len()];
        for (corner, share) in spot {
            weights[corner].iter().for_each(|(b, w)| sums[usize::from(*b)] += w * share);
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
        if all.iter().all(|p| differs(&weights[*p], &one) <= NEARLY && differs(&weights[*p], &first) <= NEARLY) {
            continue;
        }
        all.iter().for_each(|p| place[*p] = Some(one));
    }
    for (weights, first) in weights.iter_mut().zip(dress.first) {
        if let Some(one) = place[*first] {
            *weights = one;
        }
    }
}

//! A first skeleton for a body of any shape, from the middle lines of its limbs.
//!
//! It knows where limbs are and how they bend, not what they are for. Whoever
//! sees the picture corrects it and gives the names that fit.

use std::collections::BTreeMap;

use glam::Vec3;

use crate::file::Joint;
use crate::limbs::{self, Limb};
use crate::model::Model;
use crate::volume::Volume;

/// Places on the trunk that are nearer to each other than this share of the body's size are one joint.
const CLOSE: f32 = 0.045;
/// Shorter things than this, such as ears and claws, get no bones of their own.
const SHORT: f32 = 0.09;

/// What starts this near to the middle, in the same shares, hangs from the trunk.
const MIDDLE: f32 = 0.07;
/// Limbs that start together and run within this angle are one sheet, such as a wing or a fin.
const SHEET: f32 = 0.7;

struct Node {
    name: String,
    parent: Option<usize>,
    at: Vec3,
}

/// A limb without the part of its line that runs through the trunk.
struct Branch {
    /// From the trunk to the tip.
    line: Limb,
    /// The same limb is on the other side too. Then this is the left one.
    twin: bool,
    ground: bool,
}

pub fn draft(model: &Model, volume: &Volume) -> BTreeMap<String, Joint> {
    let limbs = limbs::limbs(volume, &limbs::depth(volume));
    if limbs.is_empty() {
        return BTreeMap::new();
    }
    // Wide wings and a long tail do not make the legs of a bird short.
    let size = volume.diagonal().min(model.height * 3.0);
    let (mut trunk, branches) = branches(&limbs, size);
    let branches = twins(branches, volume, size, model.height);
    // Only places that a branch really starts from belong to the trunk.
    trunk.retain(|t| branches.iter().any(|b| b.line.line[0].distance(*t) < size * MIDDLE));
    if trunk.is_empty() {
        trunk.push(limbs[0].line[0]);
    }
    let nodes = nodes(&trunk, &branches, volume, size);

    let round = |v: f64| (v * 10.0).round() / 10.0;
    let joint = |node: &Node| {
        let [left, forward, up] = model.percent(node.at).map(round);
        let parent = node.parent.map(|p| nodes[p].name.clone());
        (node.name.clone(), Joint { left, up, forward: Some(forward), parent, doubt: None })
    };
    nodes.iter().map(joint).collect()
}

/// The places where limbs leave the body, and the limbs from there on.
fn branches(limbs: &[Limb], size: f32) -> (Vec<Vec3>, Vec<Branch>) {
    let long = |limb: &Limb| limb.length() - limb.radius[0] > size * SHORT;
    let mut trunk: Vec<Vec3> = Vec::new();
    // Where each limb is left by another one for the last time: what lies before it is trunk.
    let mut last = vec![0usize; limbs.len()];
    let near = |limb: &Limb, p: Vec3| {
        let away = |i: &usize| limb.line[*i].distance_squared(p);
        (0..limb.line.len()).min_by(|a, b| away(a).total_cmp(&away(b))).unwrap_or(0)
    };
    for limb in limbs.iter().filter(|l| long(l)) {
        let Some(parent) = limb.parent else { continue };
        let at = near(&limbs[parent], limb.line[0]);
        // A thumb on a hand does not make the arm a trunk.
        if limb.length() > limbs[parent].length() * 0.35 {
            last[parent] = last[parent].max(at);
        }
        // What leaves a wing or an arm hangs from it, and not from the trunk.
        if limb.line[0].x.abs() < size * MIDDLE {
            trunk.push(limb.line[0]);
        }
    }
    let mut out = Vec::new();
    for (i, limb) in limbs.iter().enumerate().filter(|(_, l)| long(l)) {
        let from = last[i].min(limb.line.len() - 2);
        let line = Limb { parent: None, line: limb.line[from..].to_vec(), radius: limb.radius[from..].to_vec() };
        if line.length() - line.radius[0] > size * SHORT {
            out.push(Branch { line, twin: false, ground: false });
        }
    }
    (trunk, out)
}

/// Whether a limb goes along the middle of the body, as a tail does.
fn central(limb: &Limb, size: f32) -> bool {
    let (start, tip) = (limb.line[0], limb.tip());
    let length = start.distance(tip);
    // The line of a head often ends in one of the ears.
    tip.x.abs() < (size * 0.03).max(length * 0.1) || limb.along(0.55).x.abs() < length * 0.06
}

fn mirror(p: Vec3) -> Vec3 {
    Vec3::new(-p.x, p.y, p.z)
}

/// Finds the limbs that come in pairs, and leaves out what is only another line in the same sheet.
fn twins(mut found: Vec<Branch>, volume: &Volume, size: f32, height: f32) -> Vec<Branch> {
    found.sort_by(|a, b| b.line.length().total_cmp(&a.line.length()));
    let mut branches: Vec<Branch> = Vec::new();
    for branch in found {
        let start = branch.line.line[0];
        let way = |limb: &Limb| (limb.along(0.6) - limb.along(0.0)).normalize_or_zero();
        let foot = |limb: &Limb| limb.tip().y < height * 0.08;
        let side = |limb: &Limb| if central(limb, size) { 0.0 } else { limb.tip().x.signum() };
        let same = |b: &Branch| {
            let from = b.line.line.iter().map(|p| p.distance(start)).fold(f32::INFINITY, f32::min);
            let small = start.x.abs() > size * MIDDLE && branch.line.length() < b.line.length() * 0.5;
            let beside = side(&b.line) == side(&branch.line)
                && way(&b.line).dot(way(&branch.line)) > SHEET
                && !foot(&branch.line);
            // Two edges of one wing have wing between them, two legs have air.
            let joined =
                side(&b.line) == side(&branch.line) && !central(&branch.line, size) && !foot(&branch.line) && {
                    [0.6, 0.8, 0.95].iter().all(|s| {
                        let p = branch.line.along(*s);
                        let near = b.line.line.iter().copied().min_by(|a, b| a.distance(p).total_cmp(&b.distance(p)));
                        near.is_some_and(|q| (1..20).all(|i| volume.is_solid(p.lerp(q, i as f32 / 20.0))))
                    })
                };
            joined || from < size * MIDDLE && (small || beside)
        };
        if !branches.iter().any(same) {
            branches.push(branch);
        }
    }
    let mut out: Vec<Branch> = Vec::new();
    while !branches.is_empty() {
        let mut branch = branches.remove(0);
        if !central(&branch.line, size) {
            let away = |other: &Branch| {
                let off = |s: f32| mirror(branch.line.along(s)).distance(other.line.along(s));
                off(0.5).max(off(1.0))
            };
            let near = (0..branches.len()).min_by(|a, b| away(&branches[*a]).total_cmp(&away(&branches[*b])));
            let near = near.filter(|j| away(&branches[*j]) < size * 0.15);
            // The line on the other side may have gone another way through the same wing.
            let there = || [0.4, 0.6, 0.8].iter().all(|s| volume.is_solid(mirror(branch.line.along(*s))));
            branch.twin = near.is_some() || there();
            if branch.twin && branch.line.tip().x < 0.0 {
                branch.line.line.iter_mut().for_each(|p| *p = mirror(*p));
            }
            if let Some(j) = near {
                branches.remove(j);
            }
        }
        let (start, tip) = (branch.line.line[0], branch.line.tip());
        branch.ground = branch.twin && tip.y < height * 0.08 && start.y - tip.y > height * 0.12;
        out.push(branch);
    }
    out
}

/// A tail, a neck or a trunk bends evenly, in more places the longer it is for its thickness.
/// It begins behind `before`.
fn even(limb: &Limb, before: f32) -> Vec<Vec3> {
    let mut thick = limb.radius.clone();
    thick.sort_by(f32::total_cmp);
    let length = limb.length();
    let mut start = (limb.radius[0] / length).min(0.3);
    while start < 0.5 && limb.along(start).z > before - limb.radius[0] * 0.5 {
        start += 0.02;
    }
    let count = ((length * (1.0 - start) / thick[thick.len() / 2] / 2.5) as usize).clamp(3, 8);
    (0..count).map(|i| limb.along(start + (1.0 - start) * i as f32 / count as f32)).collect()
}

/// Where a limb gets its joints: at its start, where it bends most, and not too far apart.
fn bends(limb: &Limb, ground: bool) -> Vec<Vec3> {
    let length = limb.length();
    let steps = 60;
    let line: Vec<Vec3> = (0..=steps).map(|i| limb.along(i as f32 / steps as f32)).collect();
    // The start lies in the middle of the trunk, the joint where the limb comes out of it.
    let mut start = ((limb.radius[0] * 0.6 / length).min(0.3) * steps as f32) as usize;
    if ground {
        // A leg turns in the hip, where the trunk gets thinner towards it.
        let thinner = limb.radius.iter().position(|r| *r < limb.radius[0] * 0.75).unwrap_or(0);
        let share = thinner as f32 / limb.radius.len() as f32;
        start = start.max((share.min(0.3) * steps as f32) as usize);
    }
    let mut at = vec![start, steps];
    let most = if ground { 5 } else { 4 };
    while at.len() < most {
        let mut best = (0.0, 0);
        for pair in at.windows(2) {
            let (a, b) = (line[pair[0]], line[pair[1]]);
            let along = (b - a).normalize_or_zero();
            let between = pair[0] + 6..pair[1].saturating_sub(5);
            for (i, p) in line.iter().enumerate().filter(|(i, _)| between.contains(i)) {
                let off = (*p - a - along * (*p - a).dot(along)).length();
                if off > best.0 {
                    best = (off, i);
                }
            }
        }
        if best.0 < length * 0.03 {
            break;
        }
        at.push(best.1);
        at.sort_unstable();
    }
    // A straight limb can bend too.
    while at.len() < 4 {
        let i = (1..at.len()).max_by_key(|i| at[*i] - at[i - 1]).unwrap_or(1);
        at.insert(i, (at[i] + at[i - 1]) / 2);
    }
    at.pop();
    at.into_iter().map(|i| line[i]).collect()
}

fn nodes(trunk: &[Vec3], branches: &[Branch], volume: &Volume, size: f32) -> Vec<Node> {
    let ground = |b: &&Branch| b.ground;
    // The hindmost legs carry the pelvis. Without legs it is where the body is thickest.
    let hip = |b: &Branch| {
        let (start, joint) = (b.line.line[0], bends(&b.line, true)[0]);
        if volume.is_solid(Vec3::new(0.0, start.y, joint.z)) { start.with_z(joint.z) } else { start }
    };
    let hind = branches.iter().filter(ground).map(hip).min_by(|a, b| a.z.total_cmp(&b.z));
    let pelvis = hind.unwrap_or(trunk[0]).with_x(0.0);
    let mut places: Vec<Vec3> = Vec::new();
    for place in trunk {
        // A body that is the same on both sides has its spine in the middle.
        let place = if place.x.abs() < size * MIDDLE { place.with_x(0.0) } else { *place };
        if place.distance(pelvis) > size * CLOSE && places.iter().all(|p| p.distance(place) > size * CLOSE) {
            places.push(place);
        }
    }
    places.sort_by(|a, b| a.distance(pelvis).total_cmp(&b.distance(pelvis)));

    let mut nodes = vec![Node { name: "pelvis".into(), parent: None, at: pelvis }];
    let nearest = |nodes: &[Node], p: Vec3| {
        (0..nodes.len()).min_by(|a, b| nodes[*a].at.distance(p).total_cmp(&nodes[*b].at.distance(p))).unwrap_or(0)
    };
    let mut number = 0;
    for place in places {
        let mut parent = nearest(&nodes, place);
        let from = nodes[parent].at;
        // A long back bends in more than one place.
        let pieces = ((from.distance(place) / (size * 0.16)).round() as usize).clamp(1, 4);
        for piece in 1..=pieces {
            number += 1;
            let at = from.lerp(place, piece as f32 / pieces as f32);
            nodes.push(Node { name: format!("spine_{number}"), parent: Some(parent), at });
            parent = nodes.len() - 1;
        }
    }
    let body = nodes.len();
    let front = nodes.iter().map(|n| n.at.z).fold(f32::NEG_INFINITY, f32::max);

    let mut order: Vec<usize> = (0..branches.len()).collect();
    order.sort_by(|a, b| branches[*b].line.tip().z.total_cmp(&branches[*a].line.tip().z));
    let backwards = |b: &Branch| {
        let (start, tip) = (b.line.line[0], b.line.tip());
        !b.ground && !b.twin && tip.z < pelvis.z && tip.z < start.z - size * 0.05
    };
    // The one that reaches farthest back is the tail, others are fins and spikes.
    let tail = order.iter().rev().copied().find(|i| backwards(&branches[*i]));
    let mut used: BTreeMap<String, usize> = BTreeMap::new();
    let named = |i: usize| {
        let branch = &branches[i];
        let (start, tip) = (branch.line.line[0], branch.line.tip());
        match () {
            _ if branch.ground => "leg",
            _ if branch.twin => "limb",
            _ if tail == Some(i) => "tail",
            _ if central(&branch.line, size) && (tip.z > front || tip.z > start.z && tip.y > start.y + size * 0.05) => {
                "neck"
            }
            _ => "limb",
        }
    };
    let total = |kind: &str| order.iter().filter(|i| named(**i) == kind).count();
    for i in &order {
        let (branch, kind) = (&branches[*i], named(*i));
        let count = used.entry(kind.into()).or_default();
        *count += 1;
        let mut name = if total(kind) > 1 { format!("{kind}_{count}") } else { kind.to_owned() };
        if branch.twin {
            name.push_str("_l");
        }
        let start = branch.line.line[0];
        let on_trunk = start.x.abs() < size * MIDDLE;
        let joints = match kind {
            "tail" => even(&branch.line, pelvis.z),
            "neck" => even(&branch.line, f32::INFINITY),
            _ => bends(&branch.line, branch.ground),
        };
        // The line of a tail may start far in front of the pelvis.
        let from = if kind == "tail" { joints[0] } else { start };
        let mut parent = nearest(if on_trunk { &nodes[..body] } else { &nodes }, from);
        for (k, at) in joints.into_iter().enumerate() {
            let middle = !branch.twin && (central(&branch.line, size) || at.x.abs() < size * 0.03);
            let at = if middle { at.with_x(0.0) } else { at };
            nodes.push(Node { name: format!("{name}_{}", k + 1), parent: Some(parent), at });
            parent = nodes.len() - 1;
        }
    }
    nodes
}

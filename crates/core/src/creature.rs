//! Bodies of any other build: any number of legs with any number of joints, wings, tails, no limbs at all.
//! A pose moves the parts that `anatomy` found, or that `character.toml` lists.

use std::collections::HashMap;

use glam::{DMat3, DQuat, DVec3};

use crate::anatomy::{Anatomy, PartKind};
use crate::clip::Channel;
use crate::math::{authored, turn};
use crate::rig::{Bone, Foot, Rig, RigBone};
use crate::solve::{Frame, Placed};

/// The parts of a creature at rest, in engine space.
#[derive(Debug, Clone)]
pub struct Plan {
    /// What the body turns about: the middle between the legs.
    pub center: DVec3,
    /// Every part after the one that carries it.
    pub parts: Vec<Part>,
}

#[derive(Debug, Clone)]
pub struct Part {
    pub name: String,
    pub kind: PartKind,
    pub parent: Bone,
    pub bones: Vec<Bone>,
    /// Where each bone bends. In a part that runs against the model's own order this is not its joint.
    pub pivots: Vec<DVec3>,
    /// +1 on the left, -1 on the right, 0 in the middle.
    pub side: f64,
    /// Legs only: where the last bending bone ends, which is the ankle or the tip that stands on the ground.
    pub end: DVec3,
    pub paw: Option<Paw>,
}

#[derive(Debug, Clone)]
pub struct Paw {
    pub bone: Bone,
    pub toes: Option<Bone>,
    /// The paw rolls over these points when its heel or its toes lift.
    pub ball: DVec3,
    pub heel: DVec3,
}

const TURN: [&str; 3] = ["pitch", "yaw", "roll"];
const PLACE: [&str; 3] = ["left", "forward", "up"];
const WING: [&str; 3] = ["up", "forward", "twist"];

/// Joints that are almost straight at rest still fold, as if they were bent by this much.
const FOLD: f64 = 0.5;
/// No joint folds further than this.
const SHUT: f64 = 2.7;
/// A leg keeps this much of its bend, so that it does not lock with a jerk.
const LOOSE: f64 = 0.04;
/// A joint bent less than this at rest, in radians, is close to straight.
const STRAIGHT: f64 = 0.3;

pub(crate) fn plan(
    anatomy: &Anatomy,
    joints: &HashMap<Bone, DVec3>,
    surface: &HashMap<Bone, Vec<DVec3>>,
    bones: &HashMap<usize, Bone>,
) -> Plan {
    let mut parts: Vec<Part> = Vec::new();
    for limb in &anatomy.limbs {
        let mut own: Vec<Bone> = limb.nodes.iter().map(|n| bones[n]).collect();
        let at = |b: Bone| joints[&b];
        let before = std::iter::once(&limb.parent).chain(&limb.nodes);
        let mut pivots: Vec<DVec3> = limb
            .nodes
            .iter()
            .zip(before)
            // When the part runs up the model's skeleton, the joint of a bone is its far end.
            .map(|(node, before)| at(bones[if anatomy.above_root.contains(node) { before } else { node }]))
            .collect();
        let side = match () {
            () if limb.name.ends_with("_l") => 1.0,
            () if limb.name.ends_with("_r") => -1.0,
            () => 0.0,
        };
        let (mut end, mut paw) = (pivots[pivots.len() - 1], None);
        if limb.kind == PartKind::Leg {
            let last = own[own.len() - 1];
            let base = at(own[0]);
            let skin: Vec<DVec3> = surface.get(&last).cloned().unwrap_or_default();
            let low = skin.iter().map(|p| p.z).fold(at(last).z, f64::min);
            let flat = limb.foot.unwrap_or(own.len() > 2 && at(last).z - low < (base.z - low) * 0.6);
            if flat && own.len() > 1 {
                let toes = limb.toes.map(|t| bones[&t]);
                let ankle = at(last);
                let all: Vec<DVec3> =
                    toes.and_then(|t| surface.get(&t)).into_iter().flatten().chain(&skin).copied().collect();
                let front = all.iter().map(|p| p.y).fold(ankle.y - (ankle.z - low), f64::min);
                let back = all.iter().map(|p| p.y).fold(ankle.y, f64::max);
                // A paw in one piece rolls over its front edge, one with toes over the joint of the toes,
                // so that the toes stay where they are when the heel lifts.
                let edge = DVec3::new(ankle.x, ankle.y + (front - ankle.y) * 0.9, low);
                paw = Some(Paw {
                    bone: last,
                    toes,
                    ball: toes.map_or(edge, at),
                    heel: DVec3::new(ankle.x, ankle.y + (back - ankle.y) * 0.8, low),
                });
                end = ankle;
                own.pop();
                pivots.pop();
            } else {
                // The leg ends in a point: the lowest place of its last bone.
                end = skin.iter().copied().min_by(|a, b| a.z.total_cmp(&b.z)).unwrap_or(at(last));
            }
        }
        parts.push(Part {
            name: limb.name.clone(),
            kind: limb.kind,
            parent: bones[&limb.parent],
            bones: own,
            pivots,
            side,
            end,
            paw,
        });
    }
    let legs: Vec<DVec3> = parts.iter().filter(|p| p.kind == PartKind::Leg).map(|p| p.pivots[0]).collect();
    let center = if legs.is_empty() {
        joints[&Bone::Hips]
    } else {
        legs.iter().sum::<DVec3>() / legs.len() as f64 * DVec3::new(0.0, 1.0, 1.0)
    };
    Plan { center, parts }
}

/// The bones in the order of `Rig::bones`, and which node each of them is.
pub(crate) fn bones(anatomy: &Anatomy, name: &dyn Fn(usize) -> String) -> (Vec<RigBone>, HashMap<usize, Bone>) {
    let mut list =
        vec![RigBone { bone: Bone::Hips, name: "body".into(), node: Some(name(anatomy.root)), parent: None }];
    let mut of = HashMap::from([(anatomy.root, Bone::Hips)]);
    for limb in &anatomy.limbs {
        let mut parent = of[&limb.parent];
        let count = limb.nodes.len() + limb.toes.iter().len();
        for (i, node) in limb.nodes.iter().chain(&limb.toes).enumerate() {
            let bone = Bone::Part(list.len() as u16);
            let own = if count == 1 { limb.name.clone() } else { format!("{}_{}", limb.name, i + 1) };
            list.push(RigBone { bone, name: own, node: Some(name(*node)), parent: Some(parent) });
            of.insert(*node, bone);
            parent = bone;
        }
    }
    (list, of)
}

pub(crate) fn feet(plan: &Plan) -> Vec<Foot> {
    let legs = plan.parts.iter().filter(|p| p.kind == PartKind::Leg);
    legs.map(|leg| {
        let last = leg.bones[leg.bones.len() - 1];
        let (bone, sole) = match &leg.paw {
            Some(paw) => (paw.toes.unwrap_or(paw.bone), paw.ball),
            None => (last, leg.end),
        };
        Foot { name: leg.name.clone(), bone, sole }
    })
    .collect()
}

pub(crate) fn channels(plan: &Plan, bones: &[RigBone]) -> Vec<Channel> {
    let mut out = Vec::new();
    let mut add = |name: String, parts: &[&'static str], row: Option<&str>| {
        let count = parts.len().max(1);
        out.push(Channel { name, default: vec![0.0; count], parts: parts.to_vec(), row: row.map(str::to_owned) });
    };
    add("body".into(), &PLACE, None);
    add("body_turn".into(), &TURN, None);
    if plan.parts.iter().any(|p| p.kind == PartKind::Leg) {
        add("legs_hang".into(), &[], None);
    }
    for part in &plan.parts {
        let (name, row) = (&part.name, Some(part.name.as_str()));
        match part.kind {
            PartKind::Leg => {
                add(name.clone(), &PLACE, row);
                if part.paw.is_some() {
                    add(format!("{name}_turn"), &TURN[..2], row);
                }
                add(format!("{name}_knee"), &[], row);
            }
            // `anatomy` lets no other kind into a creature.
            PartKind::Chain | PartKind::Wing | PartKind::Rigid | PartKind::Track => {
                let parts = if part.kind == PartKind::Wing { &WING } else { &TURN };
                add(name.clone(), parts, row);
                if part.bones.len() > 1 {
                    add(format!("{name}_curl"), parts, row);
                    if part.kind == PartKind::Wing {
                        for bone in &part.bones {
                            add(
                                bones.iter().find(|b| b.bone == *bone).map(|b| b.name.clone()).unwrap_or_default(),
                                parts,
                                row,
                            );
                        }
                    }
                }
            }
        }
    }
    out
}

/// `pose(channel, delay)` is the value of a channel, `delay` frames ago. `trail` is how many frames
/// each bone of a part comes after the one before it.
pub(crate) fn solve_frame(pose: &dyn Fn(&str, f64) -> Vec<f64>, trail: &dyn Fn(&str) -> f64, rig: &Rig) -> Frame {
    let Some(plan) = &rig.plan else {
        return Frame { bones: HashMap::new(), weapon_tip: None, foot_missed_by: vec![], shapes: Vec::new() };
    };
    let rest = |bone: Bone| rig.joints[&bone];
    // Where a bone takes any point that was fixed to it at rest.
    let carry = |placed: &Placed, bone: Bone, point: DVec3| placed.position + placed.turn * (point - rest(bone));

    let moved = authored(&pose("body", 0.0));
    let turned = turn(&pose("body_turn", 0.0));
    let body =
        Placed { position: plan.center + moved + turned * (rest(Bone::Hips) - plan.center), turn: turned, size: 1.0 };
    let mut bones = HashMap::from([(Bone::Hips, body)]);
    let mut foot_missed_by = Vec::new();
    let hang = if rig.feet.is_empty() { 0.0 } else { pose("legs_hang", 0.0)[0].clamp(0.0, 1.0) };

    for part in &plan.parts {
        let name = &part.name;
        let carrier = bones[&part.parent];
        if part.kind == PartKind::Leg {
            let offset = authored(&pose(name, 0.0));
            // Hanging legs move with what carries them, standing ones do not.
            let place = |p: DVec3| (p + offset).lerp(carry(&carrier, part.parent, p + offset), hang);
            let (target, paw_turn, flat) = match &part.paw {
                None => (place(part.end), DMat3::IDENTITY, DMat3::IDENTITY),
                Some(paw) => {
                    let angles = pose(&format!("{name}_turn"), 0.0);
                    let hung = DQuat::IDENTITY.slerp(DQuat::from_mat3(&carrier.turn), hang);
                    let yaw = DMat3::from_quat(hung) * DMat3::from_rotation_z(angles[1].to_radians());
                    let heel_up = DMat3::from_rotation_x(angles[0].max(0.0).to_radians());
                    let toes_up = DMat3::from_rotation_x(angles[0].min(0.0).to_radians());
                    let ankle = paw.ball + heel_up * (part.end - paw.ball);
                    let ankle = paw.heel + toes_up * (ankle - paw.heel);
                    (place(paw.ball) + yaw * (ankle - paw.ball), yaw * toes_up * heel_up, yaw * toes_up)
                }
            };
            let base = carry(&carrier, part.parent, part.pivots[0]);
            let knee = pose(&format!("{name}_knee"), 0.0)[0].to_radians() * -part.side;
            let (turns, missed) = reach(part, carrier.turn, target - base, knee);
            foot_missed_by.push(missed);
            let mut at = base;
            for (i, bone) in part.bones.iter().enumerate() {
                bones.insert(*bone, Placed { position: at, turn: turns[i], size: 1.0 });
                at += turns[i] * (part.pivots.get(i + 1).copied().unwrap_or(part.end) - part.pivots[i]);
            }
            if let Some(paw) = &part.paw {
                let placed = Placed { position: at, turn: paw_turn, size: 1.0 };
                bones.insert(paw.bone, placed);
                if let Some(toes) = paw.toes {
                    bones
                        .insert(toes, Placed { position: carry(&placed, paw.bone, rest(toes)), turn: flat, size: 1.0 });
                }
            }
            continue;
        }

        let count = part.bones.len();
        let step = trail(name);
        let share = shares(part.kind, count);
        let mut before = (part.parent, carrier);
        for (i, bone) in part.bones.iter().enumerate() {
            let delay = step * i as f64;
            let whole = pose(name, delay);
            let mut angles: Vec<f64> = whole.iter().map(|a| a * share[i]).collect();
            if count > 1 {
                let curl = pose(&format!("{name}_curl"), delay);
                let weight = curl_share(i, count);
                angles.iter_mut().zip(curl).for_each(|(a, c)| *a += c * weight);
                if part.kind == PartKind::Wing {
                    let own = rig.bones.iter().find(|b| b.bone == *bone).map(|b| pose(&b.name, 0.0));
                    angles.iter_mut().zip(own.into_iter().flatten()).for_each(|(a, c)| *a += c);
                }
            }
            let local = if part.kind == PartKind::Wing {
                let s = if part.side == 0.0 { 1.0 } else { part.side };
                turn(&[angles[2], -s * angles[1], -s * angles[0]])
            } else {
                turn(&angles)
            };
            let turned = before.1.turn * local;
            let pivot = carry(&before.1, before.0, part.pivots[i]);
            let placed = Placed { position: pivot + turned * (rest(*bone) - part.pivots[i]), turn: turned, size: 1.0 };
            bones.insert(*bone, placed);
            before = (*bone, placed);
        }
    }
    Frame { bones, weapon_tip: None, foot_missed_by, shapes: Vec::new() }
}

/// How much of the whole turn each bone takes. A wing moves mostly from the shoulder.
fn shares(kind: PartKind, count: usize) -> Vec<f64> {
    if kind == PartKind::Wing && count > 1 {
        let rest = 0.5 / (count - 1) as f64;
        return std::iter::once(0.5).chain(std::iter::repeat_n(rest, count - 1)).collect();
    }
    vec![1.0 / count as f64; count]
}

/// Bends the outer half one way and the inner half back by as much, so that the tip keeps its direction.
fn curl_share(i: usize, count: usize) -> f64 {
    let at = |i: usize| 2.0 * i as f64 / (count - 1) as f64 - 1.0;
    let outer: f64 = (0..count).map(at).filter(|x| *x > 0.0).sum();
    at(i) / outer
}

/// Bends a leg so that it ends at `target`, seen from its base. All joints fold together, each the way
/// it is bent at rest, which gives the zigzag of a hind leg and the arch of a spider's. Returns the turn
/// of every bone and how far the end is from the target.
fn reach(leg: &Part, carrier: DMat3, target: DVec3, knee: f64) -> (Vec<DMat3>, f64) {
    let points: Vec<DVec3> = leg.pivots.iter().copied().chain([leg.end]).collect();
    let steps: Vec<DVec3> = points.windows(2).map(|w| w[1] - w[0]).collect();
    let elbow = if leg.name.contains("front") { 1.0 } else { -1.0 };
    let bends: Vec<(DVec3, DVec3, f64)> = steps
        .windows(2)
        .enumerate()
        .map(|(i, w)| {
            let angle = w[0].angle_between(w[1]);
            let angle = if angle.is_finite() { angle } else { 0.0 };
            // A straight leg folds like an animal's: the front elbow back, any other knee forward. The
            // slight bend that it may have at rest says nothing about the way.
            let usual = DVec3::X * elbow * if i % 2 == 0 { -1.0 } else { 1.0 };
            let own = w[0].cross(w[1]).normalize_or(usual);
            let folds = usual.lerp(own, (angle / STRAIGHT).min(1.0)).normalize_or(own);
            (own, folds, angle)
        })
        .collect();
    // 0 is straight, 1 is as at rest, more is folded.
    let shape = |fold: f64| {
        let mut turned = DMat3::IDENTITY;
        let mut end = steps[0];
        let mut turns = vec![turned];
        for (step, (own, folds, angle)) in steps[1..].iter().zip(&bends) {
            let by = if fold <= 1.0 { angle * fold } else { (angle + (fold - 1.0) * angle.max(FOLD)).min(SHUT) };
            turned *= DMat3::from_axis_angle(if fold <= 1.0 { *own } else { *folds }, by - angle);
            turns.push(turned);
            end += turned * *step;
        }
        (turns, end)
    };
    let distance = target.length();
    let (mut open, mut shut) = if distance < shape(1.0).1.length() { (1.0, 1.0 + SHUT / FOLD) } else { (LOOSE, 1.0) };
    if shape(open).1.length() <= distance {
        shut = open;
    } else if shape(shut).1.length() >= distance {
        open = shut;
    }
    while shut - open > 1e-7 {
        let middle = (open + shut) / 2.0;
        if shape(middle).1.length() > distance { open = middle } else { shut = middle }
    }
    let (turns, end) = shape(open);
    let rest = points[points.len() - 1] - points[0];
    let arc = |a: DVec3, b: DVec3| match (a.try_normalize(), b.try_normalize()) {
        (Some(a), Some(b)) => DQuat::from_rotation_arc(a, b),
        _ => DQuat::IDENTITY,
    };
    // First back to the direction that the leg has at rest, then from there to the target, so that it never twists.
    let aim = arc(rest, carrier.transpose() * target) * arc(end, rest);
    let spin = DQuat::from_axis_angle(target.normalize_or(DVec3::NEG_Z), knee);
    let all = DMat3::from_quat(spin) * carrier * DMat3::from_quat(aim);
    let missed = (all * end).distance(target);
    (turns.into_iter().map(|t| all * t).collect(), missed)
}

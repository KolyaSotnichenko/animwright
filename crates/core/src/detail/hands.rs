//! Fingers. A pose says how far each finger is bent, the same for every model: 0 is straight,
//! 1 is closed, whatever the hand of the model does at rest.

use std::collections::HashMap;

use glam::{DMat3, DVec3};

use super::{Add, Found, carried};
use crate::biped::read_name;
use crate::check::{Check, Kind, worst};
use crate::clip::{Channel, Clip};
use crate::rig::{Bone, Rig, Side};
use crate::skeleton::Joints;
use crate::solve::{Frame, Placed};

const NAMES: [&str; 5] = ["thumb", "index", "middle", "ring", "pinky"];
/// How far the joints of a finger bend in a fist, in degrees, from the knuckle to the tip.
const FIST: [f64; 3] = [82.0, 100.0, 62.0];
const THUMB: [f64; 3] = [12.0, 42.0, 62.0];
/// How far a spread finger leans away from its neighbours.
const SPREAD: [f64; 4] = [-14.0, -3.0, 7.0, 17.0];
/// An idle hand is never straight.
const RELAXED: [f64; 5] = [0.20, 0.25, 0.30, 0.36, 0.0];

/// The bones of one finger, found in the model.
#[derive(Debug, Clone)]
pub(crate) struct Chain {
    pub side: Side,
    /// 0 is the thumb, 4 is the little finger. None in a mitten.
    pub digit: Option<usize>,
    pub bones: Vec<Bone>,
    /// A node at the end that marks the tip.
    pub tip: Option<usize>,
}

#[derive(Debug, Clone)]
pub struct Hand {
    pub side: Side,
    pub fingers: Vec<Finger>,
    /// Directions at rest: from the wrist to the fingers, and out of the palm.
    pub ahead: DVec3,
    pub palm: DVec3,
}

#[derive(Debug, Clone)]
pub struct Finger {
    pub digit: Option<usize>,
    pub joints: Vec<Joint>,
    pub tip: DVec3,
    /// Half of the finger's thickness.
    pub radius: f64,
    /// How far each joint is turned to hold the weapon, in degrees. Only the hand with a weapon has it.
    grip: Option<Vec<f64>>,
}

#[derive(Debug, Clone)]
pub struct Joint {
    pub bone: Bone,
    /// Bends towards the palm. At rest, in engine space, like the others.
    hinge: DVec3,
    /// Turns towards the little finger. For the thumb, towards the palm.
    sideways: DVec3,
    /// How far the model's own rest pose bends it already, in degrees.
    bent: f64,
}

pub(crate) fn find(
    joints: &Joints,
    taken: &HashMap<Bone, usize>,
    free: &dyn Fn(usize) -> bool,
    found: &mut Found,
    add: &mut Add,
) {
    for side in Side::BOTH {
        let Some(hand) = taken.get(&Bone::Hand(side)) else { continue };
        let below =
            |top: usize| joints.all.iter().copied().filter(move |i| joints.parents[*i] == Some(top) && free(*i));
        // A second bone in the palm may hold the fingers.
        let mut starts: Vec<usize> = Vec::new();
        let mut open: Vec<usize> = below(*hand).collect();
        while let Some(node) = open.pop() {
            let name = joints.names[node].to_lowercase();
            if name.contains("metacarpal") || (below(node).count() > 1 && digit(joints.names[node]).is_none()) {
                open.extend(below(node));
            } else {
                starts.push(node);
            }
        }
        starts.sort_unstable();
        for start in starts {
            let name = joints.names[start];
            let mitten =
                ["finger", "fingers", "mitten"].contains(&read_name(name).0.trim_end_matches(char::is_numeric));
            let digit = digit(name);
            if digit.is_none() && !mitten {
                continue;
            }
            let mut line = vec![start];
            while let Some(next) = below(line[line.len() - 1]).next() {
                line.push(next);
            }
            let is_end = |i: usize| {
                let name = joints.names[i].to_lowercase();
                name.contains("end") || name.contains("tip") || name.contains("nub")
            };
            let count = line.iter().take(3).take_while(|i| !is_end(**i)).count();
            let bones = line[..count]
                .iter()
                .enumerate()
                .map(|(i, node)| {
                    let base = digit.map_or("fingers", |d| NAMES[d]);
                    add(found, *node, format!("{base}_{}_{}", i + 1, side.suffix()))
                })
                .collect();
            found.fingers.push(Chain { side, digit, bones, tip: line.get(count).copied() });
        }
    }
}

fn digit(name: &str) -> Option<usize> {
    let name = name.to_lowercase();
    let known: [&[&str]; 5] =
        [&["thumb"], &["index", "pointer"], &["middle", "mid"], &["ring"], &["pinky", "little", "pinkie"]];
    known.iter().position(|words| words.iter().any(|w| name.contains(w)))
}

pub(crate) fn build(rig: &Rig, found: &Found) -> Vec<Hand> {
    Side::BOTH.into_iter().filter_map(|side| hand(rig, found, side)).collect()
}

fn hand(rig: &Rig, found: &Found, side: Side) -> Option<Hand> {
    let wrist = *rig.joints.get(&Bone::Hand(side))?;
    let chains: Vec<&Chain> = found.fingers.iter().filter(|c| c.side == side && !c.bones.is_empty()).collect();
    let long: Vec<&&Chain> = chains.iter().filter(|c| c.digit != Some(0)).collect();
    let base = |c: &Chain| rig.joints[&c.bones[0]];
    let (first, last) = (base(long.first()?), base(long.last()?));
    let ahead = (long.iter().map(|c| base(c)).sum::<DVec3>() / long.len() as f64 - wrist).normalize_or(DVec3::NEG_Z);
    // From the index finger to the little one.
    let order = |c: &&&&Chain| c.digit.unwrap_or(2);
    let (index, little) = (long.iter().min_by_key(order)?, long.iter().max_by_key(order)?);
    let across = if index.digit == little.digit {
        // A mitten: only the thumb tells the sides of the hand apart.
        let thumb = chains.iter().find(|c| c.digit == Some(0)).map(|c| base(c));
        (first + last) / 2.0 - thumb.unwrap_or(wrist + DVec3::NEG_Y)
    } else {
        base(little) - base(index)
    };
    let across = (across - ahead * across.dot(ahead)).normalize_or(DVec3::Y);
    let palm = ahead.cross(across) * -side.sign();
    let size = long.iter().map(|c| base(c).distance(wrist)).sum::<f64>() / long.len() as f64;
    let center = wrist + ahead * size * 0.75 + palm * size * 0.45;

    let fingers = chains
        .iter()
        .map(|chain| {
            let at: Vec<DVec3> = chain.bones.iter().map(|b| rig.joints[b]).collect();
            let end = at[at.len() - 1];
            let before = if at.len() > 1 { end - at[at.len() - 2] } else { (end - wrist) * 0.4 };
            let tip = found.tips.get(&chain.bones[0]).copied().unwrap_or(end + before * 0.85);
            let next = |i: usize| at.get(i + 1).copied().unwrap_or(tip);
            let thumb = chain.digit == Some(0);
            let joints = (0..at.len())
                .map(|i| {
                    let along = (next(i) - at[i]).normalize_or(ahead);
                    let inwards = if thumb { (center - at[i]).normalize_or(palm) } else { palm };
                    let hinge = along.cross(inwards).normalize_or(across);
                    let above = if i == 0 { ahead } else { (at[i] - at[i - 1]).normalize_or(ahead) };
                    let bent = if thumb && i == 0 { 0.0 } else { signed_angle(above, along, hinge) };
                    let sideways = along.cross(if thumb { palm } else { across }).normalize_or(palm);
                    Joint { bone: chain.bones[i], hinge, sideways, bent }
                })
                .collect();
            let radius = thickness(rig, &chain.bones, tip).unwrap_or(size * 0.09);
            Finger { digit: chain.digit, joints, tip, radius, grip: None }
        })
        .collect();
    let mut hand = Hand { side, fingers, ahead, palm };
    if side == Side::Right && rig.weapon.is_some() {
        hand.fit_grip(rig);
    }
    Some(hand)
}

/// Degrees from one direction to the other around the hinge.
fn signed_angle(from: DVec3, to: DVec3, hinge: DVec3) -> f64 {
    let flat = |v: DVec3| v - hinge * v.dot(hinge);
    let (a, b) = (flat(from), flat(to));
    a.cross(b).dot(hinge).atan2(a.dot(b)).to_degrees()
}

/// Half of the finger's thickness: how far its skin is from the line of its bones.
fn thickness(rig: &Rig, bones: &[Bone], tip: DVec3) -> Option<f64> {
    let mut away: Vec<f64> = Vec::new();
    for vertex in &rig.mesh.vertices {
        let strongest = vertex.weights.iter().max_by(|a, b| a.1.total_cmp(&b.1))?.0;
        if let Some(i) = bones.iter().skip(1).position(|b| *b == strongest) {
            let from = rig.joints[&bones[i + 1]];
            let to = bones.get(i + 2).map_or(tip, |b| rig.joints[b]);
            away.push(vertex.position.distance(closest(from, to, vertex.position)));
        }
    }
    away.sort_by(f64::total_cmp);
    away.get(away.len() / 2).copied()
}

fn closest(from: DVec3, to: DVec3, p: DVec3) -> DVec3 {
    let along = to - from;
    from + along * ((p - from).dot(along) / along.length_squared().max(1e-12)).clamp(0.0, 1.0)
}

impl Finger {
    /// How far each joint has to turn from rest, in degrees.
    fn bends(&self, curl: f64, claw: f64) -> Vec<f64> {
        let full = if self.digit == Some(0) { THUMB } else { FIST };
        let share = |i: usize| if i == 0 { 1.0 - claw.max(0.0) } else { 1.0 + claw.min(0.0) };
        // With fewer joints each one bends more.
        let more = if self.joints.len() < 3 { 1.25 } else { 1.0 };
        self.joints.iter().enumerate().map(|(i, j)| full[i.min(2)] * curl * share(i) * more - j.bent).collect()
    }

    /// Places of the joints and the tip when every joint is turned, with the hand at rest.
    fn placed(&self, rig: &Rig, base: Placed, turns: &[DMat3]) -> (Vec<Placed>, DVec3) {
        let mut out: Vec<Placed> = Vec::with_capacity(self.joints.len());
        let mut above = base;
        let mut from = rig.joints[&self.joints[0].bone];
        for (joint, turn) in self.joints.iter().zip(turns) {
            let at = rig.joints[&joint.bone];
            above = Placed { position: above.carry(at - from), turn: above.turn * *turn, size: above.size };
            from = at;
            out.push(above);
        }
        let tip = above.position + above.turn * (self.tip - from);
        (out, tip)
    }
}

impl Hand {
    /// The direction from the little finger to the index finger, at rest.
    pub fn thumb_side(&self) -> DVec3 {
        self.palm.cross(self.ahead) * self.side.sign()
    }

    /// Closes each finger around what the hand holds: joint by joint from the knuckle, each until
    /// its own part of the finger touches.
    fn fit_grip(&mut self, rig: &Rig) {
        const STEPS: usize = 60;
        for finger in &mut self.fingers {
            let rest = Placed { position: rig.joints[&finger.joints[0].bone], turn: DMat3::IDENTITY, size: 1.0 };
            let open = finger.bends(0.0, 0.0);
            let full = finger.bends(1.15, 0.0);
            let touches = |bends: &[f64], part: usize| {
                let turns: Vec<DMat3> = finger.joints.iter().zip(bends).map(|(j, b)| j.bend(*b)).collect();
                let (placed, tip) = finger.placed(rig, rest, &turns);
                let from = placed[part].position;
                let to = placed.get(part + 1).map_or(tip, |p| p.position);
                let near = |p: DVec3| rig.weapon_triangles.iter().any(|t| distance_to_triangle(p, t) < finger.radius);
                (1..=4).any(|k| near(from.lerp(to, f64::from(k) / 4.0)))
            };
            let mut bends = open.clone();
            for i in 0..bends.len() {
                for step in 1..=STEPS {
                    let before = bends[i];
                    bends[i] = open[i] + (full[i] - open[i]) * step as f64 / STEPS as f64;
                    if touches(&bends, i) {
                        bends[i] = before;
                        break;
                    }
                }
            }
            finger.grip = Some(bends);
        }
    }
}

impl Joint {
    fn bend(&self, degrees: f64) -> DMat3 {
        DMat3::from_axis_angle(self.hinge, degrees.to_radians())
    }
}

fn distance_to_triangle(p: DVec3, [a, b, c]: &[DVec3; 3]) -> f64 {
    let normal = (*b - *a).cross(*c - *a);
    let size = normal.length_squared();
    if size > 1e-18 {
        let inside = |u: DVec3, v: DVec3| (v - u).cross(p - u).dot(normal) >= 0.0;
        if inside(*a, *b) && inside(*b, *c) && inside(*c, *a) {
            return (p - *a).dot(normal).abs() / size.sqrt();
        }
    }
    [(a, b), (b, c), (c, a)].into_iter().map(|(u, v)| closest(*u, *v, p).distance(p)).fold(f64::INFINITY, f64::min)
}

pub(crate) fn channels(rig: &Rig) -> Vec<Channel> {
    let mut out = Vec::new();
    for hand in &rig.details.hands {
        let s = hand.side.suffix();
        let row = Some(format!("hand_{s}"));
        let holds = hand.fingers.iter().any(|f| f.grip.is_some());
        let mut add = |name: &str, default: &[f64], parts: &[&'static str]| {
            out.push(Channel {
                name: format!("{name}_{s}"),
                default: default.to_vec(),
                parts: parts.to_vec(),
                row: row.clone(),
            });
        };
        add("fingers", &RELAXED, &["index", "middle", "ring", "pinky", "spread"]);
        if hand.fingers.iter().any(|f| f.digit == Some(0)) {
            add("thumb", &[0.15, 0.25], &["bend", "across"]);
        }
        add("claw", &[0.0], &[]);
        if holds {
            add("grip", &[1.0], &[]);
        }
    }
    out
}

pub(crate) fn solve_frame(pose: &dyn Fn(&str) -> Vec<f64>, rig: &Rig, frame: &mut Frame) {
    for hand in &rig.details.hands {
        let s = hand.side.suffix();
        let fingers = pose(&format!("fingers_{s}"));
        let claw = pose(&format!("claw_{s}"))[0].clamp(-1.0, 1.0);
        for finger in &hand.fingers {
            let (curl, aside) = match finger.digit {
                Some(0) => {
                    let thumb = pose(&format!("thumb_{s}"));
                    (thumb[0], (thumb[1] - 0.25) * 55.0)
                }
                Some(d) => (fingers[d - 1], fingers[4] * SPREAD[d - 1]),
                None => (fingers[..4].iter().sum::<f64>() / 4.0, 0.0),
            };
            let mut bends = finger.bends(curl, if finger.digit == Some(0) { 0.0 } else { claw });
            let mut aside = aside;
            if let Some(grip) = &finger.grip {
                let hold = pose(&format!("grip_{s}"))[0].clamp(0.0, 1.0);
                bends.iter_mut().zip(grip).for_each(|(b, g)| *b += (g - *b) * hold);
                aside *= 1.0 - hold;
            }
            let turns: Vec<DMat3> = finger
                .joints
                .iter()
                .zip(&bends)
                .enumerate()
                .map(|(i, (j, bend))| {
                    let bend = j.bend(*bend);
                    if i > 0 { bend } else { DMat3::from_axis_angle(j.sideways, aside.to_radians()) * bend }
                })
                .collect();
            let first = finger.joints[0].bone;
            let base = carried(rig, frame, Some(Bone::Hand(hand.side)), first);
            for (joint, placed) in finger.joints.iter().zip(finger.placed(rig, base, &turns).0) {
                frame.bones.insert(joint.bone, placed);
            }
        }
    }
}

/// Fingers that are bent further than a hand can.
pub(crate) fn check(clip: &Clip, rig: &Rig, frames: &[Frame], checks: &mut Vec<Check>) {
    let limit = clip.require.max_finger_bend.unwrap_or(115.0);
    for hand in &rig.details.hands {
        for finger in &hand.fingers {
            for joint in &finger.joints {
                let Some(name) = rig.bones.iter().find(|b| b.bone == joint.bone) else { continue };
                let parent = name.parent.unwrap_or(Bone::Hand(hand.side));
                let bends: Vec<f64> = frames
                    .iter()
                    .map(|f| {
                        let turn = f.bones[&parent].turn.transpose() * f.bones[&joint.bone].turn;
                        let across = joint.hinge.any_orthonormal_vector();
                        let bend = signed_angle(across, turn * across, joint.hinge) + joint.bent;
                        // Backwards a finger goes only a little.
                        if bend < 0.0 { bend * -3.0 } else { bend }
                    })
                    .collect();
                worst(Kind::Fingers, &bends, limit, format!("{} bends too far", name.name), checks);
            }
        }
    }
}

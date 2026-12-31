//! What a body has besides the bones of its plan: fingers, a face and cloth.
//!
//! Fingers and a face belong to bodies, and an object has neither, whatever its bones are called.
//! Cloth works on any kind. All of them have their own bones, at the end of `Rig::bones`,
//! and never move the bones of the body.

pub mod cloth;
pub mod face;
pub mod hands;
pub mod speech;

use std::collections::{BTreeMap, HashMap};

use glam::DVec3;

use crate::check::Check;
use crate::clip::{Channel, Clip};
use crate::rig::{Bone, Character, Kind, Rig, RigBone};
use crate::skeleton::Joints;
use crate::solve::{Frame, Placed};
use crate::{Error, Result};

/// The parts of a character that this module moves.
#[derive(Debug, Clone, Default)]
pub struct Details {
    pub hands: Vec<hands::Hand>,
    pub face: Option<face::Face>,
    pub cloth: Vec<cloth::Cloth>,
}

/// Bones of the model that belong to a detail, found by name before the mesh is read.
#[derive(Debug, Clone, Default)]
pub(crate) struct Found {
    /// Parents first. `node` in the second place is the node of the model.
    pub bones: Vec<(RigBone, usize)>,
    pub fingers: Vec<hands::Chain>,
    /// Where the finger that starts with this bone ends, when the model says so.
    pub tips: HashMap<Bone, DVec3>,
    pub jaw: Option<Bone>,
    pub eyes: BTreeMap<crate::Side, Bone>,
    /// Chains of each entry of `Character::cloth` that names its bones.
    pub cloth: Vec<Vec<Vec<Bone>>>,
}

impl Found {
    /// `first` is the place in `Rig::bones` that the first of these bones will have.
    pub fn read(
        joints: &Joints,
        taken: &HashMap<Bone, usize>,
        names: &dyn Fn(Bone) -> String,
        character: &Character,
        first: usize,
    ) -> Result<Self> {
        let mut found = Self::default();
        let mut add = |found: &mut Self, node: usize, name: String| -> Bone {
            if let Some((bone, _)) = found.bones.iter().find(|(_, n)| *n == node) {
                return bone.bone;
            }
            let bone = Bone::Part((first + found.bones.len()) as u16);
            let role = |n: usize| {
                let body = taken.iter().find(|(_, i)| **i == n).map(|(b, _)| *b);
                body.or_else(|| found.bones.iter().find(|(_, i)| *i == n).map(|(b, _)| b.bone))
            };
            let parent = joints.line(node).skip(1).find_map(role);
            let node_name = Some(joints.names[node].to_owned());
            found.bones.push((RigBone { bone, name, node: node_name, parent }, node));
            bone
        };
        let free = |node: usize| !taken.values().any(|i| *i == node);
        if character.kind != Kind::Object {
            hands::find(joints, taken, &free, &mut found, &mut add);
            face::find(joints, taken, &free, &mut found, &mut add);
        }
        for cloth in &character.cloth {
            let chains = cloth::find(joints, &free, cloth, &mut found, &mut add)?;
            found.cloth.push(chains);
        }
        let mut known: Vec<String> = taken.keys().map(|b| names(*b)).collect();
        for (bone, _) in &found.bones {
            if known.contains(&bone.name) {
                return Err(Error::Invalid(format!("two bones would be called \"{}\"", bone.name)));
            }
            known.push(bone.name.clone());
        }
        Ok(found)
    }
}

/// Gives a new bone to a node of the model.
pub(crate) type Add<'a> = dyn FnMut(&mut Found, usize, String) -> Bone + 'a;

/// Builds the details once the mesh and the body are known. New bones and channels go into the rig.
pub(crate) fn attach(rig: &mut Rig, found: &Found, character: &Character) -> Result<()> {
    rig.bones.extend(found.bones.iter().map(|(b, _)| b.clone()));
    rig.details.hands = hands::build(rig, found);
    rig.details.face = face::build(rig, found, character)?;
    for (i, made) in character.cloth.iter().enumerate() {
        let chains = found.cloth.get(i).filter(|c| !c.is_empty());
        let later: Vec<Bone> = found.cloth.iter().skip(i + 1).flatten().flatten().copied().collect();
        let cloth = cloth::build(rig, made, chains, &later)?;
        rig.details.cloth.push(cloth);
    }
    let mut channels = Vec::new();
    // With a weapon in it, the hand turns where the weapon points.
    if rig.kind == Kind::Biped && rig.weapon.is_none() {
        channels.push(Channel {
            name: "hand_r".into(),
            default: vec![0.0; 3],
            parts: vec!["pitch", "yaw", "roll"],
            row: Some("arm_r".into()),
        });
    }
    channels.extend(hands::channels(rig));
    channels.extend(face::channels(rig));
    if !rig.details.cloth.is_empty() {
        channels.push(Channel {
            name: "wind".into(),
            default: vec![0.0; 3],
            parts: vec!["left", "forward", "up"],
            row: Some("cloth".into()),
        });
    }
    channels.retain(|c| rig.channel(&c.name).is_none());
    rig.channels.extend(channels);
    Ok(())
}

/// Moves every detail, after the body has been solved in all frames.
pub(crate) fn solve(pose: &dyn Fn(usize, &str) -> Vec<f64>, clip: &Clip, rig: &Rig, frames: &mut [Frame]) {
    for (i, frame) in frames.iter_mut().enumerate() {
        let pose = |name: &str| pose(i, name);
        hands::solve_frame(&pose, rig, frame);
        face::solve_frame(&pose, i as f64, clip, rig, frame);
    }
    let wind: Vec<DVec3> = match rig.details.cloth.is_empty() {
        true => Vec::new(),
        false => (0..frames.len()).map(|i| crate::math::authored(&pose(i, "wind"))).collect(),
    };
    for cloth in &rig.details.cloth {
        cloth.simulate(clip, rig, &wind, frames);
    }
}

pub(crate) fn check(clip: &Clip, rig: &Rig, frames: &[Frame], checks: &mut Vec<Check>) {
    hands::check(clip, rig, frames, checks);
    face::check(clip, rig, frames, checks);
    for cloth in &rig.details.cloth {
        cloth.check(clip, rig, frames, checks);
    }
}

/// Where a bone would be if it were fixed to its parent. A bone of the model may hang from no bone
/// that has a place yet, and then the first bone of the body carries it.
pub(crate) fn carried(rig: &Rig, frame: &Frame, parent: Option<Bone>, bone: Bone) -> Placed {
    let parent = parent.filter(|p| frame.bones.contains_key(p)).unwrap_or(rig.bones[0].bone);
    let above = frame.bones[&parent];
    Placed { position: above.carry(rig.joints[&bone] - rig.joints[&parent]), ..above }
}

/// Gives a place to every bone that the solver of the body left out, such as the bones of cloth in a
/// picture that does not move it. Every bone of `Rig::bones` needs one.
pub(crate) fn hold(rig: &Rig, frame: &mut Frame) {
    for bone in &rig.bones {
        if !frame.bones.contains_key(&bone.bone) {
            let placed = carried(rig, frame, bone.parent, bone.bone);
            frame.bones.insert(bone.bone, placed);
        }
    }
}

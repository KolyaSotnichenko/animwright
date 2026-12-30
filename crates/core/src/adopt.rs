//! Looks at a model that has no `character.toml` yet, and says what is known and what is not.

use std::collections::BTreeSet;

use crate::anatomy::{Forward, PartKind};
use crate::rig::{Bone, Character, Kind, Side};
use crate::skeleton::Skeleton;
use crate::{Result, biped, object};

/// What is inside a model file.
pub struct Found {
    /// Names of the joints, and how deep each hangs.
    pub joints: Vec<(String, usize)>,
    /// The bones of a two-legged character. A creature has `limbs` instead.
    pub roles: Vec<Role>,
    pub limbs: Vec<Limb>,
    /// What the model looks like, whatever `character` says.
    pub kind: Kind,
    pub parts: Vec<Part>,
    /// The height as the file has it, before `scale`.
    pub height: f64,
    /// Makes a character of a believable size out of one made in other units.
    pub scale: Option<f64>,
    /// Which way the model faces, as far as the kind that `character` says tells.
    pub forward: Forward,
}

/// A bone that the engine wants, and the joint that it is in this model.
pub struct Role {
    pub name: String,
    pub node: Option<String>,
    /// The engine can do without it.
    pub optional: bool,
}

/// A leg, tail, neck, wing or other part of a creature.
pub struct Limb {
    pub name: String,
    pub kind: PartKind,
    /// The joints from the base to the tip.
    pub joints: Vec<String>,
}

/// A visible piece of the model.
pub struct Part {
    pub name: String,
    pub triangles: usize,
    /// A stiff piece held in this hand, such as a sword.
    pub held: Option<Side>,
}

impl Found {
    pub fn missing(&self) -> impl Iterator<Item = &Role> {
        self.roles.iter().filter(|r| r.node.is_none() && !r.optional)
    }
}

/// `character` holds what is decided already, such as bones that the person named.
pub fn inspect(model: &[u8], character: &Character) -> Result<Found> {
    let prepared = object::prepare(model, character)?;
    let gltf::Gltf { document, blob } = gltf::Gltf::from_slice(prepared.as_deref().unwrap_or(model))?;
    let blob = crate::binary(&document, blob)?;
    let bare = Character { scale: None, ..character.clone() };
    let skeleton = Skeleton::read(&document, &blob, &bare)?;
    let nodes: Vec<_> = document.nodes().collect();
    let name = |i: usize| nodes[i].name().unwrap_or_default().to_owned();

    let mut joints = Vec::new();
    let tops = skeleton.joints.iter().filter(|i| !line(&skeleton, **i).skip(1).any(|p| skeleton.joints.contains(&p)));
    for top in tops {
        list(&nodes[*top], 0, &skeleton.joints, &mut joints);
    }

    let biped = character.kind == Kind::Biped;
    let roles: Vec<Role> = Bone::biped()
        .into_iter()
        .filter(|_| biped)
        .map(|bone| Role {
            name: bone.name(),
            node: skeleton.bones.get(&bone).map(|i| name(*i)),
            optional: biped::may_miss(bone),
        })
        .collect();

    let limbs = skeleton.anatomy.iter().flat_map(|a| &a.limbs).map(|limb| Limb {
        name: limb.name.clone(),
        kind: limb.kind,
        joints: limb.nodes.iter().map(|i| name(*i)).collect(),
    });

    let mut parts = Vec::new();
    for node in &nodes {
        let Some(mesh) = node.mesh() else { continue };
        let mut triangles = 0;
        for primitive in mesh.primitives() {
            let reader = primitive.reader(|buffer| (buffer.index() == 0).then_some(blob.as_slice()));
            let Some(positions) = reader.read_positions() else { continue };
            let count = primitive.indices().map_or(positions.len(), |i| i.count());
            triangles += count / 3;
        }
        let hand = |side: Side| skeleton.bones.get(&Bone::Hand(side)).copied();
        let held = Side::BOTH.into_iter().find(|side| {
            node.skin().is_none() && hand(*side).is_some_and(|h| line(&skeleton, node.index()).any(|i| i == h))
        });
        parts.push(Part { name: name(node.index()), triangles, held });
    }

    let height = skeleton.height;
    let scale = match height {
        h if h > 10.0 => Some(if h > 300.0 { 0.001 } else { 0.01 }),
        h if h > 0.0 && h < 0.1 => Some(100.0),
        _ => None,
    };
    let kind = guess(&document, &blob, &bare, &skeleton);
    let forward = Forward::nearest(skeleton.front);
    Ok(Found { joints, roles, limbs: limbs.collect(), kind, parts, height, scale, forward })
}

/// Four-legged models often borrow the joint names of people, so the legs that stand on the ground
/// decide before the names do.
fn guess(document: &gltf::Document, blob: &[u8], bare: &Character, read: &Skeleton) -> Kind {
    let other = match bare.kind {
        // Nothing in the shape of a model says that it is an object. The person or the agent does.
        Kind::Object => return Kind::Object,
        Kind::Biped => Kind::Creature,
        Kind::Creature => Kind::Biped,
    };
    let other = Skeleton::read(document, blob, &Character { kind: other, ..bare.clone() }).ok();
    let (biped, creature) = match bare.kind {
        Kind::Biped | Kind::Object => (Some(read), other.as_ref()),
        Kind::Creature => (other.as_ref(), Some(read)),
    };
    let Some(anatomy) = creature.and_then(|c| c.anatomy.as_ref()) else { return Kind::Biped };
    let nodes: Vec<_> = document.nodes().collect();
    let legs = anatomy.limbs.iter().filter(|l| l.kind == PartKind::Leg).count();
    // Arms of a two-legged skeleton cannot fly, and it has nothing to move a tail with.
    let more = anatomy.limbs.iter().any(|limb| {
        let winged = |i: &usize| nodes[*i].name().is_some_and(|n| n.to_lowercase().contains("wing"));
        limb.nodes.iter().any(winged) || (limb.name == "tail" && limb.nodes.len() > 2)
    });
    match biped {
        Some(biped) if biped.missing.is_empty() && legs <= 2 && !more => Kind::Biped,
        _ => Kind::Creature,
    }
}

fn line(skeleton: &Skeleton, node: usize) -> impl Iterator<Item = usize> {
    std::iter::successors(Some(node), |i| skeleton.parents[*i])
}

fn list(node: &gltf::Node, depth: usize, joints: &BTreeSet<usize>, out: &mut Vec<(String, usize)>) {
    let is_joint = joints.contains(&node.index());
    if is_joint {
        out.push((node.name().unwrap_or_default().to_owned(), depth));
    }
    for child in node.children() {
        list(&child, depth + usize::from(is_joint), joints, out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_knight_is_understood_without_help() {
        let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/knight/Knight.glb");
        let found = inspect(&std::fs::read(file).unwrap(), &Character::default()).unwrap();
        assert_eq!(found.missing().count(), 0);
        assert_eq!(found.roles[2].node.as_deref(), Some("chest"));
        assert_eq!(found.scale, None);
        let held = |name: &str| found.parts.iter().find(|p| p.name == name).unwrap().held;
        assert_eq!(held("1H_Sword"), Some(Side::Right));
        assert_eq!(held("Round_Shield"), Some(Side::Left));
        assert_eq!(held("Knight_Body"), None);
    }

    #[test]
    fn a_bone_can_be_named_or_denied() {
        let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/knight/Knight.glb");
        let mut character = Character::default();
        character.bones.insert("hand_r".into(), "hand.r".into());
        character.bones.insert("toes_l".into(), String::new());
        let found = inspect(&std::fs::read(file).unwrap(), &character).unwrap();
        let node = |name: &str| found.roles.iter().find(|r| r.name == name).unwrap().node.clone();
        assert_eq!(node("hand_r").as_deref(), Some("hand.r"));
        assert_eq!(node("toes_l"), None);
        assert_eq!(found.missing().count(), 0);
    }
}

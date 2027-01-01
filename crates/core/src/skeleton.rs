//! The model's own nodes, read so that every model stands on the ground and faces the same way.

use std::collections::{BTreeSet, HashMap};

use glam::{DMat3, DMat4, DQuat, DVec3};

use crate::anatomy::{self, Anatomy};
use crate::detail::Found;
use crate::rig::{Bone, Character, Kind, RigBone, Side};
use crate::{Error, Result, biped, creature, object};

/// The model's nodes at rest, in glTF's space.
pub(crate) struct Skeleton {
    pub parents: Vec<Option<usize>>,
    /// Where each node is in the scene. Joints are where the bind pose has them.
    pub rest: Vec<DMat4>,
    /// Turns, moves and sizes the file's scene into the space of `rest`.
    pub world: DMat4,
    /// Nodes that move the skin.
    pub joints: BTreeSet<usize>,
    /// Places the vertices of each skin when every joint is at rest.
    pub skins: Vec<DMat4>,
    pub bones: HashMap<Bone, usize>,
    /// From the ground to the top of the head or the hat.
    pub height: f64,
    /// Bones that a character of this kind needs and that were not found.
    pub missing: Vec<Bone>,
    /// Fingers, face and cloth. Their bones are in `bones` too.
    pub found: Found,
    /// The parts of a creature.
    pub anatomy: Option<Anatomy>,
    pub object: Option<object::Build>,
    /// Which way the model faces, as it was read or as the character says.
    pub front: DVec3,
}

/// Names and family of the joints, for finding out which is which.
pub(crate) struct Joints<'a> {
    pub names: Vec<&'a str>,
    pub parents: &'a [Option<usize>],
    pub all: &'a BTreeSet<usize>,
}

impl Joints<'_> {
    /// The node itself, its parent, and so on up to the top.
    pub fn line(&self, node: usize) -> impl Iterator<Item = usize> {
        std::iter::successors(Some(node), |i| self.parents[*i])
    }

    /// The closest joint that all these nodes hang from.
    pub fn common(&self, nodes: &[usize]) -> Option<usize> {
        let (first, others) = nodes.split_first()?;
        self.line(*first)
            .skip(1)
            .find(|a| self.all.contains(a) && others.iter().all(|n| self.line(*n).skip(1).any(|b| b == *a)))
    }
}

impl Skeleton {
    pub fn read(document: &gltf::Document, blob: &[u8], character: &Character) -> Result<Self> {
        let nodes: Vec<_> = document.nodes().collect();
        let mut parents = vec![None; nodes.len()];
        for node in &nodes {
            for child in node.children() {
                parents[child.index()] = Some(node.index());
            }
        }
        let own = locals(document);
        let (mut bind, mut skins) = bound(document, blob, &parents, &own, character.scale.unwrap_or(1.0));
        if bind.is_empty() {
            return Err(Error::Invalid("the model has no skeleton".into()));
        }

        let joints: BTreeSet<usize> = bind.keys().copied().collect();
        let known = Joints {
            names: nodes.iter().map(|n| n.name().unwrap_or_default()).collect(),
            parents: &parents,
            all: &joints,
        };
        let mut object = None;
        // The names of the bones in `Rig::bones`; those of the details come after them.
        let mut names: HashMap<Bone, String> = Bone::biped().into_iter().map(|b| (b, b.name())).collect();
        let named = |bones: Vec<RigBone>| bones.into_iter().map(|b| (b.bone, b.name)).collect();
        let (mut bones, missing, anatomy, facing) = match character.kind {
            Kind::Biped => {
                let (bones, missing) = biped::find(&known, &character.bones)?;
                let facing = biped::facing(&|bone| bones.get(&bone).map(|i| bind[i].w_axis.truncate()));
                (bones, missing, None, facing)
            }
            Kind::Creature => {
                let at = bind.iter().map(|(j, m)| (*j, m.w_axis.truncate())).collect();
                let anatomy = anatomy::find(&known, &at, &skin(document, blob, character, &skins), character)?;
                let (list, of) = creature::bones(&anatomy, &|_| String::new());
                names = named(list);
                let facing = anatomy.facing;
                (of.into_iter().map(|(node, bone)| (bone, node)).collect(), Vec::new(), Some(anatomy), facing)
            }
            Kind::Object => {
                let build = object::find(&known, character, &object::animated(document, &character.moved))?;
                let (list, of) = object::bones(&build, &|_| String::new());
                names = named(list);
                object = Some(build);
                let front = character.forward.map_or(DVec3::Z, |f| f.axis());
                let facing = DMat3::from_cols(DVec3::Y.cross(front), DVec3::Y, front).transpose();
                (of.into_iter().map(|(node, bone)| (bone, node)).collect(), Vec::new(), None, facing)
            }
        };
        let found = Found::read(&known, &bones, &|b| names[&b].clone(), character, names.len())?;
        bones.extend(found.bones.iter().map(|(b, node)| (b.bone, *node)));

        let turn = DMat4::from_mat3(facing);
        let mut soles = f64::INFINITY;
        let mut top = f64::NEG_INFINITY;
        for node in &nodes {
            let in_hand = |i: usize| [Side::Left, Side::Right].iter().any(|s| bones.get(&Bone::Hand(*s)) == Some(&i));
            let hidden = character.hide.iter().any(|h| Some(h.as_str()) == node.name());
            let Some(mesh) = node.mesh().filter(|_| !hidden) else { continue };
            let m = match node.skin() {
                Some(skin) => skins[skin.index()],
                // A sword may hang lower than the feet, and what is outside the skeleton does not belong to the body.
                None if known.line(node.index()).any(in_hand) => continue,
                None if !known.line(node.index()).any(|i| joints.contains(&i)) => continue,
                None => hung(&bind, &parents, &own, node.index()),
            };
            for primitive in mesh.primitives() {
                let reader = primitive.reader(|buffer| (buffer.index() == 0).then_some(blob));
                for p in reader.read_positions().into_iter().flatten() {
                    let y = (turn * m).transform_point3(glam::Vec3::from(p).as_dvec3()).y;
                    (soles, top) = (soles.min(y), top.max(y));
                }
            }
        }
        // Small differences are the artist's choice, and so is the place of an object: a gun is held, a lamp hangs.
        let off = if object.is_none() && soles.is_finite() && soles.abs() > (top - soles) * 0.02 { soles } else { 0.0 };
        let fix = DMat4::from_translation(DVec3::NEG_Y * off) * turn;
        skins.iter_mut().for_each(|m| *m = fix * *m);
        bind.values_mut().for_each(|m| *m = fix * *m);
        let height = if soles.is_finite() { top - off } else { 0.0 };
        let world = fix * DMat4::from_scale(DVec3::splat(character.scale.unwrap_or(1.0)));
        // What no joint carries is turned and sized like the rest of the model.
        let rest = (0..nodes.len())
            .map(|i| {
                let carried = std::iter::successors(Some(i), |i| parents[*i]).any(|p| bind.contains_key(&p));
                let place = hung(&bind, &parents, &own, i);
                if carried { place } else { world * place }
            })
            .collect();
        let front = facing.transpose().z_axis;
        Ok(Self { rest, world, joints, skins, bones, missing, anatomy, object, height, parents, found, front })
    }

    /// Whether the node is a joint or hangs from one. What only holds the skeleton is neither.
    pub fn carried(&self, node: usize) -> bool {
        std::iter::successors(Some(node), |i| self.parents[*i]).any(|i| self.joints.contains(&i))
    }

    /// The bone that moves a node: its own, or that of the closest node above it.
    pub fn carrier(&self, node: usize) -> Option<Bone> {
        std::iter::successors(Some(node), |i| self.parents[*i]).find_map(|i| self.role(i).or_else(|| self.follows(i)))
    }

    /// The bone that a joint moves along with, though it does not hang from it.
    pub fn follows(&self, node: usize) -> Option<Bone> {
        let all = self.anatomy.as_ref().map(|a| &a.follows).or(self.object.as_ref().map(|o| &o.follows))?;
        all.get(&node).and_then(|f| self.role(*f))
    }

    pub fn role(&self, node: usize) -> Option<Bone> {
        self.bones.iter().find(|(_, i)| **i == node).map(|(b, _)| *b)
    }
}

/// Where each node is beside its parent, as the file has it.
pub(crate) fn locals(document: &gltf::Document) -> Vec<DMat4> {
    document.nodes().map(|n| glam::Mat4::from_cols_array_2d(&n.transform().matrix()).as_dmat4()).collect()
}

/// Where the bind pose has every joint, and where each skin places its vertices then.
pub(crate) fn bound(
    document: &gltf::Document,
    blob: &[u8],
    parents: &[Option<usize>],
    own: &[DMat4],
    scale: f64,
) -> (HashMap<usize, DMat4>, Vec<DMat4>) {
    let in_scene = |i: usize| std::iter::successors(Some(i), |i| parents[*i]).fold(DMat4::IDENTITY, |m, i| own[i] * m);
    let mut bind: HashMap<usize, DMat4> = HashMap::new();
    let mut skins = Vec::new();
    for skin in document.skins() {
        let reader = skin.reader(|buffer| (buffer.index() == 0).then_some(blob));
        let joints: Vec<usize> = skin.joints().map(|j| j.index()).collect();
        let inverse: Vec<DMat4> = match reader.read_inverse_bind_matrices() {
            Some(all) => all.map(|m| glam::Mat4::from_cols_array_2d(&m).as_dmat4()).collect(),
            None => joints.iter().map(|_| DMat4::IDENTITY).collect(),
        };
        let place = joints
            .iter()
            .zip(&inverse)
            .find(|(j, _)| !std::iter::successors(parents[**j], |i| parents[*i]).any(|p| joints.contains(&p)))
            .map_or(DMat4::IDENTITY, |(j, m)| upright(in_scene(*j) * *m));
        let place = DMat4::from_scale(DVec3::splat(scale)) * place;
        for (joint, m) in joints.into_iter().zip(inverse) {
            bind.entry(joint).or_insert(place * m.inverse());
        }
        skins.push(place);
    }
    (bind, skins)
}

/// Every node hangs from the joint above it, or stays where the scene has it.
pub(crate) fn hung(bind: &HashMap<usize, DMat4>, parents: &[Option<usize>], own: &[DMat4], node: usize) -> DMat4 {
    let mut m = DMat4::IDENTITY;
    for i in std::iter::successors(Some(node), |i| parents[*i]) {
        if let Some(b) = bind.get(&i) {
            return *b * m;
        }
        m = own[i] * m;
    }
    m
}

/// Keeps the size and the quarter turns of a placement. The rest of it is the pose
/// in which the model happened to be saved.
fn upright(m: DMat4) -> DMat4 {
    let (scale, turn, _) = m.to_scale_rotation_translation();
    let size = (scale.x * scale.y * scale.z).abs().cbrt();
    DMat4::from_scale(DVec3::splat(if size > 0.0 { size } else { 1.0 })) * DMat4::from_mat3(quarter(turn))
}

/// The nearest turn that maps axes to axes.
fn quarter(turn: DQuat) -> DMat3 {
    let x = nearest_axis(turn * DVec3::X, |_| true);
    let y = nearest_axis(turn * DVec3::Y, |a| a.dot(x) == 0.0);
    DMat3::from_cols(x, y, x.cross(y))
}

pub(crate) fn nearest_axis(v: DVec3, allowed: impl Fn(DVec3) -> bool) -> DVec3 {
    [DVec3::X, DVec3::Y, DVec3::Z, DVec3::NEG_X, DVec3::NEG_Y, DVec3::NEG_Z]
        .into_iter()
        .filter(|a| allowed(*a))
        .max_by(|a, b| a.dot(v).total_cmp(&b.dot(v)))
        .unwrap_or(DVec3::X)
}

/// The points that each joint moves more than any other joint does. Joints that only help others have none.
fn skin(document: &gltf::Document, blob: &[u8], character: &Character, skins: &[DMat4]) -> HashMap<usize, Vec<DVec3>> {
    let mut out: HashMap<usize, Vec<DVec3>> = HashMap::new();
    for node in document.nodes() {
        let (Some(mesh), Some(skin)) = (node.mesh(), node.skin()) else { continue };
        if character.hide.iter().any(|h| Some(h.as_str()) == node.name()) {
            continue;
        }
        let joints: Vec<usize> = skin.joints().map(|j| j.index()).collect();
        for primitive in mesh.primitives() {
            let reader = primitive.reader(|buffer| (buffer.index() == 0).then_some(blob));
            let (Some(places), Some(which), Some(weights)) =
                (reader.read_positions(), reader.read_joints(0), reader.read_weights(0))
            else {
                continue;
            };
            for ((p, which), weights) in places.zip(which.into_u16()).zip(weights.into_f32()) {
                let strongest = (0..4).max_by(|a, b| weights[*a].total_cmp(&weights[*b])).unwrap_or(0);
                let Some(joint) = joints.get(which[strongest] as usize).filter(|_| weights[strongest] > 0.0) else {
                    continue;
                };
                for joint in (0..4).filter(|i| weights[*i] > 0.0).filter_map(|i| joints.get(which[i] as usize)) {
                    out.entry(*joint).or_default();
                }
                let place = skins[skin.index()].transform_point3(glam::Vec3::from(p).as_dvec3());
                out.entry(*joint).or_default().push(place);
            }
        }
    }
    out
}

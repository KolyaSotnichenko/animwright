//! Writes motion as animated GLB files on the model's own skeleton.

use std::collections::{BTreeMap, BTreeSet};

use glam::{DMat3, DMat4, DQuat, DVec3};
use serde_json::{Map, Value, json};

use crate::attach::{UNSIGNED_SHORT, add, attach, bytes};
use crate::rig::{Bone, Character, Kind, Rig, Side, plain};
use crate::skeleton::Skeleton;
use crate::solve::Motion;
use crate::{Error, Result, object};

pub(crate) const FLOAT: u32 = 5126;

/// The model without the parts that `character.toml` hides and without its old animations.
pub struct Exporter {
    document: Value,
    blob: Vec<u8>,
    /// Every joint after its parent.
    joints: Vec<Joint>,
    /// Nodes with blend shapes, and for each shape of the mesh its place in `Frame::shapes`.
    faces: Vec<(usize, Vec<Option<usize>>)>,
    /// Joints that the model did not have.
    added: usize,
}

struct Joint {
    name: String,
    /// Place in the written file.
    node: usize,
    /// Place in `Exporter::joints`.
    parent: Option<usize>,
    /// Where a parent that is not a joint puts it.
    above: DMat4,
    rest: DMat4,
    bone: Option<Bone>,
    /// Helper bones that games use for foot and hand placement go with the real ones,
    /// and so do a creature's joints that hang from nothing.
    follows: Option<Bone>,
}

/// Place, turn and size of a joint beside its parent.
type Key = (DVec3, DQuat, DVec3);

/// One animation to write.
pub struct Take<'a> {
    pub name: &'a str,
    pub motion: &'a Motion,
    pub fps: f64,
    /// Let the root bone carry the character over the ground.
    pub root_motion: bool,
    /// Anything else about the clip, for programs that read the file. Null for nothing.
    pub extras: Value,
}

impl Exporter {
    pub fn new(model: &[u8], character: &Character) -> Result<Self> {
        let prepared = object::prepare(model, character)?;
        let model = prepared.as_deref().unwrap_or(model);
        let gltf::Gltf { document, blob } = gltf::Gltf::from_slice(model)?;
        let mut blob = crate::binary(&document, blob)?;
        let mut skeleton = Skeleton::read(&document, &blob, character)?;
        // The text itself, because the reader forgets extensions it does not know.
        let mut json: Value = serde_json::from_slice(&gltf::Glb::from_slice(model)?.json)
            .map_err(|e| Error::Invalid(format!("cannot copy the model: {e}")))?;
        if let Value::Object(top) = &mut json {
            top.remove("animations");
        }

        let rig = Rig::from_glb(model, character)?;
        let added = add_bones(&mut json, &mut skeleton, &rig);

        // Engines show a skeleton as it is written, sizes and turns above the joints included: Unreal
        // applies even those of a skinned mesh's node, which the format says to pass over. So no node
        // has a size, and what only holds the skeleton has no turn either.
        let frames = crate::clean::frames(&skeleton.parents, &skeleton.rest, &skeleton.joints);
        let mut order: Vec<usize> = skeleton.joints.iter().copied().collect();
        let depth = |i: usize| std::iter::successors(Some(i), |i| skeleton.parents[*i]).count();
        order.sort_by_key(|i| depth(*i));
        for (i, parent) in skeleton.parents.iter().enumerate() {
            let above = parent.map_or(DMat4::IDENTITY, |p| frames[p]);
            crate::clean::set_local(&mut json["nodes"][i], above.inverse() * frames[i])?;
        }

        attach(&mut json, &mut blob, &document, &skeleton, &frames, &character.hide);
        for mesh in character.cloth.iter().filter_map(|c| c.mesh.as_ref()) {
            tie_mesh(&mut json, &mut blob, &skeleton, &rig, mesh)?;
        }
        let new_place = drop_hidden(&mut json, &character.hide, &skeleton);
        let blob = drop_unused(&mut json, &blob);
        own_names(&mut json, order.iter().map(|i| new_place[i]));
        let joints = order
            .iter()
            .map(|&i| {
                let name = json["nodes"][new_place[&i]]["name"].as_str().unwrap_or_default().to_owned();
                Joint {
                    node: new_place[&i],
                    parent: skeleton.parents[i].and_then(|p| order.iter().position(|o| *o == p)),
                    above: skeleton.parents[i].map_or(DMat4::IDENTITY, |p| frames[p]),
                    rest: frames[i],
                    bone: skeleton.role(i),
                    follows: match character.kind {
                        Kind::Biped => helper(&plain(&name)),
                        Kind::Creature | Kind::Object => skeleton.follows(i),
                    },
                    name,
                }
            })
            .collect();
        let faces = faces(&json, &rig);
        Ok(Self { document: json, blob, joints, faces, added: added.len() })
    }

    /// Gives a mesh that is called like a joint another name. Godot keeps one name for one thing
    /// and would rename the joint.
    pub fn set_meshes_apart(&mut self) {
        let mut taken: BTreeSet<String> = self.joints.iter().map(|j| plain(&j.name)).collect();
        let joints: BTreeSet<usize> = self.joints.iter().map(|j| j.node).collect();
        for (i, node) in list(&mut self.document, "nodes").iter_mut().enumerate() {
            let Some(name) = node["name"].as_str().map(str::to_owned).filter(|_| !joints.contains(&i)) else {
                continue;
            };
            if taken.contains(&plain(&name)) {
                let mut free = std::iter::once(format!("{name}_mesh")).chain((2..).map(|n| format!("{name}_mesh_{n}")));
                node["name"] = json!(free.find(|n| taken.insert(plain(n))));
            }
        }
    }

    /// How many joints the written model has that the source did not, for cloth. A game that already
    /// has the character needs the new one before its clips fit.
    pub fn added_joints(&self) -> usize {
        self.added
    }

    /// Every joint with its parent, parents first.
    pub fn joints(&self) -> impl Iterator<Item = (&str, Option<&str>)> {
        self.joints.iter().map(|j| (j.name.as_str(), j.parent.map(|p| self.joints[p].name.as_str())))
    }

    /// The name of a bone's joint in the written files. It is not always that in the model, because
    /// there two joints may share one.
    pub fn joint_name(&self, bone: Bone) -> Option<&str> {
        self.joints.iter().find(|j| j.bone == Some(bone)).map(|j| j.name.as_str())
    }

    /// The corners of the box around the model at rest.
    pub fn bounds(&self) -> [DVec3; 2] {
        let mut out = [DVec3::INFINITY, DVec3::NEG_INFINITY];
        let shown = self.document["nodes"].as_array().into_iter().flatten().filter(|n| n.get("skin").is_some());
        for mesh in shown.filter_map(|n| n["mesh"].as_u64()) {
            for part in self.document["meshes"][mesh as usize]["primitives"].as_array().into_iter().flatten() {
                let positions = part["attributes"]["POSITION"].as_u64().unwrap_or(0) as usize;
                for corner in ["min", "max"] {
                    let at = |i: usize| self.document["accessors"][positions][corner][i].as_f64().unwrap_or(0.0);
                    let place = DVec3::new(at(0), -at(2), at(1));
                    out = [out[0].min(place), out[1].max(place)];
                }
            }
        }
        out
    }

    /// The model alone, at rest.
    pub fn character(&self) -> Vec<u8> {
        glb(&self.document, &self.blob)
    }

    /// Whether the skeleton has a bone above the hips that can carry the character through the world.
    pub fn has_root(&self) -> bool {
        self.root().is_some()
    }

    /// The joint that carries a character with root motion.
    pub fn root_name(&self) -> Option<&str> {
        self.root().map(|i| self.joints[i].name.as_str())
    }

    fn root(&self) -> Option<usize> {
        let hips = self.joints.iter().position(|j| j.bone == Some(Bone::Hips))?;
        std::iter::successors(self.joints[hips].parent, |j| self.joints[*j].parent).last()
    }

    /// The model with one animation, a key in every frame. With `root_motion` the root bone
    /// carries the character over the ground and the hips move only around it.
    pub fn clip(&self, name: &str, motion: &Motion, fps: f64, root_motion: bool) -> Vec<u8> {
        self.clips(&[Take { name, motion, fps, root_motion, extras: Value::Null }], Value::Null)
    }

    /// The model with all these animations in one file. `extras` is about the whole file.
    pub fn clips(&self, takes: &[Take], extras: Value) -> Vec<u8> {
        let tracks: Vec<_> = takes.iter().map(|t| self.tracks(t.motion, t.root_motion)).collect();
        // A joint that changes its size in one clip needs its own size back in all the others.
        let sized: Vec<bool> = (0..self.joints.len())
            .map(|i| {
                let own = self.own_size(i);
                tracks.iter().flat_map(|t| &t[i]).any(|(.., s)| s.distance(own) > 1e-5 * own.length())
            })
            .collect();
        let mut document = self.document.clone();
        let mut blob = self.blob.clone();
        let animations: Vec<Value> = takes
            .iter()
            .zip(&tracks)
            .map(|(take, tracks)| self.write(take, tracks, &sized, &mut document, &mut blob))
            .collect();
        document["animations"] = json!(animations);
        if !extras.is_null() {
            document["asset"]["extras"] = extras;
        }
        glb(&document, &blob)
    }

    /// The size of a joint in the model, beside its parent.
    fn own_size(&self, joint: usize) -> DVec3 {
        let joint = &self.joints[joint];
        let above = joint.parent.map_or(joint.above, |p| self.joints[p].rest);
        (above.inverse() * joint.rest).to_scale_rotation_translation().0
    }

    /// Where each joint is in each frame, beside its parent.
    fn tracks(&self, motion: &Motion, root_motion: bool) -> Vec<Vec<Key>> {
        let root = root_motion.then(|| self.root()).flatten();
        let start = motion.frames[0].bones[&Bone::Hips].position;
        let mut tracks: Vec<Vec<Key>> = vec![Vec::with_capacity(motion.frames.len()); self.joints.len()];
        for frame in &motion.frames {
            let moved = |bone: Bone, rest: DMat4, joint: DVec3| {
                let placed = &frame.bones[&bone];
                // Engine space to glTF's: the same turn seen in other axes.
                let axes = DMat3::from_cols(DVec3::X, DVec3::Z, DVec3::NEG_Y);
                let turn = axes.transpose() * placed.turn * axes;
                DMat4::from_translation(gltf(placed.position))
                    * DMat4::from_mat3(turn * placed.size)
                    * DMat4::from_translation(-joint)
                    * rest
            };
            let mut now: Vec<DMat4> = Vec::with_capacity(self.joints.len());
            for (i, joint) in self.joints.iter().enumerate() {
                let above = joint.parent.map_or(joint.above, |p| now[p]);
                let at_rest = joint.parent.map_or(joint.above, |p| self.joints[p].rest);
                let place = if let Some(bone) = joint.bone {
                    moved(bone, joint.rest, joint.rest.w_axis.truncate())
                } else if root == Some(i) {
                    let gone = frame.bones[&Bone::Hips].position - start;
                    DMat4::from_translation(gltf(DVec3::new(gone.x, gone.y, 0.0))) * joint.rest
                } else if let Some(real) = joint.follows.and_then(|b| self.joints.iter().find(|j| j.bone == Some(b))) {
                    moved(real.bone.unwrap_or(Bone::Hips), joint.rest, real.rest.w_axis.truncate())
                } else {
                    above * at_rest.inverse() * joint.rest
                };
                now.push(place);
                let (size, turn, position) = (above.inverse() * place).to_scale_rotation_translation();
                // The same turn has two spellings. Keep to one, so that blending takes the short way.
                let turn = match tracks[i].last() {
                    Some((_, before, _)) if before.dot(turn) < 0.0 => -turn,
                    _ => turn,
                };
                tracks[i].push((position, turn.normalize(), size));
            }
        }
        tracks
    }

    /// Adds one animation's numbers to the file and returns the animation.
    fn write(
        &self,
        take: &Take,
        tracks: &[Vec<Key>],
        sized: &[bool],
        document: &mut Value,
        blob: &mut Vec<u8>,
    ) -> Value {
        let motion = take.motion;
        let count = tracks.first().map_or(0, Vec::len);
        let times: Vec<f32> = (0..count).map(|i| (i as f64 / take.fps) as f32).collect();
        let last = times.last().copied().unwrap_or(0.0);
        let mut add = |numbers: &[f32], kind: &str, parts: usize| {
            let views = list(document, "bufferViews");
            views.push(json!({"buffer": 0, "byteOffset": blob.len(), "byteLength": numbers.len() * 4}));
            let view = views.len() - 1;
            blob.extend(numbers.iter().flat_map(|n| n.to_le_bytes()));
            let accessors = list(document, "accessors");
            accessors.push(json!({
                "bufferView": view, "componentType": FLOAT, "count": numbers.len() / parts.max(1), "type": kind,
            }));
            if parts == 0 {
                accessors.last_mut().expect("just added")["min"] = json!([0.0]);
                accessors.last_mut().expect("just added")["max"] = json!([last]);
            }
            accessors.len() - 1
        };
        let input = add(&times, "SCALAR", 0);
        let (mut samplers, mut channels) = (Vec::new(), Vec::new());
        for ((joint, track), sized) in self.joints.iter().zip(tracks).zip(sized) {
            let places: Vec<f32> = track.iter().flat_map(|(p, ..)| p.as_vec3().to_array()).collect();
            let turns: Vec<f32> = track.iter().flat_map(|(_, q, _)| q.as_quat().to_array()).collect();
            // Every joint gets both tracks, so that a game never fills a missing one with another pose.
            let mut outputs = vec![("translation", add(&places, "VEC3", 3)), ("rotation", add(&turns, "VEC4", 4))];
            // The size is written only when it is not that of the model.
            if *sized {
                let sizes: Vec<f32> = track.iter().flat_map(|(.., s)| s.as_vec3().to_array()).collect();
                outputs.push(("scale", add(&sizes, "VEC3", 3)));
            }
            for (path, output) in outputs {
                channels.push(json!({"sampler": samplers.len(), "target": {"node": joint.node, "path": path}}));
                samplers.push(json!({"input": input, "interpolation": "LINEAR", "output": output}));
            }
        }
        for (node, places) in &self.faces {
            let weights: Vec<f32> = motion
                .frames
                .iter()
                .flat_map(|f| places.iter().map(|p| p.and_then(|p| f.shapes.get(p)).copied().unwrap_or(0.0) as f32))
                .collect();
            channels.push(json!({"sampler": samplers.len(), "target": {"node": node, "path": "weights"}}));
            samplers.push(json!({"input": input, "interpolation": "LINEAR", "output": add(&weights, "SCALAR", 1)}));
        }
        let mut animation = json!({"name": take.name, "samplers": samplers, "channels": channels});
        if !take.extras.is_null() {
            animation["extras"] = take.extras.clone();
        }
        animation
    }
}

/// How far the hips are from where they started, over the ground.
pub fn travel(motion: &Motion) -> f64 {
    let hips = |i: usize| motion.frames[i].bones[&Bone::Hips].position * DVec3::new(1.0, 1.0, 0.0);
    hips(0).distance(hips(motion.frames.len() - 1))
}

fn gltf(v: DVec3) -> DVec3 {
    DVec3::new(v.x, v.z, -v.y)
}

/// Unreal's mannequin keeps copies of the feet and hands at the root.
fn helper(name: &str) -> Option<Bone> {
    Some(match name {
        "ikfootl" => Bone::Foot(Side::Left),
        "ikfootr" => Bone::Foot(Side::Right),
        "ikhandl" => Bone::Hand(Side::Left),
        "ikhandr" | "ikhandgun" => Bone::Hand(Side::Right),
        _ => return None,
    })
}

pub(crate) fn list<'a>(document: &'a mut Value, name: &str) -> &'a mut Vec<Value> {
    if !document[name].is_array() {
        document[name] = json!([]);
    }
    document[name].as_array_mut().expect("just made")
}

/// Gives the document the bones that the engine made for cloth. Returns the node of each.
fn add_bones(json: &mut Value, skeleton: &mut Skeleton, rig: &Rig) -> Vec<(Bone, usize)> {
    let mut out = Vec::new();
    for bone in &rig.bones {
        let made = !skeleton.bones.contains_key(&bone.bone)
            && rig.details.cloth.iter().any(|c| c.chains.iter().flatten().any(|b| *b == bone.bone));
        let parent = bone.parent.and_then(|p| skeleton.bones.get(&p)).copied();
        let (true, Some(parent)) = (made, parent) else { continue };
        let nodes = list(json, "nodes");
        let index = nodes.len();
        nodes.push(json!({"name": bone.name}));
        match nodes[parent].get_mut("children").and_then(Value::as_array_mut) {
            Some(children) => children.push(json!(index)),
            None => nodes[parent]["children"] = json!([index]),
        }
        skeleton.parents.push(Some(parent));
        skeleton.rest.push(DMat4::from_translation(gltf(rig.joints[&bone.bone])));
        skeleton.joints.insert(index);
        skeleton.bones.insert(bone.bone, index);
        out.push((bone.bone, index));
    }
    out
}

/// Ties a mesh to the bones that were made for it.
fn tie_mesh(json: &mut Value, blob: &mut Vec<u8>, skeleton: &Skeleton, rig: &Rig, name: &str) -> Result<()> {
    let missing = || Error::Invalid(format!("cannot tie \"{name}\" to the bones of its cloth"));
    let nodes = json["nodes"].as_array().ok_or_else(missing)?;
    let node = nodes.iter().find(|n| n["name"] == name && n.get("mesh").is_some() && n.get("skin").is_some());
    let node = node.ok_or_else(missing)?;
    let index = |field: &str| node[field].as_u64().map(|i| i as usize).ok_or_else(missing);
    let (mesh, skin) = (index("mesh")?, index("skin")?);

    let joints: Vec<usize> = json["skins"][skin]["joints"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_u64)
        .map(|i| i as usize)
        .collect();

    let vertices = rig.mesh.parts.iter().find(|p| p.node == name).map(|p| p.vertices.clone()).ok_or_else(missing)?;
    let mut rest = &rig.mesh.vertices[vertices];
    let count = json["meshes"][mesh]["primitives"].as_array().map_or(0, Vec::len);
    for i in 0..count {
        let positions = json["meshes"][mesh]["primitives"][i]["attributes"]["POSITION"].as_u64().ok_or_else(missing)?;
        let many = json["accessors"][positions as usize]["count"].as_u64().ok_or_else(missing)? as usize;
        let (own, others) = rest.split_at_checked(many).ok_or_else(missing)?;
        rest = others;
        let (mut slots, mut weights) = (Vec::<u8>::new(), Vec::<f32>::new());
        for vertex in own {
            for k in 0..4 {
                let (bone, weight) = vertex.weights.get(k).copied().unwrap_or((vertex.weights[0].0, 0.0));
                let node = skeleton.bones.get(&bone).ok_or_else(missing)?;
                let slot = joints.iter().position(|j| j == node).ok_or_else(missing)?;
                slots.extend((if weight > 0.0 { slot as u16 } else { 0 }).to_le_bytes());
                weights.push(weight as f32);
            }
        }
        let slots = add(json, blob, &slots, UNSIGNED_SHORT, "VEC4", many);
        let weights = add(json, blob, &bytes(&weights), FLOAT, "VEC4", many);
        let attributes = &mut json["meshes"][mesh]["primitives"][i]["attributes"];
        attributes["JOINTS_0"] = json!(slots);
        attributes["WEIGHTS_0"] = json!(weights);
        if let Value::Object(attributes) = attributes {
            attributes.remove("JOINTS_1");
            attributes.remove("WEIGHTS_1");
        }
    }
    Ok(())
}

/// Engines find joints by name, so each needs its own.
fn own_names(json: &mut Value, joints: impl Iterator<Item = usize>) {
    let joints: Vec<usize> = joints.collect();
    let name = |json: &Value, i: usize| json["nodes"][i]["name"].as_str().unwrap_or("joint").to_owned();
    let given: BTreeSet<String> = joints.iter().map(|i| plain(&name(json, *i))).collect();
    let mut taken = BTreeSet::new();
    for joint in joints {
        let old = name(json, joint);
        if !taken.insert(plain(&old)) {
            let free =
                (2..).map(|n| format!("{old}_{n}")).find(|n| !given.contains(&plain(n)) && taken.insert(plain(n)));
            json["nodes"][joint]["name"] = json!(free);
        } else if json["nodes"][joint].get("name").is_none() {
            json["nodes"][joint]["name"] = json!(old);
        }
    }
}

fn faces(json: &Value, rig: &Rig) -> Vec<(usize, Vec<Option<usize>>)> {
    let nodes = json["nodes"].as_array().into_iter().flatten().enumerate();
    nodes
        .filter_map(|(i, node)| {
            let mesh = &json["meshes"][node.get("mesh")?.as_u64()? as usize];
            let count = mesh["primitives"][0]["targets"].as_array()?.len();
            let names = mesh["extras"]["targetNames"].as_array();
            let own = node["name"].as_str().unwrap_or_default();
            let place = |k: usize| {
                let name = names.and_then(|n| n.get(k)?.as_str()).map_or_else(|| format!("{own}_{k}"), Into::into);
                rig.mesh.shapes.iter().position(|s| s.name == name)
            };
            Some((i, (0..count).map(place).collect()))
        })
        .collect()
}

fn renumber(value: &mut Value, places: &BTreeMap<usize, usize>) {
    if let Some(new) = value.as_u64().and_then(|i| places.get(&(i as usize))) {
        *value = json!(new);
    }
}

/// Keeps some items of a list. Returns the new place of each.
fn keep(document: &mut Value, name: &str, wanted: impl Fn(usize) -> bool) -> BTreeMap<usize, usize> {
    let mut places = BTreeMap::new();
    let mut kept = Vec::new();
    for (i, item) in std::mem::take(list(document, name)).into_iter().enumerate() {
        if wanted(i) {
            places.insert(i, kept.len());
            kept.push(item);
        }
    }
    *list(document, name) = kept;
    places
}

/// Removes hidden parts, and returns the new place of every node that is left.
fn drop_hidden(document: &mut Value, hide: &[String], skeleton: &Skeleton) -> BTreeMap<usize, usize> {
    let count = list(document, "nodes").len();
    let mut dropped = vec![false; count];
    for (i, node) in list(document, "nodes").iter_mut().enumerate() {
        if !node["name"].as_str().is_some_and(|name| hide.iter().any(|h| h == name)) {
            continue;
        }
        if let Value::Object(node) = node {
            node.remove("mesh");
            node.remove("skin");
        }
        // A hidden part may still hold something that is not hidden.
        dropped[i] = !skeleton.joints.contains(&i) && !skeleton.parents.contains(&Some(i));
    }
    let places = keep(document, "nodes", |i| !dropped[i]);
    let still = |children: &mut Value| {
        if let Value::Array(all) = children {
            all.retain(|c| c.as_u64().is_some_and(|c| places.contains_key(&(c as usize))));
            all.iter_mut().for_each(|c| renumber(c, &places));
        }
    };
    for (section, field) in [("nodes", "children"), ("scenes", "nodes"), ("skins", "joints")] {
        for item in list(document, section) {
            let Value::Object(item) = item else { continue };
            if let Some(children) = item.get_mut(field) {
                still(children);
                if children.as_array().is_some_and(Vec::is_empty) {
                    item.remove(field);
                }
            }
            if let Some(root) = item.get_mut("skeleton") {
                renumber(root, &places);
            }
        }
    }
    places
}

/// Removes meshes that no node shows and data that nothing reads.
pub(crate) fn drop_unused(document: &mut Value, blob: &[u8]) -> Vec<u8> {
    let used = |items: &mut Vec<Value>, field: &str| -> Vec<usize> {
        items.iter().filter_map(|n| n.get(field)?.as_u64()).map(|i| i as usize).collect()
    };
    let meshes = used(list(document, "nodes"), "mesh");
    let places = keep(document, "meshes", |i| meshes.contains(&i));
    for node in list(document, "nodes") {
        if let Some(mesh) = node.get_mut("mesh") {
            renumber(mesh, &places);
        }
    }

    let mut accessors = Vec::new();
    each_accessor(document, &mut |a| accessors.extend(a.as_u64().map(|i| i as usize)));
    let places = keep(document, "accessors", |i| accessors.contains(&i));
    each_accessor(document, &mut |a| renumber(a, &places));

    let mut views = Vec::new();
    each_view(document, &mut |v| views.extend(v.as_u64().map(|i| i as usize)));
    let places = keep(document, "bufferViews", |i| views.contains(&i));
    each_view(document, &mut |v| renumber(v, &places));

    let mut out = Vec::new();
    for view in list(document, "bufferViews") {
        let from = view["byteOffset"].as_u64().unwrap_or(0) as usize;
        let length = view["byteLength"].as_u64().unwrap_or(0) as usize;
        view["byteOffset"] = json!(out.len());
        out.extend(blob.get(from..from + length).unwrap_or_default());
        out.resize(out.len().next_multiple_of(4), 0);
    }
    out
}

fn each_accessor(document: &mut Value, visit: &mut dyn FnMut(&mut Value)) {
    for skin in list(document, "skins") {
        if let Some(a) = skin.get_mut("inverseBindMatrices") {
            visit(a);
        }
    }
    for animation in list(document, "animations") {
        for sampler in animation["samplers"].as_array_mut().into_iter().flatten() {
            for end in ["input", "output"] {
                if let Some(a) = sampler.get_mut(end) {
                    visit(a);
                }
            }
        }
    }
    for mesh in list(document, "meshes") {
        for part in mesh["primitives"].as_array_mut().into_iter().flatten() {
            if let Some(a) = part.get_mut("indices") {
                visit(a);
            }
            let mut set = |attributes: &mut Value| {
                attributes.as_object_mut().into_iter().flat_map(Map::values_mut).for_each(&mut *visit);
            };
            if let Some(attributes) = part.get_mut("attributes") {
                set(attributes);
            }
            if let Some(Value::Array(targets)) = part.get_mut("targets") {
                targets.iter_mut().for_each(set);
            }
        }
    }
}

fn each_view(document: &mut Value, visit: &mut dyn FnMut(&mut Value)) {
    for section in ["accessors", "images"] {
        for item in list(document, section) {
            if let Some(view) = item.get_mut("bufferView") {
                visit(view);
            }
            if let Some(Value::Object(sparse)) = item.get_mut("sparse") {
                for part in ["indices", "values"] {
                    if let Some(view) = sparse.get_mut(part).and_then(|p| p.get_mut("bufferView")) {
                        visit(view);
                    }
                }
            }
        }
    }
}

pub(crate) fn glb(document: &Value, blob: &[u8]) -> Vec<u8> {
    let mut document = document.clone();
    document["asset"]["generator"] = json!("Animwright");
    document["buffers"] = json!([{"byteLength": blob.len()}]);
    if let Value::Object(top) = &mut document {
        // The format does not allow empty lists.
        top.retain(|_, v| !v.as_array().is_some_and(Vec::is_empty));
    }
    let mut text = document.to_string().into_bytes();
    text.resize(text.len().next_multiple_of(4), b' ');
    let size = 12 + 8 + text.len() + 8 + blob.len();
    let mut out = Vec::with_capacity(size);
    out.extend(b"glTF");
    for number in [2, size as u32, text.len() as u32] {
        out.extend(number.to_le_bytes());
    }
    out.extend(b"JSON");
    out.extend(text);
    out.extend((blob.len() as u32).to_le_bytes());
    out.extend(b"BIN\0");
    out.extend(blob);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Clip, Rig, solve};
    use std::path::Path;

    fn knight() -> (Character, Rig, Vec<u8>) {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/knight");
        let (character, rig) = Character::load(&folder.join("character.toml")).unwrap();
        let bytes = std::fs::read(&character.model).unwrap();
        (character, rig, bytes)
    }

    fn clip(name: &str) -> Clip {
        Clip::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/knight").join(name), &knight().1)
            .unwrap()
    }

    /// Where the file itself puts each joint in one frame, in engine space.
    fn joints(bytes: &[u8], frame: usize) -> BTreeMap<String, DVec3> {
        let gltf::Gltf { document, blob } = gltf::Gltf::from_slice(bytes).unwrap();
        let mut local: Vec<DMat4> =
            document.nodes().map(|n| glam::Mat4::from_cols_array_2d(&n.transform().matrix()).as_dmat4()).collect();
        for channel in document.animations().flat_map(|a| a.channels().collect::<Vec<_>>()) {
            let node = &mut local[channel.target().node().index()];
            let (scale, mut turn, mut place) = node.to_scale_rotation_translation();
            match channel.reader(|_| blob.as_deref()).read_outputs().unwrap() {
                gltf::animation::util::ReadOutputs::Translations(mut all) => {
                    place = glam::Vec3::from(all.nth(frame).unwrap()).as_dvec3();
                }
                gltf::animation::util::ReadOutputs::Rotations(all) => {
                    turn = glam::Quat::from_array(all.into_f32().nth(frame).unwrap()).as_dquat();
                }
                _ => continue,
            }
            *node = DMat4::from_scale_rotation_translation(scale, turn, place);
        }
        fn walk(node: gltf::Node, above: DMat4, local: &[DMat4], out: &mut BTreeMap<String, DVec3>) {
            let m = above * local[node.index()];
            out.insert(node.name().unwrap_or_default().into(), crate::rig::engine(m.w_axis.truncate()));
            node.children().for_each(|c| walk(c, m, local, out));
        }
        let mut out = BTreeMap::new();
        document.scenes().flat_map(|s| s.nodes().collect::<Vec<_>>()).for_each(|n| {
            walk(n, DMat4::IDENTITY, &local, &mut out);
        });
        out
    }

    #[test]
    fn the_file_moves_the_joints_as_the_engine_does() {
        let (character, rig, bytes) = knight();
        let exporter = Exporter::new(&bytes, &character).unwrap();
        for (name, root_motion) in [("attack.toml", false), ("run.toml", false), ("death.toml", true)] {
            let clip = clip(name);
            let motion = solve(&clip, &rig);
            let file = exporter.clip(&clip.name, &motion, clip.fps, root_motion);
            for (i, frame) in motion.frames.iter().enumerate() {
                let written = joints(&file, i);
                for bone in &rig.bones {
                    let node = bone.node.as_ref().unwrap();
                    let off = written[node].distance(frame.bones[&bone.bone].position);
                    assert!(off < 1e-4, "{name}, frame {i}: {} is off by {off}", bone.name);
                }
            }
        }
    }

    #[test]
    fn a_creature_is_written_as_the_engine_moves_it() {
        for name in ["wolf/gallop", "eagle/fly", "spider/walk", "piranha/swim", "dragon/roar", "snake/strike"] {
            let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples").join(format!("{name}.toml"));
            let (character, rig) = Character::load(&path.with_file_name("character.toml")).unwrap();
            let clip = Clip::load(&path, &rig).unwrap();
            let motion = solve(&clip, &rig);
            let exporter = Exporter::new(&std::fs::read(&character.model).unwrap(), &character).unwrap();
            let file = exporter.clip(&clip.name, &motion, clip.fps, false);
            for i in [0, clip.frames / 3, clip.frames] {
                let written = joints(&file, i);
                for bone in &rig.bones {
                    let node = bone.node.as_ref().unwrap();
                    let off = written[node].distance(motion.frames[i].bones[&bone.bone].position);
                    assert!(off < 1e-3, "{name}, frame {i}: {} is off by {off}", bone.name);
                }
            }
        }
    }

    #[test]
    fn every_model_becomes_one_mesh_on_one_skeleton_in_its_rest_pose() {
        for name in ["digger", "dragon", "eagle", "fridge", "human", "piranha", "snake", "spider", "turret", "wolf"] {
            let file = format!("{}/../../examples/{name}/character.toml", env!("CARGO_MANIFEST_DIR"));
            let (character, rig) = Character::load(file.as_ref()).unwrap();
            let exporter = Exporter::new(&std::fs::read(&character.model).unwrap(), &character).unwrap();
            let bytes = exporter.character();
            let document = gltf::Gltf::from_slice(&bytes).unwrap().document;
            assert_eq!(document.skins().count(), 1, "{name}");
            assert!(document.nodes().all(|n| n.mesh().is_none() || n.skin().is_some()), "{name}");

            let joints: Vec<_> = document.skins().next().unwrap().joints().collect();
            let names: BTreeSet<_> = joints.iter().map(|j| plain(j.name().unwrap())).collect();
            assert_eq!(names.len(), joints.len(), "{name}");
            let parent = |i: usize| document.nodes().find(|n| n.children().any(|c| c.index() == i)).map(|n| n.index());
            let holders: BTreeSet<_> = joints
                .iter()
                .map(|j| j.index())
                .filter(|j| {
                    let mut above = std::iter::successors(parent(*j), |i| parent(*i));
                    !above.any(|p| joints.iter().any(|j| j.index() == p))
                })
                .map(parent)
                .collect();
            assert_eq!(holders.len(), 1, "{name}");

            // The skin leaves the vertices where the engine has them.
            let near = |a: DVec3, b: DVec3| a.distance(b) < 1e-4 * rig.height.max(1.0);
            let shown = vertices(&bytes, 0);
            let box_of = |all: &mut dyn Iterator<Item = DVec3>| {
                all.fold([DVec3::INFINITY, DVec3::NEG_INFINITY], |b, v| [b[0].min(v), b[1].max(v)])
            };
            let (now, want) = (box_of(&mut shown.iter().copied()), exporter.bounds());
            assert!(near(now[0], want[0]) && near(now[1], want[1]), "{name}: {now:?}, not {want:?}");
            let own = box_of(&mut rig.mesh.vertices.iter().map(|v| v.position));
            assert!(near(now[0], own[0]) && near(now[1], own[1]), "{name}: {now:?}, not {own:?}");
        }
    }

    #[test]
    fn root_motion_moves_the_root_and_not_the_pose() {
        let (character, rig, bytes) = knight();
        let exporter = Exporter::new(&bytes, &character).unwrap();
        assert!(exporter.has_root());
        let clip = clip("death.toml");
        let motion = solve(&clip, &rig);
        let last = motion.frames.len() - 1;
        let still = joints(&exporter.clip("a", &motion, clip.fps, false), last)["root"];
        let moved = joints(&exporter.clip("a", &motion, clip.fps, true), last)["root"];
        assert!(still.length() < 1e-6);
        assert!((moved.length() - travel(&motion)).abs() < 1e-4 && moved.z.abs() < 1e-6);
    }

    #[test]
    fn the_character_keeps_its_shape_and_loses_hidden_parts() {
        let (character, rig, bytes) = knight();
        let exporter = Exporter::new(&bytes, &character).unwrap();
        let file = exporter.character();
        assert!(file.len() < bytes.len() / 2);
        let again = Rig::from_glb(&file, &character).unwrap();
        assert_eq!(again.mesh.triangles.len(), rig.mesh.triangles.len());
        for (a, b) in again.mesh.vertices.iter().zip(&rig.mesh.vertices) {
            assert!(a.position.distance(b.position) < 1e-5);
        }
        // Nothing is left for a game to take for a separate object.
        let gltf::Gltf { document, .. } = gltf::Gltf::from_slice(&file).unwrap();
        assert!(document.nodes().all(|n| n.mesh().is_none() || n.skin().is_some()));
        for name in ["Knight_Helmet", "Knight_Cape", "1H_Sword"] {
            assert!(document.nodes().any(|n| n.name() == Some(name) && n.mesh().is_some()), "{name}");
        }
        let names: Vec<_> = joints(&file, 0).into_keys().collect();
        assert!(names.iter().any(|n| n == "1H_Sword") && !names.iter().any(|n| character.hide.contains(n)));
    }

    /// Every vertex as a game would place it: blend shapes first, then the skin.
    fn vertices(bytes: &[u8], frame: usize) -> Vec<DVec3> {
        let gltf::Gltf { document, blob } = gltf::Gltf::from_slice(bytes).unwrap();
        let data = |_: gltf::Buffer| blob.as_deref();
        let mut local: Vec<DMat4> =
            document.nodes().map(|n| glam::Mat4::from_cols_array_2d(&n.transform().matrix()).as_dmat4()).collect();
        let mut shapes: BTreeMap<usize, Vec<f32>> = BTreeMap::new();
        for channel in document.animations().flat_map(|a| a.channels().collect::<Vec<_>>()) {
            let index = channel.target().node().index();
            let (scale, mut turn, mut place) = local[index].to_scale_rotation_translation();
            match channel.reader(data).read_outputs().unwrap() {
                gltf::animation::util::ReadOutputs::Translations(mut all) => {
                    place = glam::Vec3::from(all.nth(frame).unwrap()).as_dvec3();
                }
                gltf::animation::util::ReadOutputs::Rotations(all) => {
                    turn = glam::Quat::from_array(all.into_f32().nth(frame).unwrap()).as_dquat();
                }
                gltf::animation::util::ReadOutputs::MorphTargetWeights(all) => {
                    let all: Vec<f32> = all.into_f32().collect();
                    let count =
                        channel.target().node().mesh().unwrap().primitives().next().unwrap().morph_targets().len();
                    shapes.insert(index, all[frame * count..][..count].to_vec());
                }
                _ => {}
            }
            local[index] = DMat4::from_scale_rotation_translation(scale, turn, place);
        }
        let mut above = vec![None; local.len()];
        document.nodes().for_each(|n| n.children().for_each(|c| above[c.index()] = Some(n.index())));
        let world = |i: usize| std::iter::successors(Some(i), |i| above[*i]).fold(DMat4::IDENTITY, |m, i| local[i] * m);
        let mut out = Vec::new();
        for node in document.nodes().filter(|n| n.mesh().is_some()) {
            let skin = node.skin().unwrap();
            let inverse = skin.reader(data).read_inverse_bind_matrices().unwrap();
            let bones: Vec<DMat4> = skin
                .joints()
                .zip(inverse)
                .map(|(j, m)| world(j.index()) * glam::Mat4::from_cols_array_2d(&m).as_dmat4())
                .collect();
            for primitive in node.mesh().unwrap().primitives() {
                let reader = primitive.reader(data);
                let mut places: Vec<DVec3> =
                    reader.read_positions().unwrap().map(|p| glam::Vec3::from(p).as_dvec3()).collect();
                for (i, (moves, _, _)) in reader.read_morph_targets().enumerate() {
                    let weight = shapes.get(&node.index()).map_or(0.0, |s| f64::from(s[i]));
                    for (place, by) in places.iter_mut().zip(moves.into_iter().flatten()) {
                        *place += glam::Vec3::from(by).as_dvec3() * weight;
                    }
                }
                let ties = reader.read_joints(0).unwrap().into_u16().zip(reader.read_weights(0).unwrap().into_f32());
                out.extend(places.iter().zip(ties).map(|(p, (slots, weights))| {
                    let part = |k: usize| bones[slots[k] as usize].transform_point3(*p) * f64::from(weights[k]);
                    crate::rig::engine((0..4).map(part).sum())
                }));
            }
        }
        out
    }

    #[test]
    fn fingers_face_and_cloth_arrive_in_the_file() {
        for (folder, name, frames) in [("human", "talk.toml", [0, 30, 45]), ("knight", "attack.toml", [0, 11, 20])] {
            let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples").join(folder);
            let (character, rig) = Character::load(&folder.join("character.toml")).unwrap();
            let exporter = Exporter::new(&std::fs::read(&character.model).unwrap(), &character).unwrap();
            assert!(exporter.added_joints() >= 9);
            let clip = Clip::load(&folder.join(name), &rig).unwrap();
            let motion = solve(&clip, &rig);
            let file = exporter.clip("t", &motion, clip.fps, false);
            for frame in frames {
                let now = &motion.frames[frame];
                let mut places: Vec<DVec3> = rig.mesh.vertices.iter().map(|v| v.position).collect();
                for (shape, weight) in rig.mesh.shapes.iter().zip(&now.shapes) {
                    shape.moves.iter().for_each(|(v, by)| places[*v as usize] += *by * *weight);
                }
                let place = |(v, p): (&crate::rig::Vertex, &DVec3)| -> DVec3 {
                    let part =
                        |(b, w): &(Bone, f64)| (now.bones[b].position + now.bones[b].turn * (*p - rig.joints[b])) * *w;
                    v.weights.iter().map(part).sum()
                };
                let mut wanted: Vec<DVec3> = rig.mesh.vertices.iter().zip(&places).map(place).collect();
                let mut written = vertices(&file, frame);
                assert_eq!(wanted.len(), written.len());
                // The file keeps its parts in another order.
                let order = |a: &DVec3, b: &DVec3| {
                    let key = |p: &DVec3| [p.x, p.y, p.z].map(|n| (n * 1e3).round() as i64);
                    key(a).cmp(&key(b))
                };
                wanted.sort_by(order);
                written.sort_by(order);
                let near = |p: &DVec3| {
                    let from = written.partition_point(|q| q.x < p.x - 2e-3);
                    let close = written[from..].iter().take_while(|q| q.x < p.x + 2e-3);
                    close.map(|q| q.distance(*p)).fold(f64::INFINITY, f64::min)
                };
                let off = wanted.iter().map(near).fold(0.0, f64::max);
                assert!(off < 5e-4, "{name}, frame {frame}: a vertex is off by {off}");
            }
        }
    }
}

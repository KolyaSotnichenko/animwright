//! Writes motion as animated GLB files on the model's own skeleton.

use std::collections::BTreeMap;

use glam::{DMat3, DMat4, DQuat, DVec3};
use serde_json::{Map, Value, json};

use crate::rig::{Bone, Character, Kind, Side, plain};
use crate::skeleton::Skeleton;
use crate::solve::Motion;
use crate::{Error, Result, object};

const FLOAT: u32 = 5126;

/// The model without the parts that `character.toml` hides and without its old animations.
pub struct Exporter {
    document: Value,
    blob: Vec<u8>,
    /// Every joint after its parent.
    joints: Vec<Joint>,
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

impl Exporter {
    pub fn new(model: &[u8], character: &Character) -> Result<Self> {
        let prepared = object::prepare(model, character)?;
        let model = prepared.as_deref().unwrap_or(model);
        let gltf::Gltf { document, blob } = gltf::Gltf::from_slice(model)?;
        let blob = blob.ok_or_else(|| Error::Invalid("the model must be a single .glb file".into()))?;
        let skeleton = Skeleton::read(&document, &blob, character)?;
        // The text itself, because the reader forgets extensions it does not know.
        let mut json: Value = serde_json::from_slice(&gltf::Glb::from_slice(model)?.json)
            .map_err(|e| Error::Invalid(format!("cannot copy the model: {e}")))?;
        if let Value::Object(top) = &mut json {
            top.remove("animations");
        }

        let mut order: Vec<usize> = skeleton.joints.iter().copied().collect();
        let depth = |i: usize| std::iter::successors(Some(i), |i| skeleton.parents[*i]).count();
        order.sort_by_key(|i| depth(*i));
        for &i in &order {
            let above = skeleton.parents[i].map_or(DMat4::IDENTITY, |p| skeleton.rest[p]);
            let (scale, turn, place) = (above.inverse() * skeleton.rest[i]).to_scale_rotation_translation();
            let node =
                json["nodes"][i].as_object_mut().ok_or_else(|| Error::Invalid("the model has no nodes".into()))?;
            node.remove("matrix");
            node.insert("translation".into(), json!(place.as_vec3().to_array()));
            node.insert("rotation".into(), json!(turn.as_quat().normalize().to_array()));
            node.insert("scale".into(), json!(scale.as_vec3().to_array()));
        }

        let new_place = drop_hidden(&mut json, &character.hide, &skeleton);
        let blob = drop_unused(&mut json, &blob);
        let joints = order
            .iter()
            .map(|&i| {
                let name = json["nodes"][new_place[&i]]["name"].as_str().unwrap_or_default().to_owned();
                Joint {
                    node: new_place[&i],
                    parent: skeleton.parents[i].and_then(|p| order.iter().position(|o| *o == p)),
                    above: skeleton.parents[i].map_or(DMat4::IDENTITY, |p| skeleton.rest[p]),
                    rest: skeleton.rest[i],
                    bone: skeleton.role(i),
                    follows: match character.kind {
                        Kind::Biped => helper(&plain(&name)),
                        Kind::Creature | Kind::Object => skeleton.follows(i),
                    },
                    name,
                }
            })
            .collect();
        Ok(Self { document: json, blob, joints })
    }

    /// Every joint with its parent, parents first.
    pub fn joints(&self) -> impl Iterator<Item = (&str, Option<&str>)> {
        self.joints.iter().map(|j| (j.name.as_str(), j.parent.map(|p| self.joints[p].name.as_str())))
    }

    /// The model alone, at rest.
    pub fn character(&self) -> Vec<u8> {
        glb(&self.document, &self.blob)
    }

    /// Whether the skeleton has a bone above the hips that can carry the character through the world.
    pub fn has_root(&self) -> bool {
        self.root().is_some()
    }

    fn root(&self) -> Option<usize> {
        let hips = self.joints.iter().position(|j| j.bone == Some(Bone::Hips))?;
        std::iter::successors(self.joints[hips].parent, |j| self.joints[*j].parent).last()
    }

    /// The model with one animation, a key in every frame. With `root_motion` the root bone
    /// carries the character over the ground and the hips move only around it.
    pub fn clip(&self, name: &str, motion: &Motion, fps: f64, root_motion: bool) -> Vec<u8> {
        let root = root_motion.then(|| self.root()).flatten();
        let start = motion.frames[0].bones[&Bone::Hips].position;
        let mut tracks: Vec<Vec<(DVec3, DQuat, DVec3)>> =
            vec![Vec::with_capacity(motion.frames.len()); self.joints.len()];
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
        self.write(name, &tracks, fps)
    }

    fn write(&self, name: &str, tracks: &[Vec<(DVec3, DQuat, DVec3)>], fps: f64) -> Vec<u8> {
        let mut document = self.document.clone();
        let mut blob = self.blob.clone();
        let count = tracks.first().map_or(0, Vec::len);
        let times: Vec<f32> = (0..count).map(|i| (i as f64 / fps) as f32).collect();
        let last = times.last().copied().unwrap_or(0.0);
        let mut add = |numbers: &[f32], kind: &str, parts: usize| {
            let views = list(&mut document, "bufferViews");
            views.push(json!({"buffer": 0, "byteOffset": blob.len(), "byteLength": numbers.len() * 4}));
            let view = views.len() - 1;
            blob.extend(numbers.iter().flat_map(|n| n.to_le_bytes()));
            let accessors = list(&mut document, "accessors");
            accessors.push(json!({
                "bufferView": view, "componentType": FLOAT, "count": numbers.len() / parts, "type": kind,
            }));
            if kind == "SCALAR" {
                accessors.last_mut().expect("just added")["min"] = json!([0.0]);
                accessors.last_mut().expect("just added")["max"] = json!([last]);
            }
            accessors.len() - 1
        };
        let input = add(&times, "SCALAR", 1);
        let (mut samplers, mut channels) = (Vec::new(), Vec::new());
        for (joint, track) in self.joints.iter().zip(tracks) {
            let places: Vec<f32> = track.iter().flat_map(|(p, ..)| p.as_vec3().to_array()).collect();
            let turns: Vec<f32> = track.iter().flat_map(|(_, q, _)| q.as_quat().to_array()).collect();
            // Every joint gets both tracks, so that a game never fills a missing one with another pose.
            let mut outputs = vec![("translation", add(&places, "VEC3", 3)), ("rotation", add(&turns, "VEC4", 4))];
            // The size is written only when it is not that of the model.
            let own = (joint.parent.map_or(joint.above, |p| self.joints[p].rest).inverse() * joint.rest)
                .to_scale_rotation_translation()
                .0;
            if track.iter().any(|(.., s)| s.distance(own) > 1e-5 * own.length()) {
                let sizes: Vec<f32> = track.iter().flat_map(|(.., s)| s.as_vec3().to_array()).collect();
                outputs.push(("scale", add(&sizes, "VEC3", 3)));
            }
            for (path, output) in outputs {
                channels.push(json!({"sampler": samplers.len(), "target": {"node": joint.node, "path": path}}));
                samplers.push(json!({"input": input, "interpolation": "LINEAR", "output": output}));
            }
        }
        document["animations"] = json!([{"name": name, "samplers": samplers, "channels": channels}]);
        glb(&document, &blob)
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
fn drop_unused(document: &mut Value, blob: &[u8]) -> Vec<u8> {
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
    document["asset"]["generator"] = json!("Aviato");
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
                _ => panic!("only places and turns are written"),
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
        let names: Vec<_> = joints(&file, 0).into_keys().collect();
        assert!(names.iter().any(|n| n == "1H_Sword") && !names.iter().any(|n| character.hide.contains(n)));
    }
}

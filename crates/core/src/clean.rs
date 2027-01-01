//! Takes the sizes and turns out of the nodes of a skinned model, so that every program sees it the
//! same way.
//!
//! An FBX that goes into a GLB keeps a size of 100 and a quarter turn on the armature and on every
//! mesh. The format says that the node of a skinned mesh is passed over, but engines apply it. Here
//! the sizes go into the places of the joints and of the vertices, and the skinned meshes stand at
//! the top of the scene. Nothing moves, and the units of the file stay.

use std::collections::BTreeSet;

use glam::{DMat4, DQuat, DVec3, DVec4};
use serde_json::{Value, json};

use crate::attach::{add, bytes, move_to_top, place_vertices, to_rest, vertex_places};
use crate::export::{FLOAT, drop_unused, glb, list};
use crate::skeleton::{bound, hung, locals};
use crate::{Error, Result};

/// Smaller differences than this are rounding.
const SAME: f64 = 1e-5;

/// The frame that each node of a written skeleton has: where it is, and for a joint and what hangs
/// from one also how it is turned. No frame has a size.
pub(crate) fn frames(parents: &[Option<usize>], rest: &[DMat4], joints: &BTreeSet<usize>) -> Vec<DMat4> {
    (0..rest.len())
        .map(|i| {
            let (_, turn, place) = rest[i].to_scale_rotation_translation();
            let turn = if carried(parents, joints, i) { turn.normalize() } else { DQuat::IDENTITY };
            DMat4::from_rotation_translation(turn, place)
        })
        .collect()
}

/// Whether a joint moves the node: it is one, or it hangs from one.
fn carried(parents: &[Option<usize>], joints: &BTreeSet<usize>, node: usize) -> bool {
    std::iter::successors(Some(node), |i| parents[*i]).any(|i| joints.contains(&i))
}

/// Writes the place of a node beside its parent.
pub(crate) fn set_local(node: &mut Value, local: DMat4) -> Result<()> {
    let node = node.as_object_mut().ok_or_else(|| Error::Invalid("the model has no nodes".into()))?;
    let (scale, turn, place) = local.to_scale_rotation_translation();
    node.remove("matrix");
    node.insert("translation".into(), json!(place.as_vec3().to_array()));
    node.insert("rotation".into(), json!(turn.as_quat().normalize().to_array()));
    node.insert("scale".into(), json!(scale.as_vec3().to_array()));
    Ok(())
}

/// The model without sizes and turns that would be left to the reader. Its skins and animations come
/// along. None if it has no skin or is clean already.
pub fn clean(model: &[u8]) -> Result<Option<Vec<u8>>> {
    let gltf::Gltf { document, blob } = gltf::Gltf::from_slice(model)?;
    if document.skins().len() == 0 || document.meshes().len() == 0 {
        return Ok(None);
    }
    let blob = crate::binary(&document, blob)?;
    let parents = parents(&document);
    let own = locals(&document);
    let (bind, _) = bound(&document, &blob, &parents, &own, 1.0);
    let rest: Vec<DMat4> = (0..own.len()).map(|i| hung(&bind, &parents, &own, i)).collect();
    let joints = bind.keys().copied().collect();
    rewrite(model, &document, blob, &parents, &rest, &joints)
}

/// `clean` for a file with motion and no model: `joints` are the nodes that are bones of the character.
pub(crate) fn clean_motion(motion: &[u8], joints: &BTreeSet<usize>) -> Result<Option<Vec<u8>>> {
    let gltf::Gltf { document, blob } = gltf::Gltf::from_slice(motion)?;
    let Some(blob) = blob.filter(|_| !joints.is_empty()) else { return Ok(None) };
    let parents = parents(&document);
    let own = locals(&document);
    let rest: Vec<DMat4> = (0..own.len()).map(|i| hung(&Default::default(), &parents, &own, i)).collect();
    rewrite(motion, &document, blob, &parents, &rest, joints)
}

fn parents(document: &gltf::Document) -> Vec<Option<usize>> {
    let mut out = vec![None; document.nodes().len()];
    for node in document.nodes() {
        node.children().for_each(|c| out[c.index()] = Some(node.index()));
    }
    out
}

/// What is taken off a node: `node as it was * taken⁻¹` is the node as it is written. A size for
/// everything, and a turn too for what only holds the skeleton or a mesh.
struct Taken {
    turn: DQuat,
    size: f64,
}

impl Taken {
    fn matrix(&self) -> DMat4 {
        DMat4::from_scale_rotation_translation(DVec3::splat(self.size), self.turn, DVec3::ZERO)
    }

    fn nothing(&self) -> bool {
        self.matrix().abs_diff_eq(DMat4::IDENTITY, SAME)
    }
}

fn rewrite(
    file: &[u8],
    document: &gltf::Document,
    mut blob: Vec<u8>,
    parents: &[Option<usize>],
    rest: &[DMat4],
    joints: &BTreeSet<usize>,
) -> Result<Option<Vec<u8>>> {
    let own = locals(document);
    let holds: BTreeSet<usize> =
        joints.iter().flat_map(|j| std::iter::successors(parents[*j], |i| parents[*i])).collect();
    let taken: Vec<Taken> = document
        .nodes()
        .map(|node| {
            let i = node.index();
            let (scale, turn, _) = rest[i].to_scale_rotation_translation();
            let size = (scale.x * scale.y * scale.z).abs().cbrt();
            let size = if size.is_finite() && size > 0.0 { size } else { 1.0 };
            let wrapper = !carried(parents, joints, i) && (holds.contains(&i) || node.mesh().is_some());
            Taken { turn: if wrapper { turn.normalize() } else { DQuat::IDENTITY }, size }
        })
        .collect();
    let placed =
        |node: &gltf::Node| parents[node.index()].is_none() && own[node.index()].abs_diff_eq(DMat4::IDENTITY, SAME);
    if taken.iter().all(Taken::nothing) && document.nodes().filter(|n| n.skin().is_some()).all(|n| placed(&n)) {
        return Ok(None);
    }

    let mut json: Value = serde_json::from_slice(&gltf::Glb::from_slice(file)?.json)
        .map_err(|e| Error::Invalid(format!("cannot copy the model: {e}")))?;
    let above = |i: usize| parents[i].map_or(DMat4::IDENTITY, |p| taken[p].matrix());
    for (i, local) in own.iter().enumerate() {
        set_local(&mut json["nodes"][i], above(i) * *local * taken[i].matrix().inverse())?;
    }

    let source = blob.clone();
    // Where a mesh went from a node that also holds others: its blend shapes are animated there now.
    let mut moved = Vec::new();
    for node in document.nodes() {
        let Some(mesh) = node.mesh() else { continue };
        let i = node.index();
        let skin = node.skin();
        if skin.is_none() && taken[i].nothing() {
            continue;
        }
        let mut copy = json["meshes"][mesh.index()].clone();
        let moves = skin.as_ref().map(|s| to_rest(s, &source, rest));
        for primitive in mesh.primitives() {
            let part = &mut copy["primitives"][primitive.index()];
            match &moves {
                Some(moves) => {
                    let places = vertex_places(&primitive, &source, moves);
                    place_vertices(&mut json, &mut blob, &source, &primitive, part, &|k| places[k]);
                }
                None => {
                    let by = taken[i].matrix();
                    place_vertices(&mut json, &mut blob, &source, &primitive, part, &|_| by);
                }
            }
        }
        let meshes = list(&mut json, "meshes");
        meshes.push(copy);
        let new_mesh = meshes.len() - 1;
        match skin {
            Some(skin) => {
                let now = move_to_top(&mut json, i, parents, joints, new_mesh, Some(skin.index()));
                if now != i {
                    moved.push((i, now));
                }
            }
            None => json["nodes"][i]["mesh"] = json!(new_mesh),
        }
    }

    for skin in document.skins() {
        let inverse: Vec<f32> = skin
            .joints()
            .flat_map(|j| (rest[j.index()] * taken[j.index()].matrix().inverse()).inverse().as_mat4().to_cols_array())
            .collect();
        let accessor = add(&mut json, &mut blob, &bytes(&inverse), FLOAT, "MAT4", skin.joints().count());
        json["skins"][skin.index()]["inverseBindMatrices"] = json!(accessor);
    }

    for (a, animation) in document.animations().enumerate() {
        for (c, channel) in animation.channels().enumerate() {
            let node = channel.target().node().index();
            if channel.target().property() == gltf::animation::Property::MorphTargetWeights {
                if let Some((_, now)) = moved.iter().find(|(old, _)| *old == node) {
                    json["animations"][a]["channels"][c]["target"]["node"] = json!(now);
                }
                continue;
            }
            let (before, after) = (parents[node].map(|p| &taken[p]), &taken[node]);
            if before.is_none_or(Taken::nothing) && after.nothing() {
                continue;
            }
            let (turn, size) = before.map_or((DQuat::IDENTITY, 1.0), |t| (t.turn, t.size));
            let reader = channel.reader(|buffer| (buffer.index() == 0).then_some(source.as_slice()));
            use gltf::animation::util::ReadOutputs;
            let vector = |v: [f32; 3]| glam::Vec3::from(v).as_dvec3();
            let (numbers, kind, parts): (Vec<f32>, &str, usize) = match reader.read_outputs() {
                Some(ReadOutputs::Translations(all)) => {
                    let place = above(node);
                    let all = all.flat_map(|p| place.transform_vector3(vector(p)).as_vec3().to_array());
                    (all.collect(), "VEC3", 3)
                }
                Some(ReadOutputs::Rotations(all)) => {
                    let all = all.into_f32().flat_map(|q| {
                        // Not normalized: a slope of a cubic track is not a turn.
                        let q = turn * DQuat::from_array(q.map(f64::from)) * after.turn.inverse();
                        DVec4::from_array(q.to_array()).as_vec4().to_array()
                    });
                    (all.collect(), "VEC4", 4)
                }
                Some(ReadOutputs::Scales(all)) => {
                    let all = all.flat_map(|s| (vector(s) * size / after.size).as_vec3().to_array());
                    (all.collect(), "VEC3", 3)
                }
                _ => continue,
            };
            let output = add(&mut json, &mut blob, &bytes(&numbers), FLOAT, kind, numbers.len() / parts);
            // A sampler may serve several nodes, so each channel gets its own.
            let sampler = json["animations"][a]["channels"][c]["sampler"].as_u64().unwrap_or(0) as usize;
            let mut copy = json["animations"][a]["samplers"][sampler].clone();
            copy["output"] = json!(output);
            let samplers = list(&mut json["animations"][a], "samplers");
            samplers.push(copy);
            let last = samplers.len() - 1;
            json["animations"][a]["channels"][c]["sampler"] = json!(last);
        }
        drop_unused_samplers(&mut json["animations"][a]);
    }

    let blob = drop_unused(&mut json, &blob);
    Ok(Some(glb(&json, &blob)))
}

fn drop_unused_samplers(animation: &mut Value) {
    let used: Vec<u64> = list(animation, "channels").iter().filter_map(|c| c["sampler"].as_u64()).collect();
    let mut places = Vec::new();
    let mut kept = Vec::new();
    for (i, sampler) in std::mem::take(list(animation, "samplers")).into_iter().enumerate() {
        places.push(kept.len());
        if used.contains(&(i as u64)) {
            kept.push(sampler);
        }
    }
    *list(animation, "samplers") = kept;
    for channel in list(animation, "channels") {
        if let Some(old) = channel["sampler"].as_u64() {
            channel["sampler"] = json!(places[old as usize]);
        }
    }
}

//! Makes one skinned model of everything that the skeleton moves.
//!
//! In a glTF scene it does not matter how a model is put together. Game engines make separate assets
//! of stiff parts, such as a helmet, and of each skin, and show the pose that the skin was made for.

use std::collections::BTreeSet;

use glam::{DMat3, DMat4, DVec3};
use serde_json::{Value, json};

use crate::export::{FLOAT, list};
use crate::skeleton::Skeleton;

pub(crate) const UNSIGNED_SHORT: u32 = 5123;

/// Gives the whole model one skin that is written for the pose the joints rest in, with the stiff
/// parts in it. `frames` is how the written nodes stand. No mesh keeps a transform of its own: every
/// vertex is written where it is seen. Hidden parts are left alone.
pub(crate) fn attach(
    json: &mut Value,
    blob: &mut Vec<u8>,
    document: &gltf::Document,
    skeleton: &Skeleton,
    frames: &[DMat4],
    hide: &[String],
) {
    let source = blob.clone();
    let mut joints: Vec<usize> = Vec::new();
    for joint in document.skins().flat_map(|s| s.joints()).map(|j| j.index()).chain(skeleton.joints.iter().copied()) {
        if !joints.contains(&joint) {
            joints.push(joint);
        }
    }
    let slot = |joint: usize| joints.iter().position(|j| *j == joint).unwrap_or(0) as u16;
    for node in document.nodes() {
        let hidden = hide.iter().any(|h| Some(h.as_str()) == node.name());
        let Some(mesh) = node.mesh().filter(|_| !hidden) else { continue };
        let mut copy = json["meshes"][mesh.index()].clone();
        if let Some(skin) = node.skin() {
            let slots: Vec<u16> = skin.joints().map(|j| slot(j.index())).collect();
            let moves = to_rest(&skin, &source, &skeleton.rest);
            for primitive in mesh.primitives() {
                let part = &mut copy["primitives"][primitive.index()];
                let places = vertex_places(&primitive, &source, &moves);
                place_vertices(json, blob, &source, &primitive, part, &|i| places[i]);
                let reader = primitive.reader(|buffer| (buffer.index() == 0).then_some(source.as_slice()));
                for set in 0.. {
                    let Some(all) = reader.read_joints(set) else { break };
                    let new: Vec<u16> =
                        all.into_u16().flatten().map(|j| slots.get(j as usize).copied().unwrap_or(0)).collect();
                    let data: Vec<u8> = new.iter().flat_map(|j| j.to_le_bytes()).collect();
                    part["attributes"][format!("JOINTS_{set}")] =
                        json!(add(json, blob, &data, UNSIGNED_SHORT, "VEC4", new.len() / 4));
                }
            }
            let meshes = list(json, "meshes");
            meshes.push(copy);
            let new_mesh = meshes.len() - 1;
            move_to_top(json, node.index(), &skeleton.parents, &skeleton.joints, new_mesh, Some(0));
            continue;
        }
        let above = std::iter::successors(Some(node.index()), |i| skeleton.parents[*i]);
        let Some(joint) = above.into_iter().find(|i| skeleton.joints.contains(i)) else {
            // Nothing moves it, so it stays where it is.
            for primitive in mesh.primitives() {
                let part = &mut copy["primitives"][primitive.index()];
                place_vertices(json, blob, &source, &primitive, part, &|_| skeleton.rest[node.index()]);
            }
            let meshes = list(json, "meshes");
            meshes.push(copy);
            let new_mesh = meshes.len() - 1;
            move_to_top(json, node.index(), &skeleton.parents, &skeleton.joints, new_mesh, None);
            continue;
        };
        for primitive in mesh.primitives() {
            let part = &mut copy["primitives"][primitive.index()];
            place_vertices(json, blob, &source, &primitive, part, &|_| skeleton.rest[node.index()]);
            let count = primitive.get(&gltf::Semantic::Positions).map_or(0, |a| a.count());
            let joints: Vec<u8> = (0..count).flat_map(|_| [slot(joint), 0, 0, 0]).flat_map(u16::to_le_bytes).collect();
            let weights = (0..count).flat_map(|_| [1.0, 0.0, 0.0, 0.0]).collect::<Vec<f32>>();
            part["attributes"]["JOINTS_0"] = json!(add(json, blob, &joints, UNSIGNED_SHORT, "VEC4", count));
            part["attributes"]["WEIGHTS_0"] = json!(add(json, blob, &bytes(&weights), FLOAT, "VEC4", count));
        }
        let meshes = list(json, "meshes");
        meshes.push(copy);
        let new_mesh = meshes.len() - 1;
        move_to_top(json, node.index(), &skeleton.parents, &skeleton.joints, new_mesh, Some(0));
    }

    let mut inverse: Vec<f32> = joints.iter().flat_map(|j| frames[*j].inverse().as_mat4().to_cols_array()).collect();
    if let Some(root) = one_root(json, skeleton) {
        joints.push(root);
        inverse.extend(DMat4::IDENTITY.as_mat4().to_cols_array());
    }
    let inverse = add(json, blob, &bytes(&inverse), FLOAT, "MAT4", joints.len());
    json["skins"] = json!([{"joints": joints, "inverseBindMatrices": inverse}]);
}

/// For each joint of a skin, what takes a vertex to its place in the rest pose. The same for all,
/// unless another skin holds the joint in another pose.
pub(crate) fn to_rest(skin: &gltf::Skin, source: &[u8], rest: &[DMat4]) -> Vec<DMat4> {
    let reader = skin.reader(|buffer| (buffer.index() == 0).then_some(source));
    let inverse: Vec<DMat4> = match reader.read_inverse_bind_matrices() {
        Some(all) => all.map(|m| glam::Mat4::from_cols_array_2d(&m).as_dmat4()).collect(),
        None => skin.joints().map(|_| DMat4::IDENTITY).collect(),
    };
    skin.joints().zip(inverse).map(|(joint, m)| rest[joint.index()] * m).collect()
}

pub(crate) fn vertex_places(primitive: &gltf::Primitive, source: &[u8], moves: &[DMat4]) -> Vec<DMat4> {
    let count = primitive.get(&gltf::Semantic::Positions).map_or(0, |a| a.count());
    let reader = primitive.reader(|buffer| (buffer.index() == 0).then_some(source));
    let mut sums = vec![(DMat4::ZERO, 0.0); count];
    for set in 0.. {
        let (Some(joints), Some(weights)) = (reader.read_joints(set), reader.read_weights(set)) else { break };
        for ((sum, total), (joints, weights)) in sums.iter_mut().zip(joints.into_u16().zip(weights.into_f32())) {
            for (joint, weight) in joints.into_iter().zip(weights) {
                if let Some(m) = moves.get(joint as usize).filter(|_| weight > 0.0) {
                    *sum += *m * weight as f64;
                    *total += weight as f64;
                }
            }
        }
    }
    let other = moves.first().copied().unwrap_or(DMat4::IDENTITY);
    sums.into_iter().map(|(sum, total)| if total > 0.0 { sum * (1.0 / total) } else { other }).collect()
}

/// Engines keep one skeleton only when all joints hang from one place. Makes that place, if the
/// model has none.
fn one_root(json: &mut Value, skeleton: &Skeleton) -> Option<usize> {
    let line = |i: usize| std::iter::successors(Some(i), |i| skeleton.parents[*i]);
    let tops: BTreeSet<Option<usize>> = skeleton
        .joints
        .iter()
        .filter(|j| !line(**j).skip(1).any(|p| skeleton.joints.contains(&p)))
        .map(|j| skeleton.parents[*j])
        .collect();
    if tops.len() < 2 {
        return None;
    }
    let holds: BTreeSet<usize> = skeleton.joints.iter().filter_map(|j| line(*j).last()).collect();
    let nodes = list(json, "nodes");
    nodes.push(json!({"name": "Armature", "children": holds}));
    let root = nodes.len() - 1;
    let scene = json["scene"].as_u64().unwrap_or(0) as usize;
    if let Some(nodes) = json["scenes"][scene]["nodes"].as_array_mut() {
        nodes.retain(|n| !n.as_u64().is_some_and(|n| holds.contains(&(n as usize))));
        nodes.push(json!(root));
    }
    Some(root)
}

/// A skinned mesh does not follow its node, so it belongs at the top of the scene, and one whose
/// vertices are written where they are seen needs no node above it either. Returns the node that
/// shows the mesh now.
pub(crate) fn move_to_top(
    json: &mut Value,
    node: usize,
    parents: &[Option<usize>],
    joints: &BTreeSet<usize>,
    mesh: usize,
    skin: Option<usize>,
) -> usize {
    let mut part = json["nodes"][node].clone();
    let holds_others = part.get("children").is_some() || joints.contains(&node);
    if let Value::Object(part) = &mut part {
        for field in ["matrix", "translation", "rotation", "scale", "children"] {
            part.remove(field);
        }
    }
    part["mesh"] = json!(mesh);
    if let Some(skin) = skin {
        part["skin"] = json!(skin);
    }
    let place = if holds_others {
        if let Value::Object(old) = &mut json["nodes"][node] {
            old.remove("mesh");
            old.remove("skin");
            old.remove("weights");
        }
        let nodes = list(json, "nodes");
        nodes.push(part);
        nodes.len() - 1
    } else {
        json["nodes"][node] = part;
        if let Some(parent) = parents[node] {
            let parent = &mut json["nodes"][parent];
            if let Some(children) = parent["children"].as_array_mut() {
                children.retain(|c| *c != json!(node));
                if children.is_empty() {
                    parent.as_object_mut().map(|p| p.remove("children"));
                }
            }
        }
        node
    };
    let scene = json["scene"].as_u64().unwrap_or(0) as usize;
    if let Some(nodes) = json["scenes"][scene]["nodes"].as_array_mut() {
        nodes.retain(|n| *n != json!(place));
        nodes.push(json!(place));
    }
    place
}

pub(crate) fn place_vertices(
    json: &mut Value,
    blob: &mut Vec<u8>,
    source: &[u8],
    primitive: &gltf::Primitive,
    part: &mut Value,
    place: &dyn Fn(usize) -> DMat4,
) {
    let linear = |i: usize| DMat3::from_mat4(place(i));
    let normal = |i: usize| linear(i).inverse().transpose();
    let vector = |v: [f32; 3]| glam::Vec3::from(v).as_dvec3();
    let reader = primitive.reader(|buffer| (buffer.index() == 0).then_some(source));
    let mut save = |json: &mut Value, values: Vec<DVec3>| {
        let numbers: Vec<f32> = values.iter().flat_map(|v| v.as_vec3().to_array()).collect();
        let index = add(json, blob, &bytes(&numbers), FLOAT, "VEC3", values.len());
        // The format asks for the bounds of positions.
        let low = values.iter().copied().fold(DVec3::INFINITY, DVec3::min).as_vec3();
        let high = values.iter().copied().fold(DVec3::NEG_INFINITY, DVec3::max).as_vec3();
        json["accessors"][index]["min"] = json!(low.to_array());
        json["accessors"][index]["max"] = json!(high.to_array());
        json!(index)
    };
    if let Some(all) = reader.read_positions() {
        part["attributes"]["POSITION"] =
            save(json, all.enumerate().map(|(i, p)| place(i).transform_point3(vector(p))).collect());
    }
    if let Some(all) = reader.read_normals() {
        part["attributes"]["NORMAL"] =
            save(json, all.enumerate().map(|(i, n)| (normal(i) * vector(n)).normalize_or(DVec3::Y)).collect());
    }
    for (k, (positions, normals, _)) in reader.read_morph_targets().enumerate() {
        if let Some(all) = positions {
            part["targets"][k]["POSITION"] = save(json, all.enumerate().map(|(i, p)| linear(i) * vector(p)).collect());
        }
        if let Some(all) = normals {
            part["targets"][k]["NORMAL"] = save(json, all.enumerate().map(|(i, n)| normal(i) * vector(n)).collect());
        }
    }
    let tangents: Option<Vec<f32>> = reader.read_tangents().map(|all| {
        let turned = |(i, [x, y, z, w]): (usize, [f32; 4])| {
            let v = (linear(i) * vector([x, y, z])).normalize_or(DVec3::X).as_vec3();
            [v.x, v.y, v.z, w]
        };
        all.enumerate().flat_map(turned).collect()
    });
    if let Some(tangents) = tangents {
        part["attributes"]["TANGENT"] = json!(add(json, blob, &bytes(&tangents), FLOAT, "VEC4", tangents.len() / 4));
    }
}

pub(crate) fn bytes(numbers: &[f32]) -> Vec<u8> {
    numbers.iter().flat_map(|n| n.to_le_bytes()).collect()
}

pub(crate) fn add(
    json: &mut Value,
    blob: &mut Vec<u8>,
    data: &[u8],
    component: u32,
    kind: &str,
    count: usize,
) -> usize {
    blob.resize(blob.len().next_multiple_of(4), 0);
    let views = list(json, "bufferViews");
    views.push(json!({"buffer": 0, "byteOffset": blob.len(), "byteLength": data.len()}));
    let view = views.len() - 1;
    blob.extend(data);
    let accessors = list(json, "accessors");
    accessors.push(json!({"bufferView": view, "componentType": component, "count": count, "type": kind}));
    accessors.len() - 1
}

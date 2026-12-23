//! Turns stiff parts that hang on a bone, such as a helmet, into skinned ones.
//!
//! In a glTF scene both move the same. Game engines make separate assets of the stiff ones, and
//! the character arrives without its helmet.

use glam::{DMat3, DMat4, DVec3};
use serde_json::{Value, json};

use crate::export::{FLOAT, list};
use crate::skeleton::Skeleton;

pub(crate) const UNSIGNED_SHORT: u32 = 5123;

/// Changes the document and its data. Hidden parts are left alone.
pub(crate) fn attach(
    json: &mut Value,
    blob: &mut Vec<u8>,
    document: &gltf::Document,
    skeleton: &Skeleton,
    hide: &[String],
) {
    let source = blob.clone();
    for node in document.nodes() {
        let hidden = hide.iter().any(|h| Some(h.as_str()) == node.name());
        let Some(mesh) = node.mesh().filter(|_| node.skin().is_none() && !hidden) else { continue };
        let above = std::iter::successors(Some(node.index()), |i| skeleton.parents[*i]);
        let Some(joint) = above.into_iter().find(|i| skeleton.joints.contains(i)) else { continue };
        let Some((skin, slot)) =
            document.skins().find_map(|s| s.joints().position(|j| j.index() == joint).map(|slot| (s.index(), slot)))
        else {
            continue;
        };
        // Where the vertices must be for the skin to put them where they are now.
        let place = skeleton.skins[skin].inverse() * skeleton.rest[node.index()];
        let mut copy = json["meshes"][mesh.index()].clone();
        for primitive in mesh.primitives() {
            let part = &mut copy["primitives"][primitive.index()];
            place_vertices(json, blob, &source, &primitive, part, place);
            let count = primitive.get(&gltf::Semantic::Positions).map_or(0, |a| a.count());
            let joints: Vec<u8> = (0..count).flat_map(|_| [slot as u16, 0, 0, 0]).flat_map(u16::to_le_bytes).collect();
            let weights = (0..count).flat_map(|_| [1.0, 0.0, 0.0, 0.0]).collect::<Vec<f32>>();
            part["attributes"]["JOINTS_0"] = json!(add(json, blob, &joints, UNSIGNED_SHORT, "VEC4", count));
            part["attributes"]["WEIGHTS_0"] = json!(add(json, blob, &bytes(&weights), FLOAT, "VEC4", count));
        }
        let meshes = list(json, "meshes");
        meshes.push(copy);
        let new_mesh = meshes.len() - 1;
        move_to_top(json, node.index(), skeleton, new_mesh, skin);
    }
}

/// A skinned mesh does not follow its node, so it belongs at the top of the scene.
fn move_to_top(json: &mut Value, node: usize, skeleton: &Skeleton, mesh: usize, skin: usize) {
    let mut part = json["nodes"][node].clone();
    let holds_others = part.get("children").is_some() || skeleton.joints.contains(&node);
    if let Value::Object(part) = &mut part {
        for field in ["matrix", "translation", "rotation", "scale", "children"] {
            part.remove(field);
        }
    }
    part["mesh"] = json!(mesh);
    part["skin"] = json!(skin);
    let place = if holds_others {
        if let Value::Object(old) = &mut json["nodes"][node] {
            old.remove("mesh");
            old.remove("weights");
        }
        let nodes = list(json, "nodes");
        nodes.push(part);
        nodes.len() - 1
    } else {
        json["nodes"][node] = part;
        if let Some(parent) = skeleton.parents[node] {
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
        nodes.push(json!(place));
    }
}

fn place_vertices(
    json: &mut Value,
    blob: &mut Vec<u8>,
    source: &[u8],
    primitive: &gltf::Primitive,
    part: &mut Value,
    place: DMat4,
) {
    let linear = DMat3::from_mat4(place);
    let normal = linear.inverse().transpose();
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
        part["attributes"]["POSITION"] = save(json, all.map(|p| place.transform_point3(vector(p))).collect());
    }
    if let Some(all) = reader.read_normals() {
        part["attributes"]["NORMAL"] = save(json, all.map(|n| (normal * vector(n)).normalize_or(DVec3::Y)).collect());
    }
    for (i, (positions, normals, _)) in reader.read_morph_targets().enumerate() {
        if let Some(all) = positions {
            part["targets"][i]["POSITION"] = save(json, all.map(|p| linear * vector(p)).collect());
        }
        if let Some(all) = normals {
            part["targets"][i]["NORMAL"] = save(json, all.map(|n| normal * vector(n)).collect());
        }
    }
    let tangents: Option<Vec<f32>> = reader.read_tangents().map(|all| {
        let turned = |[x, y, z, w]: [f32; 4]| {
            let v = (linear * vector([x, y, z])).normalize_or(DVec3::X).as_vec3();
            [v.x, v.y, v.z, w]
        };
        all.flat_map(turned).collect()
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

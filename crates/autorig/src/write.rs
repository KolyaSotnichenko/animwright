//! Writes the model with its new skeleton as an ordinary skinned GLB.

use std::collections::{BTreeMap, HashMap};

use anyhow::{Context, Result, bail};
use glam::{Mat4, Vec3};
use serde_json::{Value, json};

use crate::Bound;
use crate::bind::bone_of;
use crate::file::RigFile;
use crate::model::Model;
use crate::patch::{self, Patch};

const FLOAT: u32 = 5126;
const UNSIGNED_SHORT: u32 = 5123;
const UNSIGNED_INT: u32 = 5125;

struct Output {
    bin: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
}

impl Output {
    fn view(&mut self, bytes: &[u8]) -> usize {
        self.bin.resize(self.bin.len().next_multiple_of(4), 0);
        self.views.push(json!({"buffer": 0, "byteOffset": self.bin.len(), "byteLength": bytes.len()}));
        self.bin.extend_from_slice(bytes);
        self.views.len() - 1
    }

    fn accessor(&mut self, bytes: &[u8], count: usize, component: u32, kind: &str) -> usize {
        let view = self.view(bytes);
        self.accessors.push(json!({"bufferView": view, "componentType": component, "count": count, "type": kind}));
        self.accessors.len() - 1
    }

    fn floats<const N: usize>(&mut self, rows: impl Iterator<Item = [f32; N]>, kind: &str) -> usize {
        let bytes: Vec<u8> = rows.flatten().flat_map(f32::to_le_bytes).collect();
        self.accessor(&bytes, bytes.len() / (4 * N), FLOAT, kind)
    }
}

pub fn glb(file: &RigFile, model: &Model, bound: &Bound) -> Result<Vec<u8>> {
    let Bound { bones, weights, cut, patch, shells, .. } = bound;
    let patch = patch.as_ref();
    let (mut root, bin) = split(&model.bytes)?;
    let mut out = Output { bin: Vec::new(), views: Vec::new(), accessors: Vec::new() };
    let empty = Vec::new();
    let old_views = root["bufferViews"].as_array().unwrap_or(&empty).clone();
    let old_accessors = root["accessors"].as_array().unwrap_or(&empty).clone();
    let old_nodes = root["nodes"].as_array().unwrap_or(&empty).clone();
    let old_meshes = root["meshes"].as_array().unwrap_or(&empty).clone();

    let mut views: HashMap<u64, usize> = HashMap::new();
    let mut copy_view = |out: &mut Output, index: &Value| -> Result<usize> {
        let index = index.as_u64().context("the model has a broken reference")?;
        if let Some(known) = views.get(&index) {
            return Ok(*known);
        }
        let view = old_views.get(index as usize).context("the model has a broken reference")?;
        let from = view["byteOffset"].as_u64().unwrap_or(0) as usize;
        let length = view["byteLength"].as_u64().unwrap_or(0) as usize;
        let bytes = bin.get(from..from + length).context("the model is cut short")?;
        let new = out.view(bytes);
        for key in ["byteStride", "target"] {
            if !view[key].is_null() {
                out.views[new][key] = view[key].clone();
            }
        }
        views.insert(index, new);
        Ok(new)
    };

    let mut nodes: Vec<Value> = Vec::new();
    for (i, bone) in bones.iter().enumerate() {
        let at = bone.at - bone.parent.map_or(Vec3::ZERO, |p| bones[p].at);
        let children: Vec<usize> = (0..bones.len()).filter(|c| bones[*c].parent == Some(i)).collect();
        let mut node = json!({"name": bone.name, "translation": at.to_array()});
        if !children.is_empty() {
            node["children"] = json!(children);
        }
        nodes.push(node);
    }
    let mut top = vec![0usize];

    let mut accessors: HashMap<u64, usize> = HashMap::new();
    let mut meshes: Vec<Value> = Vec::new();
    let mut by_node: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (i, part) in model.parts.iter().enumerate() {
        by_node.entry(part.node).or_default().push(i);
    }
    for (node, parts) in by_node {
        let first = &model.parts[parts[0]];
        let old = &old_nodes[node];
        let mesh = &old_meshes[old["mesh"].as_u64().unwrap_or(0) as usize];
        let holder = file.rigid.get(&first.name).and_then(|j| bone_of(file, bones, j)).filter(|_| !first.was_skinned);
        let mut primitives = Vec::new();
        for index in &parts {
            let part = &model.parts[*index];
            let mut primitive = mesh["primitives"][part.primitive].clone();
            let entry = primitive.as_object_mut().context("the model has a broken mesh")?;
            entry.remove("targets");
            let flipped = holder.is_none() && part.place.determinant() < 0.0;
            let left_out = |t: &usize| cut.get(*index).is_some_and(|c| c[*t]);
            let rewritten = flipped || (0..part.triangles.len()).any(|t| left_out(&t));
            if rewritten {
                let order = if flipped { [0, 2, 1] } else { [0, 1, 2] };
                let kept = part.triangles.iter().enumerate().filter(|(i, _)| !left_out(i));
                let bytes: Vec<u8> = kept.flat_map(|(_, t)| order.map(|k| t[k])).flat_map(u32::to_le_bytes).collect();
                entry.insert("indices".into(), json!(out.accessor(&bytes, bytes.len() / 4, UNSIGNED_INT, "SCALAR")));
            }
            let mut copy = |out: &mut Output, value: &Value| -> Result<Value> {
                let index = value.as_u64().context("the model has a broken reference")?;
                if let Some(known) = accessors.get(&index) {
                    return Ok(json!(known));
                }
                let mut accessor =
                    old_accessors.get(index as usize).context("the model has a broken reference")?.clone();
                for path in ["/bufferView", "/sparse/indices/bufferView", "/sparse/values/bufferView"] {
                    if let Some(view) = accessor.pointer_mut(path) {
                        *view = json!(copy_view(out, view)?);
                    }
                }
                out.accessors.push(accessor);
                accessors.insert(index, out.accessors.len() - 1);
                Ok(json!(out.accessors.len() - 1))
            };
            if let Some(indices) = entry.get("indices").filter(|_| !rewritten).cloned() {
                entry.insert("indices".into(), copy(&mut out, &indices)?);
            }
            let old_attributes = entry["attributes"].as_object().cloned().unwrap_or_default();
            let mut attributes = serde_json::Map::new();
            for (name, value) in &old_attributes {
                let bound = name.starts_with("JOINTS_") || name.starts_with("WEIGHTS_");
                let shape = ["POSITION", "NORMAL", "TANGENT"].contains(&name.as_str());
                if !bound && (holder.is_some() || !shape) {
                    attributes.insert(name.clone(), copy(&mut out, value)?);
                }
            }
            if holder.is_none() {
                let position = out.floats(part.points.iter().map(|p| p.to_array()), "VEC3");
                let (low, high) = crate::model::bounds(part.points.iter());
                out.accessors[position]["min"] = json!(low.to_array());
                out.accessors[position]["max"] = json!(high.to_array());
                attributes.insert("POSITION".into(), json!(position));
                if !part.normals.is_empty() {
                    let normals = part.normals.iter().map(|n| n.to_array());
                    attributes.insert("NORMAL".into(), json!(out.floats(normals, "VEC3")));
                }
                if !part.tangents.is_empty() {
                    attributes.insert("TANGENT".into(), json!(out.floats(part.tangents.iter().copied(), "VEC4")));
                }
                let own = &weights[*index];
                let joints: Vec<u8> = own.iter().flatten().flat_map(|w| w.0.to_le_bytes()).collect();
                attributes.insert("JOINTS_0".into(), json!(out.accessor(&joints, own.len(), UNSIGNED_SHORT, "VEC4")));
                attributes.insert("WEIGHTS_0".into(), json!(out.floats(own.iter().map(|w| w.map(|w| w.1)), "VEC4")));
            }
            entry.insert("attributes".into(), Value::Object(attributes));
            primitives.push(primitive);
        }
        let mut new_mesh = json!({"primitives": primitives});
        if !mesh["name"].is_null() {
            new_mesh["name"] = mesh["name"].clone();
        }
        meshes.push(new_mesh);
        let mut new_node = json!({"mesh": meshes.len() - 1});
        if !old["name"].is_null() {
            new_node["name"] = old["name"].clone();
        }
        match holder {
            Some(bone) => {
                let place = Mat4::from_translation(-bones[bone].at) * first.place;
                new_node["matrix"] = json!(place.to_cols_array());
                let index = nodes.len();
                match nodes[bone]["children"].as_array_mut() {
                    Some(children) => children.push(json!(index)),
                    None => nodes[bone]["children"] = json!([index]),
                }
            }
            None => {
                new_node["skin"] = json!(0);
                top.push(nodes.len());
            }
        }
        nodes.push(new_node);
    }
    if let Some(images) = root.get_mut("images").and_then(|i| i.as_array_mut()) {
        for image in images {
            if let Some(view) = image.get_mut("bufferView") {
                *view = json!(copy_view(&mut out, view)?);
            }
        }
    }
    if let Some(patch) = patch {
        let material = skin_material(&mut root, &mut out, &patch.picture);
        let mesh = json!({"primitives": [primitive(&mut out, patch, material)]});
        meshes.push(mesh);
        top.push(nodes.len());
        nodes.push(json!({"name": patch::NAME, "mesh": meshes.len() - 1, "skin": 0}));
    }
    let inverse = out.floats(bones.iter().map(|b| Mat4::from_translation(-b.at).to_cols_array()), "MAT4");
    let joints: Vec<usize> = (0..bones.len()).collect();
    // For the checks of clips: this model has thin pieces over its body that may go wrong.
    if *shells && (root["asset"]["extras"].is_null() || root["asset"]["extras"].is_object()) {
        root["asset"]["extras"][animwright_core::shell::MARK] = json!(true);
    }
    root["skins"] = json!([{"inverseBindMatrices": inverse, "joints": joints, "skeleton": 0}]);
    root["nodes"] = json!(nodes);
    root["meshes"] = json!(meshes);
    root["scenes"] = json!([{"nodes": top}]);
    root["scene"] = json!(0);
    root["accessors"] = json!(out.accessors);
    root["bufferViews"] = json!(out.views);
    out.bin.resize(out.bin.len().next_multiple_of(4), 0);
    root["buffers"] = json!([{"byteLength": out.bin.len()}]);
    if let Some(root) = root.as_object_mut() {
        root.remove("animations");
        root.remove("cameras");
    }
    join(&root, &out.bin)
}

/// Adds an entry to a list at the top of the file, and tells its place.
fn add(root: &mut Value, list: &str, entry: Value) -> usize {
    if !root[list].is_array() {
        root[list] = json!([]);
    }
    let all = root[list].as_array_mut().expect("it was made just now");
    all.push(entry);
    all.len() - 1
}

fn skin_material(root: &mut Value, out: &mut Output, picture: &[u8]) -> usize {
    let view = out.view(picture);
    let image = add(root, "images", json!({"bufferView": view, "mimeType": "image/png"}));
    let texture = add(root, "textures", json!({"source": image}));
    let look = json!({"baseColorTexture": {"index": texture}, "metallicFactor": 0.0, "roughnessFactor": 0.7});
    add(root, "materials", json!({"name": patch::NAME, "pbrMetallicRoughness": look}))
}

fn primitive(out: &mut Output, patch: &Patch, material: usize) -> Value {
    let skin = &patch.surface;
    let position = out.floats(skin.points.iter().map(|p| p.to_array()), "VEC3");
    let (low, high) = crate::model::bounds(skin.points.iter());
    out.accessors[position]["min"] = json!(low.to_array());
    out.accessors[position]["max"] = json!(high.to_array());
    let joints: Vec<u8> = patch.weights.iter().flatten().flat_map(|w| w.0.to_le_bytes()).collect();
    let index: Vec<u8> = skin.triangles.iter().flatten().flat_map(|i| i.to_le_bytes()).collect();
    json!({
        "attributes": {
            "POSITION": position,
            "NORMAL": out.floats(skin.normals.iter().map(|n| n.to_array()), "VEC3"),
            "TEXCOORD_0": out.floats(skin.uv.iter().copied(), "VEC2"),
            "JOINTS_0": out.accessor(&joints, patch.weights.len(), UNSIGNED_SHORT, "VEC4"),
            "WEIGHTS_0": out.floats(patch.weights.iter().map(|w| w.map(|w| w.1)), "VEC4"),
        },
        "indices": out.accessor(&index, index.len() / 4, UNSIGNED_INT, "SCALAR"),
        "material": material,
    })
}

fn split(bytes: &[u8]) -> Result<(Value, &[u8])> {
    let number = |at: usize| Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?) as usize);
    let broken = "the model is cut short";
    let length = number(12).context(broken)?;
    let root = serde_json::from_slice(bytes.get(20..20 + length).context(broken)?)?;
    let at = 20 + length;
    let size = number(at).context(broken)?;
    if bytes.get(at + 4..at + 8) != Some(b"BIN\0") {
        bail!("the model must be a single .glb file");
    }
    Ok((root, bytes.get(at + 8..at + 8 + size).context(broken)?))
}

fn join(root: &Value, bin: &[u8]) -> Result<Vec<u8>> {
    let mut text = serde_json::to_vec(root)?;
    text.resize(text.len().next_multiple_of(4), b' ');
    let total = u32::try_from(12 + 8 + text.len() + 8 + bin.len()).context("the model is too large for a GLB")?;
    let mut out = Vec::with_capacity(total as usize);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&total.to_le_bytes());
    for (kind, bytes) in [(b"JSON", text.as_slice()), (b"BIN\0", bin)] {
        out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(kind);
        out.extend_from_slice(bytes);
    }
    Ok(out)
}

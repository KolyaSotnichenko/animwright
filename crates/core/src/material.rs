//! Makes the materials of a model readable. Extensions for materials change only how a surface looks,
//! so none of them is a reason to refuse a model, even when the file says that a reader needs them.

use serde_json::{Map, Value, json};

use crate::export::glb;
use crate::{Error, Result};

/// The way of describing a surface that came before metal and roughness. Many models on Sketchfab have it.
const GLOSSY: &str = "KHR_materials_pbrSpecularGlossiness";
/// Shapes that are packed in a way that the engine cannot unpack.
const PACKED: [&str; 2] = ["KHR_draco_mesh_compression", "EXT_meshopt_compression"];

/// The model with ordinary materials, or None when it can be read as it is.
pub fn readable(model: &[u8]) -> Result<Option<Vec<u8>>> {
    // Whatever is wrong with the file is told by the one who reads it.
    let Ok(file) = gltf::Glb::from_slice(model) else { return Ok(None) };
    let Ok(mut json) = serde_json::from_slice::<Value>(&file.json) else { return Ok(None) };
    let needed: Vec<String> = json["extensionsRequired"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|e| e.as_str().map(Into::into))
        .collect();
    if let Some(name) = needed.iter().find(|n| PACKED.contains(&n.as_str())) {
        return Err(Error::Invalid(format!(
            "the model is compressed ({name}): export it again without compression, for example from Blender"
        )));
    }
    let surface = |name: &str| name.starts_with("KHR_materials_");
    let glossy = json["materials"].as_array().is_some_and(|all| all.iter().any(|m| !m["extensions"][GLOSSY].is_null()));
    if !glossy && !needed.iter().any(|n| surface(n)) {
        return Ok(None);
    }
    for material in json["materials"].as_array_mut().into_iter().flatten().filter_map(Value::as_object_mut) {
        make_ordinary(material);
    }
    if let Some(top) = json.as_object_mut() {
        drop_names(top, "extensionsRequired", &surface);
        drop_names(top, "extensionsUsed", &|name| name == GLOSSY);
    }
    let blob = file.bin.unwrap_or_default();
    Ok(Some(glb(&json, &blob)))
}

/// Colour and its picture stay. Shine becomes roughness. A picture of the shine has no counterpart that
/// could be used without painting it anew, so such a surface is taken for cloth or skin.
fn make_ordinary(material: &mut Map<String, Value>) {
    let Some(extensions) = material.get_mut("extensions").and_then(Value::as_object_mut) else { return };
    let Some(old) = extensions.remove(GLOSSY) else { return };
    if extensions.is_empty() {
        material.remove("extensions");
    }
    if material.contains_key("pbrMetallicRoughness") {
        // The file brought the ordinary description along, for readers like this one.
        return;
    }
    let shine = old["glossinessFactor"].as_f64().unwrap_or(1.0);
    let rough = if old["specularGlossinessTexture"].is_null() { 1.0 - shine } else { 0.7 };
    let mut new = json!({"metallicFactor": 0.0, "roughnessFactor": rough.clamp(0.0, 1.0)});
    for (from, to) in [("diffuseFactor", "baseColorFactor"), ("diffuseTexture", "baseColorTexture")] {
        if !old[from].is_null() {
            new[to] = old[from].clone();
        }
    }
    material.insert("pbrMetallicRoughness".into(), new);
}

fn drop_names(top: &mut Map<String, Value>, list: &str, gone: &dyn Fn(&str) -> bool) {
    let Some(names) = top.get_mut(list).and_then(Value::as_array_mut) else { return };
    names.retain(|n| !n.as_str().is_some_and(gone));
    if names.is_empty() {
        // An empty list is not allowed in the format.
        top.remove(list);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Character, Rig};

    const KNIGHT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/knight/");

    fn changed(change: impl Fn(&mut Value)) -> Vec<u8> {
        let model = std::fs::read(format!("{KNIGHT}Knight.glb")).unwrap();
        let file = gltf::Glb::from_slice(&model).unwrap();
        let mut json: Value = serde_json::from_slice(&file.json).unwrap();
        change(&mut json);
        glb(&json, &file.bin.unwrap())
    }

    #[test]
    fn a_model_with_the_old_glossy_materials_opens_with_its_colours() {
        let glossy = changed(|json| {
            for material in json["materials"].as_array_mut().unwrap() {
                let usual = material.as_object_mut().unwrap().remove("pbrMetallicRoughness").unwrap();
                let old = json!({"diffuseTexture": usual["baseColorTexture"], "glossinessFactor": 0.25});
                material["extensions"] = json!({GLOSSY: old});
            }
            json["extensionsUsed"] = json!([GLOSSY]);
            json["extensionsRequired"] = json!([GLOSSY]);
        });
        assert!(gltf::Gltf::from_slice(&glossy).is_err());
        let character = Character::read(format!("{KNIGHT}character.toml").as_ref()).unwrap();
        let rig = Rig::from_glb(&glossy, &character).unwrap();
        assert!(!rig.mesh.textures.is_empty() && rig.mesh.triangles.iter().all(|t| t.texture.is_some()));

        let file = readable(&glossy).unwrap().unwrap();
        let json: Value = serde_json::from_slice(&gltf::Glb::from_slice(&file).unwrap().json).unwrap();
        assert_eq!(json["materials"][0]["pbrMetallicRoughness"]["roughnessFactor"], 0.75);
        assert!(json["extensionsRequired"].is_null() && json["extensionsUsed"].is_null());
        assert!(readable(&file).unwrap().is_none());
    }

    #[test]
    fn a_packed_model_is_refused_with_what_to_do() {
        let packed = changed(|json| json["extensionsRequired"] = json!([PACKED[0]]));
        assert!(readable(&packed).unwrap_err().to_string().contains("without compression"));
    }
}

//! Pictures that a model names but does not hold: files beside it, or text in the model itself. The
//! engine reads only what is inside the GLB, so they are put there before the model is read.

use std::path::{Path, PathBuf};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::Serialize;
use serde_json::{Value, json};

use crate::export::{glb, list};
use crate::{Error, Result};

/// A picture that the model should have and does not.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Missing {
    /// The name of the file, as the model has it.
    pub name: String,
    /// Where it was looked for.
    pub looked: Vec<String>,
    /// Something is there and it is no picture that can be read.
    pub unreadable: bool,
}

/// The kind of a picture, told by its first bytes. Only these can be read.
pub fn kind(bytes: &[u8]) -> Option<&'static str> {
    match bytes {
        [0x89, b'P', b'N', b'G', ..] => Some("image/png"),
        [0xff, 0xd8, 0xff, ..] => Some("image/jpeg"),
        _ => None,
    }
}

/// Whether the bytes are a picture at all, also one that only a browser can turn into another.
fn picture(bytes: &[u8]) -> bool {
    kind(bytes).is_some()
        || matches!(
            bytes,
            [b'B', b'M', ..] | [b'G', b'I', b'F', b'8', ..] | [b'I', b'I', 42, 0, ..] | [b'M', b'M', 0, 42, ..]
        )
        || (bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"))
}

/// Kinds of pictures that are found by their ending: nothing here reads them, or, as with TGA, only
/// the window does. They are found all the same, so that the person is
/// not told that a file which lies there is missing. Some have no first bytes to tell them by.
const UNREADABLE: [&str; 4] = ["tga", "dds", "psd", "exr"];

/// A file of pictures that a model in `folder` names. `names` are the ways in which it names one, the
/// likeliest first: beside the model, on the way that it gives, or where its maker had it. Only a
/// picture, by its first bytes or by an ending of `UNREADABLE`, is taken, whatever a model names. The places that were looked at come back too.
pub fn find(folder: &Path, names: &[String]) -> (Option<PathBuf>, Vec<String>) {
    let mut places: Vec<PathBuf> = Vec::new();
    for name in names {
        // Programs on Windows write their own strokes, and whole paths of their own computer.
        let name = name.replace('\\', "/");
        let Some(file) = name.rsplit('/').next().filter(|f| !f.is_empty()) else { continue };
        let whole = name.starts_with('/') || name.get(1..3) == Some(":/");
        let given = if whole { PathBuf::from(&name) } else { folder.join(&name) };
        for place in [given, folder.join(file)] {
            if !places.contains(&place) {
                places.push(place);
            }
        }
    }
    let found = places.iter().find(|place| {
        let named = place.extension().is_some_and(|e| UNREADABLE.iter().any(|u| e.eq_ignore_ascii_case(u)));
        if named && place.is_file() {
            return true;
        }
        let mut start = [0; 12];
        std::fs::File::open(place)
            .and_then(|mut f| std::io::Read::read(&mut f, &mut start))
            .is_ok_and(|n| picture(&start[..n]))
    });
    (found.cloned(), places.iter().map(|p| p.display().to_string()).collect())
}

/// The model with every picture inside it, and those that could not be had. None when nothing had
/// to be put in. `folder` is where the model's file is.
pub fn embed(model: &[u8], folder: &Path) -> Result<(Option<Vec<u8>>, Vec<Missing>)> {
    // Whatever is wrong with the file is told by the one who reads it.
    let Ok(file) = gltf::Glb::from_slice(model) else { return Ok((None, Vec::new())) };
    let Ok(mut json) = serde_json::from_slice::<Value>(&file.json) else { return Ok((None, Vec::new())) };
    let outside = |image: &Value| image["uri"].is_string();
    if !json["images"].as_array().is_some_and(|all| all.iter().any(outside)) || json["buffers"][0]["uri"].is_string() {
        return Ok((None, Vec::new()));
    }
    let mut blob = file.bin.map(|b| b.into_owned()).unwrap_or_default();
    let count = json["images"].as_array().map_or(0, Vec::len);
    let mut missing = Vec::new();
    let mut changed = false;
    for i in 0..count {
        let Some(uri) = json["images"][i]["uri"].as_str().map(str::to_owned) else { continue };
        let (bytes, name, looked) = match uri.strip_prefix("data:") {
            Some(data) => {
                let bytes = data.split_once(";base64,").and_then(|(_, text)| STANDARD.decode(text).ok());
                (bytes, format!("image {}", i + 1), Vec::new())
            }
            None => {
                let path = unescaped(&uri);
                let (found, looked) = find(folder, std::slice::from_ref(&path));
                let bytes = found.map(|f| crate::read(&f)).transpose()?;
                (bytes, path, looked)
            }
        };
        let Some((bytes, kind)) = bytes.as_ref().and_then(|b| Some((b, kind(b)?))) else {
            missing.push(Missing { name, unreadable: bytes.is_some(), looked });
            continue;
        };
        blob.resize(blob.len().next_multiple_of(4), 0);
        let view = json!({"buffer": 0, "byteOffset": blob.len(), "byteLength": bytes.len()});
        blob.extend(bytes);
        let views = list(&mut json, "bufferViews");
        views.push(view);
        let view = views.len() - 1;
        let image = json["images"][i].as_object_mut().ok_or_else(|| Error::Invalid("a broken image".into()))?;
        image.remove("uri");
        image.insert("bufferView".into(), view.into());
        image.insert("mimeType".into(), kind.into());
        changed = true;
    }
    Ok((changed.then(|| glb(&json, &blob)), missing))
}

/// `my%20skin.png` is `my skin.png`.
fn unescaped(uri: &str) -> String {
    let mut out = Vec::new();
    let mut rest = uri.as_bytes();
    while let Some((first, after)) = rest.split_first() {
        let code = (*first == b'%').then(|| after.get(..2)).flatten();
        match code.and_then(|hex| u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok()) {
            Some(byte) => (out.push(byte), rest = &after[2..]),
            None => (out.push(*first), rest = after),
        };
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Character, Rig};

    const KNIGHT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/knight/Knight.glb");

    /// The knight with its first picture named as `uri`, and the picture.
    fn outside(uri: &str) -> (Vec<u8>, Vec<u8>) {
        let model = std::fs::read(KNIGHT).unwrap();
        let file = gltf::Glb::from_slice(&model).unwrap();
        let mut json: Value = serde_json::from_slice(&file.json).unwrap();
        let blob = file.bin.unwrap().into_owned();
        let view = &json["bufferViews"][json["images"][0]["bufferView"].as_u64().unwrap() as usize];
        let start = view["byteOffset"].as_u64().unwrap_or(0) as usize;
        let picture = blob[start..start + view["byteLength"].as_u64().unwrap() as usize].to_vec();
        let uri = uri.replace("DATA", &STANDARD.encode(&picture));
        json["images"][0] = json!({ "uri": uri });
        (glb(&json, &blob), picture)
    }

    fn textures(model: &[u8]) -> Vec<Vec<u8>> {
        Rig::from_glb(model, &Character::default()).unwrap().mesh.textures
    }

    #[test]
    fn a_picture_beside_the_model_or_in_its_text_is_taken_in() {
        let folder = tempfile::tempdir().unwrap();
        let (model, picture) = outside("tex%20tures/skin.png");
        assert!(textures(&model).is_empty());
        let (same, missing) = embed(&model, folder.path()).unwrap();
        assert!(same.is_none());
        assert_eq!(missing.len(), 1);
        assert_eq!((missing[0].name.as_str(), missing[0].unreadable), ("tex tures/skin.png", false));
        assert_eq!(missing[0].looked.len(), 2, "{:?}", missing[0].looked);

        // Beside the model, and on the way that it gives.
        for place in ["skin.png", "tex tures/skin.png"] {
            std::fs::create_dir_all(folder.path().join("tex tures")).unwrap();
            std::fs::write(folder.path().join(place), &picture).unwrap();
            let (whole, missing) = embed(&model, folder.path()).unwrap();
            assert!(missing.is_empty());
            assert_eq!(textures(&whole.unwrap()), std::slice::from_ref(&picture), "{place}");
            std::fs::remove_file(folder.path().join(place)).unwrap();
        }

        // What is no picture is not taken.
        std::fs::write(folder.path().join("skin.png"), "a secret").unwrap();
        assert_eq!(embed(&model, folder.path()).unwrap().1.len(), 1);

        let (model, picture) = outside("data:image/png;base64,DATA");
        let (whole, missing) = embed(&model, folder.path()).unwrap();
        assert!(missing.is_empty());
        assert_eq!(textures(&whole.unwrap()), [picture]);
    }

    #[test]
    fn a_path_of_another_computer_leads_to_the_file_beside() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("T_Base.png"), [0x89, b'P', b'N', b'G', 13, 10]).unwrap();
        let names = ["..\\textures\\T_Base.png".to_owned(), "C:\\Art\\T_Base.png".to_owned()];
        let (found, looked) = find(folder.path(), &names);
        assert_eq!(found, Some(folder.path().join("T_Base.png")), "{looked:?}");
    }
}

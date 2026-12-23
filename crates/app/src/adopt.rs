//! Making a character out of a model that the person picked, and changing that choice later.

use std::io::Cursor;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use aviato_cli::carry::carry_set;
use aviato_core::adopt::inspect;
use aviato_core::{Character, Motion, Rig};
use aviato_project::{CHARACTER, Project};
use aviato_view::{Renderer, View};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use image::codecs::jpeg::JpegEncoder;
use serde_json::{Value, json};

/// What the window shows about a model: its joints, which bones they are, its pieces, and a picture
/// as soon as every needed bone is known.
pub fn examine(model: &Path, character: &Character) -> Result<Value> {
    let bytes = std::fs::read(model).with_context(|| format!("cannot read {}", model.display()))?;
    let found = inspect(&bytes, character)?;
    let complete = found.missing().next().is_none();
    let picture = if complete { Some(picture(&Rig::from_glb(&bytes, character)?)?) } else { None };
    let side = |held: Option<aviato_core::Side>| held.map(|s| s.suffix());
    Ok(json!({
        "joints": found.joints,
        "roles": found.roles.iter().map(|r| json!({"name": r.name, "node": r.node, "optional": r.optional})).collect::<Vec<_>>(),
        "kind": found.kind,
        "limbs": found.limbs.iter().map(|l| json!({"name": l.name, "kind": l.kind, "joints": l.joints})).collect::<Vec<_>>(),
        "parts": found.parts.iter().map(|p| json!({"name": p.name, "triangles": p.triangles, "held": side(p.held)})).collect::<Vec<_>>(),
        "height": found.height,
        "scale": found.scale,
        "complete": complete,
        "picture": picture,
    }))
}

/// The model from the front and from the side, as the engine understands it.
fn picture(rig: &Rig) -> Result<String> {
    const SIZE: usize = 420;
    let motion = Motion::at_rest(rig);
    let renderer = Renderer::new(rig)?;
    let mut both = image::RgbImage::new(SIZE as u32 * 2, SIZE as u32);
    for (i, view) in [View::Front, View::Right].into_iter().enumerate() {
        let cell = renderer.draw(&renderer.framing(view, &[&motion]), &motion.frames[0], None, SIZE);
        image::imageops::replace(&mut both, &cell, (i * SIZE) as i64, 0);
    }
    let mut bytes = Cursor::new(Vec::new());
    JpegEncoder::new_with_quality(&mut bytes, 88).encode_image(&both)?;
    Ok(format!("data:image/jpeg;base64,{}", STANDARD.encode(bytes.into_inner())))
}

/// A folder for a new character that does not exist yet.
pub fn free_folder(inside: &Path, name: &str) -> PathBuf {
    let mut folder = inside.join(name);
    let mut number = 2;
    while folder.exists() {
        folder = inside.join(format!("{name}-{number}"));
        number += 1;
    }
    folder
}

/// Puts the model and its `character.toml` into a folder. Never replaces what is there.
pub fn create(folder: &Path, model: &Path, name: &str, mut character: Character) -> Result<()> {
    if folder.join(CHARACTER).exists() {
        bail!("{} already has a character", folder.display());
    }
    let file = format!("{name}.glb");
    character.model = file.clone().into();
    // The model is read once more with the final choice, so that a folder that cannot be opened is never made.
    let bytes = std::fs::read(model).with_context(|| format!("cannot read {}", model.display()))?;
    Rig::from_glb(&bytes, &character)?;
    std::fs::create_dir_all(folder).with_context(|| format!("cannot create {}", folder.display()))?;
    let target = folder.join(&file);
    if !target.exists() {
        std::fs::write(&target, bytes).with_context(|| format!("cannot write {}", target.display()))?;
    }
    write(folder, &character)
}

/// Takes the clips of another character along. Returns the names of those that had to stay.
pub fn carry(from: &Project, folder: &Path) -> Result<Vec<String>> {
    let (_, set) = carry_set(from, &Project::open(folder)?)?;
    Ok(set.into_iter().filter(|c| c.report.is_err()).map(|c| c.clip).collect())
}

/// Changes the character of an open project.
pub fn change(folder: &Path, character: Character) -> Result<()> {
    let old = Character::read(&folder.join(CHARACTER))?;
    let character = Character { model: old.model, ..character };
    Rig::from_glb(&std::fs::read(folder.join(&character.model))?, &character)?;
    write(folder, &character)
}

fn write(folder: &Path, character: &Character) -> Result<()> {
    let path = folder.join(CHARACTER);
    std::fs::write(&path, character.to_toml()?).with_context(|| format!("cannot write {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_becomes_a_project() {
        let place = tempfile::tempdir().unwrap();
        let model = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/knight/Knight.glb");
        let character = Character { weapon: Some("1H_Sword".into()), ..Character::default() };
        let seen = examine(&model, &character).unwrap();
        assert_eq!(seen["complete"], true);
        assert!(seen["picture"].as_str().unwrap().starts_with("data:image/jpeg"));

        let folder = free_folder(place.path(), "Hero");
        create(&folder, &model, "Hero", character.clone()).unwrap();
        assert!(create(&folder, &model, "Hero", character.clone()).is_err());
        assert_eq!(free_folder(place.path(), "Hero"), place.path().join("Hero-2"));
        let session = crate::session::Session::open(&folder).unwrap();
        assert!(session.project.clips().unwrap().is_empty());

        let knight = Project::open(model.parent().unwrap()).unwrap();
        assert!(carry(&knight, &folder).unwrap().is_empty());
        let clips = session.project.clips().unwrap();
        assert_eq!(clips, knight.clips().unwrap());
        assert_eq!(session.project.history(&clips[0]).unwrap().versions[0].note, "<knight");

        change(&folder, Character { hide: vec!["2H_Sword".into()], ..character }).unwrap();
        let read = Character::read(&folder.join(CHARACTER)).unwrap();
        assert_eq!((read.hide.len(), read.model), (1, "Hero.glb".into()));
    }

    #[test]
    fn a_wolf_is_a_creature() {
        let model = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/wolf/Wolf.glb");
        let seen = examine(&model, &Character::default()).unwrap();
        assert_eq!(seen["kind"], "creature");
        let seen =
            examine(&model, &Character { kind: aviato_core::rig::Kind::Creature, ..Character::default() }).unwrap();
        assert_eq!(seen["complete"], true);
        assert_eq!(seen["limbs"].as_array().unwrap().iter().filter(|l| l["kind"] == "leg").count(), 4);
    }

    #[test]
    fn a_missing_bone_is_shown_and_not_saved() {
        let place = tempfile::tempdir().unwrap();
        let model = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/knight/Knight.glb");
        let mut character = Character::default();
        character.bones.insert("head".into(), String::new());
        let seen = examine(&model, &character).unwrap();
        assert_eq!(seen["complete"], false);
        assert!(seen["picture"].is_null());
        assert!(create(&place.path().join("x"), &model, "x", character).is_err());
        assert!(!place.path().join("x").exists());
    }
}

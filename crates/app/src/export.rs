//! Takes the clips to a game engine.

use std::path::{Path, PathBuf};

use animwright_engines::{Engine, Item};
use anyhow::Result;
use serde_json::{Value, json};

/// The folder inside `picked` that the character goes to. A person picks the project of the game,
/// and its engine only sees what is in the right place.
pub fn place(engine: &str, picked: &Path, name: &str) -> PathBuf {
    let whole_project = match engine {
        "unity" => picked.join("ProjectSettings").is_dir() && picked.join("Assets").is_dir(),
        "godot" => picked.join("project.godot").exists(),
        _ => return picked.to_owned(),
    };
    match (engine, whole_project) {
        ("unity", true) => picked.join("Assets/Animwright").join(name),
        ("godot", true) => picked.join("animwright").join(name),
        _ => picked.to_owned(),
    }
}

/// `drafts` takes clips that were not accepted too, as they are now.
pub fn export(engine: &str, character: &Path, folder: &Path, root_motion: bool, drafts: bool) -> Result<Value> {
    let told = |clips: &[Item], skipped: &[(String, String)]| {
        let clips: Vec<Value> =
            clips.iter().map(|c| json!({ "name": c.name, "version": c.version, "problems": c.problems })).collect();
        let skipped: Vec<&String> = skipped.iter().map(|(name, _)| name).collect();
        json!({ "clips": clips, "skipped": skipped })
    };
    let mut out = if engine == "unreal" {
        let options = animwright_unreal::Options { root_motion, drafts, ..Default::default() };
        let done = animwright_unreal::export(character, &[], folder, &options)?;
        let mut out = told(&done.clips, &done.skipped);
        out["to"] = json!(done.to);
        out["file"] = json!(done.folder.join(animwright_unreal::SCRIPT_NAME));
        out
    } else {
        let options = animwright_engines::Options { root_motion, drafts };
        let done = animwright_engines::export(Engine::named(engine)?, character, &[], folder, &options)?;
        let mut out = told(&done.clips, &done.skipped);
        out["file"] = json!(done.model);
        out
    };
    out["folder"] = json!(folder);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn the_project_of_a_game_gets_a_folder_inside() {
        let game = tempfile::tempdir().unwrap();
        let root = game.path();
        assert_eq!(place("godot", root, "Knight"), root);
        fs::write(root.join("project.godot"), "").unwrap();
        assert_eq!(place("godot", root, "Knight"), root.join("animwright/Knight"));
        fs::create_dir_all(root.join("ProjectSettings")).unwrap();
        fs::create_dir_all(root.join("Assets/Heroes")).unwrap();
        assert_eq!(place("unity", root, "Knight"), root.join("Assets/Animwright/Knight"));
        assert_eq!(place("unity", &root.join("Assets/Heroes"), "Knight"), root.join("Assets/Heroes"));
        assert_eq!(place("glb", root, "Knight"), root);
    }

    #[test]
    fn every_engine_gets_the_clips() {
        let game = tempfile::tempdir().unwrap();
        fs::write(game.path().join("project.godot"), "").unwrap();
        let knight = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/knight/character.toml");
        for engine in ["unreal", "glb", "godot"] {
            let folder = game.path().join(engine);
            let done = export(engine, &knight, &folder, true, true).unwrap();
            assert_eq!(done["clips"].as_array().unwrap().len(), 6, "{engine}");
            assert!(Path::new(done["file"].as_str().unwrap()).is_file(), "{engine}");
        }
        assert!(export("unity", &knight, &game.path().join("unity"), true, true).is_err());
    }
}

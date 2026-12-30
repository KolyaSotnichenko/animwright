//! Takes the clips to a game engine.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use animwright_cli::work::Figure;
use animwright_engines::shared::{HOW_TO_ACCEPT, accepted, asset_name};
use animwright_engines::{Engine, Item, home};
use animwright_project::Project;
use animwright_sprites::Settings;
use anyhow::{Result, bail};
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

/// Says at once what `export` would say later: whether the engine can read what is put in the folder.
pub fn check(engine: &str, folder: &Path) -> Result<()> {
    if matches!(engine, "godot" | "unity") {
        home(Engine::named(engine)?, &std::path::absolute(folder)?)?;
    }
    Ok(())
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

/// The clips as sprite sheets, in the look that the person chose for the character.
pub fn export_sprites(engine: &str, character: &Path, folder: &Path, drafts: bool) -> Result<Value> {
    let game = if engine == "unreal" { None } else { Some(Engine::named(engine)?) };
    if let Some(game) = game {
        // Before the slow part, so that a wrong folder is noticed at once.
        home(game, &std::path::absolute(folder)?)?;
    }
    let root = character.parent().unwrap_or(Path::new(""));
    let (project, figure, settings) = (Project::glance(root)?, Figure::load(character)?, Settings::load(root)?);
    let (mut clips, mut skipped, mut names) = (Vec::new(), Vec::new(), HashSet::new());
    for id in project.clips()? {
        let path = project.clip_path(&id)?;
        let version = accepted(Some(&project), &path)?;
        if version.is_none() && !drafts {
            skipped.push(id);
            continue;
        }
        let (number, source) = version.map_or((None, path), |(number, file)| (Some(number), file));
        let mut atlas = figure.sprites(&source, &settings)?;
        atlas.name = asset_name(id.trim_end_matches(".toml"));
        if !names.insert(atlas.name.to_lowercase()) {
            bail!("two clips would be called \"{}\" in the game, rename one of them", atlas.name);
        }
        atlas.save(folder)?;
        clips.push(json!({ "name": atlas.name, "version": number, "problems": figure.problems(&source)? }));
    }
    if clips.is_empty() {
        bail!("nothing to export, no clip is accepted yet. {HOW_TO_ACCEPT}");
    }
    let mut out = json!({ "clips": clips, "skipped": skipped, "folder": folder });
    match game {
        None => {
            let name = root.file_name().unwrap_or_default().to_string_lossy();
            let to = format!("/Game/Animwright/Sprites/{}", asset_name(&name));
            out["file"] = json!(animwright_unreal::add_sprite_import(folder, Some(&to))?.0);
            out["to"] = json!(to);
        }
        Some(Engine::Glb) => out["file"] = json!(folder),
        Some(game) => out["file"] = json!(animwright_engines::export_sprites(game, folder)?.scene),
    }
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
    fn a_folder_that_is_no_project_is_told_when_chosen() {
        let game = tempfile::tempdir().unwrap();
        let root = game.path();
        for engine in ["godot", "unity"] {
            assert!(check(engine, root).unwrap_err().to_string().contains("not inside a"), "{engine}");
        }
        assert!(check("unreal", root).is_ok() && check("glb", root).is_ok());
        fs::write(root.join("project.godot"), "").unwrap();
        assert!(check("godot", &place("godot", root, "Knight")).is_ok());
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
        let flat = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/knight-2d/character.toml");
        for engine in ["unreal", "glb", "godot"] {
            let folder = game.path().join(format!("{engine}-sprites"));
            let done = export_sprites(engine, &flat, &folder, true).unwrap();
            assert_eq!(done["clips"].as_array().unwrap().len(), 2, "{engine}");
            assert!(Path::new(done["file"].as_str().unwrap()).exists(), "{engine}");
            assert!(folder.join("attack.png").is_file() && folder.join("attack.json").is_file(), "{engine}");
        }
        let wrong = game.path().join("unity-sprites");
        assert!(export_sprites("unity", &flat, &wrong, true).is_err() && !wrong.exists());
        assert!(export_sprites("glb", &flat, &wrong, false).unwrap_err().to_string().contains("nothing to export"));
        assert!(export("unity", &knight, &game.path().join("unity"), true, true).is_err());
    }
}

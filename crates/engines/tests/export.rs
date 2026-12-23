use std::fs;
use std::path::{Path, PathBuf};

use animwright_engines::{Engine, Exported, Options, export, export_sprites, result};
use serde_json::{Value, json};

fn example(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples").join(name).join("character.toml")
}

fn drafts() -> Options {
    Options { drafts: true, ..Options::default() }
}

fn knight(engine: Engine, out: &Path) -> Exported {
    export(engine, &example("knight"), &[], out, &drafts()).unwrap()
}

/// The text part of a GLB.
fn text(glb: &Path) -> Value {
    let bytes = fs::read(glb).unwrap();
    let size = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    serde_json::from_slice(&bytes[20..20 + size]).unwrap()
}

#[test]
fn one_file_has_every_clip_and_says_what_a_glb_cannot() {
    let folder = tempfile::tempdir().unwrap();
    let made = knight(Engine::Glb, folder.path());
    let file = text(&made.model);
    let animations = file["animations"].as_array().unwrap();
    assert_eq!(animations.len(), made.clips.len());
    let about = |name: &str| animations.iter().find(|a| a["name"] == name).unwrap()["extras"]["animwright"].clone();
    assert_eq!((about("run")["loop"].clone(), about("death")["root_motion"].clone()), (json!(true), json!(true)));
    let hit = about("attack")["events"].as_array().unwrap().iter().find(|e| e["name"] == "Hit").cloned().unwrap();
    assert_eq!((hit["frame"].clone(), hit["time"].clone()), (json!(12), json!(0.5)));

    let manifest: Value = serde_json::from_slice(&fs::read(folder.path().join("animwright.json")).unwrap()).unwrap();
    assert_eq!(manifest["id"], file["asset"]["extras"]["animwright"]["id"]);
    assert_eq!(manifest["root"], "root");
    // Upright along Y, with the left foot at +X.
    let clips = manifest["clips"].as_array().unwrap();
    let first = &clips.iter().find(|c| c["name"] == "idle").unwrap()["joints"][0]["at"];
    assert!(first["head"][1].as_f64().unwrap() > 1.0 && first["foot.l"][0].as_f64().unwrap() > 0.05, "{first}");
}

#[test]
fn a_clip_that_changes_sizes_does_not_leave_them_to_the_others() {
    let folder = tempfile::tempdir().unwrap();
    let made = export(Engine::Glb, &example("human"), &[], folder.path(), &drafts()).unwrap();
    let file = text(&made.model);
    let sized = |animation: &Value| -> Vec<Value> {
        let channels = animation["channels"].as_array().unwrap().iter();
        channels.filter(|c| c["target"]["path"] == "scale").map(|c| c["target"]["node"].clone()).collect()
    };
    let all: Vec<_> = file["animations"].as_array().unwrap().iter().map(sized).collect();
    assert!(all.len() > 1 && all.windows(2).all(|w| w[0] == w[1]));
}

#[test]
fn meshes_and_joints_have_different_names() {
    for name in ["turret", "digger", "fridge"] {
        let folder = tempfile::tempdir().unwrap();
        let made = export(Engine::Glb, &example(name), &[], folder.path(), &drafts()).unwrap();
        let names: Vec<_> =
            text(&made.model)["nodes"].as_array().unwrap().iter().map(|n| n["name"].to_string()).collect();
        let mut once = names.clone();
        once.sort();
        once.dedup();
        assert_eq!(once.len(), names.len(), "{name}: {names:?}");
    }
}

#[test]
fn a_folder_outside_the_project_is_refused() {
    let folder = tempfile::tempdir().unwrap();
    for (engine, says) in [(Engine::Godot, "Godot project"), (Engine::Unity, "Unity project")] {
        let error = export(engine, &example("knight"), &[], folder.path(), &drafts()).unwrap_err().to_string();
        assert!(error.contains(says), "{error}");
    }
    // Unity sees nothing beside its Assets.
    fs::create_dir_all(folder.path().join("ProjectSettings")).unwrap();
    fs::create_dir_all(folder.path().join("Assets")).unwrap();
    for wrong in ["Knight", "Assets"] {
        assert!(export(Engine::Unity, &example("knight"), &[], &folder.path().join(wrong), &drafts()).is_err());
    }
}

#[test]
fn unity_gets_its_scripts_once_and_its_result_is_read() {
    let folder = tempfile::tempdir().unwrap();
    fs::create_dir_all(folder.path().join("ProjectSettings")).unwrap();
    let out = folder.path().join("Assets/Knight");
    fs::create_dir_all(folder.path().join("Assets")).unwrap();
    knight(Engine::Unity, &out);
    for file in [
        "Assets/Animwright/AnimwrightEvents.cs",
        "Assets/Animwright/Editor/AnimwrightImport.cs",
        "Assets/Knight/Knight.glb",
    ] {
        assert!(folder.path().join(file).exists(), "{file}");
    }
    assert!(result(&out).unwrap().is_none());

    let manifest: Value = serde_json::from_slice(&fs::read(out.join("animwright.json")).unwrap()).unwrap();
    // As Unity writes it: every field, with empty texts for what is missing.
    let clip = json!({"name": "idle", "asset": "Assets/Knight/idle.anim", "off_by": 0.0, "off_where": "",
        "events": [], "problems": ["too bad"]});
    let found = json!({"id": manifest["id"], "engine": "Unity 6000.6", "clips": [clip], "problems": []});
    fs::write(out.join("imported.json"), found.to_string()).unwrap();
    let (passed, text) = result(&out).unwrap().unwrap();
    assert!(!passed && text.contains("FAIL idle") && !text.contains("cm off"), "{text}");
}

/// Two clips in one direction, drawn in cells of different sizes.
fn sheets(folder: &Path) {
    for (name, size, looped) in [("attack", 60.0, false), ("run", 40.0, true)] {
        let cell = |x: f64| json!({"frame": {"x": x, "y": 0, "w": size, "h": size}, "pivot": {"x": 0.5, "y": 0.9}, "duration": 50.0});
        let sheet = json!({
            "frames": {format!("{name}_00"): cell(0.0), format!("{name}_01"): cell(size)},
            "animations": [{"name": name, "loop": looped, "frames": [format!("{name}_00"), format!("{name}_01")],
                "hit": (!looped).then_some(1), "steps": {"foot_l": [0]}}],
            "meta": {"image": format!("{name}.png"), "animwright": {"clip": name, "pixels_per_unit": 40.0, "pixel": true}},
        });
        fs::write(folder.join(format!("{name}.json")), sheet.to_string()).unwrap();
    }
}

#[test]
fn sprites_become_one_godot_scene_with_the_feet_in_one_place() {
    let folder = tempfile::tempdir().unwrap();
    fs::write(folder.path().join("project.godot"), "").unwrap();
    let out = folder.path().join("knight");
    fs::create_dir(&out).unwrap();
    sheets(&out);
    let made = export_sprites(Engine::Godot, &out).unwrap();
    assert_eq!(made.sheets, ["attack", "run"]);
    let frames = fs::read_to_string(out.join("knight.tres")).unwrap();
    // The small cells get the size of the large ones, and their pivot.
    assert!(frames.contains("region = Rect2(40, 0, 40, 40)\nmargin = Rect2(10, 18, 20, 20)"), "{frames}");
    assert!(frames.contains("\"speed\": 20.0"), "{frames}");
    let scene = fs::read_to_string(out.join("knight.tscn")).unwrap();
    assert!(scene.contains("offset = Vector2(-30, -54)") && scene.contains("animation = &\"run\""), "{scene}");
    assert!(scene.contains(r#""attack": {0: ["Step_L"], 1: ["Hit"]}"#), "{scene}");
    assert!(export_sprites(Engine::Glb, &out).is_err());
}

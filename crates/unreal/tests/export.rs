use std::fs;
use std::path::Path;

use animwright_project::{Author, Project};
use animwright_unreal::{
    Exported, Options, SCRIPT_NAME, SPRITE_SCRIPT_NAME, add_sprite_import, export, imported, result,
};
use serde_json::{Value, json};

const EXAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/knight");

fn copy() -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    for entry in fs::read_dir(EXAMPLE).unwrap() {
        let path = entry.unwrap().path();
        if path.is_file() {
            fs::copy(&path, folder.path().join(path.file_name().unwrap())).unwrap();
        }
    }
    folder
}

fn events(exported: &Exported, clip: &str) -> Vec<(String, usize)> {
    let clip = exported.clips.iter().find(|c| c.name == clip).unwrap();
    clip.events.iter().map(|e| (e.name.clone(), e.frame)).collect()
}

fn drafts() -> Options {
    Options { drafts: true, ..Options::default() }
}

#[test]
fn only_the_accepted_version_is_exported() {
    let folder = copy();
    let project = Project::open(folder.path()).unwrap();
    let out = folder.path().join("unreal");
    let error = export(&project.character(), &[], &out, &Options::default()).unwrap_err().to_string();
    assert!(error.contains("attack: not accepted yet"), "{error}");

    let clip = folder.path().join("attack.toml");
    let version = project.record("attack.toml", Author::Agent, "").unwrap();
    project.accept("attack.toml", Some(version)).unwrap();
    // Work goes on after it was accepted.
    let changed = fs::read_to_string(&clip).unwrap().replace("hit_frame = 12", "hit_frame = 13");
    fs::write(&clip, changed).unwrap();

    let exported = export(&project.character(), &[], &out, &Options::default()).unwrap();
    assert_eq!(exported.clips.len(), 1);
    assert_eq!(exported.clips[0].version, Some(version));
    assert!(events(&exported, "attack").contains(&("Hit".into(), 12)));
    assert!(exported.skipped.iter().any(|(name, _)| name == "run"));
    for file in ["SK_Knight.glb", "A_attack.glb", SCRIPT_NAME] {
        assert!(out.join(file).exists(), "{file}");
    }
}

#[test]
fn the_manifest_says_what_a_glb_cannot() {
    let folder = copy();
    let out = folder.path().join("unreal");
    let exported = export(&folder.path().join("character.toml"), &[], &out, &drafts()).unwrap();
    let manifest: Value = serde_json::from_slice(&fs::read(out.join("animwright.json")).unwrap()).unwrap();
    assert_eq!(manifest["to"], "/Game/Animwright/Knight");
    let clip = |name: &str| manifest["clips"].as_array().unwrap().iter().find(|c| c["name"] == name).unwrap().clone();

    assert_eq!((clip("run")["loop"].clone(), clip("run")["root_motion"].clone()), (json!(true), json!(false)));
    assert_eq!((clip("death")["hold_end"].clone(), clip("attack")["hold_end"].clone()), (json!(true), json!(false)));
    // Each foot comes down once in a cycle, half of it apart.
    let steps = events(&exported, "run");
    assert_eq!(steps.len(), 2, "{steps:?}");
    assert_ne!(steps[0].0, steps[1].0);
    assert_eq!(steps[0].1.abs_diff(steps[1].1), 8);
    assert!(events(&exported, "idle").is_empty());
    // Standing at rest, the head is above the hips and the left foot is at +X.
    let first = &clip("idle")["joints"][0]["at"];
    let axis = |bone: &str, i: usize| first[bone][i].as_f64().unwrap();
    assert!(axis("head", 2) > 100.0 && axis("foot.l", 0) > 5.0 && axis("foot.r", 0) < -5.0, "{first}");
}

#[test]
fn a_result_belongs_to_one_export() {
    let folder = copy();
    let out = folder.path().join("unreal");
    let character = folder.path().join("character.toml");
    let idle = [folder.path().join("idle.toml")];
    export(&character, &idle, &out, &drafts()).unwrap();
    assert!(imported(&out).unwrap().is_none());

    let manifest: Value = serde_json::from_slice(&fs::read(out.join("animwright.json")).unwrap()).unwrap();
    let mut result = json!({"id": manifest["id"], "engine": "5.8.0", "problems": [], "clips": [{
        "name": "idle", "asset": "/Game/Animwright/Knight/A_idle", "montage": null, "off_by": 0.01,
        "off_where": "head, frame 3", "events": [], "problems": [],
    }]});
    fs::write(out.join("imported.json"), result.to_string()).unwrap();
    assert!(imported(&out).unwrap().unwrap().passed());
    result["id"] = json!(1);
    fs::write(out.join("imported.json"), result.to_string()).unwrap();
    assert!(imported(&out).unwrap().is_none());
}

#[test]
fn a_wrong_place_is_explained() {
    let character = Path::new(EXAMPLE).join("character.toml");
    let out = tempfile::tempdir().unwrap();
    for bad in ["Characters/Knight", "/Game/", "/Game/a b", "/Game/../x\""] {
        let options = Options { to: Some(bad.into()), ..drafts() };
        assert!(export(&character, &[], out.path(), &options).is_err(), "{bad}");
    }
}

#[test]
fn sprite_sheets_get_their_own_script() {
    let folder = tempfile::tempdir().unwrap();
    fs::write(folder.path().join("other.json"), "{}").unwrap();
    assert!(add_sprite_import(folder.path(), None).is_err());
    let sheet =
        json!({"meta": {"image": "attack.png", "animwright": {"clip": "attack"}}, "animations": [], "frames": {}});
    fs::write(folder.path().join("attack.json"), sheet.to_string()).unwrap();
    let (script, sheets, _) = add_sprite_import(folder.path(), Some("/Game/Sprites")).unwrap();
    assert!(script.ends_with(SPRITE_SCRIPT_NAME) && script.exists());
    assert_eq!(sheets, ["attack"]);
    assert!(result(folder.path()).unwrap().is_none());
    // Its own files are not taken for sheets the next time.
    assert_eq!(add_sprite_import(folder.path(), None).unwrap().1, ["attack"]);
}

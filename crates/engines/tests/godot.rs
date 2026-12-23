//! Runs only where `GODOT` names a Godot program, as in the checks on GitHub.

use std::fs;
use std::path::Path;
use std::process::Command;

use animwright_engines::{Engine, Options, export, export_sprites, result};
use serde_json::json;

fn godot(program: &str, project: &Path, args: &[&str]) -> String {
    let out = Command::new(program).arg("--headless").arg("--path").arg(project).args(args).output().unwrap();
    String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr)
}

#[test]
fn godot_plays_what_animwright_made() {
    let Ok(program) = std::env::var("GODOT") else {
        eprintln!("skipped: set GODOT to the path of Godot 4");
        return;
    };
    let folder = tempfile::tempdir().unwrap();
    let project = folder.path();
    fs::write(project.join("project.godot"), "config_version=5\n").unwrap();
    let options = Options { drafts: true, ..Options::default() };
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let names = ["knight", "human", "wolf", "spider", "snake", "dragon", "digger", "turret", "fridge"];
    for name in names {
        let character = examples.join(name).join("character.toml");
        export(Engine::Godot, &character, &[], &project.join("characters").join(name), &options).unwrap();
    }

    let sprites = project.join("sprites");
    fs::create_dir(&sprites).unwrap();
    for (name, size, looped) in [("attack", 60, false), ("run", 40, true)] {
        image::RgbaImage::new(size * 2, size).save(sprites.join(format!("{name}.png"))).unwrap();
        let frame = |i: u32| json!({"frame": {"x": i * size, "y": 0, "w": size, "h": size}, "pivot": {"x": 0.5, "y": 0.9}, "duration": 50.0});
        let sheet = json!({
            "frames": {"a": frame(0), "b": frame(1)},
            "animations": [{"name": name, "loop": looped, "frames": ["a", "b"],
                "hit": (!looped).then_some(1), "steps": {"foot_l": [1]}}],
            "meta": {"image": format!("{name}.png"), "animwright": {"pixel": true}},
        });
        fs::write(sprites.join(format!("{name}.json")), sheet.to_string()).unwrap();
    }
    export_sprites(Engine::Godot, &sprites).unwrap();

    let log = godot(&program, project, &["--import"]);
    for name in names {
        let found = result(&project.join("characters").join(name)).unwrap();
        let (passed, text) = found.unwrap_or_else(|| panic!("Godot did not import {name}: {log}"));
        assert!(passed, "{name}: {text}");
    }

    fs::write(project.join("play.gd"), include_str!("play.gd")).unwrap();
    let said = godot(&program, project, &["--fixed-fps", "60", "--script", "play.gd"]);
    for line in [
        "attack Hit@attack Step_L@attack Step_L@attack",
        "run Step_R@run Step_L@run Step_R@run Step_L@run",
        "death ",
        "root back",
        "travel 0.37",
        "sprite run Step_L@run Step_L@run",
        "sprite attack Hit@attack Step_L@attack",
        "size (60.0, 60.0)",
    ] {
        assert!(said.lines().any(|l| l == line), "no \"{line}\" in:\n{said}");
    }
}

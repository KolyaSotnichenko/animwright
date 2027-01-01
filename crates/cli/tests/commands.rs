//! Runs the commands as a person does, on files with mistakes in them.

use std::path::Path;
use std::process::Command;

const EXAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/knight");

fn copy() -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    for name in ["Knight.glb", "character.toml", "attack.toml"] {
        std::fs::copy(Path::new(EXAMPLE).join(name), folder.path().join(name)).unwrap();
    }
    folder
}

/// Exit code and everything that was said.
fn run(folder: &Path, args: &[&str]) -> (i32, String) {
    let done = Command::new(env!("CARGO_BIN_EXE_animwright"))
        .args(args)
        .current_dir(folder)
        .env("ANIMWRIGHT_SETTINGS", folder.join("settings"))
        .output()
        .unwrap();
    let said = [done.stdout, done.stderr].concat();
    (done.status.code().unwrap_or(-1), String::from_utf8_lossy(&said).into_owned())
}

#[test]
fn a_folder_stands_for_its_character() {
    let folder = copy();
    for args in [
        &["rig", "."][..],
        &["check", ".", "attack.toml"],
        &["look", ".", "attack.toml", "look.png"],
        &["solve", ".", "attack.toml"],
    ] {
        let (code, said) = run(folder.path(), args);
        assert_eq!(code, 0, "{args:?}: {said}");
    }
}

#[test]
fn mistakes_are_said_once_and_in_plain_words() {
    let folder = copy();
    let write = |name: &str, text: &str| std::fs::write(folder.path().join(name), text).unwrap();
    for args in [&["check", ".", "missing.toml"][..], &["rig", "missing.glb"], &["joints", "missing.glb", "x.png"]] {
        let (code, said) = run(folder.path(), args);
        assert_eq!((code, said.matches("os error").count()), (2, 1), "{said}");
    }
    write("nokey.toml", "name = \"a\"\nframes = 4\n");
    write("empty.toml", "");
    for name in ["nokey.toml", "empty.toml"] {
        let said = run(folder.path(), &["check", ".", name]).1;
        assert!(said.contains("a clip file needs `name`, `frames` and at least one [[key]]"), "{said}");
    }
    assert!(run(folder.path(), &["rig", "empty.toml"]).1.contains("needs at least `model = "));

    // Nodes and no mesh.
    let mut json = br#"{"asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],"nodes":[{}]}"#.to_vec();
    json.resize(json.len().next_multiple_of(4), b' ');
    let mut glb = b"glTF".to_vec();
    for number in [2, 20 + json.len() as u32, json.len() as u32] {
        glb.extend(number.to_le_bytes());
    }
    glb.extend(b"JSON");
    glb.extend(json);
    std::fs::write(folder.path().join("bare.glb"), glb).unwrap();
    for kind in ["biped", "creature", "object"] {
        write("bare.toml", &format!("kind = \"{kind}\"\nmodel = \"bare.glb\"\n"));
        let said = run(folder.path(), &["rig", "bare.toml"]).1;
        assert!(said.contains("the model has no mesh"), "{said}");
    }
}

#[test]
fn numbers_that_would_hang_or_mean_nothing_are_refused() {
    let folder = copy();
    let read = |name: &str| std::fs::read_to_string(folder.path().join(name)).unwrap();
    let write = |name: &str, text: &str| std::fs::write(folder.path().join(name), text).unwrap();
    let clip = read("attack.toml");
    for (from, to, limit) in
        [("frames = 26", "frames = 100000000", "from 1 to 7200"), ("fps = 24", "fps = 1e9", "at most 240")]
    {
        assert!(clip.contains(from));
        write("wrong.toml", &clip.replace(from, to));
        let (code, said) = run(folder.path(), &["check", ".", "wrong.toml"]);
        assert!(code == 2 && said.contains(limit), "{said}");
    }
    let character = read("character.toml");
    for scale in ["0", "-1", "nan", "inf"] {
        write("character.toml", &format!("scale = {scale}\n{character}"));
        let (code, said) = run(folder.path(), &["rig", "."]);
        assert!(code == 2 && said.contains("scale must be a number"), "{said}");
    }
    write("character.toml", &character.replace("stiffness = 0.35", "stiffness = nan"));
    assert!(run(folder.path(), &["rig", "."]).1.contains("stiffness must be a number from 0 to 1"));
    write("character.toml", &character);
    for (flag, value) in [("--count", "99999999999"), ("--count", "0"), ("--keep", "10"), ("--keep", "0")] {
        let (code, said) = run(folder.path(), &["vary", ".", "attack.toml", "tries", flag, value]);
        assert!(code == 2 && said.contains("must be from 1 to"), "{said}");
    }
    write("wrong.toml", &clip.replace("frames = 26", "frames = 7200"));
    let (code, said) = run(folder.path(), &["vary", ".", "wrong.toml", "tries", "--count", "5000"]);
    assert!(code == 2 && said.contains("try at most 69"), "{said}");
}

#[test]
fn a_wrong_number_of_words_is_told_for_that_command() {
    let folder = copy();
    for (args, first) in [
        (&["check", "attack.toml"][..], "error: `check` is missing <clip.toml>"),
        (&["check"], "error: `check` is missing <character.toml> and <clip.toml>"),
        (&["vary", ".", "attack.toml"], "error: `vary` is missing <out-folder>"),
        (&["look", "."], "error: `look` is missing <clip.toml> and <out.png>"),
        (&["export", "godot", "."], "error: `export` is missing <out-folder>"),
        (&["rig", ".", "attack.toml"], "error: `rig` was given too much, starting at \"attack.toml\""),
    ] {
        let (code, said) = run(folder.path(), args);
        let lines: Vec<&str> = said.lines().collect();
        assert_eq!((code, lines.len()), (2, 2), "{args:?}: {said}");
        assert_eq!(lines[0], first, "{args:?}");
        assert!(lines[1].starts_with(&format!("usage: animwright {} ", args[0])), "{said}");
    }
    let (code, said) = run(folder.path(), &["frobnicate", "x"]);
    assert_eq!(code, 2);
    assert!(said.starts_with("error: unknown command `frobnicate`"), "{said}");
}

#[test]
fn long_work_says_how_far_it_is() {
    let folder = copy();
    // The knight's cape makes this many tries take well over the two seconds that stay quiet.
    let (code, said) = run(folder.path(), &["vary", ".", "attack.toml", "tries", "--count", "200"]);
    assert_eq!(code, 0, "{said}");
    assert!(said.lines().any(|l| l.starts_with("vary: ") && l.ends_with(" of 200 tries")), "{said}");
}

#[test]
fn an_export_with_nothing_accepted_says_how_to_accept() {
    let folder = copy();
    let (code, said) = run(folder.path(), &["export", "glb", ".", "out"]);
    assert_eq!(code, 2, "{said}");
    for part in ["attack: not accepted yet", "Accept button", "--drafts", "drafts = true"] {
        assert!(said.contains(part), "{part}: {said}");
    }
    let (code, said) = run(folder.path(), &["export", "glb", ".", "out", "--drafts"]);
    assert_eq!(code, 0, "{said}");
}

#[test]
fn an_unreal_path_that_git_bash_rewrote_is_undone() {
    let folder = copy();
    let given = "C:/Program Files/Git/Game/Characters/Knight";
    let joined = format!("--skeleton={given}/SK_Knight_Skeleton");
    let (code, said) = run(folder.path(), &["unreal", ".", "out", "attack.toml", "--drafts", "--to", given, &joined]);
    assert_eq!(code, 0, "{said}");
    assert!(said.contains(&format!("note: \"{given}\" was read as /Game/Characters/Knight:")), "{said}");
    let manifest = std::fs::read_to_string(folder.path().join("out/animwright.json")).unwrap();
    assert!(manifest.contains("\"to\": \"/Game/Characters/Knight\""), "{manifest}");
    assert!(manifest.contains("\"skeleton\": \"/Game/Characters/Knight/SK_Knight_Skeleton\""), "{manifest}");

    let (code, said) = run(folder.path(), &["unreal", ".", "no", "--drafts", "--to", "C:/Program Files/Git/"]);
    assert_eq!(code, 2, "{said}");
    assert!(said.contains("MSYS_NO_PATHCONV=1") && said.contains("//Game/X"), "{said}");
}

/// What the uninstaller of the app runs before it deletes the program.
#[test]
fn every_agent_is_disconnected_at_once() {
    let home = tempfile::tempdir().unwrap();
    // The home folder is another one, so that the settings of whoever runs the tests are not touched.
    let run = |args: &[&str]| {
        let done = Command::new(env!("CARGO_BIN_EXE_animwright"))
            .args(args)
            .env("HOME", home.path())
            .env("USERPROFILE", home.path())
            .env("APPDATA", home.path().join("AppData/Roaming"))
            .env_remove("CLAUDE_CONFIG_DIR")
            .env_remove("CODEX_HOME")
            .output()
            .unwrap();
        let said = [done.stdout, done.stderr].concat();
        (done.status.code().unwrap_or(-1), String::from_utf8_lossy(&said).into_owned())
    };
    let here = |path: &str| home.path().join(path).exists();
    for agent in ["claude", "codex"] {
        assert_eq!(run(&["connect", agent]).0, 0);
    }
    assert!(here(".claude/skills/animwright") && here(".agents/skills/animwright"));
    assert_eq!(run(&["disconnect", "claude", "--all"]).0, 2);
    assert_eq!(run(&["disconnect"]).0, 2);
    let (code, said) = run(&["disconnect", "--all"]);
    assert_eq!(code, 0, "{said}");
    assert!(said.contains("Claude Code is disconnected") && said.contains("Codex is disconnected"), "{said}");
    assert!(!here(".claude/skills/animwright") && !here(".agents/skills/animwright"));
    assert!(!std::fs::read_to_string(home.path().join(".codex/config.toml")).unwrap().contains("animwright"));
    assert_eq!(run(&["disconnect", "--all"]), (0, String::new()));
}

/// Does what `joints` says about a model with a bad skeleton, and nothing else.
#[test]
fn a_skeleton_is_replaced_as_joints_says() {
    let folder = tempfile::tempdir().unwrap();
    std::fs::copy(Path::new(EXAMPLE).join("Knight.glb"), folder.path().join("hero.glb")).unwrap();
    let rig = folder.path().join("hero.rig.toml");
    for args in
        [&["joints", "hero.glb", "x.png"][..], &["joints", "hero.glb", "x.png"], &["bind", "hero.rig.toml", "x.png"]]
    {
        let (code, said) = run(folder.path(), args);
        assert_eq!(code, 2, "{args:?}: {said}");
        assert!(said.contains("put the line replace_skeleton = true at the top of hero.rig.toml"), "{said}");
    }

    let text = std::fs::read_to_string(&rig).unwrap();
    assert!(text.contains("\n# replace_skeleton = true\n"), "{text}");
    std::fs::write(&rig, text.replace("\n# replace_skeleton", "\nreplace_skeleton")).unwrap();
    let (code, said) = run(folder.path(), &["joints", "hero.glb", "x.png"]);
    assert_eq!(code, 0, "{said}");
    assert!(said.contains("go on with `bind`"), "{said}");
    let (code, said) = run(folder.path(), &["bind", "hero.rig.toml", "bound.png"]);
    assert_eq!(code, 0, "{said}");
    assert!(said.contains("can be animated now"), "{said}");
    // The new bones, and none of the old ones.
    let (code, said) = run(folder.path(), &["rig", "."]);
    assert_eq!(code, 0, "{said}");
    assert!(said.contains("pelvis") && !said.contains("wrist"), "{said}");
}

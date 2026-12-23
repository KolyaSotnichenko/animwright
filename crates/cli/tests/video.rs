//! A clip from a video, with a small program in place of GEM-X.
#![cfg(unix)]

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

use aviato_core::base::{FORMAT, REQUIRED, Recording, Video};
use aviato_core::{Bone, Character, Clip, solve};
use aviato_project::{Project, VideoState};
use glam::{DQuat, DVec3};

const EXAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/knight");

/// The attack of the example as a model would return it.
fn recording(folder: &Path) -> Recording {
    let (_, rig) = Character::load(&folder.join("character.toml")).unwrap();
    let clip = Clip::load(&Path::new(EXAMPLE).join("attack.toml"), &rig).unwrap();
    let gltf = |v: DVec3| [v.x * 1.5, v.z * 1.5, -v.y * 1.5];
    let bones: Vec<Bone> = REQUIRED.iter().map(|n| Bone::named(n).unwrap()).collect();
    let turn = |turn: &glam::DMat3| {
        let q = DQuat::from_mat3(turn);
        [q.x, q.z, -q.y, q.w]
    };
    let frames = solve(&clip, &rig).frames;
    Recording {
        format: FORMAT.into(),
        fps: 30.0,
        made_by: "test".into(),
        video: Some(Video { file: folder.canonicalize().unwrap().join("a.mp4"), start: 0.0, duration: 0.9, fps: 30.0 }),
        bones: REQUIRED.map(String::from).to_vec(),
        rest: bones.iter().map(|b| gltf(rig.joints[b])).collect(),
        positions: frames.iter().map(|f| bones.iter().map(|b| gltf(f.bones[b].position)).collect()).collect(),
        turns: frames.iter().map(|f| bones.iter().map(|b| turn(&f.bones[b].turn)).collect()).collect(),
        contacts: BTreeMap::from(["foot_r", "foot_l"].map(|f| (f.to_owned(), vec![0.9; frames.len()]))),
        legs_seen: 1.0,
    }
}

/// `script` runs in place of Python, with the folder of GEM-X as `$root` and the file to write as `$out`.
fn setup(script: &str) -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    for name in ["Knight.glb", "character.toml"] {
        fs::copy(Path::new(EXAMPLE).join(name), folder.path().join(name)).unwrap();
    }
    fs::write(folder.path().join("a.mp4"), "not really").unwrap();
    let gemx = folder.path().join("gemx");
    fs::create_dir_all(gemx.join("gem")).unwrap();
    fs::create_dir_all(gemx.join(".venv/bin")).unwrap();
    fs::write(gemx.join("raw.json"), serde_json::to_vec(&recording(folder.path())).unwrap()).unwrap();
    let python = gemx.join(".venv/bin/python");
    let read = "#!/bin/sh\nwhile [ $# -gt 0 ]; do case $1 in --root) root=$2;; --out) out=$2;; esac; shift; done\n";
    fs::write(&python, format!("{read}{script}")).unwrap();
    fs::set_permissions(&python, fs::Permissions::from_mode(0o755)).unwrap();
    folder
}

/// Whether it worked, and everything that it printed.
fn aviato(folder: &Path, args: &[&str]) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_aviato"))
        .args(args)
        .current_dir(folder)
        .env("XDG_CONFIG_HOME", folder.join("settings"))
        .env_remove("AVIATO_GEMX")
        .output()
        .unwrap();
    let text = [out.stdout, out.stderr].map(|t| String::from_utf8(t).unwrap()).concat();
    (out.status.success(), text)
}

const WORKS: &str = "echo aviato:device:test card\necho noise\necho aviato:stage:Finding the person\n\
    [ -z \"$out\" ] && exit 0\necho run >> $root/runs\ncp $root/raw.json $out\n";
const VIDEO: [&str; 4] = ["video", "character.toml", "a.mp4", "punch.toml"];

#[test]
fn a_video_becomes_a_clip_that_keys_can_change() {
    let folder = setup(WORKS);
    let at = folder.path();
    let (ok, text) = aviato(at, &VIDEO);
    assert!(!ok && text.contains("GEM-X is not set up"), "{text}");
    assert_eq!(Project::open(at).unwrap().video_job("punch.toml").unwrap().state, VideoState::Failed);

    let (ok, text) = aviato(at, &["video", "check", "--gemx", "gemx"]);
    assert!(ok && text.contains("runs on: test card"), "{text}");
    let (ok, text) = aviato(at, &VIDEO);
    assert!(ok, "{text}");
    assert!(text.contains("Finding the person...") && !text.contains("noise"), "{text}");
    let job = Project::open(at).unwrap().video_job("punch.toml").unwrap();
    assert_eq!((job.state, job.error), (VideoState::Done, None));
    let motion = fs::read_to_string(at.join("motion/punch.json")).unwrap();
    assert!(motion.contains("\"file\":\"a.mp4\""), "the way to the video is kept inside the project");

    let clip = fs::read_to_string(at.join("punch.toml")).unwrap();
    assert!(clip.contains("recording = \"motion/punch.json\""), "{clip}");
    let changed = clip.replace("phase = \"start\"\n", "phase = \"start\"\n[key.set]\nhead = [0, 30, 0]\n");
    fs::write(at.join("punch.toml"), &changed).unwrap();
    let (ok, text) = aviato(at, &["pose", "character.toml", "punch.toml", "--frames", "0"]);
    assert!(ok && text.contains("head = [0.0, 30.0, 0.0]"), "{text}");

    // Another way to clean it neither runs the model again nor touches the keys.
    let (ok, text) = aviato(at, &[&VIDEO[..], &["--turn", "90"]].concat());
    assert!(ok && text.contains("did not have to run again"), "{text}");
    assert_eq!(fs::read_to_string(at.join("gemx/runs")).unwrap(), "run\n");
    assert_eq!(fs::read_to_string(at.join("punch.toml")).unwrap(), changed);
    assert_ne!(fs::read_to_string(at.join("motion/punch.json")).unwrap(), motion);

    // Versions of the clip lie deeper and still find the motion.
    let project = Project::open(at).unwrap();
    let number = project.record("punch.toml", aviato_project::Author::Agent, "").unwrap();
    let version = project.version_path("punch.toml", number).unwrap();
    let (ok, text) = aviato(at, &["look", "character.toml", version.to_str().unwrap(), "look.png"]);
    assert!(ok && at.join("look.png").exists(), "{text}");
}

#[test]
fn failures_say_what_to_do() {
    let folder = setup("echo 'Traceback' >&2; echo 'torch.OutOfMemoryError: CUDA out of memory' >&2; exit 1\n");
    let at = folder.path();
    let named = |clip: &'static str| ["video", "character.toml", "a.mp4", clip, "--gemx", "gemx"];
    let (ok, text) = aviato(at, &named("punch.toml"));
    assert!(!ok && text.contains("ran out of memory"), "{text}");
    assert!(!at.join("punch.toml").exists() && !at.join("motion").exists());
    let (_, text) = aviato(at, &named("character.toml"));
    assert!(text.contains("beside the character"), "{text}");
    fs::copy(Path::new(EXAMPLE).join("idle.toml"), at.join("idle.toml")).unwrap();
    let (_, text) = aviato(at, &named("idle.toml"));
    assert!(text.contains("choose another name"), "{text}");
    let (_, text) = aviato(at, &["video", "character.toml", "b.mp4", "punch.toml", "--gemx", "gemx"]);
    assert!(text.contains("there is no video b.mp4"), "{text}");
}

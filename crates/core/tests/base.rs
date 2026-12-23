//! Recorded motion under a clip. The recordings are made from clips of the knight, so what must come
//! back is known.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use aviato_core::base::{FORMAT, REQUIRED, Recording};
use aviato_core::{Bone, Character, Clip, Motion, Rig, Side, check, solve};
use glam::{DQuat, DVec3};

fn example(file: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/knight").join(file)
}

fn knight() -> Rig {
    Character::load(&example("character.toml")).unwrap().1
}

/// Films a clip: the same motion on a body `size` times as large.
fn film(clip: &Clip, rig: &Rig, size: f64) -> Recording {
    let gltf = |v: DVec3| [v.x * size, v.z * size, -v.y * size];
    let bones: Vec<Bone> = REQUIRED.iter().map(|n| Bone::named(n).unwrap()).collect();
    let frames = solve(clip, rig).frames;
    Recording {
        format: FORMAT.into(),
        fps: clip.fps,
        made_by: "test".into(),
        video: None,
        bones: REQUIRED.map(String::from).to_vec(),
        rest: bones.iter().map(|b| gltf(rig.joints[b])).collect(),
        positions: frames.iter().map(|f| bones.iter().map(|b| gltf(f.bones[b].position)).collect()).collect(),
        turns: frames
            .iter()
            .map(|f| {
                let turn = |b: &Bone| {
                    let q = DQuat::from_mat3(&f.bones[b].turn);
                    [q.x, q.z, -q.y, q.w]
                };
                bones.iter().map(turn).collect()
            })
            .collect(),
        contacts: BTreeMap::new(),
        legs_seen: 1.0,
    }
}

/// A clip on top of a recording, both in a folder of their own.
fn clip(recording: &Recording, rig: &Rig, text: &str) -> Clip {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("take.json"), serde_json::to_string(recording).unwrap()).unwrap();
    // As deep as Aviato keeps versions.
    let deep = folder.path().join(".aviato/history/take");
    std::fs::create_dir_all(&deep).unwrap();
    std::fs::write(deep.join("1.toml"), text).unwrap();
    Clip::load(&deep.join("1.toml"), rig).unwrap()
}

fn furthest(a: &Motion, b: &Motion, frame: usize, bones: &[Bone]) -> f64 {
    let place = |m: &Motion, bone| m.frames[frame].bones[bone].position;
    bones.iter().map(|bone| place(a, bone).distance(place(b, bone))).fold(0.0, f64::max)
}

const PLAIN: &str = "[base]\nrecording = 'take.json'\n[[key]]\nframe = 0\nphase = 'start'\n";

#[test]
fn a_recording_comes_back_on_a_body_of_another_size() {
    let rig = knight();
    for name in ["attack", "hit", "jump", "idle", "run", "death"] {
        let source = Clip::load(&example(&format!("{name}.toml")), &rig).unwrap();
        let (frames, fps) = (source.frames, source.fps);
        let taken =
            clip(&film(&source, &rig, 1.7), &rig, &format!("name = 'take'\nframes = {frames}\nfps = {fps}\n{PLAIN}"));
        let (wanted, got) = (solve(&source, &rig), solve(&taken, &rig));
        for frame in 0..=frames {
            let off = furthest(&wanted, &got, frame, &Bone::biped());
            assert!(off < 0.012, "{name} frame {frame}: {off} away");
        }
    }
}

#[test]
fn a_key_changes_its_channel_and_fades_out() {
    let rig = knight();
    let source = Clip::load(&example("attack.toml"), &rig).unwrap();
    let take = film(&source, &rig, 1.0);
    let head = "name = 'take'\nframes = 26\nfps = 24\n";
    let plain = solve(&clip(&take, &rig, &format!("{head}{PLAIN}")), &rig);
    let changed = solve(
        &clip(
            &take,
            &rig,
            &format!("{head}{PLAIN}[[key]]\nframe = 12\n[key.set]\narm_l = [1, 0, 0]\nreach_l = 0.99\n"),
        ),
        &rig,
    );
    let left = [Bone::Hand(Side::Left)];
    let rest = [Bone::Hand(Side::Right), Bone::Head, Bone::Foot(Side::Left)];
    let frame = &changed.frames[12];
    let shoulder = &frame.bones[&Bone::UpperArm(Side::Left)];
    let arm = frame.bones[&Bone::Chest].turn.transpose() * (frame.bones[&left[0]].position - shoulder.position);
    assert!(arm.normalize().dot(DVec3::X) > 0.999, "the pose is exactly as written: {arm}");
    for at in [0, 8, 16, 26] {
        assert!(furthest(&plain, &changed, at, &left) < 1e-9, "frame {at} is as recorded");
    }
    assert!(furthest(&plain, &changed, 10, &left) > 0.02);
    for at in 0..=26 {
        assert!(furthest(&plain, &changed, at, &rest) < 1e-9);
    }
}

#[test]
fn slow_motion_plays_at_real_speed() {
    let rig = knight();
    let source = Clip::load(&example("attack.toml"), &rig).unwrap();
    let take = film(&source, &rig, 1.0);
    let text = "name = 'take'\nframes = 10\nfps = 24\n[base]\nrecording = 'take.json'\nfrom = 4\nspeed = 2\n[[key]]\nframe = 0\n";
    let (whole, fast) = (solve(&source, &rig), solve(&clip(&take, &rig, text), &rig));
    for (at, from) in [(0, 4), (4, 12), (10, 24)] {
        let place = |m: &Motion, f: usize| m.frames[f].bones[&Bone::Hand(Side::Right)].position;
        assert!(place(&fast, at).distance(place(&whole, from)) < 0.012);
    }
}

#[test]
fn a_loop_closes_and_stays_in_place() {
    let rig = knight();
    let walk = Clip::parse(
        "name = 'walk'\nframes = 20\n[[key]]\nframe = 0\n[key.set]\nhips = [0, 0, -0.05]\nchest = [0, 0, 0]\n\
         [[key]]\nframe = 20\n[key.set]\nhips = [0, 0.1, -0.05]\nchest = [4, 6, 0]\n",
    )
    .unwrap();
    let taken = clip(
        &film(&walk, &rig, 1.0),
        &rig,
        &format!("name = 'take'\nframes = 20\nloop = true\nin_place = true\n{PLAIN}"),
    );
    let motion = solve(&taken, &rig);
    for bone in Bone::biped() {
        let place = |f: usize| motion.frames[f].bones[&bone].position;
        assert!(place(0).distance(place(20)) < 1e-9, "{}", bone.name());
    }
    assert!(check(&taken, &rig, &motion).checks.len() > 5);
}

#[test]
fn mistakes_are_explained() {
    let rig = knight();
    let source = Clip::load(&example("attack.toml"), &rig).unwrap();
    let good = film(&source, &rig, 1.0);
    let error = |change: &dyn Fn(&mut Recording)| {
        let mut bad = good.clone();
        change(&mut bad);
        bad.validate().unwrap_err().to_string()
    };
    assert!(error(&|r| r.format = "x".into()).contains("aviato-recording-1"));
    assert!(error(&|r| r.bones[2] = "belly".into()).contains("no bone \"chest\""));
    assert!(error(&|r| r.positions[3][0][1] = f64::NAN).contains("broken"));
    assert!(error(&|r| r.turns.truncate(3)).contains("as many turns"));
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("a.toml");
    std::fs::write(&path, format!("name = 'a'\nframes = 5\n{PLAIN}")).unwrap();
    assert!(Clip::load(&path, &rig).unwrap_err().to_string().contains("no recording take.json"));
}

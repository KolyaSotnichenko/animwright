//! A clip taken to a body of another size.

use std::path::{Path, PathBuf};

use animwright_core::carry::carry;
use animwright_core::{Bone, Character, Clip, Rig, check, solve};

fn example(file: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/knight").join(file)
}

/// The knight, that many times larger.
fn knight(scale: f64) -> Rig {
    let character = Character::read(&example("character.toml")).unwrap();
    let bytes = std::fs::read(example("Knight.glb")).unwrap();
    Rig::from_glb(&bytes, &Character { scale: Some(scale), ..character }).unwrap()
}

#[test]
fn a_giant_moves_like_the_knight() {
    let (small, large) = (knight(1.0), knight(3.0));
    for name in ["attack", "run", "jump", "death"] {
        let text = std::fs::read_to_string(example(&format!("{name}.toml"))).unwrap();
        let clip = Clip::parse(&carry(&text, &small, &large).unwrap()).unwrap();
        let motion = solve(&clip, &large);
        let before = solve(&Clip::parse(&text).unwrap(), &small);
        let report = check(&clip, &large, &motion);
        assert!(report.passed(), "{name}: {:?}", report.issues().collect::<Vec<_>>());
        for (a, b) in before.frames.iter().zip(&motion.frames) {
            // The cape is not posed. It may fall into other folds after the smallest difference.
            for (bone, place) in a.bones.iter().filter(|(b, _)| !matches!(b, Bone::Part(_))) {
                let off = (place.position * 3.0).distance(b.bones[bone].position);
                assert!(off < 0.01, "{name}, {bone:?}: {off} away");
            }
        }
    }
}

#[test]
fn only_distances_change_and_comments_stay() {
    let text = "name = \"step\" # mine\nframes = 4\n[require]\nmax_foot_slide = 0.02\n[pose.a]\nhips = [0, 0.01, -0.02] # low\nspine = [10.0, 0.0, 0.0]\nreach_r = 0.5\n\
                [[key]]\nframe = 0\npose = \"a\"\n[key.set]\nfoot_l = [0.0, 0.01, 0.0]\n\
                [[vary]]\nname = \"low\"\nchange = \"add\"\nrange = [-0.01, 0.02]\nkeys = [0]\nchannels = [\"hips.up\"]\n\
                [[vary]]\nname = \"lean\"\nchange = \"add\"\nrange = [-5, 5]\nkeys = [0]\nchannels = [\"spine.pitch\"]\n";
    let out = carry(text, &knight(1.0), &knight(2.0)).unwrap();
    for line in [
        "name = \"step\" # mine",
        "max_foot_slide = 0.04",
        "hips = [0.0, 0.02, -0.04] # low",
        "spine = [10.0, 0.0, 0.0]",
        "reach_r = 0.5",
        "foot_l = [0.0, 0.02, 0.0]",
        "range = [-0.02, 0.04]",
        "range = [-5, 5]",
    ] {
        assert!(out.contains(line), "no `{line}` in:\n{out}");
    }
}

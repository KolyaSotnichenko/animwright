//! The five clips of the first trial, solved by the prototype
//! script. The engine must place every joint where the script did.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use animwright_core::vary::difference;
use animwright_core::{Bone, Character, Clip, Rig, Search, Side, check, own_pose, search, solve, upright};
use glam::DVec3;

fn example(file: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/knight").join(file)
}

fn knight() -> Rig {
    Character::load(&example("character.toml")).unwrap().1
}

fn read(text: &str) -> animwright_core::Result<Clip> {
    let clip = Clip::parse(text)?;
    clip.fits(&knight()).map(|()| clip)
}

/// The clips as they were in the trial. The ones in `examples` have moved on.
fn trial(name: &str) -> Clip {
    Clip::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/trial/{name}.toml")), &knight()).unwrap()
}

#[test]
fn joints_match_the_trial() {
    let rig = knight();
    let expected: HashMap<String, HashMap<usize, HashMap<String, DVec3>>> =
        serde_json::from_str(include_str!("trial/joints.json")).unwrap();
    for (name, frames) in expected {
        let motion = solve(&trial(&name), &rig);
        for (frame, bones) in frames {
            for bone in Bone::biped() {
                let got = motion.frames[frame].bones[&bone].position;
                let off = got.distance(bones[&bone.name()]);
                assert!(off < 1e-3, "{name} frame {frame} {}: {off} away", bone.name());
            }
        }
    }
}

#[test]
fn loops_close() {
    let rig = knight();
    for name in ["idle", "run"] {
        let motion = solve(&Clip::load(&example(&format!("{name}.toml")), &rig).unwrap(), &rig);
        let (first, last) = (&motion.frames[0], motion.frames.last().unwrap());
        for bone in Bone::biped() {
            assert!(first.bones[&bone].position.distance(last.bones[&bone].position) < 1e-9);
        }
    }
}

const STANDING: &str = r#"
name = "test"
frames = 20
[pose.stand]
hips = [0, 0, -0.05]
"#;

fn issues(keys: &str) -> Vec<(String, usize, usize)> {
    let rig = knight();
    let clip = Clip::parse(&format!("{STANDING}{keys}")).unwrap();
    let report = check(&clip, &rig, &solve(&clip, &rig));
    report.issues().map(|i| (i.what.clone(), *i.frames.start(), *i.frames.end())).collect()
}

#[test]
fn standing_still_has_no_issues() {
    assert_eq!(issues("[[key]]\nframe = 0\npose = \"stand\""), []);
}

#[test]
fn a_sliding_foot_is_found_with_its_frames() {
    let found = issues(
        "[[key]]\nframe = 0\npose = \"stand\"\n[key.set]\nfoot_l = [0, 0, 0]\n\
         [[key]]\nframe = 20\n[key.set]\nfoot_l = [0, 0.1, 0]",
    );
    assert_eq!(found, [("foot_l slides on the ground".to_owned(), 0, 20)]);
}

#[test]
fn a_target_out_of_reach_is_found() {
    let found = issues("[[key]]\nframe = 0\npose = \"stand\"\n[key.set]\nfoot_r = [0, 0.6, 0]");
    assert!(found.iter().any(|i| i.0 == "foot_r target is out of reach"), "{found:?}");
}

#[test]
fn hips_in_the_floor_are_found() {
    let found = issues("[[key]]\nframe = 0\n[key.set]\nhips = [0, 0, -0.4]");
    assert!(found.iter().any(|i| i.0 == "hips is below the ground"), "{found:?}");
}

#[test]
fn a_strike_at_the_wrong_frame_is_found() {
    let text = std::fs::read_to_string(example("attack.toml")).unwrap().replace("hit_frame = 12", "hit_frame = 16");
    let (clip, rig) = (Clip::parse(&text).unwrap(), knight());
    let report = check(&clip, &rig, &solve(&clip, &rig));
    assert!(report.issues().any(|i| i.what == "the strike is at frame 11, not 16"), "{:?}", report.checks);
}

#[test]
fn mistakes_in_a_clip_are_explained() {
    let error = |keys: &str| read(&format!("{STANDING}{keys}")).unwrap_err().to_string();
    assert!(error("[[key]]\nframe = 0\npose = \"stnd\"").contains("no pose \"stnd\", there are: stand"));
    assert!(error("[[key]]\nframe = 0\n[key.set]\nelbow = [0, 0, 0]").contains("unknown channel \"elbow\""));
    assert!(error("[[key]]\nframe = 0\n[key.set]\nhips = [0, 0]").contains("hips needs 3 finite number(s)"));
    assert!(error("[[key]]\nframe = 25").contains("outside the clip"));
    assert!(error("[[key]]\nframe = 5\n[[key]]\nframe = 5").contains("must come after"));
}

#[test]
fn every_example_passes_its_checks() {
    let rig = knight();
    for name in ["idle", "run", "attack", "hit", "death", "jump"] {
        let clip = Clip::load(&example(&format!("{name}.toml")), &rig).unwrap();
        let report = check(&clip, &rig, &solve(&clip, &rig));
        assert!(report.passed(), "{name}: {:?}", report.issues().collect::<Vec<_>>());
    }
}

#[test]
fn variants_pass_differ_and_repeat() {
    let rig = knight();
    let clip = Clip::load(&example("attack.toml"), &rig).unwrap();
    let run = |seed| search(&clip, &rig, 80, 4, seed).unwrap();
    let (first, again, other) = (run(1), run(1), run(2));
    assert_eq!(first.best.len(), 4);
    assert!(first.best.iter().all(|v| v.report.passed()));
    let values = |s: &Search| s.best.iter().map(|v| v.values.clone()).collect::<Vec<_>>();
    assert_eq!(values(&first), values(&again));
    assert_ne!(values(&first), values(&other));
    for (i, a) in first.best.iter().enumerate() {
        for b in &first.best[i + 1..] {
            assert!(difference(&a.motion, &b.motion) > 0.005);
        }
        // What is written to disk is the variant that was measured.
        let read = Clip::parse(&a.clip.to_toml().unwrap()).unwrap();
        assert!(difference(&a.motion, &solve(&read, &rig)) < 1e-9);
    }
}

#[test]
fn a_pose_that_leaves_out_the_feet_stands_on_the_ground() {
    let clip = Clip::parse(
        "name = 'hop'\nframes = 10\n[pose.stand]\nhips = [0, 0, -0.04]\n\
         [pose.air]\nhips = [0, 0, 0.4]\nfoot_r = [0, 0, 0.4]\nfoot_l = [0, 0, 0.4]\n\
         [[key]]\nframe = 0\npose = 'stand'\n[[key]]\nframe = 5\npose = 'air'\n[[key]]\nframe = 10\npose = 'stand'",
    )
    .unwrap();
    assert_eq!(
        clip.channel_keys(knight().channel("foot_r").unwrap()).into_iter().map(|(f, v, _)| (f, v)).collect::<Vec<_>>(),
        [(0.0, vec![0.0; 3]), (5.0, vec![0.0, 0.0, 0.4]), (10.0, vec![0.0; 3])]
    );
}

#[test]
fn a_foot_can_strike_and_a_weak_kick_is_found() {
    let rig = knight();
    let kick = |reach: f64, hit_with: &str| {
        let clip = read(&format!(
            "name = 'kick'\nframes = 24\nfps = 24\n[require]\nhit_frame = 12\nhit_with = '{hit_with}'\nmax_reach_miss = 1\n\
             [pose.stand]\nhips = [0, 0, -0.05]\n[pose.lift]\nfoot_r = [0, 0.05, 0.25]\n[pose.kick]\nfoot_r = [0, {reach}, 0.3]\n\
             [[key]]\nframe = 0\npose = 'stand'\n[[key]]\nframe = 6\npose = 'lift'\n[[key]]\nframe = 10\npose = 'lift'\n\
             [[key]]\nframe = 13\npose = 'kick'\n[[key]]\nframe = 24\npose = 'stand'"
        ))?;
        Ok::<_, animwright_core::Error>(check(&clip, &rig, &solve(&clip, &rig)))
    };
    let strong = kick(0.4, "foot_r").unwrap();
    assert!(strong.passed(), "{:?}", strong.issues().collect::<Vec<_>>());
    assert!(!kick(0.12, "foot_r").unwrap().passed());
    assert!(kick(0.4, "tail").unwrap_err().to_string().contains("foot_r"));
}

#[test]
fn the_pose_of_the_model_can_be_written_as_channels() {
    let mut rig = knight();
    // An arm sculpted with the hand held up.
    let shoulder = rig.joints[&Bone::UpperArm(Side::Left)];
    rig.joints.insert(Bone::LowerArm(Side::Left), shoulder + DVec3::new(0.1, 0.03, -0.12));
    rig.joints.insert(Bone::Hand(Side::Left), shoulder + DVec3::new(0.2, -0.12, 0.02));
    let straight = upright(&rig);
    let highest = straight.highest;
    assert_eq!(straight.roll, 0.0, "the knight stands straight");
    let line = |(name, v): (String, Vec<f64>)| format!("{name} = {v:?}\n");
    let arms: String = own_pose(&rig).into_iter().map(line).collect();
    let still = Clip::parse(&format!("name = \"still\"\nframes = 2\n[[key]]\nframe = 0\n[key.set]\n{arms}")).unwrap();
    let frame = &solve(&still, &rig).frames[0];
    for bone in Side::BOTH.into_iter().flat_map(|s| [Bone::LowerArm(s), Bone::Hand(s)]) {
        let off = frame.bones[&bone].position.distance(rig.joints[&bone]);
        assert!(off < 0.02 * rig.height, "{} is {off} away", bone.name());
    }

    let feet: String = straight.feet.into_iter().map(line).collect();
    let text = format!("name = \"up\"\nframes = 2\n[[key]]\nframe = 0\n[key.set]\nhips = [0, 0, {highest}]\n{feet}");
    let up = Clip::parse(&text).unwrap();
    let report = check(&up, &rig, &solve(&up, &rig));
    let least = report.knees.iter().flatten().map(|k| k.0).fold(f64::INFINITY, f64::min);
    assert!(least < 15.0, "a leg should be nearly straight, not bent by {least}");
}

#[test]
fn hips_that_lean_in_the_model_are_found() {
    let mut rig = knight();
    // The weight is on the left leg. The right one is bent out to the side.
    let knee = rig.joints[&Bone::LowerLeg(Side::Right)];
    let hips = rig.joints[&Bone::Hips];
    rig.joints.insert(Bone::LowerLeg(Side::Right), knee - DVec3::X * 0.1 * hips.z);
    let straight = upright(&rig);
    assert!(straight.roll > 1.0, "{}", straight.roll);
    let text: String = straight.feet.iter().map(|(name, v)| format!("{name} = {v:?}\n")).collect();
    let text = format!(
        "name = \"up\"\nframes = 2\n[[key]]\nframe = 0\n[key.set]\nhips = [0, 0, {}]\nhips_turn = [0, 0, {}]\n{text}",
        straight.highest, straight.roll
    );
    let up = Clip::parse(&text).unwrap();
    let report = check(&up, &rig, &solve(&up, &rig));
    assert!(report.knees.iter().flatten().all(|k| k.1 < 15.0), "{:?}", report.knees);
}

//! Fingers, face and cloth, on a person who has all three.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use animwright_core::check::Kind;
use animwright_core::export::Exporter;
use animwright_core::rig::{RigBone, Side};
use animwright_core::{Bone, Character, Clip, Motion, Rig, check, solve};
use glam::DVec3;

fn example(file: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples").join(file)
}

fn human() -> &'static (Character, Rig) {
    static HUMAN: OnceLock<(Character, Rig)> = OnceLock::new();
    HUMAN.get_or_init(|| Character::load(&example("human/character.toml")).unwrap())
}

/// A clip that holds one pose.
fn held(rig: &Rig, pose: &str) -> (Clip, Motion) {
    let clip = Clip::parse(&format!("name = \"t\"\nframes = 4\n[[key]]\nframe = 0\n[key.set]\n{pose}\n")).unwrap();
    clip.fits(rig).unwrap();
    let motion = solve(&clip, rig);
    (clip, motion)
}

fn named<'a>(rig: &'a Rig, name: &str) -> &'a RigBone {
    rig.bones.iter().find(|b| b.name == name).unwrap_or_else(|| panic!("no {name}"))
}

/// How far the last bone of a finger is from the wrist.
fn reach(rig: &Rig, motion: &Motion, finger: &str) -> f64 {
    let bones = &motion.frames[0].bones;
    bones[&named(rig, finger).bone].position.distance(bones[&Bone::Hand(Side::Left)].position)
}

fn shape(rig: &Rig, motion: &Motion, frame: usize, name: &str) -> f64 {
    motion.frames[frame].shapes[rig.mesh.shapes.iter().position(|s| s.name == name).unwrap()]
}

#[test]
fn a_pointing_hand_closes_the_other_fingers() {
    let rig = &human().1;
    let (_, open) = held(rig, "fingers_l = [0, 0, 0, 0, 0]");
    let (clip, points) = held(rig, "fingers_l = [0, 1, 1, 1, 0]");
    assert!((reach(rig, &open, "index_3_l") - reach(rig, &points, "index_3_l")).abs() < 1e-6);
    for finger in ["middle_3_l", "ring_3_l", "pinky_3_l"] {
        assert!(reach(rig, &points, finger) < reach(rig, &open, finger) * 0.75, "{finger}");
    }
    assert!(check(&clip, rig, &points).passed());
    let (clip, broken) = held(rig, "fingers_l = [0, 1.6, 1, 1, 0]");
    assert!(check(&clip, rig, &broken).issues().any(|i| i.kind == Kind::Fingers));
}

#[test]
fn the_hand_closes_around_the_weapon_by_itself() {
    let rig = &human().1;
    let far = |pose: &str| {
        let (_, motion) = held(rig, pose);
        let bones = &motion.frames[0].bones;
        let weapon = rig.weapon.as_ref().unwrap();
        let hand = bones[&Bone::Hand(Side::Right)];
        let at = |p: DVec3| hand.position + hand.turn * (p - rig.joints[&Bone::Hand(Side::Right)]);
        let (grip, way) = (at(weapon.grip), (at(weapon.tip) - at(weapon.grip)).normalize());
        (bones[&named(rig, "middle_3_r").bone].position - grip).reject_from_normalized(way).length()
    };
    let (holds, open) = (far(""), far("grip_r = 0\nfingers_r = [0, 0, 0, 0, 0]"));
    assert!(holds < 0.045 && open > holds * 1.8, "{holds} {open}");
}

#[test]
fn channels_of_the_face_become_shapes() {
    let rig = &human().1;
    let (_, m) = held(rig, "blink = [1, 0]\nsquint = 0.5\nsmile = [0.5, 0.5]\nbrows = [-1, 0]");
    assert_eq!(shape(rig, &m, 0, "eyeBlinkLeft"), 1.0);
    assert_eq!(shape(rig, &m, 0, "eyeBlinkRight"), 0.0);
    // The shut eye has nothing left to narrow.
    assert_eq!(shape(rig, &m, 0, "eyeSquintLeft"), 0.0);
    assert_eq!(shape(rig, &m, 0, "eyeSquintRight"), 0.5);
    assert_eq!(shape(rig, &m, 0, "mouthSmileLeft"), 0.5);
    assert_eq!(shape(rig, &m, 0, "browDownLeft"), 1.0);
    let (clip, m) = held(rig, "eyes = [0, 60]");
    assert!(check(&clip, rig, &m).issues().any(|i| i.kind == Kind::Face));
}

#[test]
fn words_open_the_mouth() {
    let rig = &human().1;
    let text = "name = \"t\"\nframes = 40\n[[key]]\nframe = 0\n[[say]]\nfrom = 10\nto = 30\ntext = \"Mama\"\n";
    let motion = solve(&Clip::parse(text).unwrap(), rig);
    let jaw = |f: usize| shape(rig, &motion, f, "jawOpen");
    assert_eq!((jaw(0), jaw(40)), (0.0, 0.0));
    assert!((10..30).any(|f| jaw(f) > 0.4) && (12..28).any(|f| jaw(f) < 0.1));
}

#[test]
fn wind_lifts_the_cloth() {
    let rig = &human().1;
    let hem: Vec<Bone> =
        rig.bones.iter().filter(|b| b.name.starts_with("tunic_") && b.name.ends_with("_5")).map(|b| b.bone).collect();
    let ends = |pose: &str| -> Vec<DVec3> {
        let motion = held(rig, pose).1;
        hem.iter().map(|b| motion.frames[4].bones[b].position).collect()
    };
    let (still, blown) = (ends(""), ends("wind = [15, 0, 0]"));
    let moved = blown.iter().zip(&still).map(|(a, b)| a.x - b.x).fold(0.0, f64::max);
    assert!(moved > 0.03, "{moved}");
    // The same clip always gives the same cloth.
    assert_eq!(blown, ends("wind = [15, 0, 0]"));
}

#[test]
fn every_example_of_the_person_passes() {
    let rig = &human().1;
    for name in ["run", "talk"] {
        let clip = Clip::load(&example(&format!("human/{name}.toml")), rig).unwrap();
        let motion = solve(&clip, rig);
        let report = check(&clip, rig, &motion);
        let issues: Vec<_> = report.issues().map(|i| &i.what).collect();
        assert!(issues.is_empty(), "{name}: {issues:?}");
    }
}

/// Changes the text part of a GLB.
fn edited(bytes: &[u8], change: impl Fn(String) -> String) -> Vec<u8> {
    let glb = gltf::Glb::from_slice(bytes).unwrap();
    let json = change(String::from_utf8(glb.json.to_vec()).unwrap());
    gltf::Glb { json: json.into_bytes().into(), ..glb }.to_vec().unwrap()
}

#[test]
fn a_mitten_closes_as_one() {
    let (character, _) = human();
    let model = std::fs::read(&character.model).unwrap();
    let mitten = edited(&model, |mut text| {
        for s in ["l", "r"] {
            for finger in ["index", "middle", "ring", "pinky"] {
                for i in 1..=3 {
                    let new =
                        if (finger, i) == ("middle", 1) { format!("Fingers_{s}") } else { format!("x{finger}{i}{s}") };
                    text = text.replace(&format!("\"{finger}_0{i}_{s}\""), &format!("\"{new}\""));
                }
            }
        }
        text
    });
    let rig = Rig::from_glb(&mitten, character).unwrap();
    let bone = rig.bones.iter().find(|b| b.node.as_deref() == Some("Fingers_l")).expect("the mitten is found").bone;
    let turned = |pose: &str| {
        let frame = &held(&rig, pose).1.frames[0];
        (frame.bones[&Bone::Hand(Side::Left)].turn.transpose() * frame.bones[&bone].turn).to_cols_array()
    };
    assert_ne!(turned("fingers_l = [0, 0, 0, 0, 0]"), turned("fingers_l = [1, 1, 1, 1, 0]"));
}

#[test]
fn an_empty_right_hand_can_turn() {
    let (character, _) = human();
    let model = std::fs::read(&character.model).unwrap();
    let rig = Rig::from_glb(&model, &Character { weapon: None, ..character.clone() }).unwrap();
    let (_, m) = held(&rig, "hand_r = [0, 40, 0]\nfingers_r = [1, 1, 1, 1, 0]");
    let bones = &m.frames[0].bones;
    let turn = bones[&Bone::LowerArm(Side::Right)].turn.transpose() * bones[&Bone::Hand(Side::Right)].turn;
    assert!((glam::DQuat::from_mat3(&turn).to_axis_angle().1.to_degrees() - 40.0).abs() < 1e-6);
}

#[test]
fn bones_that_a_model_has_can_be_cloth() {
    // The exported person has the bones that the engine made for the tunic.
    let (character, rig) = human();
    let exporter = Exporter::new(&std::fs::read(&character.model).unwrap(), character).unwrap();
    let chains = rig.bones.iter().filter(|b| b.name.starts_with("tunic_") && b.name.ends_with("_1"));
    let mut again = character.clone();
    again.cloth[0].mesh = None;
    again.cloth[0].bones = chains.map(|b| b.name.clone()).collect();
    let rig = Rig::from_glb(&exporter.character(), &again).unwrap();
    let clip = Clip::load(&example("human/run.toml"), &rig).unwrap();
    let motion = solve(&clip, &rig);
    let report = check(&clip, &rig, &motion);
    assert!(report.issues().next().is_none(), "{:?}", report.issues().collect::<Vec<_>>());
    let hem = named(&rig, "tunic_1_4").bone;
    let moved = |f: usize| motion.frames[f].bones[&hem].position - motion.frames[f].bones[&Bone::Hips].position;
    assert!((1..16).any(|f| moved(f).distance(moved(0)) > 0.02));
}

/// The person with the bones of the tunic in the model, and those split into two cloths.
fn split_tunic(grown: bool) -> Rig {
    let (character, rig) = human();
    let exporter = Exporter::new(&std::fs::read(&character.model).unwrap(), character).unwrap();
    let chains = rig.bones.iter().filter(|b| b.name.starts_with("tunic_") && b.name.ends_with("_1"));
    let chains: Vec<String> = chains.map(|b| b.name.clone()).collect();
    let (one, other) = chains.split_at(chains.len() / 2);
    let mut again = character.clone();
    again.cloth[0].mesh = None;
    again.cloth[0].grown = grown;
    again.cloth.push(again.cloth[0].clone());
    again.cloth[0].bones = one.to_vec();
    again.cloth[1].bones = other.to_vec();
    again.cloth[1].name = "back".into();
    Rig::from_glb(&exporter.character(), &again).unwrap()
}

#[test]
fn one_cloth_can_grow_out_of_another() {
    // At the seam the skin of the first hangs on bones of the second, which is solved later.
    let rig = split_tunic(false);
    let clip = Clip::load(&example("human/run.toml"), &rig).unwrap();
    let motion = solve(&clip, &rig);
    check(&clip, &rig, &motion);
    assert!(motion.frames.iter().flat_map(|f| f.bones.values()).all(|b| b.position.is_finite()));
}

#[test]
fn what_has_grown_keeps_its_shape_until_the_body_moves() {
    let rig = split_tunic(true);
    let hem = named(&rig, "tunic_1_4").bone;
    let off = |motion: &Motion, f: usize| {
        let bones = &motion.frames[f].bones;
        let hips = &bones[&Bone::Hips];
        bones[&hem].position.distance(hips.position + hips.turn * (rig.joints[&hem] - rig.joints[&Bone::Hips]))
    };
    let still = held(&rig, "").1;
    assert!(off(&still, 4) < 1e-6, "{}", off(&still, 4));
    let run = solve(&Clip::load(&example("human/run.toml"), &rig).unwrap(), &rig);
    let most = (0..run.frames.len()).map(|f| off(&run, f)).fold(0.0, f64::max);
    assert!(most > 0.01, "{most}");
}

/// The knight with its cape, read as another kind of body.
fn knight_as(kind: animwright_core::rig::Kind) -> Rig {
    let character = Character::read(&example("knight/character.toml")).unwrap();
    let model = std::fs::read(example("knight/Knight.glb")).unwrap();
    let weapon = None;
    Rig::from_glb(&model, &Character { kind, weapon, ..character }).unwrap()
}

fn clip(rig: &Rig, keys: &[(usize, &str)]) -> (Clip, Motion) {
    let mut text = format!("name = \"t\"\nframes = {}\n", keys.last().unwrap().0);
    keys.iter().for_each(|(f, set)| text += &format!("[[key]]\nframe = {f}\n[key.set]\n{set}\n"));
    let clip = Clip::parse(&text).unwrap();
    clip.fits(rig).unwrap();
    let motion = solve(&clip, rig);
    (clip, motion)
}

fn cloth_issues(clip: &Clip, rig: &Rig, motion: &Motion) -> Vec<String> {
    check(clip, rig, motion).issues().filter(|i| i.kind == Kind::Cloth).map(|i| i.what.clone()).collect()
}

#[test]
fn a_creature_has_cloth_and_a_face() {
    let rig = knight_as(animwright_core::rig::Kind::Creature);
    let (clip_, motion) =
        clip(&rig, &[(0, "body_turn = [0, 0, 0]"), (12, "body_turn = [0, 70, 0]"), (24, "body_turn = [0, 0, 0]")]);
    assert_eq!(cloth_issues(&clip_, &rig, &motion), Vec::<String>::new());
    // The hem trails behind the turn of the body.
    let (hem, body) = (named(&rig, "cape_4_5"), rig.bones[0].bone);
    let seen = |f: usize| {
        let bones = &motion.frames[f].bones;
        bones[&body].turn.transpose() * (bones[&hem.bone].position - bones[&body].position)
    };
    let trails = (0..24).map(|f| seen(f).distance(seen(0))).fold(0.0, f64::max);
    assert!(trails > 0.05, "{trails}");

    let (character, _) = human();
    let model = std::fs::read(&character.model).unwrap();
    let creature = Character { kind: animwright_core::rig::Kind::Creature, weapon: None, ..character.clone() };
    let rig = Rig::from_glb(&model, &creature).unwrap();
    let (_, motion) = held(&rig, "blink = [1, 1]");
    assert_eq!(shape(&rig, &motion, 0, "eyeBlinkLeft"), 1.0);
}

#[test]
fn cloth_grows_with_what_carries_it() {
    let rig = knight_as(animwright_core::rig::Kind::Object);
    let (clip, motion) = clip(&rig, &[(0, "body_size = 0.5"), (20, "body_size = 1.0"), (40, "body_size = 1.0")]);
    assert_eq!(cloth_issues(&clip, &rig, &motion), Vec::<String>::new());
    let long = |f: usize| {
        let at = |name: &str| motion.frames[f].bones[&named(&rig, name).bone].position;
        at("cape_4_1").distance(at("cape_4_2")) + at("cape_4_2").distance(at("cape_4_3"))
    };
    assert!((long(0) / long(40) - 0.5).abs() < 0.08, "{} {}", long(0), long(40));
}

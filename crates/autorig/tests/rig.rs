//! Rigs the example knight as if it had no skeleton, and a creature made of boxes.

use std::path::{Path, PathBuf};

use animwright_autorig::{AutoRig, Kind, RigFile};
use animwright_core::{Bone, Character, Clip, check, solve};
use glam::DVec3;
use serde_json::json;

const KNIGHT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/knight");
const SPARE: [&str; 6] =
    ["1H_Sword_Offhand", "2H_Sword", "Badge_Shield", "Rectangle_Shield", "Round_Shield", "Spike_Shield"];

/// The knight with a rig file that ignores its own skeleton.
fn knight() -> (tempfile::TempDir, AutoRig) {
    let folder = tempfile::tempdir().unwrap();
    let model = folder.path().join("Knight.glb");
    std::fs::copy(Path::new(KNIGHT).join("Knight.glb"), &model).unwrap();
    let mut file = RigFile::new(&model).unwrap();
    file.replace_skeleton = true;
    file.hide = SPARE.map(String::from).into();
    file.rigid.insert("1H_Sword".into(), "hand_r".into());
    let path = RigFile::beside(&model);
    file.save(&path).unwrap();
    let mut rig = AutoRig::open(&path, Kind::Biped).unwrap();
    rig.guess().unwrap();
    (folder, rig)
}

#[test]
fn a_two_legged_model_can_be_animated_after_binding() {
    let (folder, rig) = knight();
    let bound = rig.bind(&|_| ()).unwrap();
    for weights in bound.weights.iter().flatten() {
        let sum: f32 = weights.iter().map(|w| w.1).sum();
        assert!((sum - 1.0).abs() < 1e-3, "{weights:?}");
        assert!(weights.iter().all(|w| (w.0 as usize) < bound.bones.len() && w.1 >= 0.0));
    }
    // The sole belongs to the foot, or it would swing into the ground with the shin.
    let calves: Vec<_> = (0..bound.bones.len()).filter(|i| bound.bones[*i].name.starts_with("calf")).collect();
    let low = rig.model.height * 0.01;
    let soles = rig.model.parts.iter().zip(&bound.weights).flat_map(|(p, w)| p.points.iter().zip(w));
    for (_, weights) in soles.filter(|(p, _)| p.y < low) {
        let shin: f32 = weights.iter().filter(|w| calves.contains(&(w.0 as usize))).map(|w| w.1).sum();
        assert!(shin < 0.35, "{weights:?}");
    }
    // The toes stay flat when the heel lifts, so the tip of the shoe is theirs.
    for side in ["l", "r"] {
        let toes = bound.bones.iter().position(|b| b.name == format!("ball_{side}")).unwrap();
        let points = rig.model.parts.iter().zip(&bound.weights).flat_map(|(p, w)| p.points.iter().zip(w));
        let own = points.filter(|(p, _)| p.y < low && (p.x > 0.0) == (side == "l"));
        let (_, tip) = own.max_by(|a, b| a.0.z.total_cmp(&b.0.z)).unwrap();
        let share: f32 = tip.iter().filter(|w| w.0 as usize == toes).map(|w| w.1).sum();
        assert!(share > 0.8, "{tip:?}");
    }
    let saved = rig.save(&bound).unwrap();
    assert!(saved.new_character);

    let text = std::fs::read_to_string(&saved.character).unwrap();
    std::fs::write(&saved.character, format!("weapon = \"1H_Sword\"\n{text}")).unwrap();
    let (_, new) = Character::load(&saved.character).unwrap();
    let (_, old) = Character::load(&Path::new(KNIGHT).join("character.toml")).unwrap();
    assert!(new.bones.iter().all(|b| b.node.is_some()), "a bone was not recognised");

    // The guess has to land near the joints that the artist placed.
    let height = |rig: &animwright_core::Rig| rig.mesh.vertices.iter().map(|v| v.position.z).fold(0.0, f64::max);
    let (new_height, old_height) = (height(&new), height(&old));
    // The artist's knight also has bones in its cape.
    for bone in old.bones.iter().filter(|b| Bone::biped().contains(&b.bone)) {
        let off = (new.joints[&bone.bone] / new_height).distance(old.joints[&bone.bone] / old_height);
        assert!(off < 0.12, "{} is off by {:.0}% of the height", bone.name, off * 100.0);
    }
    let length = |rig: &animwright_core::Rig| {
        let weapon = rig.weapon.as_ref().unwrap();
        weapon.tip.distance(weapon.grip)
    };
    assert!((length(&new) / new_height - length(&old) / old_height).abs() < 0.02);

    let clip = Clip::load(&Path::new(KNIGHT).join("idle.toml"), &new).unwrap();
    let report = check(&clip, &new, &solve(&clip, &new));
    assert!(report.fastest.is_some());
    assert!(folder.path().join("Knight-rigged.glb").exists());
}

#[test]
fn the_two_sides_mirror_and_a_moved_joint_is_kept() {
    let (_folder, mut rig) = knight();
    rig.file.joints.remove("lower_arm_r");
    rig.move_joint("lower_arm_l", Some(30.0), None, Some(45.0)).unwrap();
    let again = AutoRig::open(&rig.path, Kind::Biped).unwrap();
    let marks = again.marks().unwrap();
    let place = |name: &str| again.model.percent(marks.iter().find(|m| m.name == name).unwrap().at);
    let (left, right) = (place("lower_arm_l"), place("lower_arm_r"));
    assert!((left[0] - 30.0).abs() < 0.01 && (left[2] - 45.0).abs() < 0.01, "{left:?}");
    assert!((right[0] + 30.0).abs() < 0.01 && (right[2] - 45.0).abs() < 0.01, "{right:?}");
    assert!(rig.move_joint("tail", None, None, None).is_err());
}

#[test]
fn an_existing_character_file_and_the_original_are_left_alone() {
    let (folder, mut rig) = knight();
    let character = folder.path().join("character.toml");
    std::fs::write(&character, "model = \"other.glb\"\n").unwrap();
    let bound = rig.bind(&|_| ()).unwrap();
    assert!(!rig.save(&bound).unwrap().new_character);
    assert_eq!(std::fs::read_to_string(&character).unwrap(), "model = \"other.glb\"\n");
    rig.file.output = rig.file.model.clone();
    assert!(rig.save(&bound).is_err());
}

#[test]
fn mistakes_in_the_file_are_explained() {
    let (_folder, rig) = knight();
    let fails = |change: &dyn Fn(&mut RigFile)| {
        let mut file = rig.file.clone();
        change(&mut file);
        file.save(&rig.path).unwrap();
        match AutoRig::open(&rig.path, Kind::Biped).and_then(|r| r.bind(&|_| ())) {
            Ok(_) => panic!("this should not work"),
            Err(error) => format!("{error:#}"),
        }
    };
    assert!(fails(&|f| f.replace_skeleton = false).contains("replace_skeleton"));
    assert!(fails(&|f| f.hide.push("Stand".into())).contains("no node \"Stand\""));
    assert!(fails(&|f| drop(f.joints.remove("hips"))).contains("not marked yet: hips"));
    assert!(fails(&|f| f.joints.get_mut("hips").unwrap().up = f64::NAN).contains("hips"));
    assert!(fails(&|f| drop(f.rigid.insert("1H_Sword".into(), "paw".into()))).contains("not a joint"));
}

/// A GLB of closed boxes, each from one corner to the opposite one.
fn boxes(path: &Path, list: &[[DVec3; 2]]) {
    let (mut points, mut index) = (Vec::<f32>::new(), Vec::<u32>::new());
    for [low, high] in list {
        let start = points.len() as u32 / 3;
        for corner in 0..8 {
            for axis in 0..3 {
                points.push(if corner >> axis & 1 == 1 { high[axis] } else { low[axis] } as f32);
            }
        }
        for face in [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]] {
            index.extend([face[0], face[1], face[2], face[0], face[2], face[3]].map(|i| start + i));
        }
    }
    let mut data: Vec<u8> = points.iter().flat_map(|v| v.to_le_bytes()).collect();
    let split = data.len();
    data.extend(index.iter().flat_map(|v| v.to_le_bytes()));
    let mut text = json!({
        "asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0]}], "nodes": [{"name": "Body", "mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "indices": 1}]}],
        "buffers": [{"byteLength": data.len()}],
        "bufferViews": [{"buffer": 0, "byteLength": split},
                        {"buffer": 0, "byteOffset": split, "byteLength": data.len() - split}],
        "accessors": [{"bufferView": 0, "componentType": 5126, "count": points.len() / 3, "type": "VEC3",
                       "min": [-9, -9, -9], "max": [9, 9, 9]},
                      {"bufferView": 1, "componentType": 5125, "count": index.len(), "type": "SCALAR"}]
    })
    .to_string();
    while !text.len().is_multiple_of(4) {
        text.push(' ');
    }
    let mut out = b"glTF".to_vec();
    out.extend([2, (28 + text.len() + data.len()) as u32, text.len() as u32].iter().flat_map(|v| v.to_le_bytes()));
    out.extend(b"JSON");
    out.extend(text.as_bytes());
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(b"BIN\0");
    out.extend(data);
    std::fs::write(path, out).unwrap();
}

fn creature(folder: &Path) -> PathBuf {
    let mut list = vec![[DVec3::new(-0.2, 0.5, -0.6), DVec3::new(0.2, 0.9, 0.6)]];
    for side in [-0.13, 0.13] {
        for along in [-0.5, 0.5] {
            list.push([DVec3::new(side - 0.06, 0.0, along - 0.06), DVec3::new(side + 0.06, 0.55, along + 0.06)]);
        }
    }
    list.push([DVec3::new(-0.12, 0.7, 0.55), DVec3::new(0.12, 1.0, 0.95)]);
    let model = folder.join("beast.glb");
    boxes(&model, &list);
    model
}

#[test]
fn a_creature_gets_the_joints_and_parts_of_its_file() {
    let folder = tempfile::tempdir().unwrap();
    let model = creature(folder.path());
    let empty = AutoRig::open(&model, Kind::Creature).unwrap();
    assert!(empty.marks().unwrap().is_empty());
    assert!(empty.bind(&|_| ()).is_err());

    let mut text = std::fs::read_to_string(&empty.path).unwrap();
    let mut joint = |name: &str, parent: &str, [left, up, forward]: [f64; 3]| {
        text.push_str(&format!("\n[joints.{name}]\nleft = {left:?}\nup = {up:?}\nforward = {forward:?}\n"));
        if !parent.is_empty() {
            text.push_str(&format!("parent = \"{parent}\"\n"));
        }
    };
    // The body is centred on its own box, from 0.6 behind to 0.95 ahead.
    let ahead = -17.5;
    joint("pelvis", "", [0.0, 70.0, ahead - 40.0]);
    joint("spine_1", "pelvis", [0.0, 70.0, ahead]);
    joint("head_1", "spine_1", [0.0, 82.0, ahead + 60.0]);
    for (name, parent, along) in [("leg_back_l", "pelvis", -50.0), ("leg_front_l", "spine_1", 50.0)] {
        joint(&format!("{name}_1"), parent, [13.0, 55.0, ahead + along]);
        joint(&format!("{name}_2"), &format!("{name}_1"), [13.0, 28.0, ahead + along]);
        joint(&format!("{name}_3"), &format!("{name}_2"), [13.0, 4.0, ahead + along]);
    }
    text.push_str("\n[[part]]\nname = \"leg_back_l\"\nkind = \"leg\"\nbones = [\"leg_back_l_1\", \"leg_back_l_2\", \"leg_back_l_3\"]\n");
    std::fs::write(&empty.path, text.replace("[joints]\n", "")).unwrap();

    let rig = AutoRig::open(&model, Kind::Creature).unwrap();
    let doubts: Vec<_> =
        rig.marks().unwrap().into_iter().filter(|m| !m.doubts.is_empty()).map(|m| (m.name, m.doubts)).collect();
    assert!(doubts.is_empty(), "{doubts:?}");
    let bound = rig.bind(&|_| ()).unwrap();
    let parent = |name: &str| {
        let bone = bound.bones.iter().find(|b| b.name == name).unwrap();
        bound.bones[bone.parent.unwrap()].name.clone()
    };
    assert_eq!(parent("leg_back_r_2"), "leg_back_r_1");
    assert_eq!(parent("leg_front_r_1"), "spine_1");
    let saved = rig.save(&bound).unwrap();
    let character = std::fs::read_to_string(saved.character).unwrap();
    assert!(character.contains("kind = \"creature\"") && character.contains("root = \"pelvis\""), "{character}");
    assert!(character.contains("name = \"leg_back_l\""), "{character}");
    assert!(rig.test_picture(&bound).unwrap().width() > 500);
}

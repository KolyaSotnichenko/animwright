//! Rigs the example knight as if it had no skeleton, and a creature made of boxes.

use std::path::{Path, PathBuf};

use animwright_autorig::{AutoRig, Facing, Joint, Kind, Region, RigFile, Side, Sight, Soft, Stroke, Weights};
use animwright_core::{self as core, Bone, Character, Clip, check, solve};
use glam::DVec3;
use serde_json::json;

const KNIGHT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/knight");
const HUMAN: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/human");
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
        assert!(shin < 0.4, "{weights:?}");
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
        // The artist's hips lie as low as the crotch, and the spine with them.
        let most = if ["hips", "spine"].contains(&bone.name.as_str()) { 0.12 } else { 0.08 };
        assert!(off < most, "{} is off by {:.0}% of the height", bone.name, off * 100.0);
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

/// The example with hands, as if it had no skeleton.
fn human(change: impl Fn(&mut RigFile)) -> (tempfile::TempDir, AutoRig) {
    let folder = tempfile::tempdir().unwrap();
    let model = folder.path().join("human.glb");
    std::fs::copy(Path::new(HUMAN).join("human.glb"), &model).unwrap();
    let mut file = RigFile::new(&model).unwrap();
    file.replace_skeleton = true;
    file.hide = vec!["Sword".into()];
    let path = RigFile::beside(&model);
    file.save(&path).unwrap();
    let mut rig = AutoRig::open(&path, Kind::Biped).unwrap();
    rig.guess().unwrap();
    change(&mut rig.file);
    (folder, rig)
}

/// The example with joints marked by hand, while its sword was part of the model. `ahead` moves all of
/// them forward, in percent of the height.
fn marked_human(hide: &[&str], ahead: f64) -> (tempfile::TempDir, AutoRig) {
    let folder = tempfile::tempdir().unwrap();
    let model = folder.path().join("human.glb");
    std::fs::copy(Path::new(HUMAN).join("human.glb"), &model).unwrap();
    let mut file = RigFile::new(&model).unwrap();
    file.replace_skeleton = true;
    file.hide = hide.iter().map(|h| (*h).to_owned()).collect();
    for (name, left, up, forward) in [
        ("chest", 0.0, 70.8, None),
        ("foot_l", 11.8, 5.4, Some(-22.4)),
        ("foot_r", -11.2, 5.4, Some(-22.4)),
        ("hand_l", 28.9, 61.4, Some(-11.2)),
        ("hand_r", -28.8, 61.5, Some(-11.2)),
        ("head", 0.0, 89.4, Some(-20.6)),
        ("hips", 0.0, 54.2, None),
        ("lower_arm_l", 21.2, 69.1, Some(-20.9)),
        ("lower_arm_r", -21.2, 69.1, Some(-20.9)),
        ("lower_leg_l", 9.4, 28.9, None),
        ("lower_leg_r", -8.9, 28.9, None),
        ("toes_l", 11.8, 1.5, Some(-14.8)),
        ("toes_r", -11.5, 1.5, Some(-14.8)),
        ("upper_arm_l", 11.2, 77.9, Some(-22.4)),
        ("upper_arm_r", -11.2, 77.9, Some(-22.4)),
        ("upper_leg_l", 7.0, 51.4, None),
        ("upper_leg_r", -6.7, 51.4, None),
    ] {
        let forward = forward.map(|f: f64| f + ahead);
        file.joints.insert(name.into(), Joint { left, up, forward, ..Joint::default() });
    }
    let path = RigFile::beside(&model);
    file.save(&path).unwrap();
    let rig = AutoRig::open(&path, Kind::Biped).unwrap();
    (folder, rig)
}

/// Forward is counted from the middle of what is shown, so hiding the sword moves that far back.
#[test]
fn joints_left_behind_the_body_do_not_stop_the_binding() {
    let (_folder, rig) = marked_human(&["Sword"], 0.0);
    let bound = rig.bind(&|_| ()).unwrap();
    assert_eq!(bound.whole.len(), 2);
    // The same joints where the body is now.
    let (_folder, rig) = marked_human(&["Sword"], 16.1);
    let bound = rig.bind(&|_| ()).unwrap();
    assert_eq!(bound.whole, []);
    assert_eq!(bound.bones.len(), 53);
    let fists = bound.poses.iter().find(|p| p.name == "fists").unwrap();
    assert_eq!((&fists.torn, &fists.open), (&Vec::new(), &Vec::new()));
}

/// Hands whose fingers are limbs of their own are what rigs in use have. Nothing that is done for
/// other hands may move them by a hair.
#[test]
fn the_fingers_of_a_usual_hand_stay_where_they_were() {
    let (_folder, rig) = marked_human(&[], 0.0);
    let found = rig.picture(&Sight { near: Some("hand_l".into()), ..Sight::default() }).unwrap().fingers;
    let was = [
        "thumb_l = [[28.5, -7.2, 60.4], [27.8, -5.7, 59.6], [27.3, -4.5, 59.1], [26.9, -3.4, 58.5]]",
        "index_l = [[30.6, -6.0, 59.3], [30.9, -3.9, 57.8], [30.9, -2.5, 56.8], [30.9, -1.3, 56.0]]",
        "middle_l = [[31.2, -6.7, 58.5], [31.9, -4.9, 56.5], [32.4, -3.6, 55.3], [32.7, -2.5, 54.2]]",
        "ring_l = [[31.8, -7.6, 58.0], [32.7, -6.2, 56.0], [33.2, -5.4, 54.6], [33.7, -4.6, 53.4]]",
        "pinky_l = [[32.2, -8.5, 57.4], [32.7, -7.8, 55.8], [33.0, -7.4, 54.8], [33.3, -7.0, 53.9]]",
        "thumb_r = [[-28.6, -7.1, 60.3], [-27.9, -5.7, 59.6], [-27.2, -4.7, 59.1], [-26.6, -3.8, 58.5]]",
        "index_r = [[-30.9, -4.0, 58.2], [-30.9, -2.6, 56.9], [-31.0, -1.6, 56.4], [-31.2, -0.5, 56.2]]",
        "middle_r = [[-31.4, -6.4, 58.2], [-32.0, -4.7, 56.4], [-32.4, -3.6, 55.2], [-32.7, -2.5, 54.2]]",
        "ring_r = [[-32.1, -7.2, 57.4], [-32.8, -6.0, 55.6], [-33.3, -5.3, 54.5], [-33.7, -4.5, 53.5]]",
        "pinky_r = [[-32.3, -8.3, 57.0], [-32.7, -7.8, 55.6], [-33.0, -7.3, 54.7], [-33.2, -6.8, 54.0]]",
    ];
    assert_eq!(found, was);
}

#[test]
fn fingers_are_found_and_close_without_tearing() {
    let (_folder, rig) = human(|_| ());
    let bound = rig.bind(&|_| ()).unwrap();
    let fists = bound.poses.iter().find(|p| p.name == "fists").unwrap();
    assert_eq!(fists.torn, []);
    let saved = rig.save(&bound).unwrap();
    let (_, new) = Character::load(&saved.character).unwrap();
    let (_, old) = Character::load(&Path::new(HUMAN).join("character.toml")).unwrap();
    let height = |rig: &animwright_core::Rig| rig.mesh.vertices.iter().map(|v| v.position.z).fold(0.0, f64::max);
    let (new_height, old_height) = (height(&new), height(&old));
    let mut count = 0;
    for bone in &old.bones {
        if !["thumb", "index", "middle", "ring", "pinky"].iter().any(|d| bone.name.starts_with(d)) {
            continue;
        }
        let own = new.bones.iter().find(|b| b.name == bone.name).unwrap_or_else(|| panic!("no {}", bone.name));
        // Each file has its own middle, so the wrist is what both are measured from.
        let hand = Bone::Hand(if bone.name.ends_with("_l") { core::Side::Left } else { core::Side::Right });
        let new_at = (new.joints[&own.bone] - new.joints[&hand]) / new_height;
        let off = new_at.distance((old.joints[&bone.bone] - old.joints[&hand]) / old_height);
        assert!(off < 0.025, "{} is off by {:.1}% of the height", bone.name, off * 100.0);
        count += 1;
    }
    assert_eq!(count, 30);
}

/// The example with hands in one piece with what `more` builds around the wrist, given the place of the
/// wrist, the way ahead and two ways across, in percent of the height. A piece is a closed block, its
/// corners in the order of `boxes`.
fn dressed(more: impl Fn(DVec3, [DVec3; 3]) -> Vec<[DVec3; 8]>) -> (tempfile::TempDir, AutoRig) {
    let (_folder, bare) = human(|_| ());
    let (mut points, mut index) = (Vec::<DVec3>::new(), Vec::<u32>::new());
    for part in bare.model.parts.iter().filter(|p| p.name != "Sword") {
        let start = points.len() as u32;
        points.extend(part.points.iter().map(|p| DVec3::from_array(bare.model.percent(*p).map(f64::from))));
        index.extend(part.triangles.iter().flatten().map(|i| start + i));
    }
    let marks = bare.marks().unwrap();
    for side in ["l", "r"] {
        let at = |name: &str| {
            let mark = marks.iter().find(|m| m.name == format!("{name}_{side}")).unwrap();
            DVec3::from_array(bare.model.percent(mark.at).map(f64::from))
        };
        let ahead = (at("hand") - at("lower_arm")).normalize();
        let (u, v) = ahead.any_orthonormal_pair();
        for piece in more(at("hand"), [ahead, u, v]) {
            let start = points.len() as u32;
            points.extend(piece);
            index.extend(BLOCK.iter().flat_map(|f| [f[0], f[1], f[2], f[0], f[2], f[3]]).map(|i| start + i));
        }
    }
    let folder = tempfile::tempdir().unwrap();
    let model = folder.path().join("dressed.glb");
    // Left, forward and up to what a GLB calls x, z and y.
    let flat: Vec<f32> = points.iter().flat_map(|p| [p.x, p.z, p.y].map(|v| (v * 0.017) as f32)).collect();
    write_glb(&model, &flat, &index);
    let mut rig = AutoRig::open(&model, Kind::Biped).unwrap();
    // The sleeves move the middle of the model, from which its joints are measured.
    let middle = rig.model.percent(rig.model.parts[0].points[0]).map(f64::from);
    let off = DVec3::from_array(middle) - points[0];
    rig.file.joints = bare.file.joints.clone();
    for joint in rig.file.joints.values_mut() {
        (joint.left, joint.forward, joint.up) =
            (joint.left + off.x, joint.forward.map(|f| f + off.y), joint.up + off.z);
    }
    (folder, rig)
}

/// Four thick walls around a line, open at both ends.
fn sleeve(from: DVec3, to: DVec3, [u, v]: [DVec3; 2], [narrow, wide]: [f64; 2]) -> Vec<[DVec3; 8]> {
    let corners = [u - v, u + v, v - u, -u - v];
    let place =
        |i: usize, far: f64, thick: f64| from.lerp(to, far) + corners[i % 4] * (narrow + (wide - narrow) * far + thick);
    // Out through the wall, on to the next corner and along the line.
    let wall = |i| std::array::from_fn(|k| place(i + (k >> 1 & 1), (k >> 2) as f64, (k & 1) as f64 * 0.8));
    (0..4).map(wall).collect()
}

fn rod(from: DVec3, to: DVec3, [u, v]: [DVec3; 2], thick: f64) -> [DVec3; 8] {
    let across = |on: usize| if on == 1 { thick } else { -thick };
    std::array::from_fn(|k| (if k >> 2 == 1 { to } else { from }) + u * across(k & 1) + v * across(k >> 1 & 1))
}

#[test]
fn a_wide_sleeve_and_a_thing_beside_the_hand_are_not_taken_for_fingers() {
    // Each model has its own middle, so the wrist is what both are measured from.
    let tips = |rig: &AutoRig| {
        let marks = rig.marks().unwrap();
        let wrist = ["hand_l", "hand_r"].map(|name| marks.iter().find(|m| m.name == name).unwrap().at);
        let hands = rig.fingers().unwrap().into_iter().zip(wrist);
        let tip = |f: &animwright_autorig::Finger, wrist| (f.digit, (f.at[3] - wrist) / rig.model.height * 100.0);
        hands.flat_map(|(all, wrist)| all.iter().map(|f| tip(f, wrist)).collect::<Vec<_>>()).collect::<Vec<_>>()
    };
    let (_folder, bare) = human(|_| ());
    let (_folder, rig) = dressed(|wrist, [ahead, u, v]| {
        let mut all = sleeve(wrist - ahead * 2.0, wrist + ahead * 7.0, [u, v], [1.0, 7.0]);
        // Thin things that hang from the sleeve and are as long as a finger, and one that touches nothing.
        for (across, on) in [(u * 5.4, 4.0), (-v * 5.4, 4.0), (v * 4.5, 9.0)] {
            let from = wrist + across + ahead * on;
            all.push(rod(from, from + ahead * 8.0, [u, v], 0.5));
        }
        all
    });
    let (found, bare) = (tips(&rig), tips(&bare));
    assert_eq!(found.len(), 10, "{found:?}");
    for ((digit, at), (bare_digit, bare_at)) in found.iter().zip(&bare) {
        assert_eq!(digit, bare_digit);
        let off = at.distance(*bare_at);
        assert!(off < 1.0, "the tip of finger {digit} is off by {off:.1}% of the height: {at} not {bare_at}");
    }
    let bound = rig.bind(&|_| ()).unwrap();
    assert!(!bound.regions.iter().any(|r| r.contains("moves as a whole")), "{:?}", bound.regions);
}

#[test]
fn a_finger_in_the_file_replaces_the_one_that_was_found() {
    let names = |rig: &AutoRig| {
        let shown = rig.picture(&Sight { near: Some("hand_l".into()), ..Sight::default() }).unwrap();
        shown.fingers.iter().map(|f| f.split(" = ").next().unwrap().to_owned()).collect::<Vec<_>>()
    };
    let own = vec![[30.0, 9.0, 58.0], [30.5, 11.0, 57.0], [31.0, 12.5, 56.0], [31.0, 13.5, 55.0]];
    let (_folder, mut rig) = human(|file| {
        file.fingers.insert("index_l".into(), own.clone());
        file.fingers.insert("ring_l".into(), Vec::new());
        file.fingers.insert("hand_r".into(), Vec::new());
    });
    assert_eq!(names(&rig), ["thumb_l", "index_l", "middle_l", "pinky_l"]);
    let index = &rig.fingers().unwrap()[0][1];
    assert!((rig.model.percent(index.at[3])[2] - 55.0).abs() < 1e-3);

    rig.file.fingers = [("index_l".to_owned(), vec![[1.0; 3]])].into();
    assert!(rig.fingers().unwrap_err().to_string().contains("four places"));
    rig.file.fingers = [("toe_l".to_owned(), Vec::new())].into();
    assert!(rig.fingers().unwrap_err().to_string().contains("\"toe_l\" is not one of"));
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

/// The sides of a block, whose corners count up along its first, its second and its third edge.
const BLOCK: [[u32; 4]; 6] = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];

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
        for face in BLOCK {
            index.extend([face[0], face[1], face[2], face[0], face[2], face[3]].map(|i| start + i));
        }
    }
    write_glb(path, &points, &index);
}

fn write_glb(path: &Path, points: &[f32], index: &[u32]) {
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
    let mut empty = AutoRig::open(&model, Kind::Creature).unwrap();
    empty.file.joints.clear();
    empty.file.save(&empty.path).unwrap();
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

#[test]
fn a_creature_starts_with_a_draft_that_can_be_bound() {
    let folder = tempfile::tempdir().unwrap();
    let rig = AutoRig::open(&creature(folder.path()), Kind::Creature).unwrap();
    let marks = rig.marks().unwrap();
    assert!(marks.iter().all(|m| m.doubts.is_empty()), "{marks:?}");
    let place = |name: &str| rig.model.percent(marks.iter().find(|m| m.name == name).expect(name).at);
    // The foremost pair of legs comes first, and each stands in its box.
    for (leg, along) in [("leg_1", 0.5), ("leg_2", -0.5)] {
        let [left, forward, up] = place(&format!("{leg}_l_3"));
        assert!((left - 13.0).abs() < 3.0, "{leg}: {left}");
        assert!((forward - (along - 0.175) * 100.0).abs() < 4.0, "{leg}: {forward}");
        assert!(up < 30.0, "{leg}: {up}");
        assert_eq!(place(&format!("{leg}_r_3"))[0], -left);
    }
    assert!(place("pelvis")[1] < -30.0);
    assert!(rig.bind(&|_| ()).is_ok());
}

#[test]
fn hair_down_the_back_does_not_mislead_the_guess() {
    let (_folder, mut rig) = statue();
    let real = rig.marks().unwrap();
    rig.guess().unwrap();
    for mark in rig.marks().unwrap() {
        let real = real.iter().find(|m| m.name == mark.name).unwrap();
        let [a, b] = [mark.at, real.at].map(|p| rig.model.percent(p));
        // The hair moves the middle of the slab, and boxes have no joints of their own.
        let off = (a[0] - b[0]).hypot(a[2] - b[2]);
        assert!(off < 9.0, "{} is at {a:?} and not at {b:?}", mark.name);
    }
}

#[test]
fn a_body_that_looks_to_one_side_is_noticed() {
    let folder = tempfile::tempdir().unwrap();
    let model = creature(folder.path());
    let mut rig = AutoRig::open(&model, Kind::Creature).unwrap();
    let told = |rig: &AutoRig| rig.notes().unwrap().iter().any(|n| n.contains("looks to one side"));
    assert!(!told(&rig));
    rig.file.facing = Facing::PlusX;
    rig.file.save(&rig.path).unwrap();
    assert!(told(&AutoRig::open(&model, Kind::Creature).unwrap()));
}

fn stroke(from: Side, at: &[[f64; 2]]) -> Stroke {
    Stroke { from, at: at.to_vec(), cut: None }
}

fn region(name: &str, paint: Vec<Stroke>, on: &[&str]) -> Region {
    let on = on.iter().map(|o| o.to_string()).collect();
    Region {
        name: name.into(),
        paint,
        on,
        root: None,
        chains: vec![],
        bones: None,
        loose: None,
        stiffness: None,
        air: None,
    }
}

/// A trunk with legs and arms, and a slab of hair that is one piece with the head and touches the back.
/// Because of the hair, everything lies 3 percent farther forward than it is written here.
fn statue() -> (tempfile::TempDir, AutoRig) {
    let folder = tempfile::tempdir().unwrap();
    let model = folder.path().join("statue.glb");
    let solid = |p: DVec3| {
        let inside = |low: [f64; 3], high: [f64; 3]| (0..3).all(|k| p[k] > low[k] && p[k] < high[k]);
        inside([-20.0, 45.0, -8.0], [20.0, 80.0, 8.0])
            || inside([-8.0, 78.0, -8.0], [8.0, 100.0, 8.0])
            || inside([-45.0, 70.0, -5.0], [45.0, 80.0, 5.0])
            || inside([4.0, 0.0, -6.0], [16.0, 46.0, 6.0])
            || inside([-16.0, 0.0, -6.0], [-4.0, 46.0, 6.0])
            || inside([-6.0, 50.0, -14.0], [6.0, 98.0, -8.0])
    };
    grid(&model, solid);
    let mut file = RigFile::new(&model).unwrap();
    let joints = [
        ("hips", 0.0, 52.0),
        ("chest", 0.0, 68.0),
        ("head", 0.0, 82.0),
        ("upper_arm_l", 20.0, 75.0),
        ("lower_arm_l", 31.0, 75.0),
        ("hand_l", 40.0, 75.0),
        ("upper_leg_l", 10.0, 46.0),
        ("lower_leg_l", 10.0, 25.0),
        ("foot_l", 10.0, 6.0),
        ("toes_l", 10.0, 2.0),
    ];
    for (name, left, up) in joints {
        let forward = Some(if name == "toes_l" { 3.0 } else { 0.0 });
        file.joints.insert(name.into(), Joint { left, up, forward, ..Joint::default() });
    }
    let path = RigFile::beside(&model);
    file.save(&path).unwrap();
    (folder, AutoRig::open(&path, Kind::Biped).unwrap())
}

/// The surface of a solid in steps of two, as one connected mesh.
fn grid(path: &Path, solid: impl Fn(DVec3) -> bool) {
    let mut known = std::collections::HashMap::new();
    let (mut points, mut index) = (Vec::<f32>::new(), Vec::<u32>::new());
    let at = |c: [i32; 3]| DVec3::from_array(c.map(|v| f64::from(v) * 2.0 + 1.0));
    for (x, y, z) in (-24..24).flat_map(|x| (-1..52).flat_map(move |y| (-10..10).map(move |z| (x, y, z)))) {
        let c = [x, y, z];
        if !solid(at(c)) {
            continue;
        }
        for (axis, step) in [(0, 1), (0, -1), (1, 1), (1, -1), (2, 1), (2, -1)] {
            let mut beside = c;
            beside[axis] += step;
            if solid(at(beside)) {
                continue;
            }
            let (u, v) = if step > 0 { ((axis + 1) % 3, (axis + 2) % 3) } else { ((axis + 2) % 3, (axis + 1) % 3) };
            let corner = [(0, 0), (1, 0), (1, 1), (0, 1)].map(|(a, b)| {
                let mut p = c;
                p[axis] += i32::from(step > 0);
                p[u] += a;
                p[v] += b;
                *known.entry(p).or_insert_with(|| {
                    points.extend(p.map(|v| v as f32 * 0.02));
                    points.len() as u32 / 3 - 1
                })
            });
            index.extend([corner[0], corner[1], corner[2], corner[0], corner[2], corner[3]]);
        }
    }
    write_glb(path, &points, &index);
}

#[test]
fn a_part_that_has_grown_together_with_the_body_gets_its_own_bones() {
    let (_folder, mut rig) = statue();
    let mut hair = region("hair", vec![stroke(Side::Back, &[[0.0, 95.0], [0.0, 55.0]])], &["head"]);
    hair.chains = vec![stroke(Side::Back, &[[0.0, 94.0], [0.0, 52.0]])];
    hair.bones = Some(3);
    let body = vec![
        stroke(Side::Front, &[[0.0, 95.0], [0.0, 50.0]]),
        stroke(Side::Front, &[[-40.0, 75.0], [40.0, 75.0]]),
        stroke(Side::Back, &[[-14.0, 75.0], [-14.0, 50.0]]),
        stroke(Side::Back, &[[14.0, 75.0], [14.0, 50.0]]),
        stroke(Side::Back, &[[-10.0, 40.0], [-10.0, 5.0]]),
        stroke(Side::Back, &[[10.0, 40.0], [10.0, 5.0]]),
        stroke(Side::Left, &[[0.0, 95.0], [0.0, 88.0]]),
        stroke(Side::Right, &[[0.0, 95.0], [0.0, 88.0]]),
    ];
    rig.file.regions = vec![region("body", body, &[]), hair];
    rig.file.soft.push(Soft {
        name: "belly".into(),
        on: "hips".into(),
        left: 0.0,
        up: 58.0,
        forward: 10.0,
        size: [8.0, 6.0, 8.0],
        loose: None,
        stiffness: None,
        air: None,
    });
    rig.file.save(&rig.path).unwrap();
    // The regions survive being written and read.
    let rig = AutoRig::open(&rig.path, Kind::Biped).unwrap();
    let bound = rig.bind(&|_| ()).unwrap();
    let share = |w: &Weights, name: &str| -> f32 {
        w.iter().filter(|w| w.1 > 0.0 && bound.bones[w.0 as usize].name.starts_with(name)).map(|w| w.1).sum()
    };
    let skin = || rig.model.parts.iter().zip(&bound.weights).flat_map(|(p, w)| p.points.iter().zip(w));
    for (p, w) in skin() {
        let [left, forward, up] = rig.model.percent(*p);
        assert!((w.iter().map(|w| w.1).sum::<f32>() - 1.0).abs() < 1e-3);
        if forward < -9.0 && up < 75.0 {
            assert!(share(w, "hair") > 0.95, "hair at {left} {forward} {up}: {w:?}");
        }
        if forward > 3.0 || left.abs() > 10.0 {
            assert!(share(w, "hair") < 0.05, "body at {left} {forward} {up}: {w:?}");
        }
    }
    let middle = skin()
        .filter(|(p, _)| rig.model.percent(**p)[1] > 6.0)
        .max_by(|a, b| share(a.1, "belly").total_cmp(&share(b.1, "belly")));
    let (at, w) = middle.unwrap();
    assert!(share(w, "belly") > 0.8 && (rig.model.percent(*at)[2] - 58.0).abs() < 3.0);

    // Hair and back only touch, so the skin between them is gone and nothing stretches.
    assert!(bound.cut.iter().flatten().any(|c| *c));
    let swing = bound.poses.iter().find(|p| p.name == "swing").unwrap();
    assert!(swing.torn.is_empty(), "{:?}", swing.torn);
    let chain: Vec<_> = bound.bones.iter().filter(|b| b.name.starts_with("hair")).collect();
    assert_eq!(chain.len(), 3);
    for bone in &chain {
        let [_, forward, _] = rig.model.percent(bone.at);
        assert!((-11.0..-5.0).contains(&forward), "{} is at {forward}", bone.name);
    }

    let saved = rig.save(&bound).unwrap();
    let (_, new) = Character::load(&saved.character).unwrap();
    // The statue has no hole, and both the back and the hair are closed again where they came apart. Only
    // where the hair stays attached, at 90 percent, a slit is left between the two caps.
    let place = |v: usize| (new.mesh.vertices[v].position / new.height * 1e4).round().as_i64vec3();
    let mut sides = std::collections::HashMap::<_, i32>::new();
    for t in &new.mesh.triangles {
        let corners = t.vertices.map(place);
        for (a, b) in [(0, 1), (1, 2), (2, 0)].map(|(a, b)| (corners[a], corners[b])) {
            *sides.entry((a, b)).or_default() += 1;
            *sides.entry((b, a)).or_default() -= 1;
        }
    }
    let open: Vec<_> =
        sides.iter().filter(|(at, count)| **count != 0 && at.0 != at.1 && at.0.z.min(at.1.z) < 8900).collect();
    assert!(open.is_empty(), "{} sides of triangles are open, such as {:?}", open.len(), open[0]);
    assert!(bound.regions.iter().any(|l| l.contains("closed with new skin")), "{:?}", bound.regions);
    assert!(new.bones.iter().any(|b| b.name == "hair_1_1") && new.bones.iter().any(|b| b.name == "belly_1_1"));
    assert_eq!(bound.bones.len(), 23 + 3 + 2);
    assert!(rig.picture(&Sight::default()).unwrap().regions.iter().any(|l| l.contains("hair") && l.contains("orange")));
}

/// The statue with one part that has bones of its own, hair or flesh, and the text of its character.toml.
fn with_part(change: impl Fn(&mut RigFile)) -> (tempfile::TempDir, PathBuf) {
    let (folder, mut rig) = statue();
    change(&mut rig.file);
    let bound = rig.bind(&|_| ()).unwrap();
    let saved = rig.save(&bound).unwrap();
    (folder, saved.character)
}

#[test]
fn long_hair_can_be_kept_out_of_a_leaning_back() {
    let (_folder, path) = with_part(|file| {
        let mut hair = region("hair", vec![stroke(Side::Back, &[[0.0, 95.0], [0.0, 55.0]])], &["head"]);
        hair.chains = vec![stroke(Side::Back, &[[0.0, 94.0], [0.0, 52.0]])];
        hair.bones = Some(6);
        let sides = [Side::Left, Side::Right].map(|s| stroke(s, &[[0.0, 95.0], [0.0, 88.0]]));
        let front =
            [stroke(Side::Front, &[[0.0, 95.0], [0.0, 50.0]]), stroke(Side::Back, &[[-14.0, 75.0], [14.0, 45.0]])];
        file.regions = vec![region("body", sides.into_iter().chain(front).collect(), &[]), hair];
    });
    let text = std::fs::read_to_string(&path).unwrap();
    // The chest leans and the head stays level, so the hair would hang through the back.
    let lean = "name = \"t\"\nframes = 30\n[[key]]\nframe = 0\n[key.set]\nchest = [0, 0, 0]\n\
                [[key]]\nframe = 12\n[key.set]\nchest = [45, 0, 0]\nhead = [-45, 0, 0]\n";
    let sinks = |text: &str| {
        std::fs::write(&path, text).unwrap();
        let (_, rig) = Character::load(&path).unwrap();
        let clip = Clip::parse(lean).unwrap();
        let motion = solve(&clip, &rig);
        let tip = rig.bones.iter().find(|b| b.name == "hair_1_6").unwrap().bone;
        let places: Vec<DVec3> = motion.frames.iter().map(|f| f.bones[&tip].position).collect();
        let step = places.windows(2).map(|w| w[0].distance(w[1])).fold(0.0, f64::max) / rig.height;
        (check(&clip, &rig, &motion).sinks, step)
    };
    let (through, _) = sinks(&text);
    assert!(through.iter().any(|(name, ..)| name == "hair"), "{through:?}");
    let (kept, step) = sinks(&text.replace("grown = true", "grown = true\noff_body = true"));
    assert!(kept.is_empty(), "{kept:?}");
    // And it is not thrown about.
    assert!(step < 0.08, "{step}");
}

#[test]
fn flesh_follows_the_body_late_and_comes_to_rest() {
    let (_folder, path) = with_part(|file| {
        file.soft.push(Soft {
            name: "belly".into(),
            on: "hips".into(),
            left: 0.0,
            up: 58.0,
            forward: 10.0,
            size: [8.0, 6.0, 8.0],
            loose: None,
            stiffness: None,
            air: None,
        });
    });
    let (_, rig) = Character::load(&path).unwrap();
    let drop = format!(
        "name = \"t\"\nframes = 60\nfps = 30\n[[key]]\nframe = 0\n[key.set]\nhips = [0, 0, 0]\n\
         [[key]]\nframe = 5\n[key.set]\nhips = [0, 0, {}]\n",
        -0.08 * rig.height
    );
    let motion = solve(&Clip::parse(&drop).unwrap(), &rig);
    let bone = |name: &str| rig.bones.iter().find(|b| b.name == name).unwrap().bone;
    let (root, tip) = (bone("belly_1_1"), bone("belly_1_2"));
    let rest = rig.joints[&tip].z - rig.joints[&root].z;
    let up: Vec<f64> = motion
        .frames
        .iter()
        .map(|f| (f.bones[&tip].position.z - f.bones[&root].position.z - rest) / rig.height)
        .collect();
    let (high, low) = (up.iter().copied().fold(0.0, f64::max), up.iter().copied().fold(0.0, f64::min));
    // It stays behind when the body drops, swings past its place, and settles.
    assert!(high > 0.002 && low < -0.002, "{high} {low}");
    assert!(high.max(-low) < 0.05, "{high} {low}");
    assert!(up[45..].iter().all(|u| u.abs() < 0.0015), "{:?}", &up[45..]);
}

#[test]
fn a_limb_that_touches_the_body_is_joined_only_at_its_root() {
    let (_folder, mut rig) = statue();
    let paint = |x: f64| vec![stroke(Side::Front, &[[x, 40.0], [x, 5.0]]), stroke(Side::Back, &[[x, 40.0], [x, 5.0]])];
    let mut leg = region("leg", paint(10.0), &["upper_leg_l", "lower_leg_l", "foot_l", "toes_l"]);
    leg.root = Some(stroke(Side::Front, &[[4.0, 46.0], [16.0, 46.0]]));
    let mut body = paint(-10.0);
    for side in [Side::Front, Side::Back] {
        body.push(stroke(side, &[[-19.0, 50.0], [19.0, 50.0]]));
    }
    body.push(stroke(Side::Left, &[[-4.0, 50.0], [10.0, 50.0]]));
    rig.file.regions = vec![region("body", body, &[]), leg];
    let bound = rig.bind(&|_| ()).unwrap();
    for (p, w) in rig.model.parts.iter().zip(&bound.weights).flat_map(|(p, w)| p.points.iter().zip(w)) {
        let [left, _, up] = rig.model.percent(*p);
        if left > 3.0 && up < 30.0 {
            let other = |w: &&(u16, f32)| w.1 > 0.0 && !bound.bones[w.0 as usize].name.ends_with("_l");
            assert!(w.iter().find(other).is_none(), "{left} {up}: {w:?}");
        }
    }
    for (part, cut) in rig.model.parts.iter().zip(&bound.cut) {
        let torn = part.triangles.iter().zip(cut).find(|(_, cut)| **cut).map(|(t, _)| part.points[t[0] as usize]);
        assert!(torn.is_none(), "torn at {:?}", torn.map(|p| rig.model.percent(p)));
    }
}

#[test]
fn mistakes_in_regions_are_explained() {
    let (_folder, rig) = statue();
    let body = || region("body", vec![stroke(Side::Front, &[[0.0, 60.0]])], &[]);
    let fails = |regions: Vec<Region>| {
        let mut file = rig.file.clone();
        file.regions = regions;
        file.save(&rig.path).unwrap();
        let rig = AutoRig::open(&rig.path, Kind::Biped).unwrap();
        // The picture is there all the same, because it shows where the strokes went.
        assert!(rig.picture(&Sight::default()).unwrap().regions[0].contains("not shown"));
        format!("{:#}", rig.bind(&|_| ()).err().expect("this should not work"))
    };
    let hair = |paint: Vec<Stroke>, on: &[&str]| region("hair", paint, on);
    let back = || vec![stroke(Side::Back, &[[0.0, 90.0]])];
    assert!(fails(vec![hair(back(), &["head"])]).contains("no region named body"));
    assert!(fails(vec![body(), hair(back(), &[])]).contains("on must name"));
    assert!(fails(vec![body(), hair(back(), &["tail"])]).contains("tail, which is not a joint"));
    assert!(fails(vec![body(), hair(vec![stroke(Side::Back, &[[90.0, 90.0]])], &["head"])]).contains("none of its"));
    assert!(fails(vec![body(), region("head", back(), &["head"])]).contains("used twice"));
    let mut far = hair(back(), &["head"]);
    far.chains = vec![stroke(Side::Back, &[[80.0, 90.0], [80.0, 60.0]])];
    assert!(fails(vec![body(), far]).contains("does not lie over it"));
}

/// Writes a GLB, or without `data` the text of a .gltf, and says why it cannot be rigged.
fn refused(json: serde_json::Value, data: Option<&[u8]>) -> String {
    let folder = tempfile::tempdir().unwrap();
    let model = folder.path().join("model.glb");
    let mut text = json.to_string();
    while !text.len().is_multiple_of(4) {
        text.push(' ');
    }
    let Some(data) = data else {
        std::fs::write(&model, text).unwrap();
        return format!("{:#}", AutoRig::open(&model, Kind::Biped).err().expect("this should not work"));
    };
    let chunk = if data.is_empty() { 0 } else { 8 + data.len() };
    let mut out = b"glTF".to_vec();
    out.extend([2, (20 + text.len() + chunk) as u32, text.len() as u32].iter().flat_map(|v| v.to_le_bytes()));
    out.extend(b"JSON");
    out.extend(text.as_bytes());
    if !data.is_empty() {
        out.extend((data.len() as u32).to_le_bytes());
        out.extend(b"BIN\0");
        out.extend(data);
    }
    std::fs::write(&model, out).unwrap();
    format!("{:#}", AutoRig::open(&model, Kind::Biped).err().expect("this should not work"))
}

#[test]
fn a_file_that_cannot_be_rigged_is_told_what_is_wrong() {
    let asset = json!({"version": "2.0"});
    let nodes = refused(json!({"asset": asset, "nodes": [{"name": "Hips"}]}), Some(&[]));
    assert!(nodes.contains("the model has no mesh, only nodes"), "{nodes}");

    // One triangle, or three points that are not joined.
    let points: Vec<u8> =
        [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0].iter().flat_map(|v| v.to_le_bytes()).collect();
    let mesh = |mode: u32, buffer: serde_json::Value, scene: &[u32]| {
        json!({
            "asset": asset, "scene": 0, "scenes": [{"nodes": scene}], "nodes": [{"mesh": 0}],
            "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "mode": mode}]}],
            "buffers": [buffer], "bufferViews": [{"buffer": 0, "byteLength": 36}],
            "accessors": [{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3",
                           "min": [0, 0, 0], "max": [1, 1, 0]}]
        })
    };
    let inside = json!({"byteLength": 36});
    let loose = refused(mesh(0, inside.clone(), &[0]), Some(&points));
    assert!(loose.contains("no triangles"), "{loose}");
    let unseen = refused(mesh(4, inside, &[]), Some(&points));
    assert!(unseen.contains("outside its scene"), "{unseen}");
    let beside = refused(mesh(4, json!({"byteLength": 36, "uri": "model.bin"}), &[0]), None);
    assert!(beside.contains("single .glb") && beside.contains("other files"), "{beside}");

    let folder = tempfile::tempdir().unwrap();
    let other = folder.path().join("model.glb");
    std::fs::write(&other, "solid cube").unwrap();
    let not = format!("{:#}", AutoRig::open(&other, Kind::Biped).err().expect("this should not work"));
    assert!(not.contains("not a GLB file"), "{not}");
}

/// A body of boxes in steps of two, looking along +Z, as percent of its height.
fn person(name: &str, more: impl Fn(DVec3) -> bool) -> (tempfile::TempDir, AutoRig) {
    let folder = tempfile::tempdir().unwrap();
    let model = folder.path().join(format!("{name}.glb"));
    grid(&model, more);
    let rig = AutoRig::open(&model, Kind::Biped).unwrap();
    (folder, rig)
}

fn within(p: DVec3, low: [f64; 3], high: [f64; 3]) -> bool {
    (0..3).all(|k| p[k] > low[k] && p[k] < high[k])
}

/// Trunk, neck and head.
fn upright(p: DVec3) -> bool {
    within(p, [-12.0, 46.0, -8.0], [12.0, 80.0, 8.0])
        || within(p, [-4.0, 78.0, -4.0], [4.0, 86.0, 4.0])
        || within(p, [-8.0, 84.0, -8.0], [8.0, 100.0, 8.0])
}

fn arms_out(p: DVec3) -> bool {
    within(p, [-44.0, 70.0, -4.0], [44.0, 78.0, 4.0])
}

/// A leg of one thickness from the hip to the ground, with a foot that goes `toes` forward.
/// `foot` is where it stands: to the left and forward.
fn leg(p: DVec3, hip: f64, foot: [f64; 2], toes: f64) -> bool {
    let share = (1.0 - p.y / 50.0).clamp(0.0, 1.0);
    let (x, z) = (hip + (foot[0] - hip) * share, foot[1] * share);
    let shin = p.y > 0.0 && p.y < 50.0 && (p.x - x).hypot(p.z - z) < 5.5;
    let (back, front) = if toes > 0.0 { (-5.0, toes) } else { (toes, 5.0) };
    shin || within(p, [foot[0] - 5.0, 0.0, foot[1] + back], [foot[0] + 5.0, 6.0, foot[1] + front])
}

/// Every leg joint is where the leg of that side is, so no two lines of a picture cross.
fn legs_are_at(rig: &AutoRig, left: [f64; 2], right: [f64; 2]) {
    let marks = rig.marks().unwrap();
    let place = |name: &str| rig.model.percent(marks.iter().find(|m| m.name == name).unwrap().at);
    // The model is moved so that its middle is at zero, which the two hips tell.
    let middle = [0, 1].map(|k| (place("upper_leg_l")[k] + place("upper_leg_r")[k]) / 2.0);
    for (side, hip, foot) in [("l", 9.0, left), ("r", -9.0, right)] {
        for (joint, up) in [("lower_leg", 27.0), ("foot", 8.0)] {
            let [x, z, y] = place(&format!("{joint}_{side}"));
            let share = 1.0 - y / 50.0;
            let off = (x - middle[0] - (hip + (foot[0] - hip) * share), y - up);
            assert!(off.0.abs() < 5.0 && off.1.abs() < 9.0, "{joint}_{side} at {x} {z} {y}");
        }
    }
    let ahead = |side: &str| place(&format!("foot_{side}"))[1];
    assert!((ahead("l") - ahead("r") - (left[1] - right[1])).abs() < 6.0, "{} {}", ahead("l"), ahead("r"));
}

#[test]
fn a_step_forward_and_crossed_legs_do_not_mix_up_the_sides() {
    let step = [[10.0, 14.0], [-10.0, -6.0]];
    let (_folder, rig) =
        person("step", |p| upright(p) || arms_out(p) || leg(p, 9.0, step[0], 12.0) || leg(p, -9.0, step[1], 12.0));
    legs_are_at(&rig, step[0], step[1]);
    // The left foot stands ahead of the right one and to its right.
    let crossed = [[-8.0, 14.0], [8.0, -8.0]];
    let (_folder, rig) = person("crossed", |p| {
        upright(p) || arms_out(p) || leg(p, 9.0, crossed[0], 12.0) || leg(p, -9.0, crossed[1], 12.0)
    });
    legs_are_at(&rig, crossed[0], crossed[1]);
}

#[test]
fn a_body_that_looks_away_is_turned_by_its_feet() {
    // The toes point to -Z, and the leg on the character's own left, at -X, is one step ahead.
    let (_folder, mut rig) = person("away", |p| {
        upright(p) || arms_out(p) || leg(p, 9.0, [11.0, 0.0], -12.0) || leg(p, -9.0, [-11.0, -12.0], -12.0)
    });
    assert_eq!(rig.file.facing, Facing::MinusZ);
    assert!(rig.notes().unwrap().iter().all(|n| !n.contains("point backwards")), "{:?}", rig.notes());
    legs_are_at(&rig, [11.0, 12.0], [-11.0, 0.0]);
    let marks = rig.marks().unwrap();
    let left = |name: &str| marks.iter().find(|m| m.name == name).unwrap().at.x;
    assert!(left("upper_arm_l") > 0.0 && left("hand_l") > left("upper_arm_l"));
    assert!(left("upper_arm_r") < 0.0 && left("hand_r") < left("upper_arm_r"));
    // What the person or the agent has set is kept.
    rig.file.facing = Facing::PlusZ;
    rig.file.save(&rig.path).unwrap();
    let mut rig = AutoRig::open(&rig.path, Kind::Biped).unwrap();
    rig.guess().unwrap();
    assert_eq!(rig.file.facing, Facing::PlusZ);
    assert!(rig.notes().unwrap().iter().any(|n| n.contains("point backwards")));
}

#[test]
fn a_wide_sleeve_and_a_lock_of_hair_are_not_taken_for_arms() {
    let (_folder, rig) = person("sleeve", |p| {
        // The left arm is raised and a sleeve hangs from it. The right arm is lost in a wide cloth,
        // and a thick lock of hair falls from the top of the head on that side, much like an arm.
        let along = ((p.x - 11.0) / 14.0).clamp(0.0, 1.0);
        let raised = p.x > 10.0 && p.x < 26.0 && (p.y - (74.0 + 22.0 * along)).abs() < 5.0 && p.z.abs() < 4.0;
        let sleeve = within(p, [14.0, 30.0, -2.0], [30.0, 82.0, 2.0]);
        let down = ((96.0 - p.y) / 40.0).clamp(0.0, 1.0);
        let lock = p.y > 54.0 && p.y < 100.0 && (p.x + 6.0 + 24.0 * down).hypot(p.z) < 5.0;
        let cloth = within(p, [-22.0, 34.0, -2.0], [-10.0, 76.0, 2.0]);
        let legs = leg(p, 9.0, [10.0, 0.0], 12.0) || leg(p, -9.0, [-10.0, 0.0], 12.0);
        upright(p) || raised || sleeve || lock || cloth || legs
    });
    legs_are_at(&rig, [10.0, 0.0], [-10.0, 0.0]);
    let marks = rig.marks().unwrap();
    let place = |name: &str| rig.model.percent(marks.iter().find(|m| m.name == name).unwrap().at);
    for (side, sign) in [("l", 1.0), ("r", -1.0)] {
        let [shoulder, elbow, hand] = ["upper_arm", "lower_arm", "hand"].map(|j| place(&format!("{j}_{side}")));
        // The shoulders are at the top of the trunk, and each arm stays on its side.
        assert!(shoulder[2] > 62.0 && shoulder[2] < 85.0, "{side}: {shoulder:?}");
        assert!(shoulder[0] * sign > 4.0 && shoulder[0] * sign < 20.0, "{side}: {shoulder:?}");
        assert!(
            elbow[0] * sign > shoulder[0] * sign && hand[0] * sign > shoulder[0] * sign,
            "{side}: {elbow:?} {hand:?}"
        );
    }
    assert!((place("upper_arm_l")[2] - place("upper_arm_r")[2]).abs() < 8.0);
}

/// A bell of cloth around the legs, from the waist down to `hem`, that widens to `wide` on each
/// side. It is solid, as a closed skirt is after the body has been cut into cubes.
fn skirt(p: DVec3, waist: f64, hem: f64, wide: f64) -> bool {
    let down = ((waist - p.y) / (waist - hem)).clamp(0.0, 1.0);
    p.y > hem && p.y < waist && (p.x / (12.0 + (wide - 12.0) * down)).hypot(p.z / (9.0 + 9.0 * down)) < 1.0
}

fn standing(p: DVec3) -> bool {
    leg(p, 9.0, [10.0, 0.0], 12.0) || leg(p, -9.0, [-10.0, 0.0], 12.0)
}

/// A child: a large head, a short trunk and short legs under a skirt.
fn child(p: DVec3) -> bool {
    within(p, [-9.0, 34.0, -6.0], [9.0, 62.0, 6.0])
        || within(p, [-17.0, 62.0, -14.0], [17.0, 100.0, 14.0])
        || within(p, [-32.0, 52.0, -3.0], [32.0, 58.0, 3.0])
        || skirt(p, 42.0, 18.0, 26.0)
        || (p.y < 36.0 && standing(p))
}

/// Left, up and forward of every joint: hips, chest and head, then the left side and the right one.
type Old = [(f64, f64, Option<f64>); 17];

// What the guess said before the legs were followed, measured with the code of commit a91dde0 on
// these very bodies. An ordinary body must still get exactly this.
const KNIGHT_OLD: Old = [
    (0.0, 22.4, None),
    (0.0, 38.9, None),
    (0.0, 51.4, Some(-6.0)),
    (12.5, 46.0, Some(-3.5)),
    (22.0, 44.9, Some(-3.5)),
    (32.2, 44.9, Some(-3.5)),
    (6.6, 20.8, None),
    (7.0, 13.3, None),
    (6.7, 5.4, Some(-2.8)),
    (6.7, 1.5, Some(3.2)),
    (-12.5, 46.0, Some(-3.5)),
    (-22.0, 44.9, Some(-3.5)),
    (-32.2, 44.9, Some(-3.5)),
    (-6.6, 20.8, None),
    (-7.0, 13.3, None),
    (-6.7, 5.4, Some(-2.8)),
    (-6.7, 1.5, Some(3.2)),
];
const HUMAN_OLD: Old = [
    (0.0, 54.2, None),
    (0.0, 70.8, None),
    (0.0, 89.4, Some(-20.6)),
    (11.2, 77.9, Some(-22.4)),
    (21.2, 69.1, Some(-20.9)),
    (28.9, 61.4, Some(-11.2)),
    (7.0, 51.4, None),
    (9.4, 28.9, None),
    (11.8, 5.4, Some(-22.4)),
    (11.8, 1.5, Some(-14.8)),
    (-11.2, 77.9, Some(-22.4)),
    (-21.2, 69.1, Some(-20.9)),
    (-28.8, 61.5, Some(-11.2)),
    (-6.7, 51.4, None),
    (-8.9, 28.9, None),
    (-11.2, 5.4, Some(-22.4)),
    (-11.5, 1.5, Some(-14.8)),
];
const WIDE_SKIRT_OLD: Old = [
    (0.0, 51.3, None),
    (0.0, 67.1, None),
    (0.0, 84.7, Some(0.5)),
    (10.1, 73.8, Some(-0.1)),
    (23.0, 73.8, Some(-0.1)),
    (36.6, 73.8, Some(-0.1)),
    (9.2, 48.7, None),
    (9.3, 28.4, None),
    (9.4, 7.2, Some(-0.1)),
    (9.4, 1.5, Some(6.2)),
    (-10.1, 73.8, Some(-0.1)),
    (-23.0, 73.8, Some(-0.1)),
    (-36.6, 73.8, Some(-0.1)),
    (-10.1, 48.7, None),
    (-10.3, 28.4, None),
    (-10.6, 7.2, Some(-0.1)),
    (-10.6, 1.5, Some(6.2)),
];
const LONG_ROBE_OLD: Old = [
    (0.0, 51.3, None),
    (0.0, 67.1, None),
    (0.0, 84.7, Some(0.5)),
    (10.1, 73.8, Some(-0.1)),
    (23.0, 73.8, Some(-0.1)),
    (36.6, 73.8, Some(-0.1)),
    (6.4, 48.7, None),
    (7.9, 26.9, None),
    (9.4, 4.1, Some(-0.1)),
    (9.4, 1.5, Some(6.2)),
    (-10.1, 73.8, Some(-0.1)),
    (-23.0, 73.8, Some(-0.1)),
    (-36.6, 73.8, Some(-0.1)),
    (-7.0, 48.7, None),
    (-8.8, 26.9, None),
    (-10.6, 4.1, Some(-0.1)),
    (-10.6, 1.5, Some(6.2)),
];
const FLOOR_ROBE_OLD: Old = [
    (0.0, 51.3, None),
    (0.0, 67.1, None),
    (0.0, 84.7, Some(0.5)),
    (10.1, 73.8, Some(-0.1)),
    (23.0, 73.8, Some(-0.1)),
    (36.6, 73.8, Some(-0.1)),
    (6.4, 48.7, None),
    (8.1, 26.9, None),
    (9.7, 4.1, Some(-0.1)),
    (10.9, 1.5, Some(5.8)),
    (-10.1, 73.8, Some(-0.1)),
    (-23.0, 73.8, Some(-0.1)),
    (-36.6, 73.8, Some(-0.1)),
    (-7.0, 48.7, None),
    (-8.8, 26.9, None),
    (-10.6, 4.1, Some(-0.1)),
    (-11.5, 1.5, Some(5.8)),
];
const CHILD_SKIRT_OLD: Old = [
    (0.0, 32.5, None),
    (0.0, 49.1, None),
    (0.0, 63.0, Some(-0.1)),
    (7.2, 56.2, Some(-0.1)),
    (15.4, 56.2, Some(-0.1)),
    (24.9, 56.2, Some(-0.1)),
    (9.5, 30.5, None),
    (9.6, 19.1, None),
    (9.7, 7.2, Some(-0.1)),
    (9.7, 1.5, Some(6.2)),
    (-7.2, 56.2, Some(-0.1)),
    (-15.4, 56.2, Some(-0.1)),
    (-24.9, 56.2, Some(-0.1)),
    (-9.8, 30.5, None),
    (-10.0, 19.1, None),
    (-10.3, 7.2, Some(-0.1)),
    (-10.3, 1.5, Some(6.2)),
];
const THIN_HAT_OLD: Old = [
    (0.0, 45.0, None),
    (0.0, 48.6, None),
    (0.0, 55.9, Some(0.1)),
    (14.7, 50.2, Some(-0.5)),
    (28.6, 50.2, Some(-0.5)),
    (29.3, 35.0, Some(-0.5)),
    (7.5, 43.2, None),
    (7.9, 26.9, None),
    (10.6, 10.0, Some(-0.2)),
    (7.6, 1.5, Some(0.7)),
    (-14.9, 50.2, Some(-0.5)),
    (-28.8, 50.2, Some(-0.5)),
    (-29.5, 35.0, Some(-0.5)),
    (-7.8, 43.2, None),
    (-8.2, 26.9, None),
    (-11.2, 10.0, Some(-0.2)),
    (-8.2, 1.5, Some(0.7)),
];

/// The guess is, joint for joint, what it was before the legs were followed.
fn assert_unchanged(rig: &AutoRig, old: &Old) {
    const SIDE: [&str; 7] = ["upper_arm", "lower_arm", "hand", "upper_leg", "lower_leg", "foot", "toes"];
    let sides = ["l", "r"].iter().flat_map(|side| SIDE.iter().map(move |joint| format!("{joint}_{side}")));
    let names = ["hips", "chest", "head"].map(String::from).into_iter().chain(sides);
    for (name, (left, up, forward)) in names.zip(old) {
        let joint = &rig.file.joints[&name];
        assert_eq!((joint.left, joint.up, joint.forward), (*left, *up, *forward), "{name} of {:?}", rig.file.model);
    }
}

#[test]
fn the_examples_are_guessed_as_before() {
    let (_folder, rig) = knight();
    assert_unchanged(&rig, &KNIGHT_OLD);
    let folder = tempfile::tempdir().unwrap();
    let model = folder.path().join("human.glb");
    std::fs::copy(Path::new(KNIGHT).join("../human/human.glb"), &model).unwrap();
    let mut file = RigFile::new(&model).unwrap();
    file.replace_skeleton = true;
    file.save(&RigFile::beside(&model)).unwrap();
    let mut rig = AutoRig::open(&RigFile::beside(&model), Kind::Biped).unwrap();
    rig.guess().unwrap();
    assert_unchanged(&rig, &HUMAN_OLD);
}

/// The knees, ankles and toes are each inside the leg of their own side.
fn feet_are_in_the_legs(rig: &AutoRig) {
    let marks = rig.marks().unwrap();
    for (side, sign) in [("l", 1.0), ("r", -1.0)] {
        for joint in ["lower_leg", "foot", "toes"] {
            let name = format!("{joint}_{side}");
            let [left, _, _] = rig.model.percent(marks.iter().find(|m| m.name == name).unwrap().at);
            assert!((left * sign - 9.5).abs() < 5.0, "{name} is {left} to the left");
        }
    }
}

#[test]
fn legs_under_skirts_and_robes_are_guessed_as_before() {
    let robed =
        |hem: f64, wide: f64| move |p: DVec3| upright(p) || arms_out(p) || skirt(p, 56.0, hem, wide) || standing(p);
    for (name, hem, wide, old) in [
        ("wide_skirt", 28.0, 30.0, &WIDE_SKIRT_OLD),
        ("long_robe", 8.0, 24.0, &LONG_ROBE_OLD),
        ("floor_robe", 0.0, 24.0, &FLOOR_ROBE_OLD),
    ] {
        let (_folder, rig) = person(name, robed(hem, wide));
        feet_are_in_the_legs(&rig);
        assert_unchanged(&rig, old);
    }
    let (_folder, rig) = person("child_skirt", child);
    feet_are_in_the_legs(&rig);
    assert_unchanged(&rig, &CHILD_SKIRT_OLD);
}

/// Thin bones, a wide hat and two panels of a coat. A stricter look at the shoulders once threw
/// away the right arms here and took the brim of the hat for them.
#[test]
fn thin_arms_under_a_wide_hat_are_guessed_as_before() {
    let (_folder, rig) = person("thin_hat", |p| {
        let (crotch, shoulder) = (22.0, 52.0);
        let bone = |x: f64| {
            (p.x - x).hypot(p.z) < 3.0 && p.y < crotch || within(p, [x - 4.0, 0.0, -4.0], [x + 4.0, 4.0, 10.0])
        };
        let coat = [1.0, -1.0].iter().any(|s| {
            (p.x - s * 11.0).abs() < 6.0 && p.z.abs() < 8.0 && p.y > 12.0 && p.y < 48.0
                || (p.x - s * 32.0).abs() < 5.0 && p.z.abs() < 3.0 && p.y > 24.0 && p.y < shoulder
        });
        bone(8.0)
            || bone(-8.0)
            || coat
            || within(p, [-9.0, crotch - 2.0, -5.0], [9.0, shoulder + 2.0, 5.0])
            || within(p, [-40.0, shoulder - 4.0, -3.0], [40.0, shoulder + 1.0, 3.0])
            || within(p, [-10.0, shoulder + 2.0, -9.0], [10.0, shoulder + 22.0, 9.0])
            || (p.y > shoulder + 18.0 && p.y < shoulder + 24.0 && p.x.hypot(p.z) < 30.0)
            || (p.y > shoulder + 22.0 && p.y < 100.0 && p.x.hypot(p.z) < (102.0 - p.y) * 0.5)
    });
    assert_unchanged(&rig, &THIN_HAT_OLD);
}

#[test]
fn a_knee_is_not_taken_into_a_sleeve_that_hangs_beside_it() {
    let (_folder, rig) = person("hanging", |p| {
        // Thicker than the leg, and at the height of the knee only.
        let sleeve =
            within(p, [17.0, 16.0, -8.0], [31.0, 40.0, 8.0]) || within(p, [27.0, 38.0, -2.0], [31.0, 76.0, 2.0]);
        upright(p) || arms_out(p) || sleeve || standing(p)
    });
    feet_are_in_the_legs(&rig);
}

/// The surface of a solid in cubes of `step` percent, over the space that a cartoon body takes.
fn fine(step: f64, solid: impl Fn(DVec3) -> bool) -> (Vec<f32>, Vec<u32>) {
    let low = DVec3::new(-58.0, 0.0, -14.0);
    let size = [116.0, 100.0, 28.0].map(|far: f64| (far / step).ceil() as i32);
    let at = |c: [i32; 3]| low + DVec3::new(f64::from(c[0]), f64::from(c[1]), f64::from(c[2])) * step;
    let index = |c: [i32; 3]| ((c[0] * size[1] + c[1]) * size[2] + c[2]) as usize;
    let cubes = || (0..size[0]).flat_map(|x| (0..size[1]).flat_map(move |y| (0..size[2]).map(move |z| [x, y, z])));
    let filled: Vec<bool> = cubes().map(|c| solid(at(c) + step / 2.0)).collect();
    let is = |c: [i32; 3]| (0..3).all(|k| c[k] >= 0 && c[k] < size[k]) && filled[index(c)];
    let mut known = std::collections::HashMap::new();
    let (mut points, mut triangles) = (Vec::<f32>::new(), Vec::<u32>::new());
    for c in cubes().filter(|c| is(*c)) {
        for (axis, way) in [(0, 1), (0, -1), (1, 1), (1, -1), (2, 1), (2, -1)] {
            let mut beside = c;
            beside[axis] += way;
            if is(beside) {
                continue;
            }
            let (u, v) = if way > 0 { ((axis + 1) % 3, (axis + 2) % 3) } else { ((axis + 2) % 3, (axis + 1) % 3) };
            let corner = [(0, 0), (1, 0), (1, 1), (0, 1)].map(|(a, b)| {
                let mut p = c;
                p[axis] += i32::from(way > 0);
                p[u] += a;
                p[v] += b;
                *known.entry(p).or_insert_with(|| {
                    points.extend(at(p).to_array().map(|v| (v * 0.017) as f32));
                    points.len() as u32 / 3 - 1
                })
            });
            triangles.extend([corner[0], corner[1], corner[2], corner[0], corner[2], corner[3]]);
        }
    }
    (points, triangles)
}

fn round(p: DVec3, a: DVec3, b: DVec3, thick: f64) -> bool {
    let t = ((p - a).dot(b - a) / (b - a).length_squared()).clamp(0.0, 1.0);
    p.distance(a + (b - a) * t) < thick
}

/// A stylised body with level arms that end at the wrists, 36 percent to each side.
fn cartoon(p: DVec3) -> bool {
    let limb = |x: f64| round(p, DVec3::new(x, 46.0, 0.0), DVec3::new(x * 7.0 / 6.0, 3.0, 0.0), 4.5);
    let foot = |x: f64| within(p, [x - 5.0, 0.0, -4.0], [x + 5.0, 5.0, 10.0]);
    within(p, [-11.0, 44.0, -7.0], [11.0, 78.0, 7.0])
        || within(p, [-4.0, 76.0, -4.0], [4.0, 82.0, 4.0])
        || round(p, DVec3::new(0.0, 89.0, 0.0), DVec3::new(0.0, 91.0, 0.0), 9.0)
        || round(p, DVec3::new(-36.0, 74.0, 0.0), DVec3::new(36.0, 74.0, 0.0), 3.5)
        || limb(6.0)
        || limb(-6.0)
        || foot(7.0)
        || foot(-7.0)
}

/// Short thick fingers on a chunky palm, and a thumb that points forward. The right hand of `q` is
/// the mirror of the left one. `long` is how much of a finger sticks out, in shares of its width.
fn cartoon_hand(q: DVec3, count: usize, thick: f64, long: f64) -> bool {
    hand_with_palm(q, 7.0, count, thick, long)
}

fn hand_with_palm(q: DVec3, palm: f64, count: usize, thick: f64, long: f64) -> bool {
    let q = DVec3::new(q.x.abs(), q.y, q.z);
    let (wrist, gap) = (36.0, thick / 3.0);
    let long = long * thick;
    let wide = count as f64 * thick + (count as f64 - 1.0) * gap;
    let finger = |i: usize| {
        let z = -wide / 2.0 + thick / 2.0 + i as f64 * (thick + gap);
        let tip = DVec3::new(wrist + palm + long - thick / 2.0, 74.0, z);
        round(q, DVec3::new(wrist + palm - 1.0, 74.0, z), tip, thick / 2.0)
    };
    let thumb = DVec3::new(wrist + palm * 0.35, 74.0, wide / 2.0 - 0.5);
    within(q, [wrist, 74.0 - thick * 0.75, -wide / 2.0], [wrist + palm, 74.0 + thick * 0.75, wide / 2.0])
        || (0..count).any(finger)
        || round(q, thumb, thumb + DVec3::new(0.6, 0.0, 0.8) * (long + 0.5), thick * 0.55)
}

/// The joints of the cartoon body. Its right side mirrors them.
fn cartoon_joints(file: &mut RigFile) {
    for (name, left, up) in [
        ("hips", 0.0, 48.0),
        ("chest", 0.0, 66.0),
        ("head", 0.0, 81.0),
        ("upper_arm_l", 11.0, 74.0),
        ("lower_arm_l", 23.0, 74.0),
        ("hand_l", 36.0, 74.0),
        ("upper_leg_l", 6.0, 45.0),
        ("lower_leg_l", 6.5, 25.0),
        ("foot_l", 7.0, 6.0),
        ("toes_l", 7.0, 2.0),
    ] {
        let forward = Some(if name == "toes_l" { 6.0 } else { 0.0 });
        file.joints.insert(name.into(), Joint { left, up, forward, ..Joint::default() });
    }
}

fn cartoon_with(hands: impl Fn(DVec3) -> bool) -> (tempfile::TempDir, AutoRig) {
    let folder = tempfile::tempdir().unwrap();
    let model = folder.path().join("cartoon.glb");
    let (points, triangles) = fine(0.5, |p| cartoon(p) || hands(p));
    write_glb(&model, &points, &triangles);
    let mut file = RigFile::new(&model).unwrap();
    cartoon_joints(&mut file);
    let path = RigFile::beside(&model);
    file.save(&path).unwrap();
    (folder, AutoRig::open(&path, Kind::Biped).unwrap())
}

#[test]
fn short_thick_fingers_of_a_cartoon_are_found() {
    // A hand with three fingers is not made to have five.
    for (count, thick, long) in [(4, 2.2, 1.2), (3, 2.8, 1.2), (3, 3.6, 2.0), (4, 3.0, 1.5)] {
        let (_folder, rig) = cartoon_with(|p| cartoon_hand(p, count, thick, long));
        let expected: Vec<usize> = (0..=count).collect();
        for found in rig.fingers().unwrap() {
            let digits: Vec<usize> = found.iter().map(|f| f.digit).collect();
            assert_eq!(digits, expected, "{count} fingers {thick} thick, {long} long");
        }
        let bound = rig.bind(&|_| ()).unwrap();
        assert_eq!(bound.whole, []);
        let fists = bound.poses.iter().find(|p| p.name == "fists").expect("the hands close");
        // Stubs that close all the way stretch a little, far from what would give the hand up.
        assert!(fists.torn.iter().all(|t| t.worst < 6.0), "{count} fingers {thick} thick: {:?}", fists.torn);
    }
}

#[test]
fn hands_without_fingers_stay_whole_and_that_is_said() {
    type Hand = fn(DVec3) -> bool;
    let stump: Hand = |q| round(q, DVec3::new(36.0, 74.0, 0.0), DVec3::new(42.0, 74.0, 0.0), 3.5);
    let block: Hand = |q| within(q, [36.0, 71.0, -5.0], [47.0, 77.0, 5.0]);
    let fist: Hand = |q| {
        let knuckle = |i: i32| {
            let z = -4.5 + 3.0 * f64::from(i);
            round(q, DVec3::new(45.0, 74.0, z), DVec3::new(45.5, 74.0, z), 1.6)
        };
        round(q, DVec3::new(41.0, 74.0, -2.0), DVec3::new(41.0, 74.0, 2.0), 5.0) || (0..4).any(knuckle)
    };
    let mitten: Hand = |q| {
        within(q, [36.0, 72.0, -5.0], [43.0, 76.0, 5.0])
            || round(q, DVec3::new(42.0, 74.0, -1.5), DVec3::new(48.0, 74.0, -1.5), 3.2)
            || round(q, DVec3::new(39.0, 74.0, 4.0), DVec3::new(43.0, 74.0, 9.0), 1.6)
    };
    for (name, hand) in [("stump", stump), ("block", block), ("fist", fist), ("mitten", mitten)] {
        let (_folder, rig) = cartoon_with(|p| hand(DVec3::new(p.x.abs(), p.y, p.z)));
        assert!(rig.fingers().unwrap().iter().all(Vec::is_empty), "{name}");
        if name == "stump" {
            let bound = rig.bind(&|_| ()).unwrap();
            let said: Vec<String> = bound.whole.iter().map(|w| w.describe()).collect();
            let line = |side| {
                format!(
                    "hand_{side}: no separate fingers found, it moves as a whole; mark them in [fingers] if it has some"
                )
            };
            assert_eq!(said, [line("l"), line("r")]);
        }
    }
}

/// The cartoon body with a hand of long fingers, as meshes of the names given.
fn long_fingers(meshes: impl FnOnce(Vec<f32>, Vec<u32>) -> Vec<Mesh>) -> (tempfile::TempDir, AutoRig) {
    let folder = tempfile::tempdir().unwrap();
    let model = folder.path().join("cartoon.glb");
    let (points, triangles) = fine(0.5, |p| cartoon(p) || hand_with_palm(p, 7.0, 4, 2.2, 3.0));
    write_meshes(&model, &meshes(points, triangles));
    let mut file = RigFile::new(&model).unwrap();
    cartoon_joints(&mut file);
    let path = RigFile::beside(&model);
    file.save(&path).unwrap();
    (folder, AutoRig::open(&path, Kind::Biped).unwrap())
}

/// A nail on each finger of both hands, each a small box of its own that lies flush in the skin.
fn nails() -> Mesh {
    let mut nails: Mesh = ("Nails", Vec::new(), Vec::new());
    let thumb = DVec3::new(38.45, 74.85, 5.0) + DVec3::new(0.6, 0.0, 0.8) * 5.8;
    let fingers = (0..4).map(|i| DVec3::new(47.9, 74.85, -4.4 + 2.933 * f64::from(i)));
    for at in fingers.chain([thumb]) {
        for side in [1.0, -1.0] {
            let start = nails.1.len() as u32 / 3;
            for k in 0..8u32 {
                let s = |b: u32| if k >> b & 1 == 1 { 1.0 } else { -1.0 };
                let p = DVec3::new(side * (at.x + 0.8 * s(0)), at.y + 0.15 * s(1), at.z + 0.5 * s(2));
                nails.1.extend(p.to_array().map(|v| (v * 0.017) as f32));
            }
            for [a, b, c, d] in [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]] {
                nails.2.extend([a, b, c, a, c, d].map(|k: u32| start + k));
            }
        }
    }
    nails
}

/// The same body with the last third of every finger as a closed piece of its own, which begins a
/// hair beyond where the rest ends.
fn last_segments() -> Vec<Mesh> {
    let whole = |p: DVec3| cartoon(p) || hand_with_palm(p, 7.0, 4, 2.2, 3.0);
    let end = |p: DVec3| {
        let (x, z) = (p.x.abs(), p.z);
        let thumb = (x - 38.45) * 0.6 + (z - 5.0) * 0.8;
        x > 47.0 || (z > 6.5 && thumb > 5.0)
    };
    let (points, triangles) = fine(0.5, |p| whole(p) && !end(p));
    let (mut ends, of_ends) = fine(0.5, |p| whole(p) && end(p));
    ends.chunks_mut(3).for_each(|p| p[0] += 0.03 * 0.017 * p[0].signum());
    vec![("Body", points, triangles), ("Ends", ends, of_ends)]
}

/// A nail or the last segment of a finger is a piece of its own and no finger: the fingers stay
/// where they are found in the whole hand.
#[test]
fn a_piece_at_the_end_of_a_finger_is_not_taken_for_it() {
    let (_plain_folder, plain) = long_fingers(|points, triangles| vec![("Body", points, triangles)]);
    let plain = plain.fingers().unwrap();
    assert!(plain.iter().all(|hand| hand.len() == 5), "{plain:?}");
    let with_nails = long_fingers(|points, triangles| vec![("Body", points, triangles), nails()]);
    for (name, (_folder, rig)) in [("nails", with_nails), ("segments", long_fingers(|_, _| last_segments()))] {
        let found = rig.fingers().unwrap();
        for (found, plain) in found.iter().zip(&plain) {
            assert_eq!(found.len(), plain.len(), "{name}");
            for (found, plain) in found.iter().zip(plain) {
                // In percent of the height, which is 100. A piece of its own changes a little what is seen.
                let off = found.at.iter().zip(plain.at).map(|(a, b)| a.distance(b) / 0.017).fold(0.0, f32::max);
                assert!(off < 1.5, "{name}: finger {} is {off} off", plain.digit);
            }
        }
        let bound = rig.bind(&|_| ()).unwrap();
        let fists = bound.poses.iter().find(|p| p.name == "fists").unwrap();
        assert!(fists.fingers.is_empty() && fists.open.is_empty(), "{name}: {:?} {:?}", fists.fingers, fists.open);
    }
}

/// A mesh with a name of its own.
type Mesh = (&'static str, Vec<f32>, Vec<u32>);

fn write_meshes(path: &Path, meshes: &[Mesh]) {
    let mut data: Vec<u8> = Vec::new();
    let (mut views, mut accessors, mut shapes, mut nodes) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for (i, (name, points, triangles)) in meshes.iter().enumerate() {
        let from = data.len();
        data.extend(points.iter().flat_map(|v| v.to_le_bytes()));
        let split = data.len();
        data.extend(triangles.iter().flat_map(|v| v.to_le_bytes()));
        views.push(json!({"buffer": 0, "byteOffset": from, "byteLength": split - from}));
        views.push(json!({"buffer": 0, "byteOffset": split, "byteLength": data.len() - split}));
        accessors.push(json!({"bufferView": 2 * i, "componentType": 5126, "count": points.len() / 3, "type": "VEC3",
                              "min": [-9, -9, -9], "max": [9, 9, 9]}));
        accessors
            .push(json!({"bufferView": 2 * i + 1, "componentType": 5125, "count": triangles.len(), "type": "SCALAR"}));
        shapes.push(json!({"primitives": [{"attributes": {"POSITION": 2 * i}, "indices": 2 * i + 1}]}));
        nodes.push(json!({"name": name, "mesh": i}));
    }
    let mut text = json!({
        "asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": (0..meshes.len()).collect::<Vec<_>>()}],
        "nodes": nodes, "meshes": shapes, "buffers": [{"byteLength": data.len()}], "bufferViews": views,
        "accessors": accessors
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

/// Adds a tube around a line. Its section has the half widths `half` along `across`, and is the
/// rounder the nearer `round` is to 1. `skip` leaves out what is inside an armhole.
fn tube(
    mesh: &mut Mesh,
    [from, to]: [DVec3; 2],
    across: [DVec3; 2],
    half: [f64; 2],
    round: f64,
    skip: &dyn Fn(DVec3) -> bool,
) {
    const AROUND: u32 = 48;
    let rows = from.distance(to).ceil() as u32;
    let start = mesh.1.len() as u32 / 3;
    let mut places = Vec::new();
    for row in 0..=rows {
        let center = from.lerp(to, f64::from(row) / f64::from(rows));
        for k in 0..AROUND {
            let turn = f64::from(k) / f64::from(AROUND) * std::f64::consts::TAU;
            let shape = |v: f64| v.signum() * v.abs().powf(round);
            let p = center + across[0] * shape(turn.cos()) * half[0] + across[1] * shape(turn.sin()) * half[1];
            places.push(p);
            mesh.1.extend(p.to_array().map(|v| (v * 0.017) as f32));
        }
    }
    for row in 0..rows {
        for k in 0..AROUND {
            let at = |row: u32, k: u32| row * AROUND + k % AROUND;
            for t in
                [[at(row, k), at(row + 1, k), at(row + 1, k + 1)], [at(row, k), at(row + 1, k + 1), at(row, k + 1)]]
            {
                if !t.iter().all(|i| skip(places[*i as usize])) {
                    mesh.2.extend(t.map(|i| start + i));
                }
            }
        }
    }
}

/// The cartoon body in a shirt, a collar and a belt of separate flaps, each a thin shell `off`
/// percent from the body.
fn dressed_cartoon(off: f64) -> (tempfile::TempDir, AutoRig) {
    let v = DVec3::new;
    let (points, triangles) = fine(0.8, |p| cartoon(p) || hand_with_palm(p, 6.0, 4, 2.6, 1.6));
    let body: Mesh = ("Body", points, triangles);
    let mut shirt: Mesh = ("Shirt", Vec::new(), Vec::new());
    let armhole = |p: DVec3| p.x.abs() > 9.0 && (p.y - 74.0).hypot(p.z) < 3.5 + off;
    tube(
        &mut shirt,
        [v(0.0, 53.0, 0.0), v(0.0, 76.0, 0.0)],
        [DVec3::X, DVec3::Z],
        [11.0 + off, 7.0 + off],
        0.3,
        &armhole,
    );
    for side in [1.0, -1.0] {
        let ends = [v(12.0 * side, 74.0, 0.0), v(24.0 * side, 74.0, 0.0)];
        tube(&mut shirt, ends, [DVec3::Y * side, DVec3::Z], [3.5 + off; 2], 1.0, &|_| false);
    }
    let mut collar: Mesh = ("Collar", Vec::new(), Vec::new());
    let around = [4.0 + off; 2];
    tube(&mut collar, [v(0.0, 77.0, 0.0), v(0.0, 79.0, 0.0)], [DVec3::X, DVec3::Z], around, 0.3, &|_| false);
    // Twelve flaps with small gaps between them, as a net of straps is made.
    let mut belt: Mesh = ("Belt", Vec::new(), Vec::new());
    for flap in 0..12 {
        let start = belt.1.len() as u32 / 3;
        for row in 0..=6 {
            for k in 0..=4 {
                let turn = (f64::from(flap) + 0.04 + 0.23 * f64::from(k)) / 12.0 * std::f64::consts::TAU;
                let shape = |v: f64| v.signum() * v.abs().powf(0.3);
                let p = v(
                    shape(turn.cos()) * (11.0 + off),
                    46.0 + 4.0 * f64::from(row) / 6.0,
                    shape(turn.sin()) * (7.0 + off),
                );
                belt.1.extend(p.to_array().map(|v| (v * 0.017) as f32));
            }
        }
        for (row, k) in (0..6).flat_map(|row| (0..4).map(move |k| (row, k))) {
            let at = |row: u32, k: u32| start + row * 5 + k;
            belt.2.extend([
                at(row, k),
                at(row + 1, k),
                at(row + 1, k + 1),
                at(row, k),
                at(row + 1, k + 1),
                at(row, k + 1),
            ]);
        }
    }
    let folder = tempfile::tempdir().unwrap();
    let model = folder.path().join("dressed.glb");
    write_meshes(&model, &[body, shirt, collar, belt]);
    let mut file = RigFile::new(&model).unwrap();
    cartoon_joints(&mut file);
    let path = RigFile::beside(&model);
    file.save(&path).unwrap();
    (folder, AutoRig::open(&path, Kind::Biped).unwrap())
}

#[test]
fn clothes_that_lie_over_the_body_move_with_it() {
    // Close, far enough for a sleeve and the side of the shirt to be joined up in the voxels, and loose.
    for off in [1.0, 2.8, 3.0] {
        let (_folder, rig) = dressed_cartoon(off);
        let bound = rig.bind(&|_| ()).unwrap();
        for pose in bound.poses.iter().filter(|p| p.name != "fists") {
            assert_eq!(pose.damage, [], "{off} {}", pose.name);
            assert_eq!(pose.torn, [], "{off} {}", pose.name);
        }
    }
}

#[test]
fn a_clip_is_checked_for_what_lies_over_the_body() {
    let (_folder, rig) = dressed_cartoon(2.8);
    let saved = rig.save(&rig.bind(&|_| ()).unwrap()).unwrap();
    let (_, mut new) = Character::load(&saved.character).unwrap();
    let lean = "name = \"t\"\nframes = 20\n[[key]]\nframe = 0\n[key.set]\nchest = [0, 0, 0]\n\
                [[key]]\nframe = 10\n[key.set]\nchest = [10, 25, 0]\n";
    let clip = Clip::parse(lean).unwrap();
    let lines = |rig: &core::Rig| {
        let report = check(&clip, rig, &solve(&clip, rig));
        report.checks.into_iter().filter(|c| c.kind == core::check::Kind::Pieces).collect::<Vec<_>>()
    };
    let right = lines(&new);
    assert!(!right.is_empty() && right.iter().all(|c| c.passed()), "{right:?}");

    // A shirt that goes only half the way of the body under it, as with weights of its own.
    let shirt = new.mesh.parts.iter().find(|p| p.node == "Shirt").unwrap().vertices.clone();
    for vertex in &mut new.mesh.vertices[shirt] {
        vertex.weights.iter_mut().for_each(|w| w.1 /= 2.0);
        vertex.weights.push((Bone::Hips, 0.5));
    }
    let wrong = lines(&new);
    let shirt: Vec<_> = wrong.iter().filter(|c| !c.passed() && c.what.starts_with("Shirt at ")).collect();
    // One line for the piece, however many things are wrong with it and in however many frames.
    let [shirt] = shirt.as_slice() else { panic!("{wrong:?}") };
    assert!(shirt.what.contains("the body comes through it") && shirt.frames.contains(&10), "{shirt:?}");
    // It is told and does not fail the clip, because nobody can repair skin from a clip.
    let report = check(&clip, &new, &solve(&clip, &new));
    assert!(report.warnings().any(|c| c.what == shirt.what));
    assert!(report.issues().all(|c| c.kind != core::check::Kind::Pieces), "{:?}", report.issues().collect::<Vec<_>>());
}

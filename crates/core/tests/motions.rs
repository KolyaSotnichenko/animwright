//! Motion files without a model, added to a character.

use std::path::{Path, PathBuf};

use animwright_core::own::{MOTIONS, Player, motion_only};
use animwright_core::{Character, Motion, Rig};
use glam::{Quat, Vec3};
use serde_json::{Value, json};

const CHOP: &str = "1H_Melee_Attack_Chop";

fn example(file: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples").join(file)
}

fn parts(glb: &[u8]) -> (Value, Vec<u8>) {
    let length = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
    (serde_json::from_slice(&glb[20..20 + length]).unwrap(), glb[28 + length..].to_vec())
}

fn glb(json: &Value, bin: &[u8]) -> Vec<u8> {
    let mut text = json.to_string().into_bytes();
    text.resize(text.len().next_multiple_of(4), b' ');
    let mut out = b"glTF".to_vec();
    for number in [2, 28 + text.len() + bin.len(), text.len()] {
        out.extend((number as u32).to_le_bytes());
    }
    out.extend(b"JSON");
    out.extend(text);
    out.extend((bin.len() as u32).to_le_bytes());
    out.extend(b"BIN\0");
    out.extend(bin);
    out
}

/// The skeleton of the knight and one of his animations, without the model. Every bone is renamed by
/// `name`, and every length written `unit` times as large.
fn motion(name: impl Fn(&str) -> String, unit: f32) -> Vec<u8> {
    let (mut json, mut bin) = parts(&std::fs::read(example("knight/Knight.glb")).unwrap());
    let top = json.as_object_mut().unwrap();
    for gone in ["meshes", "skins", "materials", "textures", "images", "samplers"] {
        top.remove(gone);
    }
    let attack = json["animations"].as_array().unwrap().iter().find(|a| a["name"] == "1H_Melee_Attack_Chop").unwrap();
    json["animations"] = json!([attack]);
    for node in json["nodes"].as_array_mut().unwrap() {
        let node = node.as_object_mut().unwrap();
        node.remove("mesh");
        node.remove("skin");
        if let Some(own) = node.get("name").and_then(Value::as_str) {
            node.insert("name".into(), name(own).into());
        }
        if let Some(t) = node.get_mut("translation") {
            *t = t.as_array().unwrap().iter().map(|v| json!(v.as_f64().unwrap() * f64::from(unit))).collect();
        }
    }
    let channels = json["animations"][0]["channels"].clone();
    let mut done = Vec::new();
    for channel in channels.as_array().unwrap() {
        if channel["target"]["path"] != "translation" {
            continue;
        }
        let sampler = channel["sampler"].as_u64().unwrap() as usize;
        let accessor = json["animations"][0]["samplers"][sampler]["output"].as_u64().unwrap() as usize;
        if done.contains(&accessor) {
            continue;
        }
        done.push(accessor);
        let accessor = &json["accessors"][accessor];
        let view = &json["bufferViews"][accessor["bufferView"].as_u64().unwrap() as usize];
        let at = view["byteOffset"].as_u64().unwrap_or(0) + accessor["byteOffset"].as_u64().unwrap_or(0);
        let stride = view["byteStride"].as_u64().unwrap_or(12) as usize;
        for i in 0..accessor["count"].as_u64().unwrap() as usize {
            for axis in 0..3 {
                let from = at as usize + i * stride + axis * 4;
                let value = f32::from_le_bytes(bin[from..from + 4].try_into().unwrap()) * unit;
                bin[from..from + 4].copy_from_slice(&value.to_le_bytes());
            }
        }
    }
    glb(&json, &bin)
}

fn knight() -> (Vec<u8>, Character, Rig) {
    let (character, rig) = Character::load(&example("knight/character.toml")).unwrap();
    let model = std::fs::read(example("knight/Knight.glb")).unwrap();
    (model, character, rig)
}

/// How far the joints of the two motions are from each other at the most, in metres.
fn apart(a: &Motion, b: &Motion) -> f64 {
    assert_eq!(a.frames.len(), b.frames.len());
    let frames = a.frames.iter().zip(&b.frames);
    frames
        .flat_map(|(a, b)| a.bones.iter().map(|(bone, p)| p.position.distance(b.bones[bone].position)))
        .fold(0.0, f64::max)
}

#[test]
fn a_motion_file_moves_the_character_as_its_own_animation_does() {
    let (model, character, rig) = knight();
    let mut player = Player::new(&model, &character).unwrap();
    let own = player.play(&rig, "1H_Melee_Attack_Chop", 30.0).unwrap();
    let before = player.list().len();

    let file = motion(|n| n.into(), 1.0);
    assert!(motion_only(&file) && !motion_only(&model));
    let (fit, _) = player.add(&file, CHOP).unwrap();
    assert_eq!((fit.animations.clone(), fit.refused), (vec!["1H_Melee_Attack_Chop 2".to_owned()], false));
    assert_eq!((fit.matched, fit.unknown.len(), fit.absent.len()), (fit.moved, 0, 0));
    assert_eq!(player.list().len(), before + 1);
    assert!(apart(&own, &player.play(&rig, "1H_Melee_Attack_Chop 2", 30.0).unwrap()) < 1e-4);
}

#[test]
fn a_motion_in_other_units_and_with_other_prefixes_fits_too() {
    let (model, character, rig) = knight();
    let mut player = Player::new(&model, &character).unwrap();
    let own = player.play(&rig, "1H_Melee_Attack_Chop", 30.0).unwrap();
    let (fit, _) = player.add(&motion(|n| format!("mixamorig:{n}"), 100.0), CHOP).unwrap();
    assert_eq!((fit.matched, fit.refused), (fit.moved, false));
    let played = player.play(&rig, "1H_Melee_Attack_Chop 2", 30.0).unwrap();
    assert!(apart(&own, &played) < 1e-3, "{}", apart(&own, &played));
}

#[test]
fn bones_that_do_not_match_are_named_and_another_skeleton_is_refused() {
    let (model, character, _) = knight();
    let mut player = Player::new(&model, &character).unwrap();
    let odd = |n: &str| if n == "upperarm.l" { "tentacle".into() } else { n.to_owned() };
    let fit = player.fit(&motion(odd, 1.0), CHOP).unwrap();
    assert_eq!(fit.unknown, ["tentacle"]);
    assert_eq!(fit.absent, ["upperarm.l"]);
    assert!(!fit.refused);

    let other = motion(|n| format!("other_{n}"), 1.0);
    let fit = player.fit(&other, CHOP).unwrap();
    assert!(fit.refused && fit.matched == 0, "{fit:?}");
    let refused = player.add(&other, CHOP).unwrap_err().to_string();
    assert!(refused.contains("another skeleton"), "{refused}");
}

#[test]
fn a_motion_kept_beside_the_character_is_found_again() {
    let (model, character, rig) = knight();
    let folder = tempfile::tempdir().unwrap();
    let mut player = Player::new(&model, &character).unwrap();
    let (_, kept) = player.add(&motion(|n| n.into(), 1.0), CHOP).unwrap();
    std::fs::create_dir(folder.path().join(MOTIONS)).unwrap();
    std::fs::write(folder.path().join(MOTIONS).join("chop.glb"), kept).unwrap();

    let again = Player::with_motions(&model, &character, folder.path()).unwrap();
    assert_eq!(again.list().len(), player.list().len());
    again.play(&rig, "1H_Melee_Attack_Chop 2", 30.0).unwrap();
}

/// The turn of a quarter about an axis of the bone, as other programs set their bones.
const OTHER: Quat = Quat::from_xyzw(std::f32::consts::FRAC_1_SQRT_2, 0.0, 0.0, std::f32::consts::FRAC_1_SQRT_2);

/// The same motion from a file whose bones are set along other axes. With `lowered` its rest pose
/// holds the left arm lower as well. The animation itself looks as it did.
fn other_axes(lowered: f32) -> Vec<u8> {
    let (mut json, mut bin) = parts(&motion(|n| n.into(), 1.0));
    let quat = |v: &Value, or: Quat| {
        v.as_array().map_or(or, |a| Quat::from_array(std::array::from_fn(|i| a[i].as_f64().unwrap() as f32)))
    };
    let count = json["nodes"].as_array().unwrap().len();
    let parents: Vec<Option<usize>> = (0..count)
        .map(|i| {
            (0..count).find(|p| {
                json["nodes"][*p]["children"].as_array().is_some_and(|c| c.iter().any(|c| c.as_u64() == Some(i as u64)))
            })
        })
        .collect();
    let above = |i: usize| if parents[i].is_some() { OTHER } else { Quat::IDENTITY };
    for i in 0..count {
        let node = json["nodes"][i].as_object_mut().unwrap();
        let mut turn = quat(node.get("rotation").unwrap_or(&Value::Null), Quat::IDENTITY);
        if node.get("name").and_then(Value::as_str) == Some("upperarm.l") {
            turn = Quat::from_rotation_z(lowered) * turn;
        }
        let turn = above(i).inverse() * turn * OTHER;
        node.insert("rotation".into(), json!(turn.to_array()));
        if let Some(t) = node.get_mut("translation") {
            let place = Vec3::from_array(std::array::from_fn(|k| t[k].as_f64().unwrap() as f32));
            *t = json!((above(i).inverse() * place).to_array());
        }
    }
    let mut done = Vec::new();
    let animation = json["animations"][0].clone();
    for channel in animation["channels"].as_array().unwrap() {
        let node = channel["target"]["node"].as_u64().unwrap() as usize;
        let turns = channel["target"]["path"] == "rotation";
        if !turns && channel["target"]["path"] != "translation" {
            continue;
        }
        let sampler = &animation["samplers"][channel["sampler"].as_u64().unwrap() as usize];
        let index = sampler["output"].as_u64().unwrap() as usize;
        let accessor = &json["accessors"][index];
        let view = &json["bufferViews"][accessor["bufferView"].as_u64().unwrap() as usize];
        let at = view["byteOffset"].as_u64().unwrap_or(0) + accessor["byteOffset"].as_u64().unwrap_or(0);
        let width = if turns { 4 } else { 3 };
        let stride = view["byteStride"].as_u64().unwrap_or(4 * width) as usize;
        assert_eq!(accessor["componentType"], 5126);
        // Channels may share their values, which must be changed once.
        if done.contains(&at) {
            continue;
        }
        done.push(at);
        for key in 0..accessor["count"].as_u64().unwrap() as usize {
            let from = at as usize + key * stride;
            let read = |k: usize| f32::from_le_bytes(bin[from + k * 4..][..4].try_into().unwrap());
            let new = if turns {
                let turn = Quat::from_xyzw(read(0), read(1), read(2), read(3));
                (above(node).inverse() * turn * OTHER).to_array().to_vec()
            } else {
                (above(node).inverse() * Vec3::new(read(0), read(1), read(2))).to_array().to_vec()
            };
            for (k, value) in new.into_iter().enumerate() {
                bin[from + k * 4..][..4].copy_from_slice(&value.to_le_bytes());
            }
        }
    }
    glb(&json, &bin)
}

#[test]
fn a_motion_with_bones_set_along_other_axes_is_turned_to_fit() {
    let (model, character, rig) = knight();
    for lowered in [0.0, 0.7] {
        let mut player = Player::new(&model, &character).unwrap();
        let own = player.play(&rig, "1H_Melee_Attack_Chop", 30.0).unwrap();
        let (fit, _) = player.add(&other_axes(lowered), CHOP).unwrap();
        assert!(fit.retargeted && !fit.refused, "{fit:?}");
        let played = player.play(&rig, "1H_Melee_Attack_Chop 2", 30.0).unwrap();
        let far = apart(&own, &played);
        assert!(far < 1e-2, "with the arm lowered by {lowered}: {far}");
    }
    // Bones set alike are taken as they are.
    let player = Player::new(&model, &character).unwrap();
    assert!(!player.fit(&motion(|n| n.into(), 1.0), CHOP).unwrap().retargeted);
}

/// The skeleton of the wolf with a bow of two of its bones, the whole of it turned by `turn` at its
/// topmost node, in the rest pose and in a key of its own, as a file lies that was written with
/// another side up.
fn wolf_motion(turn: Quat, name: &str) -> Vec<u8> {
    let (mut json, mut bin) = parts(&std::fs::read(example("wolf/Wolf.glb")).unwrap());
    let top = json.as_object_mut().unwrap();
    for gone in ["meshes", "skins", "materials", "textures", "images", "samplers", "animations"] {
        top.remove(gone);
    }
    let nodes = json["nodes"].as_array_mut().unwrap();
    for node in nodes.iter_mut() {
        let node = node.as_object_mut().unwrap();
        node.remove("mesh");
        node.remove("skin");
    }
    let at = |nodes: &[Value], wanted: &str| nodes.iter().position(|n| n["name"] == wanted).unwrap();
    let rest = |node: &Value| {
        node["rotation"]
            .as_array()
            .map_or(Quat::IDENTITY, |q| Quat::from_array(std::array::from_fn(|k| q[k].as_f64().unwrap() as f32)))
    };
    let armature = at(nodes, "WolfArmature");
    let turned = turn * rest(&nodes[armature]);
    nodes[armature]["rotation"] = json!(turned.to_array());
    let mut keys = vec![(armature, turned, turned)];
    for bone in ["Bone.001", "Bone.005"] {
        let node = at(nodes, bone);
        let own = rest(&nodes[node]);
        keys.push((node, own, own * Quat::from_rotation_x(0.6)));
    }

    let mut push = |json: &mut Value, values: &[f32], kind: &str, count: usize| {
        let offset = bin.len();
        bin.extend(values.iter().flat_map(|v| v.to_le_bytes()));
        let views = json["bufferViews"].as_array_mut().unwrap();
        views.push(json!({"buffer": 0, "byteOffset": offset, "byteLength": values.len() * 4}));
        let view = views.len() - 1;
        let accessors = json["accessors"].as_array_mut().unwrap();
        accessors.push(json!({"bufferView": view, "componentType": 5126, "count": count, "type": kind,
            "min": [0.0], "max": [1.0]}));
        if kind != "SCALAR" {
            let last = accessors.last_mut().unwrap().as_object_mut().unwrap();
            last.remove("min");
            last.remove("max");
        }
        accessors.len() - 1
    };
    let times = push(&mut json, &[0.0, 1.0], "SCALAR", 2);
    let (mut samplers, mut channels) = (Vec::new(), Vec::new());
    for (node, from, to) in keys {
        let values: Vec<f32> = from.to_array().into_iter().chain(to.to_array()).collect();
        let output = push(&mut json, &values, "VEC4", 2);
        channels.push(json!({"sampler": samplers.len(), "target": {"node": node, "path": "rotation"}}));
        samplers.push(json!({"input": times, "output": output}));
    }
    json["animations"] = json!([{"name": name, "samplers": samplers, "channels": channels}]);
    json["buffers"] = json!([{"byteLength": bin.len()}]);
    glb(&json, &bin)
}

#[test]
fn a_motion_whose_whole_skeleton_lies_another_way_is_stood_up_and_not_turned_bone_by_bone() {
    let (character, rig) = Character::load(&example("wolf/character.toml")).unwrap();
    let model = std::fs::read(example("wolf/Wolf.glb")).unwrap();
    let mut player = Player::new(&model, &character).unwrap();
    player.add(&wolf_motion(Quat::IDENTITY, "bow"), "upright").unwrap();
    let own = player.play(&rig, "upright", 30.0).unwrap();
    // It does move something.
    assert!(apart(&own, &Motion { frames: vec![own.frames[0].clone(); own.frames.len()] }) > 0.01);

    for turn in [Quat::from_rotation_x(std::f32::consts::FRAC_PI_2), Quat::from_rotation_z(std::f32::consts::PI)] {
        let mut player = Player::new(&model, &character).unwrap();
        let (fit, _) = player.add(&wolf_motion(turn, "bow"), "lying").unwrap();
        assert!(!fit.retargeted && !fit.refused, "{turn}: {fit:?}");
        let far = apart(&own, &player.play(&rig, "lying", 30.0).unwrap());
        assert!(far < 1e-4, "{turn}: {far}");
    }
}

#[test]
fn added_animations_are_called_after_their_file() {
    let (character, _) = Character::load(&example("wolf/character.toml")).unwrap();
    let model = std::fs::read(example("wolf/Wolf.glb")).unwrap();
    let mut player = Player::new(&model, &character).unwrap();
    let names =
        |player: &Player, take: &str| player.fit(&wolf_motion(Quat::IDENTITY, take), "Howl").unwrap().animations;
    for take in ["Scene", "Take 001", "mixamo.com", "WolfArmature|Scene", "Bow"] {
        assert_eq!(names(&player, take), ["Howl"], "{take}");
    }

    let (mut json, bin) = parts(&wolf_motion(Quat::IDENTITY, "Scene"));
    let mut second = json["animations"][0].clone();
    second["name"] = json!("Bow");
    json["animations"].as_array_mut().unwrap().push(second);
    let (fit, kept) = player.add(&glb(&json, &bin), "Howl").unwrap();
    assert_eq!(fit.animations, ["Howl: 1", "Howl: Bow"]);
    // A kept file has its names already.
    let mut again = Player::new(&model, &character).unwrap();
    assert_eq!(again.add_kept(&kept).unwrap().0.animations, fit.animations);
}

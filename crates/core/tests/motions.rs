//! Motion files without a model, added to a character.

use std::path::{Path, PathBuf};

use animwright_core::own::{MOTIONS, Player, motion_only};
use animwright_core::{Character, Motion, Rig};
use glam::{Quat, Vec3};
use serde_json::{Value, json};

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
    let (fit, _) = player.add(&file).unwrap();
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
    let (fit, _) = player.add(&motion(|n| format!("mixamorig:{n}"), 100.0)).unwrap();
    assert_eq!((fit.matched, fit.refused), (fit.moved, false));
    let played = player.play(&rig, "1H_Melee_Attack_Chop 2", 30.0).unwrap();
    assert!(apart(&own, &played) < 1e-3, "{}", apart(&own, &played));
}

#[test]
fn bones_that_do_not_match_are_named_and_another_skeleton_is_refused() {
    let (model, character, _) = knight();
    let mut player = Player::new(&model, &character).unwrap();
    let odd = |n: &str| if n == "upperarm.l" { "tentacle".into() } else { n.to_owned() };
    let fit = player.fit(&motion(odd, 1.0)).unwrap();
    assert_eq!(fit.unknown, ["tentacle"]);
    assert_eq!(fit.absent, ["upperarm.l"]);
    assert!(!fit.refused);

    let other = motion(|n| format!("other_{n}"), 1.0);
    let fit = player.fit(&other).unwrap();
    assert!(fit.refused && fit.matched == 0, "{fit:?}");
    let refused = player.add(&other).unwrap_err().to_string();
    assert!(refused.contains("another skeleton"), "{refused}");
}

#[test]
fn a_motion_kept_beside_the_character_is_found_again() {
    let (model, character, rig) = knight();
    let folder = tempfile::tempdir().unwrap();
    let mut player = Player::new(&model, &character).unwrap();
    let (_, kept) = player.add(&motion(|n| n.into(), 1.0)).unwrap();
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
        let (fit, _) = player.add(&other_axes(lowered)).unwrap();
        assert!(fit.retargeted && !fit.refused, "{fit:?}");
        let played = player.play(&rig, "1H_Melee_Attack_Chop 2", 30.0).unwrap();
        let far = apart(&own, &played);
        assert!(far < 1e-2, "with the arm lowered by {lowered}: {far}");
    }
    // Bones set alike are taken as they are.
    let player = Player::new(&model, &character).unwrap();
    assert!(!player.fit(&motion(|n| n.into(), 1.0)).unwrap().retargeted);
}

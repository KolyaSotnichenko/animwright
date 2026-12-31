//! Bones with the names of a face, on every kind of model: an object has no face, and no name of a
//! bone may make the engine fail.

use animwright_core::object::posed;
use animwright_core::rig::Kind;
use animwright_core::{Character, Clip, Motion, Rig, anatomy, check, solve};
use serde_json::{Value, json};

/// Every name that the face is found by, as programs spell them.
const NAMES: [&str; 14] = [
    "Jaw",
    "jaw",
    "LowerJaw",
    "lower_jaw",
    "JawRoot",
    "Mandible",
    "Eye_L",
    "Eye_R",
    "eye.l",
    "EyeBall_L",
    "eyeball_r",
    "FaceEye_L",
    "Adj_Eye_R",
    "mixamorig:Jaw",
];

/// A skeleton with one box of skin at every joint. `parent` is a place in the list.
fn model(joints: &[(&str, Option<usize>, [f32; 3])]) -> Vec<u8> {
    let mut blob: Vec<u8> = Vec::new();
    let mut views: Vec<Value> = Vec::new();
    let mut accessors: Vec<Value> = Vec::new();
    let mut add = |blob: &mut Vec<u8>,
                   bytes: Vec<u8>,
                   kind: u32,
                   count: usize,
                   what: &str,
                   bounds: Option<([f32; 3], [f32; 3])>| {
        blob.resize(blob.len().next_multiple_of(4), 0);
        views.push(json!({"buffer": 0, "byteOffset": blob.len(), "byteLength": bytes.len()}));
        blob.extend(bytes);
        let mut accessor = json!({"bufferView": views.len() - 1, "componentType": kind, "count": count, "type": what});
        if let Some((low, high)) = bounds {
            accessor["min"] = json!(low);
            accessor["max"] = json!(high);
        }
        accessors.push(accessor);
        accessors.len() - 1
    };
    let floats = |all: &[f32]| all.iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<u8>>();

    let (mut positions, mut bones, mut weights, mut indices) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let (mut low, mut high) = ([f32::MAX; 3], [f32::MIN; 3]);
    for (j, (_, _, at)) in joints.iter().enumerate() {
        let start = (positions.len() / 3) as u16;
        for corner in 0..8 {
            let p: [f32; 3] = std::array::from_fn(|k| at[k] + if corner >> k & 1 == 1 { 0.05 } else { -0.05 });
            (0..3).for_each(|k| (low[k], high[k]) = (low[k].min(p[k]), high[k].max(p[k])));
            positions.extend(p);
            bones.extend([j as u8, 0, 0, 0]);
            weights.extend([1.0f32, 0.0, 0.0, 0.0]);
        }
        for face in [[0, 1, 3, 2], [4, 6, 7, 5], [0, 4, 5, 1], [2, 3, 7, 6], [0, 2, 6, 4], [1, 5, 7, 3]] {
            indices.extend([0, 1, 2, 0, 2, 3].map(|i| start + face[i]));
        }
    }
    let count = positions.len() / 3;
    let position = add(&mut blob, floats(&positions), 5126, count, "VEC3", Some((low, high)));
    let joint = add(&mut blob, bones, 5121, count, "VEC4", None);
    let weight = add(&mut blob, floats(&weights), 5126, count, "VEC4", None);
    let index =
        add(&mut blob, indices.iter().flat_map(|i| i.to_le_bytes()).collect(), 5123, indices.len(), "SCALAR", None);
    let inverse: Vec<f32> = joints
        .iter()
        .flat_map(|(_, _, at)| {
            [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, -at[0], -at[1], -at[2], 1.0]
        })
        .collect();
    let inverse = add(&mut blob, floats(&inverse), 5126, joints.len(), "MAT4", None);

    let mut nodes: Vec<Value> = joints
        .iter()
        .enumerate()
        .map(|(i, (name, parent, at))| {
            let from = parent.map_or([0.0; 3], |p| joints[p].2);
            let children: Vec<usize> = (0..joints.len()).filter(|c| joints[*c].1 == Some(i)).collect();
            let mut node = json!({"name": name, "translation": std::array::from_fn::<f32, 3, _>(|k| at[k] - from[k])});
            if !children.is_empty() {
                node["children"] = json!(children);
            }
            node
        })
        .collect();
    nodes.push(json!({"name": "Skin", "mesh": 0, "skin": 0}));
    let tops: Vec<usize> = (0..nodes.len()).filter(|i| joints.get(*i).is_none_or(|j| j.1.is_none())).collect();
    let all: Vec<usize> = (0..joints.len()).collect();
    let document = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": tops}],
        "nodes": nodes,
        "skins": [{"joints": all, "inverseBindMatrices": inverse}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": position, "JOINTS_0": joint, "WEIGHTS_0": weight}, "indices": index}]}],
        "accessors": accessors,
        "bufferViews": views,
        "buffers": [{"byteLength": blob.len().next_multiple_of(4)}],
    });
    let mut text = document.to_string().into_bytes();
    text.resize(text.len().next_multiple_of(4), b' ');
    blob.resize(blob.len().next_multiple_of(4), 0);
    let mut out = b"glTF".to_vec();
    for number in [2, (12 + 8 + text.len() + 8 + blob.len()) as u32, text.len() as u32] {
        out.extend(number.to_le_bytes());
    }
    out.extend(b"JSON");
    out.extend(text);
    out.extend((blob.len() as u32).to_le_bytes());
    out.extend(b"BIN\0");
    out.extend(blob);
    out
}

type Joint<'a> = (&'a str, Option<usize>, [f32; 3]);

fn object(name: &str) -> Vec<u8> {
    model(&[
        ("Machine", None, [0.0, 0.0, 0.0]),
        ("Carriage", Some(0), [0.0, 0.5, 0.0]),
        (name, Some(1), [0.0, 0.8, 0.3]),
    ])
}

/// A two-legged body with one more joint under `parent`, a place in the list: 3 is the head.
fn biped(name: &str, parent: usize) -> Vec<u8> {
    let mut joints: Vec<Joint> = vec![
        ("hips", None, [0.0, 1.0, 0.0]),
        ("spine", Some(0), [0.0, 1.2, 0.0]),
        ("chest", Some(1), [0.0, 1.4, 0.0]),
        ("head", Some(2), [0.0, 1.7, 0.0]),
    ];
    for (side, x) in [("l", 0.2), ("r", -0.2)] {
        let leak = |text: String| -> &'static str { text.leak() };
        let at = joints.len();
        joints.extend([
            (leak(format!("upper_arm_{side}")), Some(2), [x, 1.4, 0.0]),
            (leak(format!("lower_arm_{side}")), Some(at), [2.0 * x, 1.4, 0.0]),
            (leak(format!("hand_{side}")), Some(at + 1), [3.0 * x, 1.4, 0.0]),
            (leak(format!("upper_leg_{side}")), Some(0), [x / 2.0, 0.95, 0.0]),
            (leak(format!("lower_leg_{side}")), Some(at + 3), [x / 2.0, 0.5, 0.02]),
            (leak(format!("foot_{side}")), Some(at + 4), [x / 2.0, 0.08, 0.0]),
        ]);
    }
    joints.push((name, Some(parent), [0.0, 1.65, 0.1]));
    model(&joints)
}

/// A four-legged body. The extra joint hangs from `parent`, or from nothing.
fn creature(name: &str, parent: Option<usize>) -> Vec<u8> {
    let mut joints: Vec<Joint> =
        vec![("body", None, [0.0, 0.8, 0.0]), ("neck", Some(0), [0.0, 1.0, 0.6]), ("head", Some(1), [0.0, 1.2, 0.8])];
    for (leg, x, z) in [("front_l", 0.3, 0.5), ("front_r", -0.3, 0.5), ("back_l", 0.3, -0.5), ("back_r", -0.3, -0.5)] {
        let leak = |text: String| -> &'static str { text.leak() };
        let at = joints.len();
        joints.extend([
            (leak(format!("leg_{leg}")), Some(0), [x, 0.75, z]),
            (leak(format!("shin_{leg}")), Some(at), [x, 0.4, z + 0.05]),
            (leak(format!("foot_{leg}")), Some(at + 1), [x, 0.05, z]),
        ]);
    }
    joints.push((name, parent, [0.0, 1.1, 0.9]));
    model(&joints)
}

/// Nothing of the rig may be left without a place in any picture of it.
fn placed(rig: &Rig, motion: &Motion, what: &str) {
    for frame in &motion.frames {
        for bone in &rig.bones {
            assert!(frame.bones.contains_key(&bone.bone), "{what}: {} has no place", bone.name);
        }
        for bone in rig.surface.keys() {
            assert!(frame.bones.contains_key(bone), "{what}: skin follows a bone without a place");
        }
    }
}

/// Plays a clip that uses every channel of the face there is.
fn moves(rig: &Rig, what: &str) {
    placed(rig, &Motion::at_rest(rig), what);
    let mut pose = String::new();
    for name in ["jaw", "eyes"] {
        if let Some(channel) = rig.channel(name) {
            pose += &format!("{name} = {:?}\n", vec![1.0; channel.default.len()]);
        }
    }
    let clip = Clip::parse(&format!("name = 't'\nframes = 4\n[[key]]\nframe = 0\n[key.set]\n{pose}")).unwrap();
    clip.fits(rig).unwrap();
    let motion = solve(&clip, rig);
    placed(rig, &motion, what);
    check(&clip, rig, &motion);
}

#[test]
fn an_object_has_no_face() {
    for name in NAMES {
        // As the window asks for it: all pieces, and one chosen piece that leaves the others alone.
        for part in [
            vec![],
            vec![anatomy::Part { name: "carriage".into(), bones: vec!["Carriage".into()], ..Default::default() }],
        ] {
            let character = Character { kind: Kind::Object, part, ..Character::default() };
            let rig = Rig::from_glb(&object(name), &character).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(rig.details.face.is_none() && rig.details.hands.is_empty(), "{name}");
            // What is called jaw may well be a part of the object, but never a channel of a face.
            assert!(rig.channels.iter().all(|c| c.row.as_deref() != Some("face")), "{name}");
            moves(&rig, name);
            let channel = rig.channels.first().map_or(String::new(), |c| c.name.clone());
            placed(&rig, &Motion { frames: vec![posed(&rig, &channel, 1.0)] }, name);
        }
    }
}

#[test]
fn a_biped_keeps_its_face() {
    for name in NAMES {
        let rig = Rig::from_glb(&biped(name, 3), &Character::default()).unwrap_or_else(|e| panic!("{name}: {e}"));
        let channel = if name.to_lowercase().contains("eye") { "eyes" } else { "jaw" };
        assert!(rig.channel(channel).is_some(), "{name}");
        moves(&rig, name);
    }
}

#[test]
fn a_creature_keeps_its_face_wherever_the_bone_hangs() {
    let character = Character { kind: Kind::Creature, ..Character::default() };
    for name in NAMES {
        for parent in [Some(2), None] {
            let rig = Rig::from_glb(&creature(name, parent), &character).unwrap_or_else(|e| panic!("{name}: {e}"));
            moves(&rig, &format!("{name} under {parent:?}"));
        }
    }
}

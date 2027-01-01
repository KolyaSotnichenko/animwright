//! A GLB that keeps a size and a turn on its armature and on its meshes, as one made of an FBX from
//! Blender does: engines must get it without them.

use std::collections::BTreeMap;

use animwright_core::clean::clean;
use animwright_core::export::Exporter;
use animwright_core::own::Player;
use animwright_core::{Bone, Character, Motion, Rig};
use glam::{DMat4, DQuat, DVec3};
use serde_json::{Value, json};

/// Name, parent and place of the head of every bone, in metres with Y up.
const BONES: [(&str, Option<&str>, [f64; 3]); 18] = [
    ("root", None, [0.0, 0.0, 0.0]),
    ("hips", Some("root"), [0.0, 1.0, 0.0]),
    ("spine", Some("hips"), [0.0, 1.15, 0.0]),
    ("chest", Some("spine"), [0.0, 1.35, 0.0]),
    ("head", Some("chest"), [0.0, 1.6, 0.0]),
    ("upperarm.l", Some("chest"), [0.2, 1.5, 0.0]),
    ("lowerarm.l", Some("upperarm.l"), [0.5, 1.5, 0.0]),
    ("hand.l", Some("lowerarm.l"), [0.8, 1.5, 0.0]),
    ("upperarm.r", Some("chest"), [-0.2, 1.5, 0.0]),
    ("lowerarm.r", Some("upperarm.r"), [-0.5, 1.5, 0.0]),
    ("hand.r", Some("lowerarm.r"), [-0.8, 1.5, 0.0]),
    ("upperleg.l", Some("hips"), [0.12, 1.0, 0.0]),
    ("lowerleg.l", Some("upperleg.l"), [0.12, 0.55, 0.0]),
    ("foot.l", Some("lowerleg.l"), [0.12, 0.1, 0.0]),
    ("upperleg.r", Some("hips"), [-0.12, 1.0, 0.0]),
    ("lowerleg.r", Some("upperleg.r"), [-0.12, 0.55, 0.0]),
    ("foot.r", Some("lowerleg.r"), [-0.12, 0.1, 0.0]),
    ("tail", Some("hips"), [0.0, 1.0, -0.2]),
];

#[derive(Default)]
struct File {
    blob: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
}

impl File {
    fn add(&mut self, bytes: &[u8], count: usize, component: u32, kind: &str) -> usize {
        self.views.push(json!({"buffer": 0, "byteOffset": self.blob.len(), "byteLength": bytes.len()}));
        self.blob.extend(bytes);
        self.blob.resize(self.blob.len().next_multiple_of(4), 0);
        let view = self.views.len() - 1;
        self.accessors.push(json!({"bufferView": view, "componentType": component, "count": count, "type": kind}));
        self.accessors.len() - 1
    }

    fn floats(&mut self, numbers: &[f32], parts: usize, kind: &str) -> usize {
        let bytes: Vec<u8> = numbers.iter().flat_map(|n| n.to_le_bytes()).collect();
        self.add(&bytes, numbers.len() / parts, 5126, kind)
    }

    fn glb(self, mut document: Value) -> Vec<u8> {
        document["asset"] = json!({"version": "2.0"});
        document["bufferViews"] = json!(self.views);
        document["accessors"] = json!(self.accessors);
        document["buffers"] = json!([{"byteLength": self.blob.len()}]);
        let mut text = document.to_string().into_bytes();
        text.resize(text.len().next_multiple_of(4), b' ');
        let mut out = Vec::from(*b"glTF");
        let size = 12 + 8 + text.len() + 8 + self.blob.len();
        for number in [2, size as u32, text.len() as u32] {
            out.extend(number.to_le_bytes());
        }
        out.extend(b"JSON");
        out.extend(text);
        out.extend((self.blob.len() as u32).to_le_bytes());
        out.extend(b"BIN\0");
        out.extend(self.blob);
        out
    }
}

/// The turn and size that Blender puts on the armature and on each mesh: Z up in metres to Y up in
/// centimetres.
fn armature() -> DMat4 {
    DMat4::from_scale_rotation_translation(
        DVec3::splat(100.0),
        DQuat::from_rotation_x(-std::f64::consts::FRAC_PI_2),
        DVec3::ZERO,
    )
}

fn placed(name: &str) -> Value {
    let (scale, turn, _) = armature().to_scale_rotation_translation();
    json!({"name": name, "rotation": turn.as_quat().to_array(), "scale": scale.as_vec3().to_array()})
}

fn head(name: &str) -> DVec3 {
    DVec3::from_array(BONES.iter().find(|b| b.0 == name).unwrap().2)
}

/// The nodes of the skeleton: "Rig" at 1, and bone `i` of `BONES` at `2 + i`.
fn bones(nodes: &mut Vec<Value>) {
    nodes.push(placed("Rig"));
    nodes[0]["children"] = json!([1]);
    // The turn of the root takes that of the armature back, as in Blender's files.
    let back = DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2);
    for (name, parent, at) in BONES {
        let from = parent.map_or(DVec3::ZERO, head);
        let mut node = json!({"name": name, "translation": (DVec3::from_array(at) - from).as_vec3().to_array()});
        if parent.is_none() {
            node["rotation"] = json!(back.as_quat().to_array());
        }
        nodes.push(node);
    }
    for (i, (_, parent, _)) in BONES.iter().enumerate() {
        let above = parent.map_or(1, |p| 2 + BONES.iter().position(|b| b.0 == p).unwrap());
        match nodes[above]["children"].as_array_mut() {
            Some(children) => children.push(json!(2 + i)),
            None => nodes[above]["children"] = json!([2 + i]),
        }
    }
}

/// Where a bone is in the scene: in centimetres.
fn world(name: &str) -> DMat4 {
    DMat4::from_scale_rotation_translation(DVec3::splat(100.0), DQuat::IDENTITY, head(name) * 100.0)
}

/// A small pyramid around a place of the scene, in the space of the mesh.
fn pyramid(at: DVec3) -> Vec<DVec3> {
    let points = [[0.05, -0.05, 0.05], [-0.05, -0.05, 0.05], [0.0, -0.05, -0.05], [0.0, 0.08, 0.0]];
    let back = armature().inverse();
    points.iter().map(|p| back.transform_point3((at + DVec3::from_array(*p)) * 100.0)).collect()
}

fn primitive(file: &mut File, points: &[DVec3]) -> Value {
    let numbers: Vec<f32> = points.iter().flat_map(|p| p.as_vec3().to_array()).collect();
    let positions = file.floats(&numbers, 3, "VEC3");
    let low = points.iter().copied().fold(DVec3::INFINITY, DVec3::min).as_vec3();
    let high = points.iter().copied().fold(DVec3::NEG_INFINITY, DVec3::max).as_vec3();
    file.accessors[positions]["min"] = json!(low.to_array());
    file.accessors[positions]["max"] = json!(high.to_array());
    let indices: Vec<u8> = (0..points.len() as u16 / 4)
        .flat_map(|p| [0, 1, 2, 0, 3, 1, 1, 3, 2, 2, 3, 0].map(|i| p * 4 + i))
        .flat_map(u16::to_le_bytes)
        .collect();
    let indices = file.add(&indices, indices.len() / 2, 5123, "SCALAR");
    json!({"attributes": {"POSITION": positions}, "indices": indices})
}

/// A mesh that these bones move, each a pyramid of it, with a skin of its own.
fn skinned(file: &mut File, names: &[&str]) -> (Value, Value) {
    let points: Vec<DVec3> = names.iter().flat_map(|n| pyramid(head(n))).collect();
    let mut part = primitive(file, &points);
    let joints: Vec<u8> =
        (0..points.len()).flat_map(|i| [(i / 4) as u16, 0, 0, 0]).flat_map(u16::to_le_bytes).collect();
    part["attributes"]["JOINTS_0"] = json!(file.add(&joints, points.len(), 5123, "VEC4"));
    let weights: Vec<f32> = (0..points.len()).flat_map(|_| [1.0, 0.0, 0.0, 0.0]).collect();
    part["attributes"]["WEIGHTS_0"] = json!(file.floats(&weights, 4, "VEC4"));
    // As three.js writes it: the inverse of where the bone is, times where the mesh is.
    let inverse: Vec<f32> =
        names.iter().flat_map(|n| (world(n).inverse() * armature()).as_mat4().to_cols_array()).collect();
    let inverse = file.floats(&inverse, 16, "MAT4");
    let joints: Vec<usize> = names.iter().map(|n| 2 + BONES.iter().position(|b| b.0 == *n).unwrap()).collect();
    (json!({"primitives": [part]}), json!({"joints": joints, "inverseBindMatrices": inverse}))
}

/// One animation of three keys: the armature moves a little, with its turn and size written out as
/// Blender does, the hips rise and the head and an arm turn.
fn animation(file: &mut File) -> Value {
    let times = file.floats(&[0.0, 0.5, 1.0], 1, "SCALAR");
    file.accessors[times]["min"] = json!([0.0]);
    file.accessors[times]["max"] = json!([1.0]);
    let (mut samplers, mut channels) = (Vec::new(), Vec::new());
    let mut channel = |file: &mut File, node: usize, path: &str, numbers: Vec<f32>| {
        let parts = numbers.len() / 3;
        let output = file.floats(&numbers, parts, if parts == 4 { "VEC4" } else { "VEC3" });
        channels.push(json!({"sampler": samplers.len(), "target": {"node": node, "path": path}}));
        samplers.push(json!({"input": times, "output": output}));
    };
    let (scale, turn, _) = armature().to_scale_rotation_translation();
    channel(file, 1, "rotation", [turn.as_quat().to_array(); 3].concat());
    channel(file, 1, "scale", [scale.as_vec3().to_array(); 3].concat());
    // The armature itself steps aside too, in the units of the scene.
    channel(file, 1, "translation", vec![0.0, 0.0, 0.0, 30.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
    let node = |name: &str| 2 + BONES.iter().position(|b| b.0 == name).unwrap();
    channel(file, node("hips"), "translation", vec![0.0, 1.0, 0.0, 0.0, 1.2, 0.1, 0.0, 1.0, 0.0]);
    for (name, angle) in [("head", 0.6_f32), ("upperarm.l", 1.1)] {
        let keys = [0.0, angle, 0.0].map(|a| glam::Quat::from_rotation_x(a).to_array());
        channel(file, node(name), "rotation", keys.concat());
    }
    json!({"name": "Nod", "samplers": samplers, "channels": channels})
}

/// The model as three.js writes it from such an FBX: two skinned meshes and a sword in a hand.
fn model() -> Vec<u8> {
    let mut file = File::default();
    let mut nodes = vec![json!({})];
    bones(&mut nodes);
    // The root moves no vertex, as usual.
    let upper: Vec<&str> = BONES[1..11].iter().map(|b| b.0).collect();
    let lower: Vec<&str> = BONES[11..].iter().map(|b| b.0).collect();
    let mut meshes = Vec::new();
    let mut skins = Vec::new();
    for (name, names) in [("Body", upper), ("Legs", lower)] {
        let (mesh, skin) = skinned(&mut file, &names);
        meshes.push(mesh);
        skins.push(skin);
        let mut node = placed(name);
        node["mesh"] = json!(skins.len() - 1);
        node["skin"] = json!(skins.len() - 1);
        let place = nodes.len();
        nodes[0]["children"].as_array_mut().unwrap().push(json!(place));
        nodes.push(node);
    }
    // A stiff part under a bone, with a place and a turn of its own there.
    let sword = primitive(&mut file, &pyramid(DVec3::ZERO));
    meshes.push(json!({"primitives": [sword]}));
    let hand = 2 + BONES.iter().position(|b| b.0 == "hand.r").unwrap();
    nodes[hand]["children"] = json!([nodes.len()]);
    nodes.push(json!({"name": "Sword", "mesh": 2, "translation": [-0.1, 0.0, 0.3], "rotation": [0.0, 0.70710677, 0.0, 0.70710677]}));
    let animation = animation(&mut file);
    file.glb(json!({
        "scene": 0, "scenes": [{"nodes": [0]}], "nodes": nodes, "meshes": meshes, "skins": skins,
        "animations": [animation],
    }))
}

/// A motion of the same skeleton, without a model.
fn motion() -> Vec<u8> {
    let mut file = File::default();
    let mut nodes = vec![json!({})];
    bones(&mut nodes);
    let mut animation = animation(&mut file);
    animation["name"] = json!("Wave");
    file.glb(json!({"scene": 0, "scenes": [{"nodes": [0]}], "nodes": nodes, "animations": [animation]}))
}

fn character() -> Character {
    Character { scale: Some(0.01), ..Character::default() }
}

struct Read {
    document: gltf::Document,
    blob: Vec<u8>,
    above: Vec<Option<usize>>,
}

impl Read {
    fn new(bytes: &[u8]) -> Self {
        let gltf::Gltf { document, blob } = gltf::Gltf::from_slice(bytes).unwrap();
        let mut above = vec![None; document.nodes().len()];
        document.nodes().for_each(|n| n.children().for_each(|c| above[c.index()] = Some(n.index())));
        Self { document, blob: blob.unwrap(), above }
    }

    fn local(&self) -> Vec<DMat4> {
        self.document.nodes().map(|n| glam::Mat4::from_cols_array_2d(&n.transform().matrix()).as_dmat4()).collect()
    }

    /// Every vertex at one key of the animation, or at rest. With `applied`, the node of a skinned
    /// mesh moves it too, which the format says not to do and Unreal does.
    fn vertices(&self, key: Option<usize>, applied: bool) -> Vec<DVec3> {
        let data = |_: gltf::Buffer| Some(self.blob.as_slice());
        let mut local = self.local();
        for channel in self.document.animations().flat_map(|a| a.channels().collect::<Vec<_>>()) {
            let Some(key) = key else { break };
            let node = &mut local[channel.target().node().index()];
            let (mut scale, mut turn, mut place) = node.to_scale_rotation_translation();
            match channel.reader(data).read_outputs().unwrap() {
                gltf::animation::util::ReadOutputs::Translations(mut all) => {
                    place = glam::Vec3::from(all.nth(key).unwrap()).as_dvec3();
                }
                gltf::animation::util::ReadOutputs::Rotations(all) => {
                    turn = glam::Quat::from_array(all.into_f32().nth(key).unwrap()).as_dquat().normalize();
                }
                gltf::animation::util::ReadOutputs::Scales(mut all) => {
                    scale = glam::Vec3::from(all.nth(key).unwrap()).as_dvec3();
                }
                _ => {}
            }
            *node = DMat4::from_scale_rotation_translation(scale, turn, place);
        }
        let world =
            |i: usize| std::iter::successors(Some(i), |i| self.above[*i]).fold(DMat4::IDENTITY, |m, i| local[i] * m);
        let mut out = Vec::new();
        for node in self.document.nodes() {
            let Some(mesh) = node.mesh() else { continue };
            for primitive in mesh.primitives() {
                let reader = primitive.reader(data);
                let places = reader.read_positions().unwrap().map(|p| glam::Vec3::from(p).as_dvec3());
                let Some(skin) = node.skin() else {
                    out.extend(places.map(|p| world(node.index()).transform_point3(p)));
                    continue;
                };
                let inverse = skin.reader(data).read_inverse_bind_matrices().unwrap();
                let bones: Vec<DMat4> = skin
                    .joints()
                    .zip(inverse)
                    .map(|(j, m)| world(j.index()) * glam::Mat4::from_cols_array_2d(&m).as_dmat4())
                    .collect();
                let own = if applied { world(node.index()) } else { DMat4::IDENTITY };
                let ties = reader.read_joints(0).unwrap().into_u16().zip(reader.read_weights(0).unwrap().into_f32());
                out.extend(places.zip(ties).map(|(p, (slots, weights))| {
                    let part = |k: usize| bones[slots[k] as usize].transform_point3(p) * f64::from(weights[k]);
                    own.transform_point3((0..4).map(part).sum())
                }));
            }
        }
        out
    }

    /// Nothing is left that one program applies and another passes over, and no node has a size.
    fn assert_clean(&self) {
        let skinned: Vec<usize> = self.document.skins().flat_map(|s| s.joints().map(|j| j.index())).collect();
        for (i, (node, local)) in self.document.nodes().zip(self.local()).enumerate() {
            let name = node.name().unwrap_or_default();
            let (scale, turn, _) = local.to_scale_rotation_translation();
            assert!(scale.abs_diff_eq(DVec3::ONE, 1e-4), "{name} has a size of {scale}");
            if node.skin().is_some() {
                assert!(self.above[i].is_none(), "{name} is a skinned mesh below another node");
                assert!(local.abs_diff_eq(DMat4::IDENTITY, 1e-5), "{name} is a skinned mesh with a transform");
            }
            let mut line = std::iter::successors(Some(i), |i| self.above[*i]);
            if !line.any(|i| skinned.contains(&i)) {
                assert!(turn.angle_between(DQuat::IDENTITY) < 1e-4, "{name} above the skeleton is turned");
            }
        }
    }
}

fn corners(points: &[DVec3]) -> [DVec3; 2] {
    let all = || points.iter().copied();
    [all().fold(DVec3::INFINITY, DVec3::min), all().fold(DVec3::NEG_INFINITY, DVec3::max)]
}

/// The same points, whatever their order.
fn assert_same(a: &[DVec3], b: &[DVec3], off: f64, what: &str) {
    assert_eq!(a.len(), b.len(), "{what}");
    for (from, to) in [(a, b), (b, a)] {
        for p in from {
            let near = to.iter().map(|q| q.distance(*p)).fold(f64::INFINITY, f64::min);
            assert!(near < off, "{what}: a vertex at {p} is off by {near}");
        }
    }
}

/// Animwright's own view of the model, in the axes of glTF.
fn view(rig: &Rig, motion: Option<(&Motion, usize)>) -> Vec<DVec3> {
    rig.mesh
        .vertices
        .iter()
        .map(|v| {
            let p = motion.map_or(v.position, |(motion, frame)| {
                let bones = &motion.frames[frame].bones;
                let part =
                    |(b, w): &(Bone, f64)| (bones[b].position + bones[b].turn * (v.position - rig.joints[b])) * *w;
                v.weights.iter().map(part).sum()
            });
            DVec3::new(p.x, p.z, -p.y)
        })
        .collect()
}

#[test]
fn engines_see_the_size_and_the_axes_of_the_view() {
    let bytes = model();
    let rig = Rig::from_glb(&bytes, &character()).unwrap();
    let tall = corners(&view(&rig, None))[1].y;
    assert!((1.6..1.75).contains(&tall), "{tall}");

    // The model as it was made of the FBX, and as it is kept now.
    for bytes in [bytes.clone(), clean(&bytes).unwrap().unwrap()] {
        let exporter = Exporter::new(&bytes, &character()).unwrap();
        let written = Read::new(&exporter.character());
        written.assert_clean();
        let (plain, applied) = (written.vertices(None, false), written.vertices(None, true));
        assert_same(&plain, &applied, 1e-5, "the two readings");
        assert_same(&applied, &view(&rig, None), 1e-5, "the view");
        // The box that the engine must find, in engine axes.
        let seen: Vec<DVec3> = applied.iter().map(|p| DVec3::new(p.x, -p.z, p.y)).collect();
        for (given, found) in exporter.bounds().into_iter().zip(corners(&seen)) {
            assert!(given.distance(found) < 1e-5, "{given} and {found}");
        }

        let player = Player::new(&bytes, &character()).unwrap();
        let (_, motion) = player.clip(&rig, "Nod").unwrap();
        let clip = Read::new(&exporter.clip("Nod", &motion, 30.0, true));
        clip.assert_clean();
        for frame in [0, 15, 30] {
            assert_same(&clip.vertices(Some(frame), true), &view(&rig, Some((&motion, frame))), 5e-4, "a clip");
        }
    }
}

#[test]
fn cleaning_moves_nothing() {
    let bytes = model();
    let cleaned = clean(&bytes).unwrap().unwrap();
    let (before, after) = (Read::new(&bytes), Read::new(&cleaned));
    after.assert_clean();
    assert!(clean(&cleaned).unwrap().is_none(), "there is nothing left to clean");
    assert_eq!(after.document.skins().len(), 2);
    let names = |read: &Read| {
        let mut all: Vec<String> = read.document.nodes().filter_map(|n| n.name().map(str::to_owned)).collect();
        all.sort();
        all
    };
    assert_eq!(names(&before), names(&after));
    // The units of the file stay, so the scale of the character still holds.
    for key in [None, Some(0), Some(1), Some(2)] {
        assert_same(&after.vertices(key, true), &before.vertices(key, false), 1e-3, "a key");
    }
    let [a, b] = [&bytes, &cleaned].map(|bytes| Rig::from_glb(bytes, &character()).unwrap());
    assert_same(&view(&a, None), &view(&b, None), 1e-5, "the view");
    for (bone, place) in &a.joints {
        assert!(place.distance(b.joints[bone]) < 1e-5, "{bone:?}");
    }
}

#[test]
fn a_motion_file_fits_the_model_before_and_after_it_was_cleaned() {
    let bytes = model();
    let rig = Rig::from_glb(&bytes, &character()).unwrap();
    let own = Player::new(&bytes, &character()).unwrap().clip(&rig, "Nod").unwrap().1;
    for bytes in [bytes.clone(), clean(&bytes).unwrap().unwrap()] {
        let mut player = Player::new(&bytes, &character()).unwrap();
        let (fit, kept) = player.add(&motion(), "Wave").unwrap();
        assert_eq!((fit.animations.as_slice(), fit.retargeted), (&["Wave".to_owned()][..], false), "{fit:?}");
        assert!(fit.unknown.is_empty(), "{fit:?}");
        // The file is kept as it came, and read again later.
        let mut again = Player::new(&bytes, &character()).unwrap();
        again.add_kept(&kept).unwrap();
        for player in [&player, &again] {
            let (_, added) = player.clip(&rig, "Wave").unwrap();
            assert_eq!(added.frames.len(), own.frames.len());
            for frame in [0, 15, 30] {
                assert_same(&view(&rig, Some((&added, frame))), &view(&rig, Some((&own, frame))), 5e-4, "a frame");
            }
        }
        let places: BTreeMap<usize, f64> =
            [0, 15].map(|f| (f, own.frames[f].bones[&Bone::Hips].position.z)).into_iter().collect();
        assert!((places[&15] - places[&0] - 0.2).abs() < 1e-3, "the hips rise by {}", places[&15] - places[&0]);
    }
}

//! Things that are not bodies: parts, axes, limits, tracks, and what the checks find in them.

use std::path::{Path, PathBuf};

use animwright_core::check::Kind;
use animwright_core::export::Exporter;
use animwright_core::{Bone, Character, Clip, Frame, Motion, Report, Rig, check, solve};
use glam::{DMat4, DQuat, DVec3};

fn examples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples")
}

/// An example with another character.toml.
fn load(folder: &str, text: Option<&str>) -> Result<(Character, Rig), animwright_core::Error> {
    let file = examples().join(folder).join("character.toml");
    let mut character = Character::read(&file)?;
    if let Some(text) = text {
        character = toml::from_str(text)?;
    }
    character.model = file.with_file_name(&character.model);
    let rig = Rig::from_glb(&std::fs::read(&character.model).unwrap(), &character)?;
    Ok((character, rig))
}

fn play(rig: &Rig, text: &str) -> (Motion, Report) {
    let clip = Clip::parse(&format!("name = 'test'\n{text}")).unwrap();
    clip.fits(rig).unwrap();
    let motion = solve(&clip, rig);
    let report = check(&clip, rig, &motion);
    (motion, report)
}

fn bone(rig: &Rig, name: &str) -> Bone {
    rig.find(name).unwrap_or_else(|| panic!("no {name}"))
}

/// Where a point of a part is, given by where it is at rest.
fn at(rig: &Rig, frame: &Frame, name: &str, rest: DVec3) -> DVec3 {
    let bone = bone(rig, name);
    frame.bones[&bone].carry(rest - rig.joints[&bone])
}

fn pivot(rig: &Rig, name: &str) -> DVec3 {
    rig.object.as_ref().unwrap().piece(name).unwrap().pivot
}

#[test]
fn every_object_example_passes_its_checks() {
    for (folder, clip) in [("digger", "dig.toml"), ("fridge", "open.toml"), ("turret", "fire.toml")] {
        let (_, rig) = load(folder, None).unwrap();
        let clip = Clip::load(&examples().join(folder).join(clip), &rig).unwrap();
        let report = check(&clip, &rig, &solve(&clip, &rig));
        assert!(report.passed(), "{folder}: {:?}", report.issues().collect::<Vec<_>>());
    }
}

#[test]
fn a_model_without_any_setup_moves_piece_by_piece() {
    let (_, rig) = load("fridge", Some("kind = 'object'\nmodel = 'Fridge.glb'")).unwrap();
    let names: Vec<_> = rig.bones.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(names, ["body", "door_freezer", "door_fridge"]);
    let (motion, _) = play(
        &rig,
        "frames = 4\n[[key]]\nframe = 0\n[[key]]\nframe = 4\n[key.set]\ndoor_fridge = [0, 0.5, 0]\n\
         door_fridge_turn = [0, 90, 0]\nbody = [0, 0, 1]\nbody_size = 2",
    );
    let end = &motion.frames[4];
    let hinge = pivot(&rig, "door_fridge");
    // The body lies at the origin, so everything is twice as far from it, one unit up.
    let wanted = (hinge + DVec3::NEG_Y * 0.5) * 2.0 + DVec3::Z;
    assert!(at(&rig, end, "door_fridge", hinge).distance(wanted) < 1e-9);
    assert!(at(&rig, end, "door_fridge", hinge + DVec3::X).distance(wanted + DVec3::Y * 2.0) < 1e-9);
}

#[test]
fn a_door_turns_about_its_hinge_and_stops_at_its_limits() {
    let (_, rig) = load("fridge", None).unwrap();
    let swing = |to: f64| {
        play(
            &rig,
            &format!(
                "frames = 20\n[[key]]\nframe = 0\n[key.set]\ndoor_turn = 0\n[[key]]\nframe = 20\n[key.set]\ndoor_turn = {to}"
            ),
        )
    };
    let (motion, report) = swing(-90.0);
    assert!(report.passed(), "{:?}", report.issues().collect::<Vec<_>>());
    let hinge = pivot(&rig, "door");
    let handle = at(&rig, &motion.frames[20], "door", hinge + DVec3::X * 0.3);
    assert!(handle.distance(hinge + DVec3::NEG_Y * 0.3) < 1e-9);

    // Inwards it leaves its limits and cuts into the frame.
    let (_, report) = swing(60.0);
    let found: Vec<_> = report.issues().map(|i| i.kind).collect();
    assert_eq!(found, [Kind::Limit, Kind::Through]);
    assert!((report.worst(Kind::Limit).unwrap().value - 60.0).abs() < 1e-9);
}

#[test]
fn a_loop_can_keep_turning() {
    let (_, rig) = load("turret", Some(
        "kind = 'object'\nmodel = 'Turret.glb'\n[[part]]\nname = 'head'\nbones = ['turret']\nturn = { axis = [0, 0, 1] }",
    ))
    .unwrap();
    let (motion, report) = play(
        &rig,
        "frames = 24\nloop = true\n[advance]\nhead_turn = 360\n[[key]]\nframe = 0\n[key.set]\nhead_turn = 10",
    );
    assert!(report.passed());
    let head = bone(&rig, "head");
    let turn = |f: usize| DQuat::from_mat3(&motion.frames[f].bones[&head].turn);
    for f in 0..24 {
        assert!((turn(f).angle_between(turn(f + 1)).to_degrees() - 15.0).abs() < 0.05);
    }
    assert!(turn(0).dot(turn(24)).abs() > 1.0 - 1e-12);

    // Half a turn or more in a frame looks like the other way round.
    let (_, report) = play(&rig, "frames = 24\nloop = true\n[advance]\nhead_turn = 8640\n[[key]]\nframe = 0");
    assert_eq!(report.issues().map(|i| i.kind).collect::<Vec<_>>(), [Kind::Turn]);
}

#[test]
fn a_key_says_how_to_go_on() {
    let (_, rig) = load("fridge", None).unwrap();
    let half = |ease: &str| {
        let (motion, _) = play(
            &rig,
            &format!(
                "frames = 10\n[[key]]\nframe = 0\n{ease}\n[key.set]\ndoor_turn = 0\n[[key]]\nframe = 10\n[key.set]\ndoor_turn = -100"
            ),
        );
        let turn = motion.frames[5].bones[&bone(&rig, "door")].turn;
        DQuat::from_mat3(&turn).angle_between(DQuat::IDENTITY).to_degrees()
    };
    for (ease, wanted) in [
        ("", 50.0),
        ("ease = 'linear'", 50.0),
        ("ease = 'in'", 25.0),
        ("ease = 'out'", 75.0),
        ("ease = 'hold'", 0.0),
        ("ease = { door_turn = 'in' }", 25.0),
        ("ease = { freezer_turn = 'in' }", 50.0),
    ] {
        assert!((half(ease) - wanted).abs() < 1e-6, "{ease}: {}", half(ease));
    }
}

#[test]
fn wheels_roll_and_treads_stay_on_the_ground_while_the_body_drives() {
    let (_, rig) = load("digger", None).unwrap();
    let (motion, _) = play(
        &rig,
        "frames = 40\n[[key]]\nframe = 0\nease = 'linear'\n[key.set]\nbody = [0, 0, 0]\n[[key]]\nframe = 40\n[key.set]\nbody = [0, 1, 0]",
    );
    let lowest =
        |f: &Frame, i: usize| at(&rig, f, &format!("tread_l_{i}"), rig.joints[&bone(&rig, &format!("tread_l_{i}"))]);
    let ground = lowest(&motion.frames[0], 6).z;
    let mut standing = 0;
    for w in motion.frames.windows(2) {
        for i in 1..=31 {
            let (a, b) = (lowest(&w[0], i), lowest(&w[1], i));
            // Away from the ends, where the line is straight.
            let middle = (a.y - at(&rig, &w[0], "body", DVec3::ZERO).y).abs() < 0.8;
            if middle && (a.z - ground).abs() < 1e-3 {
                standing += 1;
                assert!(a.distance(b) < 2e-3, "link {i} slides by {}", a.distance(b));
            }
        }
    }
    assert!(standing > 200);
    // The lowest point of a wheel that rolls stands still for a moment.
    let hub = pivot(&rig, "wheel_l_2");
    let rim = hub - DVec3::Z * 0.27;
    let (a, b) = (at(&rig, &motion.frames[0], "wheel_l_2", rim), at(&rig, &motion.frames[1], "wheel_l_2", rim));
    assert!(a.distance(b) < 2e-3, "{}", a.distance(b));
}

#[test]
fn cylinders_keep_pointing_at_each_other() {
    let (_, rig) = load("digger", None).unwrap();
    let clip = Clip::load(&examples().join("digger/dig.toml"), &rig).unwrap();
    let motion = solve(&clip, &rig);
    for (barrel, rod) in [("boom_barrel", "boom_rod"), ("stick_barrel", "stick_rod")] {
        let (p, q) = (pivot(&rig, barrel), pivot(&rig, rod));
        let way = (q - p).normalize();
        for frame in &motion.frames {
            let (from, to) = (at(&rig, frame, barrel, p), at(&rig, frame, rod, q));
            let now = (to - from).normalize();
            assert!((at(&rig, frame, barrel, p + way) - from).distance(now) < 1e-6);
            assert!((at(&rig, frame, rod, q - way) - to).distance(-now) < 1e-6);
        }
    }
}

#[test]
fn a_strike_is_measured_at_the_far_end() {
    let (_, rig) = load("fridge", None).unwrap();
    let (_, report) = play(
        &rig,
        "frames = 20\n[require]\nhit_frame = 15\nhit_with = 'door'\nmax_limb_turn = 180\n[[key]]\nframe = 0\n[key.set]\ndoor_turn = -100\n\
         [[key]]\nframe = 5\nease = 'in'\n[key.set]\ndoor_turn = -100\n[[key]]\nframe = 15\n[key.set]\ndoor_turn = 0",
    );
    assert!(report.passed(), "{:?}", report.issues().collect::<Vec<_>>());
    assert_eq!(report.fastest.unwrap().0, 15);
}

#[test]
fn a_piston_hits_at_full_reach() {
    let (_, rig) = load("turret", None).unwrap();
    let passes = |frame: usize| {
        let text = format!(
            "frames = 24\n[require]\nhit_frame = {frame}\nhit_with = 'barrel_l'\nmax_rival_speed = 1\n\
             [[key]]\nframe = 0\n[key.set]\nbarrel_l_slide = -0.07\n\
             [[key]]\nframe = 10\n[key.set]\nbarrel_l_slide = 0\n\
             [[key]]\nframe = 24\n[key.set]\nbarrel_l_slide = -0.07"
        );
        play(&rig, &text).1.worst(Kind::Hit).unwrap().passed()
    };
    assert!(passes(10));
    assert!(!passes(2));
    assert!(!passes(14));
}

#[test]
fn parts_built_into_each_other_may_stay_so() {
    // The rods sit in their barrels and the stick in the boom, which nobody says here.
    let text = std::fs::read_to_string(examples().join("digger/character.toml")).unwrap();
    let silent: String = text.lines().filter(|l| !l.starts_with("through")).map(|l| format!("{l}\n")).collect();
    let (_, rig) = load("digger", Some(&silent)).unwrap();
    let clip = Clip::load(&examples().join("digger/dig.toml"), &rig).unwrap();
    let report = check(&clip, &rig, &solve(&clip, &rig));
    let deepest = report.worst(Kind::Through).unwrap();
    assert!(deepest.value < 0.01, "{}: {}", deepest.what, deepest.value);
}

#[test]
fn mistakes_in_an_object_are_explained() {
    let error = |parts: &str| {
        load("fridge", Some(&format!("kind = 'object'\nmodel = 'Fridge.glb'\n{parts}"))).unwrap_err().to_string()
    };
    let part = |more: &str| format!("[[part]]\nname = 'door'\nbones = ['doorFridge']\n{more}");
    for (parts, wanted) in [
        ("[[part]]\nname = 'lid'".to_owned(), "doorFreezer"),
        (part("kind = 'leg'"), "for creatures"),
        (part("parent = 'wall'"), "\"wall\" is not body or one of: door"),
        (part("turn = { limits = [0, 90] }"), "needs an axis"),
        (part("turn = { axis = [0, 0, 1], follows = 'body.sideways' }"), "body.forward"),
        (part("aim = 'door'"), "pivot"),
        (format!("{}\n{}", part(""), part("")), "in two parts"),
        (format!("weapon = 'x'\n{}", part("")), "no `weapon`"),
        (
            format!("{}\n[[part]]\nname = 'top'\nbones = ['doorFreezer']\nparent = 'door'", part("parent = 'top'")),
            "in a circle: door, top",
        ),
    ] {
        let found = error(&parts);
        assert!(found.contains(wanted), "{parts}\n-> {found}");
    }
    let (_, rig) = load("turret", None).unwrap();
    let fits = |text: &str| {
        Clip::parse(&format!("name = 'x'\nframes = 5\n{text}")).and_then(|c| c.fits(&rig)).unwrap_err().to_string()
    };
    assert!(fits("[[key]]\nframe = 0\n[key.set]\nbarrel_turn = 4").contains("barrel_l_slide"));
    assert!(fits("[require]\nhit_frame = 3\n[[key]]\nframe = 0").contains("hit_with"));
    assert!(fits("[advance]\nhead_turn = 360\n[[key]]\nframe = 0").contains("loop"));
}

/// Where the exported file itself puts every node in one frame.
fn nodes(bytes: &[u8], frame: usize) -> Vec<(String, DMat4)> {
    use gltf::animation::util::ReadOutputs::{Rotations, Scales, Translations};
    let gltf::Gltf { document, blob } = gltf::Gltf::from_slice(bytes).unwrap();
    let matrix = |n: &gltf::Node| glam::Mat4::from_cols_array_2d(&n.transform().matrix()).as_dmat4();
    let mut own: Vec<DMat4> = document.nodes().map(|n| matrix(&n)).collect();
    for channel in document.animations().flat_map(|a| a.channels().collect::<Vec<_>>()) {
        let node = &mut own[channel.target().node().index()];
        let (mut size, mut turn, mut place) = node.to_scale_rotation_translation();
        let vector = |v: [f32; 3]| glam::Vec3::from(v).as_dvec3();
        match channel.reader(|_| blob.as_deref()).read_outputs().unwrap() {
            Translations(mut all) => place = vector(all.nth(frame).unwrap()),
            Rotations(all) => turn = glam::Quat::from_array(all.into_f32().nth(frame).unwrap()).as_dquat(),
            Scales(mut all) => size = vector(all.nth(frame).unwrap()),
            _ => panic!("no shapes are written"),
        }
        *node = DMat4::from_scale_rotation_translation(size, turn, place);
    }
    let mut out = Vec::new();
    let mut open: Vec<(usize, DMat4)> =
        document.scenes().flat_map(|s| s.nodes().map(|n| (n.index(), DMat4::IDENTITY)).collect::<Vec<_>>()).collect();
    while let Some((i, above)) = open.pop() {
        let node = document.nodes().nth(i).unwrap();
        let m = above * own[i];
        // A skinned mesh goes where its joints are, whatever its own node says.
        if node.skin().is_none() {
            out.push((node.name().unwrap_or_default().to_owned(), m));
        }
        open.extend(node.children().map(|c| (c.index(), m)));
    }
    out
}

#[test]
fn the_exported_file_moves_as_the_engine_does() {
    let grow = "frames = 6\n[[key]]\nframe = 0\n[key.set]\nbody = [0, 0, 0]\nbody_size = 1\ndoor_turn = 0\n[[key]]\nframe = 6\n[key.set]\nbody = [0, 1, 0.5]\nbody_turn = [20, 70, 0]\nbody_size = 0.4\ndoor_turn = -80";
    let dig = std::fs::read_to_string(examples().join("digger/dig.toml")).unwrap();
    for (folder, text) in [("fridge", format!("name = 'grow'\n{grow}")), ("digger", dig)] {
        let (character, rig) = load(folder, None).unwrap();
        let exporter = Exporter::new(&std::fs::read(&character.model).unwrap(), &character).unwrap();
        let clip = Clip::parse(&text).unwrap();
        let motion = solve(&clip, &rig);
        let still = nodes(&exporter.character(), 0);
        let size = |all: &[(String, DMat4)], node: &Option<String>| {
            all.iter().find(|(n, _)| Some(n) == node.as_ref()).unwrap().1.x_axis.truncate().length()
        };
        let file = exporter.clip(&clip.name, &motion, clip.fps, false);
        for f in [0, clip.frames / 2, clip.frames] {
            let written = nodes(&file, f);
            for b in &rig.bones {
                let placed = &motion.frames[f].bones[&b.bone];
                let (_, m) = written.iter().find(|(n, _)| Some(n) == b.node.as_ref()).unwrap();
                let place = m.w_axis.truncate();
                let off = DVec3::new(place.x, -place.z, place.y).distance(placed.position);
                let size = size(&written, &b.node) / size(&still, &b.node);
                assert!(off < 1e-4 && (size - placed.size).abs() < 1e-4, "{folder}, {}: {off}, {size}", b.name);
            }
        }
    }
}

#[test]
fn a_clip_can_be_taken_to_a_larger_object() {
    let same = "kind = 'object'\nmodel = 'Turret.glb'\n[[part]]\nname = 'gun'\nbones = ['Group#1']\nslide = { axis = [0, 1, 0] }";
    let (_, small) = load("turret", Some(same)).unwrap();
    let (_, large) = load("turret", Some(&same.replacen('\n', "\nscale = 2\n", 1))).unwrap();
    let text = "name = 'x'\nframes = 9\nloop = true\n[advance]\nbody = [0, 1, 0]\nbody_turn = [0, 90, 0]\n[[key]]\nframe = 0\n[key.set]\ngun_slide = 0.1";
    let carried = animwright_core::carry::carry(text, &small, &large).unwrap();
    assert!(carried.contains("gun_slide = 0.2") && carried.contains("body_turn = [0, 90, 0]"), "{carried}");
    assert!(carried.contains("body = [0.0, 2.0, 0.0]"), "{carried}");
}

/// Two boxes on one skin, two units apart, with or without a strip of skin from one to the other.
fn two_boxes(hose: bool) -> Vec<u8> {
    let mut vertices: Vec<([f32; 3], [f32; 2])> = Vec::new();
    let mut indices: Vec<u32> = Vec::new();
    for (center, half, weights) in [(0.0, 0.5, [1.0, 0.0]), (2.0, 0.3, [0.0, 1.0])] {
        let first = vertices.len() as u32;
        let side = |i: u32, bit: u32| if i >> bit & 1 == 1 { half } else { -half };
        vertices.extend((0..8).map(|i| ([center + side(i, 0), side(i, 1), side(i, 2)], weights)));
        let faces = [[0, 4, 6, 2], [1, 3, 7, 5], [0, 1, 5, 4], [2, 6, 7, 3], [0, 2, 3, 1], [4, 5, 7, 6]];
        indices.extend(faces.iter().flat_map(|[a, b, c, d]| [a, b, c, a, c, d]).map(|i| first + i));
    }
    if hose {
        vertices.push(([1.0, 0.0, 0.0], [0.5, 0.5]));
        indices.extend([1, 8, 16]);
    }
    let count = vertices.len();
    let mut bin: Vec<u8> = Vec::new();
    bin.extend(vertices.iter().flat_map(|v| v.0).flat_map(f32::to_le_bytes));
    bin.extend(vertices.iter().flat_map(|_| [0u8, 1, 0, 0]));
    bin.extend(vertices.iter().flat_map(|v| [v.1[0], v.1[1], 0.0, 0.0]).flat_map(f32::to_le_bytes));
    bin.extend(indices.iter().flat_map(|i| i.to_le_bytes()));
    let mut json = format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0,2]}}],
        "nodes":[{{"name":"Base","children":[1]}},{{"name":"Piston","translation":[2,0,0]}},{{"name":"Skin","mesh":0,"skin":0}}],
        "skins":[{{"joints":[0,1],"inverseBindMatrices":4}}],
        "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0,"JOINTS_0":1,"WEIGHTS_0":2}},"indices":3}}]}}],
        "accessors":[
        {{"bufferView":0,"componentType":5126,"count":{count},"type":"VEC3","min":[-0.5,-0.5,-0.5],"max":[2.3,0.5,0.5]}},
        {{"bufferView":1,"componentType":5121,"count":{count},"type":"VEC4"}},
        {{"bufferView":2,"componentType":5126,"count":{count},"type":"VEC4"}},
        {{"bufferView":3,"componentType":5125,"count":{},"type":"SCALAR"}},
        {{"bufferView":4,"componentType":5126,"count":2,"type":"MAT4"}}],"#,
        indices.len()
    );
    for x in [0.0f32, -2.0] {
        let bind = glam::Mat4::from_translation(glam::Vec3::X * x);
        bin.extend(bind.to_cols_array().iter().flat_map(|n| n.to_le_bytes()));
    }
    let mut views = Vec::new();
    let mut start = 0;
    for length in [count * 12, count * 4, count * 16, indices.len() * 4, 128] {
        views.push(format!(r#"{{"buffer":0,"byteOffset":{start},"byteLength":{length}}}"#));
        start += length;
    }
    json += &format!(r#""bufferViews":[{}],"buffers":[{{"byteLength":{start}}}]}}"#, views.join(","));
    while json.len() % 4 != 0 {
        json.push(' ');
    }
    let mut out = b"glTF".to_vec();
    for n in [2, 28 + json.len() + bin.len(), json.len()] {
        out.extend((n as u32).to_le_bytes());
    }
    out.extend(b"JSON");
    out.extend(json.as_bytes());
    out.extend((bin.len() as u32).to_le_bytes());
    out.extend(b"BIN\0");
    out.extend(bin);
    out
}

#[test]
fn parts_with_common_skin_may_touch() {
    let text =
        "kind = 'object'\nmodel = 'x.glb'\n[[part]]\nname = 'piston'\nbones = ['Piston']\nslide = { axis = [1, 0, 0] }";
    let character: Character = toml::from_str(text).unwrap();
    let passes = |hose: bool| {
        let rig = Rig::from_glb(&two_boxes(hose), &character).unwrap();
        let push = "frames = 9\n[[key]]\nframe = 0\n[key.set]\npiston_slide = 0\n[[key]]\nframe = 9\n[key.set]\npiston_slide = -1.6";
        play(&rig, push).1.issues().all(|i| i.kind != Kind::Through)
    };
    assert!(!passes(false));
    assert!(passes(true));
}

/// A head that carries a jaw, a box each, and with `nods` an animation that lowers the head.
fn head_and_jaw(nods: bool, meshes: bool) -> Vec<u8> {
    let mut bin: Vec<u8> = Vec::new();
    let side = |i: u32, bit: u32| if i >> bit & 1 == 1 { 0.2f32 } else { -0.2 };
    bin.extend((0..8).flat_map(|i| [side(i, 0), side(i, 1), side(i, 2)]).flat_map(f32::to_le_bytes));
    let faces = [[0u32, 4, 6, 2], [1, 3, 7, 5], [0, 1, 5, 4], [2, 6, 7, 3], [0, 2, 3, 1], [4, 5, 7, 6]];
    bin.extend(faces.iter().flat_map(|[a, b, c, d]| [a, b, c, a, c, d]).flat_map(|i| i.to_le_bytes()));
    bin.extend([0.0f32, 1.0, 0.0, 1.0, 0.0, 0.0, 0.5, 0.0].iter().flat_map(|v| v.to_le_bytes()));
    let mesh = if meshes { r#","mesh":0"# } else { "" };
    let animation = if nods {
        r#","animations":[{"name":"nod","samplers":[{"input":2,"output":3}],
        "channels":[{"sampler":0,"target":{"node":1,"path":"translation"}}]}]"#
    } else {
        ""
    };
    let mut json = format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],
        "nodes":[{{"name":"Base","children":[1]}},
        {{"name":"Head","translation":[0,1,0],"children":[2]{mesh}}},
        {{"name":"Jaw","translation":[0,-0.3,0.3]{mesh}}}],
        "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}},"indices":1}}]}}],
        "accessors":[
        {{"bufferView":0,"componentType":5126,"count":8,"type":"VEC3","min":[-0.2,-0.2,-0.2],"max":[0.2,0.2,0.2]}},
        {{"bufferView":1,"componentType":5125,"count":36,"type":"SCALAR"}},
        {{"bufferView":2,"componentType":5126,"count":2,"type":"SCALAR","min":[0],"max":[1]}},
        {{"bufferView":3,"componentType":5126,"count":2,"type":"VEC3"}}],
        "bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":96}},{{"buffer":0,"byteOffset":96,"byteLength":144}},
        {{"buffer":0,"byteOffset":240,"byteLength":8}},{{"buffer":0,"byteOffset":248,"byteLength":24}}],
        "buffers":[{{"byteLength":272}}]{animation}}}"#
    );
    // The two places of the head: where it is, and lower.
    bin.truncate(240);
    bin.extend([0.0f32, 1.0].iter().flat_map(|v| v.to_le_bytes()));
    bin.extend([0.0f32, 1.0, 0.0, 0.0, 0.5, 0.0].iter().flat_map(|v| v.to_le_bytes()));
    while json.len() % 4 != 0 {
        json.push(' ');
    }
    let mut out = b"glTF".to_vec();
    for n in [2, 28 + json.len() + bin.len(), json.len()] {
        out.extend((n as u32).to_le_bytes());
    }
    out.extend(b"JSON");
    out.extend(json.as_bytes());
    out.extend((bin.len() as u32).to_le_bytes());
    out.extend(b"BIN\0");
    out.extend(bin);
    out
}

/// A motion of a file moves what it moves, also what nobody has called a part. Else a jaw that is one
/// would leave the head behind, which carries it in the file.
#[test]
fn a_motion_moves_every_node_that_it_animates() {
    for of_a_file in [false, true] {
        let folder = tempfile::tempdir().unwrap();
        let model = head_and_jaw(!of_a_file, true);
        std::fs::write(folder.path().join("Hen.glb"), &model).unwrap();
        if of_a_file {
            std::fs::create_dir(folder.path().join("motions")).unwrap();
            std::fs::write(folder.path().join("motions/peck.glb"), head_and_jaw(true, false)).unwrap();
        }
        let text = "kind = 'object'\nmodel = 'Hen.glb'\n[[part]]\nname = 'jaw'\nbones = ['Jaw']\n";
        std::fs::write(folder.path().join("character.toml"), text).unwrap();
        let (character, rig) = Character::load(&folder.path().join("character.toml")).unwrap();
        let player = animwright_core::own::Player::with_motions(&model, &character, folder.path()).unwrap();
        let name = player.list()[0].name.clone();
        let motion = player.play(&rig, &name, 30.0).unwrap();
        let (head, jaw) = (bone(&rig, "head"), bone(&rig, "jaw"));
        let (first, last) = (&motion.frames[0].bones, motion.frames.last().unwrap());
        let went = |b: Bone| first[&b].position.z - last.bones[&b].position.z;
        assert!(went(head) > 0.4, "of a file {of_a_file}: the head went {}", went(head));
        assert!((went(head) - went(jaw)).abs() < 1e-6, "of a file {of_a_file}: {} {}", went(head), went(jaw));
        // No pose of ours can set it, and it is no part that the person named.
        assert!(rig.channel("head_turn").is_none() && rig.channel("jaw_turn").is_some());
    }
}

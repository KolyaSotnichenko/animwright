//! A stylised low-poly person as a game has them: a big head, short limbs, thick hands with four
//! fingers and a thumb, few points around every ring, and clothes that are surfaces of their own.
//! Its height is 100.

use std::path::Path;

use animwright_autorig::{AutoRig, Joint, Kind, RigFile};
use glam::DVec3;
use serde_json::json;

#[derive(Default, Clone)]
struct Mesh {
    points: Vec<DVec3>,
    triangles: Vec<[u32; 3]>,
}

/// A closed tube of flat faces along a path. Each place of it has a middle and two half widths,
/// across `u` and `v`, which with the way along the path make a right hand.
fn loft(mesh: &mut Mesh, sides: u32, path: &[(DVec3, f64, f64)], u: DVec3, v: DVec3, closed: bool) {
    let start = mesh.points.len() as u32;
    for (middle, a, b) in path {
        for k in 0..sides {
            let turn = (f64::from(k) + 0.5) / f64::from(sides) * std::f64::consts::TAU;
            mesh.points.push(*middle + u * turn.cos() * *a + v * turn.sin() * *b);
        }
    }
    let at = |row: u32, k: u32| start + row * sides + k % sides;
    let rows = path.len() as u32;
    for row in 0..rows - 1 {
        for k in 0..sides {
            mesh.triangles.push([at(row, k), at(row, k + 1), at(row + 1, k + 1)]);
            mesh.triangles.push([at(row, k), at(row + 1, k + 1), at(row + 1, k)]);
        }
    }
    if closed {
        for (row, place, first) in [(0, path[0].0, true), (rows - 1, path[path.len() - 1].0, false)] {
            let middle = mesh.points.len() as u32;
            mesh.points.push(place);
            for k in 0..sides {
                let (a, b) = (at(row, k), at(row, k + 1));
                mesh.triangles.push(if first { [middle, b, a] } else { [middle, a, b] });
            }
        }
    }
}

/// Adds the mirror image on the other side.
fn both(mesh: &mut Mesh, one: &Mesh) {
    for side in [1.0, -1.0] {
        let start = mesh.points.len() as u32;
        mesh.points.extend(one.points.iter().map(|p| DVec3::new(p.x * side, p.y, p.z)));
        let turned = one.triangles.iter().map(|t| if side > 0.0 { *t } else { [t[0], t[2], t[1]] });
        mesh.triangles.extend(turned.map(|t| t.map(|i| i + start)));
    }
}

/// How a hand of the left side is made. Lengths are in percent of the height.
#[derive(Clone, Copy, Debug)]
pub struct HandShape {
    pub wide: f64,
    /// Length of the fingers beyond the palm, in parts of the width of the hand.
    pub long: f64,
    /// Degrees by which the outer fingers lean away from each other.
    pub splay: f64,
    /// Degrees by which the far half of each finger bends towards the palm side.
    pub curl: f64,
    /// How far the outer knuckles lie below the middle ones, in parts of the width.
    pub cup: f64,
    pub sides: u32,
    /// Width of a fingertip in parts of the width of its root.
    pub taper: f64,
    /// Share of the fingers from their roots that is one web.
    pub web: f64,
    /// Half the thickness of a finger in parts of the width of the hand.
    pub thick: f64,
    /// Length of the thumb beyond its knuckle, in parts of that of a finger, and how much thicker it is.
    pub thumb: (f64, f64),
}

pub const HAND: HandShape = HandShape {
    wide: 6.0,
    long: 0.75,
    splay: 4.0,
    curl: 8.0,
    cup: 0.0,
    sides: 6,
    taper: 0.8,
    web: 0.0,
    thick: 0.111,
    thumb: (0.72, 1.2),
};

const WRIST: DVec3 = DVec3::new(30.0, 52.0, 0.0);

/// The hand of the left side, the arm level and the palm down, the thumb to the front.
fn hand(shape: HandShape) -> Mesh {
    let HandShape { wide, long, splay, curl, cup, sides, taper, web, thick, thumb } = shape;
    let mut out = Mesh::default();
    let (palm, finger, thick) = (wide * 0.85, wide * long, wide * thick);
    let row = |x: f64| WRIST + DVec3::X * x;
    let ring = |x: f64, tall: f64, half: f64| (row(x), tall, half);
    let flat = [ring(-0.5, 2.2, 2.2), ring(palm * 0.45, thick * 1.5, wide * 0.5), ring(palm, thick * 1.2, wide * 0.5)];
    loft(&mut out, 8, &flat, DVec3::Y, DVec3::Z, true);
    for i in 0..4 {
        // From the little finger at the back to the index finger at the front.
        let place = (f64::from(i) - 1.5) / 1.5;
        let z = place * (wide / 2.0 - thick);
        let y = -cup * wide * place * place;
        let lean = (place * splay).to_radians();
        let way = DVec3::new(lean.cos(), 0.0, lean.sin());
        let bent = (way * curl.to_radians().cos() - DVec3::Y * curl.to_radians().sin()).normalize();
        // The little finger is a little shorter.
        let length = finger * [0.82, 0.95, 1.0, 0.92][i as usize];
        let root = row(palm) + DVec3::new(0.0, y, z);
        let middle = root + way * length * 0.5;
        let tip = middle + bent * length * 0.5;
        let u = DVec3::Y;
        let path = [
            (root - way * finger * 0.3, thick, thick),
            (root, thick, thick),
            (middle, thick * (1.0 + taper) / 2.0, thick * (1.0 + taper) / 2.0),
            (tip - bent * thick * taper * 0.6, thick * taper, thick * taper),
            (tip, thick * taper * 0.45, thick * taper * 0.45),
        ];
        loft(&mut out, sides, &path, u, way.cross(u).normalize() * -1.0, true);
    }
    if web > 0.0 {
        let fused = [
            ring(palm - 0.5, thick * 0.6, wide * 0.5 - thick),
            ring(palm + finger * web, thick * 0.5, wide * 0.5 - thick),
        ];
        loft(&mut out, 4, &fused, DVec3::Y, DVec3::Z, true);
    }
    // The thumb leaves the palm near the wrist, at an angle and a little lower, shorter and thicker.
    let root = row(palm * 0.3) + DVec3::new(0.0, -thick * 0.5, wide * 0.32);
    let way = DVec3::new(0.66, -0.18, 0.73).normalize();
    let knuckle = root + way * wide * 0.22;
    let tip = knuckle + way * finger * thumb.0;
    let fat = thick * thumb.1;
    let path = [
        (root, fat, fat),
        (knuckle, fat, fat),
        (tip - way * fat * 0.5, fat * taper, fat * taper),
        (tip, fat * 0.5, fat * 0.5),
    ];
    let u = DVec3::Y.reject_from(way).normalize();
    // A hand may have no thumb at all.
    if thumb.0 > 0.0 {
        loft(&mut out, sides, &path, u, way.cross(u), true);
    }
    out
}

fn body(shape: HandShape) -> Mesh {
    let v = DVec3::new;
    let mut out = Mesh::default();
    let up = |mesh: &mut Mesh, sides, rows: &[(f64, f64, f64)]| {
        let path: Vec<_> = rows.iter().map(|(y, across, deep)| (v(0.0, *y, 0.0), *deep, *across)).collect();
        loft(mesh, sides, &path, DVec3::Z, DVec3::X, true);
    };
    up(
        &mut out,
        8,
        &[
            (28.0, 9.0, 6.5),
            (34.0, 10.5, 8.0),
            (42.0, 10.0, 8.0),
            (50.0, 11.5, 8.5),
            (56.0, 9.0, 7.0),
            (58.0, 6.0, 5.0),
        ],
    );
    // A thick neck and a big head.
    up(&mut out, 8, &[(55.0, 5.0, 5.0), (64.0, 5.0, 5.0)]);
    up(&mut out, 10, &[(61.0, 9.0, 9.0), (67.0, 16.0, 15.0), (78.0, 19.0, 18.0), (90.0, 17.0, 16.0), (98.0, 9.0, 9.0)]);
    let mut limbs = Mesh::default();
    let arm = [(8.0, 4.6), (15.0, 3.8), (20.0, 3.4), (25.0, 3.0), (30.0, 2.4)];
    let path: Vec<_> = arm.iter().map(|(x, r)| (v(*x, 52.0, 0.0), *r, *r)).collect();
    loft(&mut limbs, 6, &path, DVec3::Y, DVec3::Z, true);
    let leg = [(32.0, 5.8, 5.8), (24.0, 5.0, 5.8), (17.0, 4.4, 6.2), (10.0, 4.0, 6.4), (3.0, 3.8, 6.6)];
    let path: Vec<_> = leg.iter().map(|(y, r, x)| (v(*x, *y, 0.0), *r, *r)).collect();
    loft(&mut limbs, 6, &path, DVec3::X, DVec3::Z, true);
    let foot = [(-4.0, 3.0, 4.0), (3.0, 3.2, 4.6), (10.0, 2.0, 4.0)];
    let path: Vec<_> = foot.iter().map(|(z, tall, across)| (v(6.6, 3.2, *z), *across, *tall)).collect();
    loft(&mut limbs, 6, &path, DVec3::X, DVec3::Y, true);
    both(&mut out, &limbs);
    both(&mut out, &hand(shape));
    out
}

/// A shirt with short sleeves, a collar, a flat badge and a belt with a pouch.
fn clothes() -> [(&'static str, [f32; 3], Mesh); 4] {
    let v = DVec3::new;
    let up = |mesh: &mut Mesh, sides, rows: &[(f64, f64, f64)], closed| {
        let path: Vec<_> = rows.iter().map(|(y, across, deep)| (v(0.0, *y, 0.0), *deep, *across)).collect();
        loft(mesh, sides, &path, DVec3::Z, DVec3::X, closed);
    };
    let mut shirt = Mesh::default();
    up(
        &mut shirt,
        8,
        &[(35.0, 11.3, 8.9), (42.0, 10.9, 8.9), (50.0, 12.4, 9.4), (56.0, 10.0, 8.0), (58.5, 7.0, 6.0)],
        false,
    );
    let mut sleeve = Mesh::default();
    let path: Vec<_> = [(9.0, 5.6), (13.0, 5.0), (17.0, 4.6)].iter().map(|(x, r)| (v(*x, 52.0, 0.0), *r, *r)).collect();
    loft(&mut sleeve, 6, &path, DVec3::Y, DVec3::Z, false);
    both(&mut shirt, &sleeve);
    let mut collar = Mesh::default();
    up(&mut collar, 8, &[(57.5, 6.3, 6.3), (60.0, 6.0, 6.0)], false);
    let mut badge = Mesh::default();
    let flat = [(v(4.0, 47.0, 9.6), 2.0, 2.0), (v(4.0, 47.0, 10.4), 2.0, 2.0)];
    loft(&mut badge, 6, &flat, DVec3::X, DVec3::Y, true);
    let mut belt = Mesh::default();
    up(&mut belt, 8, &[(35.5, 12.0, 9.6), (39.5, 11.7, 9.5)], false);
    let pouch = [(v(8.0, 35.5, 9.0), 2.6, 1.8), (v(8.0, 41.0, 9.0), 2.6, 1.8)];
    loft(&mut belt, 4, &pouch, DVec3::Z, DVec3::X, true);
    [
        ("Shirt", [0.15, 0.35, 0.55], shirt),
        ("Collar", [0.75, 0.75, 0.7], collar),
        ("Badge", [0.8, 0.6, 0.1], badge),
        ("Belt", [0.25, 0.12, 0.05], belt),
    ]
}

fn write(path: &Path, meshes: &[(&str, [f32; 3], Mesh)]) {
    let mut data: Vec<u8> = Vec::new();
    let (mut views, mut accessors, mut shapes, mut nodes, mut materials) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for (i, (name, [r, g, b], mesh)) in meshes.iter().enumerate() {
        let from = data.len();
        data.extend(mesh.points.iter().flat_map(|p| (*p * 0.017).as_vec3().to_array()).flat_map(f32::to_le_bytes));
        let split = data.len();
        data.extend(mesh.triangles.iter().flatten().flat_map(|v| v.to_le_bytes()));
        views.push(json!({"buffer": 0, "byteOffset": from, "byteLength": split - from}));
        views.push(json!({"buffer": 0, "byteOffset": split, "byteLength": data.len() - split}));
        accessors.push(json!({"bufferView": 2 * i, "componentType": 5126, "count": mesh.points.len(), "type": "VEC3",
                              "min": [-9, -9, -9], "max": [9, 9, 9]}));
        accessors.push(json!({"bufferView": 2 * i + 1, "componentType": 5125, "count": mesh.triangles.len() * 3,
                              "type": "SCALAR"}));
        materials.push(json!({"pbrMetallicRoughness": {"baseColorFactor": [r, g, b, 1.0]}}));
        shapes.push(json!({"primitives": [{"attributes": {"POSITION": 2 * i}, "indices": 2 * i + 1, "material": i}]}));
        nodes.push(json!({"name": name, "mesh": i}));
    }
    let mut text = json!({
        "asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": (0..meshes.len()).collect::<Vec<_>>()}],
        "nodes": nodes, "meshes": shapes, "materials": materials, "buffers": [{"byteLength": data.len()}],
        "bufferViews": views, "accessors": accessors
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

/// Writes the character and its rig file into a folder.
fn character(folder: &Path, shape: HandShape, dressed: bool) -> AutoRig {
    let model = folder.join("cartoon.glb");
    let mut meshes = vec![("Body", [0.8, 0.55, 0.4], body(shape))];
    if dressed {
        meshes.extend(clothes());
    }
    write(&model, &meshes);
    let mut file = RigFile::new(&model).unwrap();
    for (name, left, up) in [
        ("hips", 0.0, 34.0),
        ("chest", 0.0, 46.0),
        ("head", 0.0, 64.0),
        ("upper_arm_l", 11.0, 52.0),
        ("lower_arm_l", 20.0, 52.0),
        ("hand_l", 30.0, 52.0),
        ("upper_leg_l", 6.0, 30.0),
        ("lower_leg_l", 6.3, 17.0),
        ("foot_l", 6.6, 5.0),
        ("toes_l", 6.6, 2.0),
    ] {
        let forward = Some(if name == "toes_l" { 6.0 } else { 0.0 });
        file.joints.insert(name.into(), Joint { left, up, forward, ..Joint::default() });
    }
    let path = RigFile::beside(&model);
    file.save(&path).unwrap();
    AutoRig::open(&path, Kind::Biped).unwrap()
}

/// Writes the character where `CARTOON_OUT` says, to look at it with the program.
#[test]
#[ignore = "writes files to look at"]
fn write_the_character() {
    let folder = std::env::var("CARTOON_OUT").unwrap();
    let wanted = std::env::var("CARTOON_SHAPE").unwrap_or_else(|_| "as is".into());
    let shape = shapes().into_iter().find(|s| s.0 == wanted).unwrap().1;
    character(Path::new(&folder), shape, true);
}

/// Hands as games and cartoons have them.
fn shapes() -> [(&'static str, HandShape); 15] {
    [
        ("as is", HAND),
        ("parallel", HandShape { splay: 0.0, ..HAND }),
        ("splayed", HandShape { splay: 12.0, ..HAND }),
        ("curled", HandShape { curl: 30.0, ..HAND }),
        ("cupped", HandShape { cup: 0.12, ..HAND }),
        ("eight sides", HandShape { sides: 8, ..HAND }),
        ("tapered", HandShape { taper: 0.55, ..HAND }),
        ("web", HandShape { web: 0.33, ..HAND }),
        ("small", HandShape { wide: 3.5, ..HAND }),
        ("large", HandShape { wide: 7.0, ..HAND }),
        ("short", HandShape { long: 0.6, ..HAND }),
        ("long", HandShape { long: 1.0, ..HAND }),
        ("touching", HandShape { thick: 0.128, splay: 0.0, ..HAND }),
        ("stub thumb", HandShape { thumb: (0.45, 1.45), ..HAND }),
        ("stub everything", HandShape { thumb: (0.45, 1.45), long: 0.55, thick: 0.122, splay: 0.0, curl: 0.0, ..HAND }),
    ]
}

const DIGITS: [usize; 5] = [0, 1, 2, 3, 4];

#[test]
fn all_five_fingers_of_chunky_hands_are_found() {
    let mut wrong = Vec::new();
    for (name, shape) in shapes() {
        let folder = tempfile::tempdir().unwrap();
        let rig = character(folder.path(), shape, false);
        for (side, found) in ["l", "r"].iter().zip(rig.fingers().unwrap()) {
            let digits: Vec<usize> = found.iter().map(|f| f.digit).collect();
            // In the model's own lengths: from the wrist of 30 percent to the front and along the arm.
            let at = |d: usize| {
                let p = found.iter().find(|f| f.digit == d).map(|f| f.at[0]).unwrap_or_default() / 0.017;
                (p.x.abs(), p.z)
            };
            let (wide, palm) = (shape.wide as f32, shape.wide as f32 * 0.85);
            let tip = |d: usize| found.iter().find(|f| f.digit == d).map_or(0.0, |f| f.at[3].x.abs() / 0.017);
            let front = |d: usize| found.iter().find(|f| f.digit == d).map_or(0.0, |f| f.at[3].z);
            // The thumb is the one near the wrist at the front, and the others go from front to back. Every
            // one reaches out of the palm and bends no farther out than where it leaves it. Where fingers
            // are limbs of their own, a knuckle may lie deeper in the palm than that, as it does on people.
            let named = digits == DIGITS
                && at(0).0 < 30.0 + palm * 0.8
                && (1..4).all(|d| front(d) > front(d + 1))
                && (1..5).all(|d| tip(d) > 30.0 + palm + wide * shape.long as f32 * 0.5)
                && (1..5).all(|d| at(d).0 < 30.0 + palm + wide * 0.3 && at(d).0 > 30.0 + palm * 0.15);
            if !named {
                let knuckles: Vec<_> = found.iter().map(|f| (f.digit, at(f.digit))).collect();
                wrong.push(format!("{name} {side}: {knuckles:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "palms end near {:.1}:\n{}", 30.0 + HAND.wide * 0.85, wrong.join("\n"));
}

#[test]
fn a_fist_that_stays_open_is_told() {
    let folder = tempfile::tempdir().unwrap();
    let rig = character(folder.path(), HAND, false);
    let open = |rig: &AutoRig| rig.bind(&|_| ()).unwrap().poses.iter().flat_map(|p| p.open.clone()).collect::<Vec<_>>();
    assert_eq!(open(&rig), Vec::<&str>::new());
    // The same hands with the knuckles of the left one marked close to the tips of its fingers.
    let path = RigFile::beside(&folder.path().join("cartoon.glb"));
    let mut file = RigFile::load(&path).unwrap();
    for finger in rig.fingers().unwrap()[0].iter().filter(|f| f.digit != 0) {
        let [knuckle, _, _, tip] = finger.at;
        let at = [0.8, 0.88, 0.94, 1.0].map(|share| {
            let p = knuckle.lerp(tip, share) / 0.017;
            [f64::from(p.x), f64::from(p.z), f64::from(p.y)]
        });
        let name = ["index", "middle", "ring", "pinky"][finger.digit - 1];
        file.fingers.insert(format!("{name}_l"), at.to_vec());
    }
    file.save(&path).unwrap();
    assert_eq!(open(&AutoRig::open(&path, Kind::Biped).unwrap()), ["hand_l"]);
}

#[test]
fn without_a_thumb_no_finger_of_the_row_is_called_one() {
    for (name, shape) in [("long", HAND), ("stubby", HandShape { long: 0.55, thick: 0.122, splay: 0.0, ..HAND })] {
        let folder = tempfile::tempdir().unwrap();
        let rig = character(folder.path(), HandShape { thumb: (0.0, 0.0), ..shape }, false);
        for found in rig.fingers().unwrap() {
            // From the index finger at the front to the little one at the back.
            let digits: Vec<usize> = found.iter().map(|f| f.digit).collect();
            assert_eq!(digits, [1, 2, 3, 4], "{name}");
            assert!(found.windows(2).all(|w| w[0].at[3].z > w[1].at[3].z), "{name}: {found:?}");
        }
    }
}

#[test]
fn a_dressed_cartoon_binds_cleanly_and_its_badge_stays_one_thing() {
    let folder = tempfile::tempdir().unwrap();
    let rig = character(folder.path(), HAND, true);
    let bound = rig.bind(&|_| ()).unwrap();
    for pose in &bound.poses {
        assert!(pose.torn.is_empty() && pose.damage.is_empty() && pose.open.is_empty(), "{}", pose.name);
    }
    // The fourth piece is the badge. A thing that small follows one place of the body.
    let badge = &bound.weights[3];
    assert!(badge.iter().all(|w| w == &badge[0]), "{badge:?}");
}

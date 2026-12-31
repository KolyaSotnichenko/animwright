//! A stylised low-poly person as a game has them: a big head, short limbs, thick hands with four
//! fingers and a thumb, few points around every ring, and clothes that are surfaces of their own.
//! Its height is 100.

use std::path::Path;

use animwright_autorig::{AutoRig, Joint, Kind, RigFile};
use glam::DVec3;

mod common;
use common::{Mesh, both, loft, write};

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

fn body(one_hand: &Mesh) -> Mesh {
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
    both(&mut out, one_hand);
    out
}

/// Where the four rounded fingers of a close hand end, from the index finger at the front: across the
/// hand and along the arm from the wrist.
const TIPS: [(f64, f64); 4] = [(2.55, 10.3), (0.85, 10.2), (-0.85, 10.2), (-2.55, 9.6)];

/// The hand of a generated cartoon: thick rounded fingers that touch all along, so that only their
/// round ends stand apart, one skin from the wrist to the tips, and a short thumb. As a mitten it has
/// no groove and one rounded end. At the wrist is the ragged edge of a sleeve.
fn close_hand(grooves: bool) -> Mesh {
    let mut out = Mesh::default();
    let radius = 0.85;
    // How deep the creases between the fingers are, and how far the round ends stand apart.
    let (crease, notch) = if grooves { (0.1, 1.05) } else { (0.0, 0.0) };
    // One ring: over the backs of the fingers from the little one, and back under them.
    let mut ring: Vec<(f64, f64, f64)> = Vec::new();
    for (i, (z, long)) in TIPS.iter().enumerate().rev() {
        // A mitten ends in one round edge.
        let end = |at: f64| if grooves { *long - notch * ((at - z) / radius).powi(2) } else { 10.3 - 0.06 * at * at };
        for step in [-0.8, -0.45, 0.0, 0.45, 0.8] {
            let at = z + radius * step;
            ring.push((at, radius - crease * step * step, end(at)));
        }
        if i > 0 {
            let at = z + radius;
            ring.push((at, radius - crease, end(at)));
        }
    }
    let under: Vec<_> = ring.iter().rev().map(|(z, y, long)| (*z, -y, *long)).collect();
    ring.extend(under);
    // How far along each ring is, as a share of the way from the knuckles to the end, and how thick.
    let knuckles = 6.0;
    let rows = [(-0.25, 1.0), (0.0, 1.0), (0.35, 1.0), (0.65, 1.0), (0.84, 0.95), (0.95, 0.75), (1.0, 0.35)];
    let count = ring.len() as u32;
    let start = out.points.len() as u32;
    for (share, size) in rows {
        for (z, y, long) in &ring {
            out.points.push(WRIST + DVec3::new(knuckles + share * (long - knuckles), y * size, *z));
        }
    }
    for row in 0..rows.len() as u32 - 1 {
        for k in 0..count {
            let at = |r: u32, k: u32| start + r * count + k % count;
            out.triangles.push([at(row, k), at(row + 1, k + 1), at(row, k + 1)]);
            out.triangles.push([at(row, k), at(row + 1, k), at(row + 1, k + 1)]);
        }
    }
    // The end is closed from each place over to the one under it, which keeps the creases.
    let last = start + (rows.len() as u32 - 1) * count;
    for k in 0..count / 2 - 1 {
        let (a, b, c, d) = (last + k, last + k + 1, last + count - 2 - k, last + count - 1 - k);
        out.triangles.extend([[a, c, b], [a, d, c]]);
    }
    let ring = |x: f64, tall: f64, half: f64| (WRIST + DVec3::X * x, tall, half);
    let palm = [ring(-0.5, 2.2, 2.6), ring(2.5, 2.0, 5.0), ring(5.0, 1.4, 4.8), ring(6.2, 0.8, 3.2)];
    loft(&mut out, 10, &palm, DVec3::Y, DVec3::Z, true);
    let way = DVec3::new(0.81, -0.1, 0.59).normalize();
    let tip = WRIST + DVec3::new(6.4, -0.6, 5.8);
    let path =
        [(tip - way * 4.0, 1.0, 1.0), (tip - way * 1.8, 1.0, 1.0), (tip - way * 0.6, 0.9, 0.9), (tip, 0.45, 0.45)];
    let u = DVec3::Y.reject_from(way).normalize();
    loft(&mut out, 10, &path, u, way.cross(u), true);
    // The edge of the sleeve: thin points that lie back along the arm.
    for k in 0..12 {
        let (sin, cos) = (f64::from(k) / 12.0 * std::f64::consts::TAU).sin_cos();
        let round = DVec3::new(0.0, sin, cos);
        let path = [(WRIST + round * 2.6, 0.25, 0.25), (WRIST - DVec3::X * 3.0 + round * 3.4, 0.08, 0.08)];
        let along = (path[1].0 - path[0].0).normalize();
        let u = round.reject_from(along).normalize();
        loft(&mut out, 4, &path, u, along.cross(u), true);
    }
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

/// Writes the character and its rig file into a folder.
fn character(folder: &Path, shape: HandShape, dressed: bool) -> AutoRig {
    with_hands(folder, &hand(shape), dressed)
}

fn with_hands(folder: &Path, one_hand: &Mesh, dressed: bool) -> AutoRig {
    let model = folder.join("cartoon.glb");
    let mut meshes = vec![("Body", [0.8, 0.55, 0.4], body(one_hand))];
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
    match wanted.as_str() {
        "close" | "mitten" => with_hands(Path::new(&folder), &close_hand(wanted == "close"), false),
        _ => character(Path::new(&folder), shapes().into_iter().find(|s| s.0 == wanted).unwrap().1, true),
    };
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

#[test]
fn fingers_that_touch_all_along_are_told_apart_by_their_ends() {
    let folder = tempfile::tempdir().unwrap();
    let rig = with_hands(folder.path(), &close_hand(true), false);
    for found in rig.fingers().unwrap() {
        let row: Vec<_> = found.iter().filter(|f| f.digit != 0).collect();
        assert_eq!(found.iter().map(|f| f.digit).collect::<Vec<_>>(), DIGITS, "{found:?}");
        // They go from front to back, and every knuckle is where the fingers would leave the palm.
        assert!(row.windows(2).all(|w| w[0].at[3].z > w[1].at[3].z), "{row:?}");
        let along = |p: f32| p.abs() / 0.017 - 30.0;
        assert!(row.iter().all(|f| (3.5..7.0).contains(&along(f.at[0].x)) && along(f.at[3].x) > 8.5), "{row:?}");
    }
    let bound = rig.bind(&|_| ()).unwrap();
    assert!(bound.whole.is_empty(), "{:?}", bound.whole);
    let fists = bound.poses.iter().find(|p| p.name == "fists").unwrap();
    assert!(fists.torn.is_empty() && fists.open.is_empty(), "{:?} {:?}", fists.torn, fists.open);
}

#[test]
fn a_mitten_is_not_taken_for_a_row_of_fingers() {
    let folder = tempfile::tempdir().unwrap();
    let rig = with_hands(folder.path(), &close_hand(false), false);
    for found in rig.fingers().unwrap() {
        assert!(found.iter().filter(|f| (1..5).contains(&f.digit)).count() == 0, "{found:?}");
    }
    let bound = rig.bind(&|_| ()).unwrap();
    assert!(bound.whole.iter().all(|w| w.describe().contains("no separate fingers")), "{:?}", bound.whole);
}

//! A character as wide as it is short, drawn after the measures of a real one: a big head, a round
//! trunk, short arms held out level from shoulder joints deep inside it at the height of the neck,
//! and no skin under the shirt. Its height is 100.

use std::path::Path;

use animwright_autorig::{AutoRig, Bone, Joint, Kind, Region, RigFile, Side, Stroke, Weights};
use glam::{DVec3, Quat, Vec3};

mod common;
use common::{Mesh, both, loft, write};

const fn v(x: f64, y: f64, z: f64) -> DVec3 {
    DVec3::new(x, y, z)
}

fn tube(sides: u32, path: &[(DVec3, f64, f64)], u: DVec3, w: DVec3, closed: bool) -> Mesh {
    let mut out = Mesh::default();
    loft(&mut out, sides, path, u, w, closed);
    out
}

fn block(at: DVec3, half: DVec3) -> Mesh {
    let corner = |k: usize| {
        let s = |b: usize| if k >> b & 1 == 1 { 1.0 } else { -1.0 };
        at + half * v(s(0), s(1), s(2))
    };
    let faces = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
    Mesh {
        points: (0..8).map(corner).collect(),
        triangles: faces.iter().flat_map(|[a, b, c, d]| [[*a, *b, *c], [*a, *c, *d]]).collect(),
    }
}

// How the character is modelled, measured on a real cartoon model, in percent of its height.
// Nothing is hollow and nothing has an inner side: every piece is a closed solid with one surface,
// and they simply push into each other.

/// How far from the middle the sleeves begin, well inside the shirt, and end, and how thick they are.
const SLEEVE_FROM: f64 = 9.0;
const SLEEVE_TO: f64 = 22.4;
const SLEEVE_RADIUS: f64 = 6.4;
/// The height of the line the sleeves lie along.
const SLEEVE_AT: f64 = 67.2;
/// How thick the straps, the collar, the chest pockets, the flaps and the snap are.
const STRAP: f64 = 1.28;
const COLLAR_THICK: f64 = 3.72;
const POCKET: f64 = 1.85;
const FLAP: f64 = 1.91;
const SNAP: f64 = 1.25;
/// How far out of the shirt the middle of a strap is, along it in turn. About half of its surface
/// is inside the shirt, and all of it within 1.85 of the surface.
const STRAP_OFF: [f64; 4] = [0.0, 0.3, 0.9, 0.2];
/// And the collar, from its tip up, to 4.2 from the shirt at most.
const COLLAR_OFF: [f64; 5] = [2.3, 1.6, 0.7, 0.3, 0.0];
/// And the chest pockets.
const POCKET_OFF: f64 = 0.1;
/// The hoop of the net: how far out from the middle, how high and how wide.
const HOOP_AT: f64 = 14.0;
const HOOP_Y: f64 = 35.0;
const HOOP: f64 = 4.0;

/// The rows of the shirt: height, half its width and half its depth.
const SHIRT: [(f64, f64, f64); 8] = [
    (46.9, 16.5, 12.0),
    (50.0, 17.5, 12.4),
    (55.0, 16.5, 12.4),
    (60.0, 15.3, 12.4),
    (66.0, 15.1, 12.0),
    (70.0, 13.5, 10.8),
    (73.0, 11.0, 9.0),
    (75.1, 6.0, 5.5),
];
/// How far forward the spine stands, and the middle of the trunk with it.
const BACK: f64 = -1.7;
/// Sides and rings of the shirt, 304 points as the real one has.
const SIDES: usize = 16;
const RINGS: usize = 19;

/// Half the width and half the depth of the shirt at a height.
fn girth(y: f64) -> (f64, f64) {
    let k = SHIRT.windows(2).position(|w| y <= w[1].0).unwrap_or(SHIRT.len() - 2);
    let (a, b) = (SHIRT[k], SHIRT[k + 1]);
    let t = (y - a.0) / (b.0 - a.0);
    (a.1 + (b.1 - a.1) * t, a.2 + (b.2 - a.2) * t)
}

/// How far forward the front of the shirt is at a height and a place across.
fn front(y: f64, x: f64) -> f64 {
    let (across, deep) = girth(y);
    BACK + deep * (1.0 - (x / across).powi(2)).max(0.0).sqrt()
}

/// A tube around the spine: each row is a height, half its width and half its depth.
fn round(sides: u32, rows: &[(f64, f64, f64)], closed: bool) -> Mesh {
    let path: Vec<_> = rows.iter().map(|(y, across, deep)| (v(0.0, *y, BACK), *deep, *across)).collect();
    tube(sides, &path, DVec3::Z, DVec3::X, closed)
}

/// A round puffy thing that faces forward, its back `out` above the cloth of the shirt.
fn disc(x: f64, y: f64, out: f64, radius: f64, thick: f64) -> Mesh {
    let low = front(y, x);
    let ring = |z: f64, r: f64| (v(x, y, low + out + z), r, r);
    let rim =
        [ring(0.0, radius * 0.7), ring(thick * 0.3, radius), ring(thick * 0.7, radius), ring(thick, radius * 0.6)];
    tube(12, &rim, DVec3::X, DVec3::Y, true)
}

const SHOULDER: DVec3 = v(7.9, 65.7, -1.4);
const ELBOW: DVec3 = v(20.3, 67.4, -1.4);
const WRIST: DVec3 = v(33.8, 67.4, -1.4);
/// The height of the neck joint, where a collar is.
const COLLAR: f32 = 65.7;

/// A place just off the cloth, on the front or the back of the shirt, and the way out of it there.
fn on_shirt(x: f64, y: f64, forward: bool, off: f64) -> (DVec3, DVec3) {
    let z = if forward { front(y, x) } else { 2.0 * BACK - front(y, x) };
    let out = v(x / 4.0, (y - 62.0).max(0.0), z - BACK).normalize();
    (v(x, y, z) + out * off, out)
}

/// A flat slab along a path, this wide to each side and this thick.
fn ribbon(path: &[(DVec3, DVec3)], half: f64, thick: f64) -> Mesh {
    let mut out = Mesh::default();
    for (at, up) in path {
        out.points.extend(
            [(-half, -0.5), (half, -0.5), (half, 0.5), (-half, 0.5)].map(|(a, b)| *at + DVec3::X * a + *up * b * thick),
        );
    }
    let last = path.len() as u32 - 1;
    for k in 0..last {
        for s in 0..4 {
            let p = |k: u32, s: u32| k * 4 + s % 4;
            out.triangles.extend([[p(k, s), p(k + 1, s), p(k + 1, s + 1)], [p(k, s), p(k + 1, s + 1), p(k, s + 1)]]);
        }
    }
    let end = last * 4;
    out.triangles.extend([[0, 1, 2], [0, 2, 3], [end, end + 2, end + 1], [end, end + 3, end + 2]]);
    out
}

struct Piece {
    name: String,
    mesh: Mesh,
}

fn piece(name: &str, mesh: Mesh) -> Piece {
    Piece { name: name.into(), mesh }
}

fn pieces() -> Vec<Piece> {
    pieces_with(SLEEVE_FROM)
}

/// The same with sleeves that begin `from` this far from the middle.
fn pieces_with(from: f64) -> Vec<Piece> {
    pieces_sleeved(from, true)
}

/// The same with sleeves that are closed at their ends, or open tubes.
fn pieces_sleeved(from: f64, closed: bool) -> Vec<Piece> {
    let mut out = vec![piece("shirt", round(SIDES as u32, &shirt_rows(), true))];
    // The shorts are two solids, a hip and a leg each, one in the other in the middle.
    for (name, side) in [("shorts_l", 1.0), ("shorts_r", -1.0)] {
        let rows: Vec<_> = SHORTS.iter().map(|(y, deep)| (v(side * HIP.0, *y, BACK), *deep, HIP.1)).collect();
        out.push(piece(name, tube(12, &rows, DVec3::Z, DVec3::X * side, true)));
    }
    out.push(piece("seat", block(v(0.0, 40.0, BACK - 1.0), v(9.0, 4.5, 11.5))));
    for (name, side) in [("shin_l", 1.0), ("shin_r", -1.0)] {
        let path = [
            (v(side * 9.0, 5.0, BACK), 4.5, 4.5),
            (v(side * 8.5, 20.0, BACK), 5.0, 5.0),
            (v(side * 8.0, 34.0, BACK), 5.5, 5.5),
        ];
        out.push(piece(name, tube(8, &path, DVec3::X * side, DVec3::Z * -1.0, true)));
    }
    let mut feet = Mesh::default();
    both(&mut feet, &block(v(9.0, 3.0, 1.5), v(5.0, 3.0, 8.0)));
    out.push(piece("shoes", feet));
    let skull = [(69.0, 7.0, 7.0), (76.0, 18.0, 16.0), (86.0, 22.0, 20.0), (95.0, 18.0, 16.0), (100.0, 8.0, 8.0)];
    out.push(piece("head", round(12, &skull, true)));
    out.push(piece("neck", round(10, &[(70.0, 5.0, 5.0), (80.0, 5.0, 5.0)], true)));
    let way = (ELBOW - SHOULDER).normalize();
    let across = DVec3::Z.cross(way);
    let along = |from: DVec3, to: DVec3, a: f64, b: f64| {
        tube(10, &[(from, a, a), ((from + to) / 2.0, (a + b) / 2.0, (a + b) / 2.0), (to, b, b)], across, DVec3::Z, true)
    };
    for (side, flip) in [("l", false), ("r", true)] {
        let turn = |m: Mesh| {
            if !flip {
                return m;
            }
            Mesh {
                points: m.points.iter().map(|p| v(-p.x, p.y, p.z)).collect(),
                triangles: m.triangles.iter().map(|t| [t[0], t[2], t[1]]).collect(),
            }
        };
        // Real sleeves begin inside the shirt. More rings than the forearm, to fold at the armhole.
        let rings: Vec<_> = (0..7)
            .map(|k| {
                let x = from + (SLEEVE_TO - from) * f64::from(k) / 6.0;
                (v(x, SLEEVE_AT, SHOULDER.z), SLEEVE_RADIUS, SLEEVE_RADIUS)
            })
            .collect();
        let sleeve = tube(10, &rings, DVec3::Y, DVec3::Z, closed);
        out.push(piece(&format!("sleeve_{side}"), turn(sleeve)));
        let cuff = [(v(20.8, SLEEVE_AT, SHOULDER.z), 6.2, 7.2), (v(23.5, SLEEVE_AT, SHOULDER.z), 6.2, 7.2)];
        out.push(piece(&format!("cuff_{side}"), turn(tube(10, &cuff, DVec3::Y, DVec3::Z, true))));
        let forearm = along(ELBOW - DVec3::X, WRIST, 4.0, 3.2);
        out.push(piece(&format!("arm_{side}"), turn(forearm)));
        let hand = along(WRIST - DVec3::X * 0.5, WRIST + DVec3::X * 8.0, 3.8, 3.0);
        out.push(piece(&format!("hand_{side}"), turn(hand)));
    }
    // The hems, a thick disc at the end of each leg of the shorts, and the belt.
    for (name, side) in [("hem_l", 1.0), ("hem_r", -1.0)] {
        let ends = [28.5, 31.5].map(|y| (v(side * HIP.0, y, BACK), 10.6, HIP.1 + 0.9));
        out.push(piece(name, tube(12, &ends, DVec3::Z, DVec3::X * side, true)));
    }
    out.push(piece("belt", round(16, &[(45.5, 16.9, 14.3), (49.0, 17.5, 14.8)], true)));
    // A badge on the left of the chest with a patch and paws.
    out.push(piece("badge", disc(8.0, 64.7, 0.6, 3.2, 1.3)));
    out.push(piece("patch", disc(8.0, 63.7, 1.9, 1.3, 0.6)));
    for (k, (x, y)) in [(6.2, 65.6), (7.3, 66.7), (8.7, 66.7), (9.8, 65.6)].into_iter().enumerate() {
        out.push(piece(&format!("paw_{k}"), disc(x, y, 1.9, 0.6, 0.8)));
    }
    net(&mut out);
    out
}

/// A catching net that hangs before the left hip: a mount on the belt, a clip, a handle, a hoop of
/// thin wire and the strands of the net, each holding the next.
fn net(out: &mut Vec<Piece>) {
    let x = HOOP_AT;
    let belt = BACK + 14.55 * (1.0 - (x / 17.2_f64).powi(2)).sqrt();
    let z = 12.0;
    let top = HOOP_Y + HOOP;
    out.push(piece("mount", block(v(x, 46.0, belt + 0.6), v(1.3, 1.4, 0.8))));
    out.push(piece("clip", block(v(x, 44.0, belt + 1.0), v(0.9, 1.2, 0.6))));
    let grip = (v(x, top - 0.2, z), v(x, 43.4, belt + 1.1));
    out.push(piece("handle", tube(4, &[(grip.0, 0.4, 0.4), (grip.1, 0.4, 0.4)], DVec3::X, DVec3::Z, true)));
    let ring = |k: u32| {
        let turn = f64::from(k) / 12.0 * std::f64::consts::TAU;
        v(x + HOOP * turn.cos(), HOOP_Y + HOOP * turn.sin(), z)
    };
    let mut hoop = Mesh::default();
    for k in 0..12 {
        let at = ring(k);
        let out_of = (at - v(x, HOOP_Y, z)).normalize();
        for side in [out_of, DVec3::Z, -out_of, -DVec3::Z] {
            hoop.points.push(at + side * 0.35);
        }
    }
    for k in 0..12u32 {
        for s in 0..4u32 {
            let p = |k: u32, s: u32| k % 12 * 4 + s % 4;
            hoop.triangles.extend([[p(k, s), p(k + 1, s), p(k + 1, s + 1)], [p(k, s), p(k + 1, s + 1), p(k, s + 1)]]);
        }
    }
    out.push(piece("hoop", hoop));
    for i in 0..12 {
        let aside = HOOP * (-0.88 + f64::from(i) * 0.16);
        let half = (HOOP * HOOP - aside * aside).sqrt();
        let strand = block(v(x + aside, HOOP_Y, z), v(0.14, half, 0.14));
        out.push(piece(&format!("mesh_{i}"), strand));
    }
    for j in 0..4 {
        let y = HOOP_Y - 0.5 * HOOP + f64::from(j) * HOOP / 3.0;
        let half = (HOOP * HOOP - (y - HOOP_Y) * (y - HOOP_Y)).sqrt();
        out.push(piece(&format!("weave_{j}"), block(v(x, y, z), v(half, 0.14, 0.18))));
    }
    // Under the hoop the net draws in to a small ring, which rests on the hem behind it.
    let knot = v(x, 28.5, 6.4);
    for (i, aside) in [-1.2, 0.0, 1.2].into_iter().enumerate() {
        let from = v(x + aside, HOOP_Y - (HOOP * HOOP - aside * aside).sqrt(), z);
        let strand = tube(4, &[(from, 0.16, 0.16), (knot, 0.16, 0.16)], DVec3::X, DVec3::Y, true);
        out.push(piece(&format!("mesh_{}", 12 + i), strand));
    }
    let mut ring = Mesh::default();
    for k in 0..8 {
        let turn = f64::from(k) / 8.0 * std::f64::consts::TAU;
        let way = v(turn.cos(), turn.sin(), 0.0);
        for side in [way, DVec3::Z, -way, -DVec3::Z] {
            ring.points.push(knot + way * 0.5 + side * 0.25);
        }
    }
    for k in 0..8u32 {
        for s in 0..4u32 {
            let p = |k: u32, s: u32| k % 8 * 4 + s % 4;
            ring.triangles.extend([[p(k, s), p(k + 1, s), p(k + 1, s + 1)], [p(k, s), p(k + 1, s + 1), p(k, s + 1)]]);
        }
    }
    out.push(piece("weave_4", ring));
}

fn shirt_rows() -> Vec<(f64, f64, f64)> {
    (0..RINGS)
        .map(|k| {
            let y = 46.9 + (75.1 - 46.9) * k as f64 / (RINGS - 1) as f64;
            (y, girth(y).0, girth(y).1)
        })
        .collect()
}

/// The hips of the shorts: how far from the middle each half is, and half its width.
const HIP: (f64, f64) = (7.5, 8.5);
/// The rows of the shorts: height and half the depth.
const SHORTS: [(f64, f64); 4] = [(30.0, 10.0), (37.0, 12.0), (42.0, 13.5), (47.5, 13.5)];

/// How far forward the front of the shorts is at a height and a place across.
fn shorts_front(y: f64, x: f64) -> f64 {
    let k = SHORTS.windows(2).position(|w| y <= w[1].0).unwrap_or(SHORTS.len() - 2);
    let (a, b) = (SHORTS[k], SHORTS[k + 1]);
    let deep = a.1 + (b.1 - a.1) * (y - a.0) / (b.0 - a.0);
    BACK + deep * (1.0 - ((x.abs() - HIP.0) / HIP.1).powi(2)).max(0.0).sqrt()
}

/// A slab before the shorts, its middle `off` them.
fn on_shorts(x: f64, from: f64, to: f64, half: f64, off: f64, thick: f64) -> Mesh {
    let path: Vec<_> = (0..4)
        .map(|k| {
            let y = from + (to - from) * f64::from(k) / 3.0;
            (v(x, y, shorts_front(y, x) + off), DVec3::Z)
        })
        .collect();
    ribbon(&path, half, thick)
}

/// The character with all that the real one wears besides: straps over the shoulders, the tips of
/// a collar, pockets, and a radio on the right hip.
fn worn() -> Vec<Piece> {
    worn_from(SLEEVE_FROM)
}

/// The same with sleeves that begin `from` this far from the middle.
fn worn_from(from: f64) -> Vec<Piece> {
    let mut out = pieces_with(from);
    // A radio: a case with a screen, a grill of two bars, an aerial and a knob.
    let z = shorts_front(45.0, 13.5) + 1.0;
    out.push(piece("radio", block(v(-13.5, 45.0, z), v(3.5, 5.0, 2.0))));
    out.push(piece("screen", block(v(-13.5, 47.0, z + 2.2), v(1.6, 1.2, 0.25))));
    for (k, y) in [(0, 43.8), (1, 42.6)] {
        out.push(piece(&format!("grill_{k}"), block(v(-13.5, y, z + 2.25), v(1.6, 0.25, 0.3))));
    }
    out.push(piece("aerial", block(v(-15.5, 52.0, z), v(0.3, 2.2, 0.3))));
    out.push(piece("knob", block(v(-12.0, 50.4, z), v(0.6, 0.6, 0.6))));
    // A large buckle, which is a small thing only beside the belt.
    out.push(piece("buckle", block(v(0.0, 47.2, 13.2), v(6.3, 2.2, 0.8))));
    // Straps over the shoulders, from the chest to the back, and the two tips of a collar.
    for (name, x) in [("strap_r", -7.6), ("strap_l", 7.6)] {
        let off = |k: i32| STRAP_OFF[k as usize % STRAP_OFF.len()];
        let mut path: Vec<(DVec3, DVec3)> =
            (0..12).map(|k| on_shirt(x, 52.0 + f64::from(k) * 1.9, true, off(k))).collect();
        path.extend((0..9).rev().map(|k| on_shirt(x, 58.0 + f64::from(k) * 1.9, false, off(k))));
        out.push(piece(name, ribbon(&path, 1.2, STRAP)));
    }
    for (name, x) in [("collar_l", 3.4), ("collar_r", -3.4)] {
        let path: Vec<(DVec3, DVec3)> =
            COLLAR_OFF.iter().enumerate().map(|(k, off)| on_shirt(x, 68.0 + k as f64 * 1.6, true, *off)).collect();
        out.push(piece(name, ribbon(&path, 2.0, COLLAR_THICK)));
    }
    // Pockets on the chest, the one on the left under the badge.
    for (name, x) in [("pocket_r", -8.0), ("pocket_l", 8.0)] {
        let path: Vec<(DVec3, DVec3)> =
            (0..5).map(|k| on_shirt(x, 56.0 + f64::from(k) * 2.0, true, POCKET_OFF)).collect();
        out.push(piece(name, ribbon(&path, 3.0, POCKET)));
    }
    // Pockets on the shorts, each a solid half sunk into them, with a flap on it and a snap on the
    // flap. The left one is right behind the net, which brushes it.
    for (pocket, flap, x) in [("cargo_l", "flap_l", 6.4), ("cargo_r", "flap_r", -6.4)] {
        out.push(piece(pocket, on_shorts(x, 31.0, 39.0, 3.8, 0.2, 3.0)));
        out.push(piece(flap, on_shorts(x, 35.5, 39.5, 3.6, 2.3, FLAP)));
    }
    let front = shorts_front(37.0, 6.4);
    for (name, x) in [("snap_l", 6.4), ("snap_r", -6.4)] {
        out.push(piece(name, block(v(x, 37.0, front + 3.6), v(1.0, 1.0, SNAP / 2.0))));
    }
    // A gourd that hangs from the belt by the net: it brushes the hoop, and its lower end is against
    // the flap of the left pocket.
    out.push(piece("gourd", tube(8, &gourd(), DVec3::X, DVec3::Z, true)));
    let top = gourd()[2].0;
    out.push(piece("stem", block(v(top.x, top.y + 1.5, top.z - 0.5), v(0.4, 2.2, 0.4))));
    // Two cords that only brush the front of the left pocket.
    let face = shorts_front(33.0, 6.4) + 1.6;
    for (k, x) in [(0, 4.0), (1, 5.6)] {
        let path = [(v(x, 33.0, face), 0.25, 0.25), (v(x, 33.0, face + 4.0), 0.25, 0.25)];
        out.push(piece(&format!("cord_{k}"), tube(4, &path, DVec3::X, DVec3::Y, true)));
    }
    // A round fob half sunk in the back of the shorts, hanging by a stalk.
    let back = 2.0 * BACK - shorts_front(37.0, 8.0) - 0.5;
    let fob = [(35.4, 0.8), (36.2, 1.7), (37.8, 1.7), (38.6, 0.8)].map(|(y, r)| (v(8.0, y, back), r, r));
    out.push(piece("fob", tube(10, &fob, DVec3::Z, DVec3::X, true)));
    let stalk = [(v(8.0, 38.2, back - 0.3), 0.25, 0.25), (v(8.0, 43.0, back - 5.5), 0.25, 0.25)];
    out.push(piece("stalk", tube(4, &stalk, DVec3::X, DVec3::Z, true)));
    out
}

fn gourd() -> [(DVec3, f64, f64); 3] {
    [(v(9.6, 36.5, 13.6), 1.0, 1.0), (v(14.0, 39.5, 14.0), 2.0, 2.0), (v(18.0, 43.5, 11.0), 0.8, 0.8)]
}

/// Half the depth of the trunk at its widest for every unit from the hips up to the shoulders, as
/// the character is drawn above.
const DRAWN: f64 = 0.55;

/// The character this many times as wide and as deep, from the head to the feet.
fn wide(times: f64) -> Vec<Piece> {
    let mut out = pieces();
    for p in out.iter_mut().flat_map(|piece| &mut piece.mesh.points) {
        (p.x, p.z) = (p.x * times, p.z * times);
    }
    out
}

/// Writes the character and its rig file into a folder. As one mesh, all the pieces are islands of it.
fn character(folder: &Path, one_mesh: bool, times: f64) -> AutoRig {
    written(folder, one_mesh, times, wide(times))
}

fn written(folder: &Path, one_mesh: bool, times: f64, all: Vec<Piece>) -> AutoRig {
    let model = folder.join("stout.glb");
    let color = |name: &str| match name {
        n if n.contains("shirt") || n.contains("sleeve") || n.contains("collar") => [0.15, 0.35, 0.55],
        n if n.contains("arm") || n.contains("hand") || n.contains("head") => [0.8, 0.55, 0.4],
        n if n.contains("badge") => [0.8, 0.6, 0.1],
        n if n.contains("paw") || n.contains("patch") => [0.7, 0.1, 0.1],
        n if n.contains("mesh") || n.contains("weave") || n.contains("hoop") => [0.85, 0.85, 0.85],
        _ => [0.25, 0.12, 0.05],
    };
    let meshes: Vec<(&str, [f32; 3], Mesh)> = if one_mesh {
        let mut one = Mesh::default();
        for p in &all {
            let start = one.points.len() as u32;
            one.points.extend(&p.mesh.points);
            one.triangles.extend(p.mesh.triangles.iter().map(|t| t.map(|i| i + start)));
        }
        vec![("Body", [0.5, 0.45, 0.4], one)]
    } else {
        all.iter().map(|p| (p.name.as_str(), color(&p.name), p.mesh.clone())).collect()
    };
    write(&model, &meshes);
    let mut file = RigFile::new(&model).unwrap();
    for (name, at) in [
        ("hips", v(0.0, 38.8, BACK)),
        ("chest", v(0.0, 57.6, BACK)),
        ("head", v(0.0, 76.5, BACK)),
        ("upper_arm_l", SHOULDER),
        ("lower_arm_l", ELBOW),
        ("hand_l", WRIST),
        ("upper_leg_l", v(8.0, 36.0, BACK)),
        ("lower_leg_l", v(8.5, 20.0, BACK)),
        ("foot_l", v(9.0, 5.0, BACK)),
        ("toes_l", v(9.0, 3.0, 6.0)),
    ] {
        let joint = Joint { left: at.x * times, up: at.y, forward: Some(at.z * times), ..Joint::default() };
        file.joints.insert(name.into(), joint);
    }
    let path = RigFile::beside(&model);
    file.save(&path).unwrap();
    AutoRig::open(&path, Kind::Biped).unwrap()
}

/// Writes the character where `STOUT_OUT` says, to look at it with the program.
#[test]
#[ignore = "writes files to look at"]
fn write_the_character() {
    let folder = std::env::var("STOUT_OUT").unwrap();
    let times = std::env::var("TIMES").ok().and_then(|t| t.parse().ok()).unwrap_or(1.0);
    let mut all = worn();
    all.iter_mut().flat_map(|p| &mut p.mesh.points).for_each(|p| (p.x, p.z) = (p.x * times, p.z * times));
    written(Path::new(&folder), std::env::var("ONE_MESH").is_ok(), times, all);
}

/// The bones that move one point, by name, and how much each.
type Named = Vec<(String, f32)>;

/// The weights of every point of a piece, by the names of the bones, after binding.
fn bound_as(rig: &AutoRig, all: Vec<Piece>) -> Vec<(String, Vec<Named>)> {
    let binding = rig.bind(&|_| ()).unwrap();
    let mut rest = binding.weights.concat().into_iter();
    let bones = binding.bones;
    all.into_iter()
        .map(|p| {
            let weights = rest.by_ref().take(p.mesh.points.len());
            let named = weights.map(|w| {
                w.iter().filter(|w| w.1 > 0.0).map(|(b, w)| (bones[usize::from(*b)].name.clone(), *w)).collect()
            });
            (p.name, named.collect())
        })
        .collect()
}

/// Hair with bones of its own that hangs down the back costs the front of the trunk nothing.
#[test]
fn hair_down_the_back_leaves_the_front_of_the_trunk_as_it_is() {
    let folder = tempfile::tempdir().unwrap();
    let mut rig = character(folder.path(), false, 1.0);
    let down = |a: f64, b: f64| Stroke { from: Side::Back, at: vec![[0.0, a], [0.0, b]], cut: None };
    let body = Region {
        name: "body".into(),
        paint: vec![
            Stroke { from: Side::Front, at: vec![[0.0, 95.0], [0.0, 40.0]], cut: None },
            Stroke { from: Side::Back, at: vec![[-14.0, 55.0], [-8.0, 45.0]], cut: None },
        ],
        on: Vec::new(),
        root: None,
        chains: Vec::new(),
        bones: None,
        loose: None,
        stiffness: None,
        air: None,
    };
    rig.file.regions = vec![
        body,
        Region {
            name: "hair".into(),
            paint: vec![down(98.0, 80.0)],
            on: vec!["head".into()],
            root: None,
            chains: vec![down(96.0, 60.0)],
            bones: Some(5),
            loose: None,
            stiffness: None,
            air: None,
        },
    ];
    let binding = rig.bind(&|_| ()).unwrap();
    assert!(binding.bones.iter().any(|b| b.name == "hair_1_5"));
    let weights = binding.weights.concat();
    let shirt = &pieces()[0].mesh.points;
    for (name, [x, y, z], beside) in PLACES.into_iter().filter(|p| p.1[2] > 0.0) {
        let at = v(x, y, z);
        let mut near: Vec<_> = shirt.iter().zip(&weights).collect();
        near.sort_by(|a, b| a.0.distance(at).total_cmp(&b.0.distance(at)));
        let of = |bone: &str| {
            let own =
                near[..12].iter().flat_map(|p| p.1).filter(|w| binding.bones[usize::from(w.0)].name.starts_with(bone));
            own.map(|w| w.1).sum::<f32>() / 12.0
        };
        let spine = of("spine") + if beside { of("clavicle") } else { 0.0 };
        println!("{name}: spine {spine:.2}, arm {:.2}", of("upperarm"));
        assert!(spine >= 0.8 && of("upperarm") < 0.15, "{name}: spine {spine}, arm {}", of("upperarm"));
    }
}

/// Places of the shirt of the real character: what is there, where it is, and whether only the spine
/// may move it, or the collar bone with it.
const PLACES: [(&str, [f64; 3], bool); 6] = [
    ("under the badge", [7.9, 66.1, 8.2], true),
    ("front right", [-7.9, 66.1, 8.2], true),
    ("chest middle", [-0.5, 56.2, 11.7], false),
    ("belly", [-0.9, 47.7, 10.5], false),
    ("upper back", [-0.5, 56.2, -15.0], false),
    ("collar", [3.0, 64.0, 12.0], true),
];

/// Every place of the trunk goes with the bone of the spine at its height, in any stout body:
/// hardly with an arm, not at all with what is beyond an elbow, with the head, or with the pelvis
/// high up.
#[test]
fn the_chest_goes_with_the_spine() {
    let mut bad = Vec::new();
    for (ratio, one_mesh) in [(0.55, false), (0.55, true), (0.6, false), (0.9, false)] {
        let times = ratio / DRAWN;
        let folder = tempfile::tempdir().unwrap();
        let rig = character(folder.path(), one_mesh, times);
        let binding = rig.bind(&|_| ()).unwrap();
        let weights = binding.weights.concat();
        let mut weights = weights.iter();
        let all: Vec<(String, Vec<(DVec3, Named)>)> = wide(times)
            .into_iter()
            .map(|piece| {
                let named = |w: &animwright_autorig::Weights| {
                    let w = w.iter().filter(|w| w.1 > 0.0);
                    w.map(|(b, w)| (binding.bones[usize::from(*b)].name.clone(), *w)).collect::<Named>()
                };
                (piece.name, piece.mesh.points.iter().zip(weights.by_ref()).map(|(p, w)| (*p, named(w))).collect())
            })
            .collect();
        let of = |w: &Named, bones: &[&str]| {
            w.iter().filter(|w| bones.iter().any(|b| w.0.starts_with(b))).map(|w| w.1).sum::<f32>()
        };
        let shirt = &all[0].1;
        let mut wrong = Vec::new();
        let mut told = Vec::new();
        for (name, [x, y, z], beside) in PLACES {
            let at = v(x * times, y, z * times);
            let mut near: Vec<_> = shirt.iter().collect();
            near.sort_by(|a, b| a.0.distance(at).total_cmp(&b.0.distance(at)));
            let mean = |bones: &[&str]| near[..12].iter().map(|p| of(&p.1, bones)).sum::<f32>() / 12.0;
            let (spine, arm, pelvis) = (mean(&["spine"]), mean(&["upperarm"]), mean(&["pelvis"]));
            told.push(format!("{name}: spine {spine:.2}, arm {arm:.2}, pelvis {pelvis:.2}"));
            let good = match beside {
                true => mean(&["spine", "clavicle"]) >= 0.8 && arm < 0.15,
                false => spine >= 0.85,
            };
            if !good {
                wrong.push(told.last().unwrap().clone());
            }
        }
        // Of every point: what is beyond an elbow, the pelvis high up, and the head below the collar.
        let mut worst = (0f32, 0f32, 0f32);
        let mut moved = 0f64;
        for (name, points) in &all {
            let on_trunk = ["shirt", "badge", "patch", "paw"].iter().any(|k| name.contains(k));
            for (p, w) in points.iter().filter(|_| on_trunk) {
                worst.0 = worst.0.max(of(w, &["lowerarm", "hand"]));
                if p.y > 51.0 {
                    worst.1 = worst.1.max(of(w, &["pelvis"]));
                }
                if (p.y as f32) < COLLAR {
                    worst.2 = worst.2.max(of(w, &["head"]));
                }
                // Both arms swung forward as far as in a run, by the shoulders alone.
                let chest = p.z > 6.0 * times && p.y > 52.0 && p.y < 68.0 && p.x.abs() < 11.0 * times;
                for (bone, weight) in w.iter().filter(|w| chest && w.0.starts_with("upperarm")) {
                    let x = if bone.ends_with("_l") { SHOULDER.x * times } else { -SHOULDER.x * times };
                    let at = v(x, SHOULDER.y, SHOULDER.z * times);
                    let swung = glam::DQuat::from_rotation_x(-45f64.to_radians()) * (*p - at);
                    moved = moved.max(f64::from(*weight) * swung.distance(*p - at));
                }
            }
        }
        if !(worst.0 == 0.0 && worst.1 < 0.1 && worst.2 < 0.01 && moved < 1.0) {
            wrong.push(format!(
                "beyond the elbow {:.2}, pelvis above {:.2}, head {:.2}, the swing moves the chest {moved:.1}",
                worst.0, worst.1, worst.2
            ));
        }
        println!(
            "ratio {ratio} one mesh {one_mesh}: {told:?}\n  beyond the elbow {:.2}, pelvis above 51 {:.2}, head below the collar {:.2}, swing {moved:.1}",
            worst.0, worst.1, worst.2
        );
        bad.extend(wrong.into_iter().map(|w| format!("ratio {ratio} one mesh {one_mesh}: {w}")));
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// The hoop, the strands and the weave of the net stay one hard thing, though the belly comes a
/// little through them then. Bent by the weights under each point they would look far worse.
#[test]
fn the_net_keeps_its_shape() {
    for one_mesh in [false, true] {
        let folder = tempfile::tempdir().unwrap();
        let bound = bound_as(&written(folder.path(), one_mesh, 1.0, worn()), worn());
        let parts = ["hoop", "mesh", "weave", "handle"];
        let net: Vec<_> = bound.iter().filter(|(n, _)| parts.iter().any(|k| n.contains(k))).collect();
        let one = &net[0].1[0];
        for (name, weights) in &net {
            let apart = weights
                .iter()
                .map(|w| {
                    w.iter().map(|w| (w.1 - one.iter().find(|o| o.0 == w.0).map_or(0.0, |o| o.1)).max(0.0)).sum::<f32>()
                })
                .fold(0.0, f32::max);
            println!("one mesh {one_mesh} {name}: {apart:.2} off, {:?}", weights[0]);
        }
        let worst = net
            .iter()
            .flat_map(|n| &n.1)
            .map(|w| {
                w.iter().map(|w| (w.1 - one.iter().find(|o| o.0 == w.0).map_or(0.0, |o| o.1)).max(0.0)).sum::<f32>()
            })
            .fold(0.0, f32::max);
        assert!(worst < 0.02, "one mesh {one_mesh}: the net is bent, {worst} apart");
        // It brushes a pocket and a gourd, which stay with what carries them.
        for name in ["cargo_l", "flap_l", "snap_l", "gourd", "stem"] {
            let weights = &bound.iter().find(|(n, _)| n == name).unwrap().1;
            let same = weights.iter().all(|w| apart(w, one) < 0.02);
            assert!(!same || share(one, &["pelvis"]) > 0.98, "one mesh {one_mesh}: {name} is of the net, {one:?}");
        }
    }
}

/// In a turn every ring of the trunk turns a little more than the one below, all round alike, and no
/// edge of it is pulled long.
#[test]
fn the_trunk_twists_ring_by_ring() {
    for one_mesh in [false, true] {
        let folder = tempfile::tempdir().unwrap();
        let rig = character(folder.path(), one_mesh, 1.0);
        let binding = rig.bind(&|_| ()).unwrap();
        let bones = &binding.bones;
        // The turn of the test poses: each of the three bones of the spine by 18 degrees.
        let mut placed: Vec<(Vec3, Quat)> = Vec::new();
        for bone in bones {
            let own =
                if bone.name.starts_with("spine") { Quat::from_rotation_y(18f32.to_radians()) } else { Quat::IDENTITY };
            placed.push(match bone.parent {
                Some(p) => (placed[p].0 + placed[p].1 * (bone.at - bones[p].at), placed[p].1 * own),
                None => (bone.at, own),
            });
        }
        let weights = binding.weights.concat();
        let points: Vec<Vec3> = rig.model.parts.iter().flat_map(|p| p.points.iter().copied()).collect();
        let posed: Vec<Vec3> = points
            .iter()
            .zip(&weights)
            .map(|(p, w)| {
                w.iter()
                    .map(|(b, w)| {
                        let b = usize::from(*b);
                        (placed[b].0 + placed[b].1 * (*p - bones[b].at)) * *w
                    })
                    .sum()
            })
            .collect();
        // The shirt is the first piece: rings of sixteen points, from below.
        let (sides, rows) = (SIDES, RINGS);
        let axis = bones.iter().find(|b| b.name == "spine_01").unwrap().at.z;
        let turn = |i: usize| {
            let (a, b): (Vec3, Vec3) = (points[i], posed[i]);
            let (z, t) = (a.z - axis, b.z - axis);
            (z * b.x - a.x * t).atan2(a.x * b.x + z * t).to_degrees()
        };
        let mut turns = Vec::new();
        for row in 0..rows {
            let ring: Vec<f32> = (row * sides..(row + 1) * sides).map(turn).collect();
            let mean = ring.iter().sum::<f32>() / sides as f32;
            let spread = ring.iter().fold(0f32, |m, t| m.max((t - mean).abs()));
            turns.push((mean, spread));
        }
        let mut worst = 0f32;
        for row in 0..rows - 1 {
            let at = |row: usize, k: usize| row * sides + k % sides;
            for k in 0..sides {
                for (a, b) in
                    [(at(row, k), at(row + 1, k)), (at(row, k), at(row + 1, k + 1)), (at(row, k), at(row, k + 1))]
                {
                    worst = worst.max(posed[a].distance(posed[b]) / points[a].distance(points[b]));
                }
            }
        }
        // The hips of the trousers and the belt, the same way, from the crotch up.
        let mut hips: Vec<(f32, f32, f32)> = Vec::new();
        let mut start = 0;
        for piece in wide(1.0) {
            let rings: Vec<(usize, usize)> = match piece.name.as_str() {
                "belt" => (0..2).map(|k| (k * 16, 16)).collect(),
                "shorts_l" | "shorts_r" => (0..4).map(|k| (k * 12, 12)).collect(),
                _ => Vec::new(),
            };
            for (from, n) in rings {
                let ring: Vec<f32> = (start + from..start + from + n).map(turn).collect();
                let mean = ring.iter().sum::<f32>() / n as f32;
                let spread = ring.iter().fold(0f32, |m, t| m.max((t - mean).abs()));
                hips.push((piece.mesh.points[from].y as f32, mean, spread));
            }
            start += piece.mesh.points.len();
        }
        hips.sort_by(|a, b| a.0.total_cmp(&b.0));
        let told: Vec<String> = hips.iter().map(|h| format!("{:.1}: {:.0}+-{:.0}", h.0, h.1, h.2)).collect();
        println!("one mesh {one_mesh}: hips {}", told.join(", "));
        assert!(hips.iter().all(|h| h.2 < 4.0), "one mesh {one_mesh}: not alike all round, {told:?}");
        assert!(hips[0].1 < 1.0, "one mesh {one_mesh}: the legs' end turns, {told:?}");
        for w in hips.windows(2) {
            let rise = w[1].1 - w[0].1;
            assert!(rise > -3.0 && rise < 3.0 + 2.0 * (w[1].0 - w[0].0), "one mesh {one_mesh}: a jump, {told:?}");
        }
        // Halfway from the crotch to the lower spine the turn has already begun.
        let at = |y: f32| hips.iter().find(|h| (h.0 - y).abs() < 0.1).unwrap().1;
        assert!(at(42.0) > at(47.5) * 0.35, "one mesh {one_mesh}: the turn begins too high, {told:?}");

        let text: Vec<String> = turns.iter().map(|t| format!("{:.0}+-{:.0}", t.0, t.1)).collect();
        println!("one mesh {one_mesh}: turns {}, worst edge {worst:.2}", text.join(" "));
        assert!(turns.windows(2).all(|w| w[1].0 > w[0].0 - 0.5), "one mesh {one_mesh}: {text:?}");
        assert!(turns.windows(2).all(|w| w[1].0 - w[0].0 < 8.0), "one mesh {one_mesh}: a jump, {text:?}");
        assert!(turns.iter().all(|t| t.1 < 4.0), "one mesh {one_mesh}: not alike all round, {text:?}");
        assert!(worst < 1.6, "one mesh {one_mesh}: an edge is {worst} times as long");
    }
}

/// A sleeve that is an open tube, beginning anywhere inside the shirt: where it comes out it moves as the shirt does,
/// a little farther along the arm it follows the arm.
#[test]
fn a_sleeve_follows_its_arm() {
    let mut wrong = Vec::new();
    for from in [SLEEVE_FROM, 10.0] {
        let folder = tempfile::tempdir().unwrap();
        let rig = written(folder.path(), false, 1.0, pieces_sleeved(from, false));
        let binding = rig.bind(&|_| ()).unwrap();
        let weights = binding.weights.concat();
        let mut rest = weights.iter();
        let all: Vec<(String, Vec<(DVec3, Named)>)> = pieces_sleeved(from, false)
            .into_iter()
            .map(|piece| {
                let named = |w: &animwright_autorig::Weights| {
                    let w = w.iter().filter(|w| w.1 > 0.0);
                    w.map(|(b, w)| (binding.bones[usize::from(*b)].name.clone(), *w)).collect::<Named>()
                };
                (piece.name, piece.mesh.points.iter().zip(rest.by_ref()).map(|(p, w)| (*p, named(w))).collect())
            })
            .collect();
        // How far a point is out of the shirt, across.
        let out_of = |p: DVec3| {
            let (across, deep) = girth(p.y.clamp(46.9, 75.1));
            let (x, z) = (p.x, p.z - BACK);
            (x.hypot(z)) * (1.0 - 1.0 / ((x / across).powi(2) + (z / deep).powi(2)).sqrt())
        };
        let of = |w: &Named| {
            let arm = ["upperarm", "lowerarm", "hand"];
            w.iter().filter(|w| arm.iter().any(|b| w.0.starts_with(b))).map(|w| w.1).sum::<f32>()
        };
        let meshes = pieces_sleeved(from, false);
        let shares: Vec<Named> = all[0].1.iter().map(|p| p.1.clone()).collect();
        let shirt: Vec<_> = faces(&meshes[0].mesh, &shares).collect();
        for (name, points) in all.iter().filter(|a| a.0.contains("sleeve")) {
            let out: Vec<_> = points.iter().filter(|(p, _)| out_of(*p) > 4.5).collect();
            let least = out.iter().map(|w| of(&w.1)).fold(1.0, f32::min);
            // Where it comes out of the shirt, both move nearly alike.
            let apart = points
                .iter()
                .filter(|(p, _)| out_of(*p).abs() < 1.0)
                .map(|(p, w)| (of(w) - of(&just_under(&shirt, *p))).abs())
                .fold(0.0, f32::max);
            println!(
                "from {from} {name}: arm at least {least:.2} on {} points out, {apart:.2} apart at the seam",
                out.len()
            );
            if !(least > 0.84 && apart < 0.15) {
                wrong.push(format!("from {from} {name}: arm {least:.2}, seam {apart:.2}"));
            }
        }
        // The arm swings down about a joint deep inside the shirt, so some of the two still cross. But
        // the sleeve does not stand off the shirt all round.
        for pose in binding.poses.iter().filter(|p| p.name != "fists") {
            let sleeves = pose.damage.iter().filter(|d| d.piece.contains("sleeve"));
            let lifted: usize = sleeves.filter(|d| format!("{:?}", d.harm) == "Lifted").map(|d| d.places).sum();
            if lifted > 25 {
                wrong.push(format!("from {from} {}: the sleeves stand off in {lifted} places", pose.name));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A helmet, a hood or a jaw belong to the head, though they reach lower than the collar.
#[test]
fn what_is_of_the_head_stays_with_it_below_the_collar() {
    let folder = tempfile::tempdir().unwrap();
    let mut all = pieces();
    let n = all.iter().map(|p| p.mesh.points.len()).sum::<usize>();
    let rows = [(63.0, 21.0, 19.0), (67.0, 23.0, 21.0), (74.0, 24.0, 22.0), (86.0, 25.0, 23.0), (96.0, 16.0, 14.0)];
    all.push(piece("helmet", round(12, &rows, false)));
    let rig = written(folder.path(), false, 1.0, all);
    let binding = rig.bind(&|_| ()).unwrap();
    let helmet = &binding.weights.concat()[n..];
    let head: Vec<f32> = helmet
        .iter()
        .map(|w| {
            let of = |w: &(u16, f32)| {
                ["head", "neck_01"].contains(&binding.bones[usize::from(w.0)].name.as_str()).then_some(w.1)
            };
            w.iter().filter_map(of).sum()
        })
        .collect();
    let least = head.iter().copied().fold(1.0, f32::min);
    println!("helmet: head and neck at least {least:.2}, {head:.2?}");
    let mean = head.iter().sum::<f32>() / head.len() as f32;
    assert!(least > 0.2 && mean > 0.55, "the helmet goes with the chest, {least} {mean}");
}

/// Every piece of the character with all it wears, with its points and how they move.
struct Told {
    name: String,
    mesh: Mesh,
    weights: Vec<Named>,
}

fn told() -> Vec<Told> {
    told_of(worn)
}

fn told_of(all: impl Fn() -> Vec<Piece>) -> Vec<Told> {
    let folder = tempfile::tempdir().unwrap();
    let bound = bound_as(&written(folder.path(), false, 1.0, all()), all());
    all().into_iter().zip(bound).map(|(p, b)| Told { name: p.name, mesh: p.mesh, weights: b.1 }).collect()
}

fn share(w: &Named, of: &[&str]) -> f32 {
    w.iter().filter(|w| of.iter().any(|k| w.0.starts_with(k))).map(|w| w.1).sum()
}

/// Half the sum of how two points differ in what moves them.
fn apart(a: &Named, b: &Named) -> f32 {
    a.iter().map(|w| (w.1 - b.iter().find(|o| o.0 == w.0).map_or(0.0, |o| o.1)).max(0.0)).sum()
}

/// How far a point is from the line of the arm on its side.
fn off_the_arm(p: DVec3) -> f64 {
    let p = v(p.x.abs(), p.y, p.z);
    let way = (ELBOW - SHOULDER).normalize();
    let along = (p - SHOULDER).dot(way).clamp(0.0, ELBOW.distance(SHOULDER));
    p.distance(SHOULDER + way * along)
}

/// The shirt goes with an arm only where the sleeve goes into it, and not far from there, though it
/// goes across there.
#[test]
fn the_shirt_follows_the_arm_only_at_its_armhole() {
    let all = told();
    let shirt = &all[0];
    let (mut most, mut badge) = (0f32, (0f32, 1f32));
    for (p, w) in shirt.mesh.points.iter().zip(&shirt.weights) {
        if off_the_arm(*p) > SLEEVE_RADIUS + 4.5 {
            most = most.max(share(w, &["upperarm"]));
        }
        if (p.x - 7.9).abs() < 2.0 && (p.y - 65.0).abs() < 2.0 && p.z > BACK {
            badge.0 = badge.0.max(share(w, &["upperarm"]));
            badge.1 = badge.1.min(share(w, &["spine", "clavicle"]));
        }
    }
    println!("away from the armholes the arm has {most:.2}, under the badge {badge:.2?}");
    assert!(most < 0.1 && badge.0 < 0.1 && badge.1 > 0.8, "arm {most}, badge {badge:?}");
}

/// A sleeve that is an open tube has nothing of the head, the neck or the pelvis.
#[test]
fn a_sleeve_has_nothing_of_the_head_or_the_pelvis() {
    let all = told_of(|| pieces_sleeved(SLEEVE_FROM, false));
    for t in all.iter().filter(|t| t.name.contains("sleeve")) {
        let worst = t.weights.iter().map(|w| share(w, &["head", "neck", "pelvis"])).fold(0.0, f32::max);
        println!("{}: {worst:.2}", t.name);
        assert!(worst < 0.02, "{} {worst}", t.name);
    }
}

/// A sleeve that is a closed solid keeps the weights of the arm it is round: the shirt it is pushed
/// into does not take it along.
#[test]
fn a_closed_sleeve_stays_with_its_arm() {
    for t in told().iter().filter(|t| t.name.contains("sleeve")) {
        let spine: f32 = t.weights.iter().map(|w| share(w, &["spine"])).sum::<f32>() / t.weights.len() as f32;
        let arm = ["clavicle", "upperarm", "lowerarm"];
        let least = t.weights.iter().map(|w| share(w, &arm)).fold(1.0, f32::min);
        println!("{}: spine {spine:.2} on the whole, arm at least {least:.2}", t.name);
        assert!(spine < 0.1, "{} {spine}", t.name);
    }
}

/// A small strap on top of a shoulder, on the shirt where the sleeve goes into it, goes with the
/// shirt: it is no stiff plate that the head and the forearm take along.
#[test]
fn a_strap_on_a_shoulder_goes_with_the_shirt() {
    let strapped = || {
        let mut all = worn();
        all.retain(|p| !p.name.starts_with("strap"));
        // A narrower head, to leave room for the straps on the shoulders.
        let head = all.iter_mut().find(|p| p.name == "head").unwrap();
        head.mesh.points.iter_mut().for_each(|p| (p.x, p.z) = (p.x * 0.45, BACK + (p.z - BACK) * 0.45));
        for (name, side) in [("epaulette_l", 1.0), ("epaulette_r", -1.0)] {
            // Made along the other way across and turned, so that it is wide from front to back.
            let path = [(9.0, 74.2), (10.0, 73.8), (11.0, 73.2), (12.0, 72.0), (13.0, 70.8), (14.0, 69.2)]
                .map(|(x, y)| (v(0.0, y, x), DVec3::Y));
            let mut mesh = ribbon(&path, 2.5, STRAP);
            mesh.points.iter_mut().for_each(|p| *p = v(side * p.z, p.y, SHOULDER.z + p.x));
            if side > 0.0 {
                mesh.triangles.iter_mut().for_each(|t| t.swap(1, 2));
            }
            all.push(piece(name, mesh));
        }
        all
    };
    let all = told_of(strapped);
    let shirt: Vec<_> = faces(&all[0].mesh, &all[0].weights).collect();
    for t in all.iter().filter(|t| t.name.starts_with("epaulette")) {
        let of = |names: &[&str]| t.weights.iter().map(|w| share(w, names)).fold(0.0, f32::max);
        let worst =
            t.mesh.points.iter().zip(&t.weights).map(|(p, w)| apart(w, &just_under(&shirt, *p))).fold(0.0, f32::max);
        let (head, forearm) = (of(&["head", "neck"]), of(&["lowerarm", "hand"]));
        println!("{}: {worst:.2} from the shirt, head {head:.2}, forearm {forearm:.2} {:?}", t.name, t.weights);
        assert!(worst < 0.25 && head < 0.1 && forearm < 0.02, "{}: {worst} {head} {forearm}", t.name);
    }
}

/// A face of a model with the shares its corners have.
type Face<'a> = ([DVec3; 3], [&'a Named; 3]);

fn faces<'a>(mesh: &'a Mesh, weights: &'a [Named]) -> impl Iterator<Item = Face<'a>> {
    mesh.triangles.iter().map(move |f| (f.map(|i| mesh.points[i as usize]), f.map(|i| &weights[i as usize])))
}

/// What the cloth has just under a point, between the corners of the face there.
fn just_under(cloth: &[Face], p: DVec3) -> Named {
    let (mut best, mut out) = (f64::MAX, Named::new());
    for (corners, weights) in cloth {
        let shares = on_triangle(p, *corners);
        let at = corners[0] * shares[0] + corners[1] * shares[1] + corners[2] * shares[2];
        if at.distance_squared(p) < best {
            best = at.distance_squared(p);
            out.clear();
            for (share, named) in shares.into_iter().zip(weights) {
                for (bone, weight) in named.iter() {
                    match out.iter_mut().find(|o| o.0 == *bone) {
                        Some(o) => o.1 += *weight * share as f32,
                        None => out.push((bone.clone(), *weight * share as f32)),
                    }
                }
            }
        }
    }
    out
}

/// The shares of the three corners at the place of a triangle that is nearest to a point.
fn on_triangle(p: DVec3, [a, b, c]: [DVec3; 3]) -> [f64; 3] {
    let normal = (b - a).cross(c - a);
    let area = normal.length_squared().max(1e-18);
    let v = (p - a).cross(c - a).dot(normal) / area;
    let w = (b - a).cross(p - a).dot(normal) / area;
    if v >= 0.0 && w >= 0.0 && v + w <= 1.0 {
        return [1.0 - v - w, v, w];
    }
    let edge =
        |from: DVec3, to: DVec3| ((p - from).dot(to - from) / (to - from).length_squared().max(1e-18)).clamp(0.0, 1.0);
    let [ab, bc, ca] = [edge(a, b), edge(b, c), edge(c, a)];
    let sides = [[1.0 - ab, ab, 0.0], [0.0, 1.0 - bc, bc], [ca, 0.0, 1.0 - ca]];
    let far = |s: &[f64; 3]| (a * s[0] + b * s[1] + c * s[2]).distance_squared(p);
    sides.into_iter().min_by(|x, y| far(x).total_cmp(&far(y))).unwrap()
}

/// Straps, the tips of a collar, pockets, flaps and hems go with what is under each of their points,
/// though they are thick and half sunk into it, and what is sewn on a flap with the flap.
#[test]
fn what_lies_on_a_garment_goes_with_it() {
    let all = told();
    let of = |names: &[&str]| {
        let chosen = all.iter().filter(|t| names.iter().any(|n| t.name.starts_with(n)));
        chosen.flat_map(|t| faces(&t.mesh, &t.weights)).collect::<Vec<_>>()
    };
    let mut wrong = Vec::new();
    for (part, on) in [
        ("strap", &["shirt"][..]),
        ("collar", &["shirt"]),
        ("pocket", &["shirt"]),
        ("hem", &["shorts", "shin"]),
        ("cargo", &["shorts"]),
        ("flap", &["cargo"]),
        ("snap", &["flap"]),
    ] {
        let under = of(on);
        for t in all.iter().filter(|t| t.name.starts_with(part)) {
            let worst = t
                .mesh
                .points
                .iter()
                .zip(&t.weights)
                .map(|(p, w)| apart(w, &just_under(&under, *p)))
                .fold(0.0, f32::max);
            let arm = t.weights.iter().map(|w| share(w, &["upperarm", "lowerarm", "hand"])).fold(0.0, f32::max);
            println!("{}: {worst:.2} from what is under it at most, arm {arm:.2}", t.name);
            if worst > 0.25 || arm > 0.25 {
                wrong.push(format!("{} {worst} arm {arm}", t.name));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// At one height the hem of the shirt, the belt, the top of the trousers and what is on the belt
/// share the pelvis and the spine alike.
#[test]
fn what_overlaps_at_one_height_moves_alike() {
    let all = told();
    let of = |name: &str| all.iter().find(|t| t.name == name).unwrap();
    let chain = |w: &Named| {
        let all = share(w, &["pelvis", "spine"]).max(1e-6);
        ["pelvis", "spine_01", "spine_02", "spine_03"].map(|b| share(w, &[b]) / all)
    };
    // The share of each bone at a height, from the points of a piece that are at it.
    let at = |name: &str, y: f64| {
        let t = of(name);
        let list: Vec<[f32; 4]> =
            t.mesh.points.iter().zip(&t.weights).filter(|p| (p.0.y - y).abs() < 0.2).map(|p| chain(p.1)).collect();
        assert!(!list.is_empty(), "{name} {y}");
        std::array::from_fn::<f32, 4, _>(|k| list.iter().map(|l| l[k]).sum::<f32>() / list.len() as f32)
    };
    let belt = [at("belt", 45.5), at("belt", 49.0)];
    let lerp = |y: f32| {
        let t = (y - 45.5) / 3.5;
        std::array::from_fn::<f32, 4, _>(|k| belt[0][k] + (belt[1][k] - belt[0][k]) * t)
    };
    let shirt = 46.9 + (75.1 - 46.9) / (RINGS - 1) as f64;
    let mut wrong = Vec::new();
    for (name, y, is) in [
        ("shirt hem", 46.9, at("shirt", 46.9)),
        ("shirt above", shirt, at("shirt", shirt)),
        ("top of the shorts", 47.5, at("shorts_l", 47.5)),
        ("buckle", 47.2, chain(&of("buckle").weights[0])),
    ] {
        // How far up the chain it goes, which rises evenly with the height.
        let belt = lerp(y as f32);
        let up = |l: [f32; 4]| l[1] + l[2] * 2.0 + l[3] * 3.0;
        let worst = (up(is) - up(belt)).abs();
        println!("{name}: {is:.2?} beside the belt {belt:.2?}");
        if worst > 0.1 {
            wrong.push(format!("{name}: {worst}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

/// What hangs by a stalk does not lie on what it brushes: bent with it, it would be crushed.
#[test]
fn what_hangs_by_a_stalk_keeps_its_shape() {
    let all = told();
    for names in [["fob", "stalk"], ["gourd", "stem"]] {
        let parts: Vec<&Told> = all.iter().filter(|t| names.contains(&t.name.as_str())).collect();
        let one = &parts[0].weights[0];
        for t in &parts {
            let worst = t.weights.iter().map(|w| apart(w, one)).fold(0.0, f32::max);
            println!("{}: {worst:.2} apart, {:?}", t.name, t.weights[0]);
        }
        assert!(parts.iter().flat_map(|t| &t.weights).all(|w| apart(w, one) < 0.02), "{names:?}");
    }
}

/// A flap with its snap is one hard stack on its pocket, on both sides alike.
#[test]
fn a_flap_with_its_snap_is_one_hard_stack() {
    let all = told();
    for side in ["l", "r"] {
        let names = [format!("flap_{side}"), format!("snap_{side}")];
        let parts: Vec<&Told> = all.iter().filter(|t| names.contains(&t.name)).collect();
        let one = &parts[0].weights[0];
        for t in &parts {
            let worst = t.weights.iter().map(|w| apart(w, one)).fold(0.0, f32::max);
            println!("{}: {worst:.2} apart, {:?}", t.name, t.weights[0]);
            assert!(worst < 0.02, "{}: {worst}", t.name);
        }
    }
}

/// A buckle is one hard thing though it is large beside the body, as it is small beside the belt.
#[test]
fn a_large_buckle_stays_hard() {
    let all = told();
    let buckle = all.iter().find(|t| t.name == "buckle").unwrap();
    let worst = buckle.weights.iter().map(|w| apart(w, &buckle.weights[0])).fold(0.0, f32::max);
    println!("buckle: {worst:.2} apart, {:?}", buckle.weights[0]);
    assert!(worst < 0.02, "{worst}");
}

/// A radio, its screen and its grill are one hard thing.
#[test]
fn a_radio_stays_together() {
    let all = told();
    let parts: Vec<&Told> = all
        .iter()
        .filter(|t| ["radio", "screen", "grill", "knob", "aerial"].iter().any(|k| t.name.contains(k)))
        .collect();
    let one = &parts[0].weights[0];
    for t in &parts {
        let worst = t.weights.iter().map(|w| apart(w, one)).fold(0.0, f32::max);
        println!("{}: {worst:.2} apart, {:?}", t.name, t.weights[0]);
    }
    assert!(parts.iter().flat_map(|t| &t.weights).all(|w| apart(w, one) < 0.02));
}

/// Where the points go with the arms in one of the test poses: the upper arms turned from level to a
/// way, the trunk bent or turned at each bone of the spine.
fn posed(bones: &[Bone], points: &[Vec3], weights: &[Weights], arm: Vec3, spine: Quat) -> Vec<Vec3> {
    let mut placed: Vec<(Vec3, Quat)> = Vec::new();
    for bone in bones {
        let own = match bone.name.as_str() {
            "upperarm_l" => Quat::from_rotation_arc(Vec3::X, arm.normalize()),
            "upperarm_r" => Quat::from_rotation_arc(Vec3::NEG_X, (arm * Vec3::new(-1.0, 1.0, 1.0)).normalize()),
            n if n.starts_with("spine") => spine,
            _ => Quat::IDENTITY,
        };
        placed.push(match bone.parent {
            Some(p) => (placed[p].0 + placed[p].1 * (bone.at - bones[p].at), placed[p].1 * own),
            None => (bone.at, own),
        });
    }
    let moved = |p: Vec3, (b, w): &(u16, f32)| {
        let b = usize::from(*b);
        (placed[b].0 + placed[b].1 * (p - bones[b].at)) * *w
    };
    points.iter().zip(weights).map(|(p, w)| w.iter().map(|w| moved(*p, w)).sum()).collect()
}

/// The tips of a collar reach down into the shirt, over the end of a sleeve that is hidden in it.
/// They lie on the shirt, not on that end: the arms do not pull them out long.
#[test]
fn a_collar_over_the_end_of_a_sleeve_in_the_shirt_stays_on_the_shirt() {
    let collared = || {
        let mut all = worn();
        all.retain(|p| !p.name.starts_with("collar"));
        for (name, x) in [("collar_l", 7.0), ("collar_r", -7.0)] {
            // The tip is deep in the shirt, the rest comes out to its surface.
            let path: Vec<(DVec3, DVec3)> = (0..15)
                .map(|k| {
                    let y = 67.0 + f64::from(k) * 0.5;
                    on_shirt(x, y, true, (-3.5 + f64::from(k) * 0.4).min(0.3))
                })
                .collect();
            all.push(piece(name, ribbon(&path, 2.0, 0.8)));
        }
        all
    };
    let folder = tempfile::tempdir().unwrap();
    let rig = written(folder.path(), false, 1.0, collared());
    let binding = rig.bind(&|_| ()).unwrap();
    let weights = binding.weights.concat();
    let points: Vec<Vec3> = rig.model.parts.iter().flat_map(|p| p.points.iter().copied()).collect();
    let poses = [
        ("squat", Vec3::new(0.25, 0.0, 1.0), Quat::from_rotation_x(8f32.to_radians())),
        ("arms up", Vec3::new(0.3, 1.0, 0.0), Quat::IDENTITY),
        ("turn", Vec3::new(0.45, -1.0, 0.0), Quat::from_rotation_y(18f32.to_radians())),
    ];
    let mut wrong = Vec::new();
    for (pose, arm, spine) in poses {
        let moved = posed(&binding.bones, &points, &weights, arm, spine);
        let mut start = 0;
        for p in collared() {
            if p.name.starts_with("collar") {
                let longer = |t: &[u32; 3]| {
                    let sides = [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])];
                    sides.map(|(a, b)| {
                        let (a, b) = (start + a as usize, start + b as usize);
                        moved[a].distance(moved[b]) / points[a].distance(points[b])
                    })
                };
                let worst = p.mesh.triangles.iter().flat_map(longer).fold(0.0, f32::max);
                println!("{pose} {}: an edge {worst:.1} times as long", p.name);
                if worst > 2.0 {
                    wrong.push(format!("{pose} {}: {worst}", p.name));
                }
            }
            start += p.mesh.points.len();
        }
    }
    let mut start = 0;
    for p in collared() {
        if p.name.starts_with("collar") {
            let of_arm = |w: &Weights| {
                let arm = w.iter().filter(|w| binding.bones[usize::from(w.0)].name.starts_with("upperarm"));
                arm.map(|w| w.1).sum::<f32>()
            };
            let most = weights[start..start + p.mesh.points.len()].iter().map(of_arm).fold(0.0, f32::max);
            println!("{}: upper arm {most:.2} at most", p.name);
            if most > 0.2 {
                wrong.push(format!("{}: upper arm {most}", p.name));
            }
        }
        start += p.mesh.points.len();
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

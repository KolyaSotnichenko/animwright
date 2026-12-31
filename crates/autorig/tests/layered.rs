//! A character made of many pieces in layers, as a low-poly game asset is: there is no skin under
//! the shirt, the shirt is the body there. Things are stacked on it, such as a patch with paws on a
//! badge, a snap on a flap on a pocket, and a net of thin parts hangs at the belt. Its height is 100.

use std::path::Path;

use animwright_autorig::{AutoRig, Joint, Kind, RigFile, Why};
use animwright_core::{Character, Clip, check, solve};
use glam::DVec3;

mod common;
use common::{Mesh, both, loft, write};

const fn v(x: f64, y: f64, z: f64) -> DVec3 {
    DVec3::new(x, y, z)
}

pub struct Piece {
    pub name: String,
    pub mesh: Mesh,
    /// What it is fixed to and has to stay on, when it is a small hard thing.
    pub on: Option<&'static str>,
}

fn piece(name: &str, mesh: Mesh) -> Piece {
    Piece { name: name.into(), mesh, on: None }
}

fn hard(name: &str, mesh: Mesh, on: &'static str) -> Piece {
    Piece { name: name.into(), mesh, on: Some(on) }
}

fn tube(sides: u32, path: &[(DVec3, f64, f64)], u: DVec3, w: DVec3, closed: bool) -> Mesh {
    let mut out = Mesh::default();
    loft(&mut out, sides, path, u, w, closed);
    out
}

/// A tube around the up axis: each row is a height, half its width and half its depth.
fn up(sides: u32, rows: &[(f64, f64, f64)], closed: bool) -> Mesh {
    let path: Vec<_> = rows.iter().map(|(y, across, deep)| (v(0.0, *y, 0.0), *deep, *across)).collect();
    tube(sides, &path, DVec3::Z, DVec3::X, closed)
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

/// A round puffy thing that faces forward, its back `out` above the cloth of the shirt.
fn disc(x: f64, y: f64, out: f64, radius: f64, thick: f64) -> Mesh {
    let low = front(y - radius, x).max(front(y + radius, x)).max(front(y, x));
    let ring = |z: f64, r: f64| (v(x, y, low + out + z), r, r);
    let rim =
        [ring(0.0, radius * 0.7), ring(thick * 0.3, radius), ring(thick * 0.7, radius), ring(thick, radius * 0.6)];
    tube(12, &rim, DVec3::X, DVec3::Y, true)
}

/// The front of the shirt: how far forward it is at a height and a place across.
fn front(y: f64, x: f64) -> f64 {
    let rows = [(34.0, 11.0, 8.6), (42.0, 10.8, 8.8), (50.0, 12.0, 9.4), (56.0, 10.0, 8.0), (58.5, 6.0, 5.4)];
    let k = rows.windows(2).position(|w| y <= w[1].0).unwrap_or(rows.len() - 2);
    let (a, b) = (rows[k], rows[k + 1]);
    let t = (y - a.0) / (b.0 - a.0);
    let (across, deep) = (a.1 + (b.1 - a.1) * t, a.2 + (b.2 - a.2) * t);
    // The eight sides of the tube have a flat front, a slanted part and a flat side.
    let (flat, side) = (across * 0.383, across * 0.924);
    if x.abs() <= flat {
        deep * 0.924
    } else {
        deep * 0.924 + (deep * 0.383 - deep * 0.924) * ((x.abs() - flat) / (side - flat)).min(1.0)
    }
}

/// A flat thing that lies on the front of the shirt, `out` above its cloth.
fn on_front(x: f64, y: f64, out: f64, half: DVec3) -> Mesh {
    let low = front(y - half.y, x).max(front(y + half.y, x)).max(front(y, x));
    block(v(x, y, low + out + half.z), half)
}

/// How far the arms hang below level, in degrees, as most game assets are made.
const HANG: f64 = 52.0;

/// Turns a place of the left arm, made level, down about the shoulder.
fn hang(p: DVec3) -> DVec3 {
    let (sin, cos) = HANG.to_radians().sin_cos();
    let (x, y) = (p.x - 11.0, p.y - 52.0);
    v(11.0 + x * cos + y * sin, 52.0 - x * sin + y * cos, p.z)
}

fn hung(mesh: &Mesh) -> Mesh {
    Mesh { points: mesh.points.iter().map(|p| hang(*p)).collect(), triangles: mesh.triangles.clone() }
}

const WRIST: DVec3 = v(30.0, 52.0, 0.0);

/// How the fingers are made.
#[derive(Clone, Copy, PartialEq)]
pub enum Hands {
    /// Stubs about as long as they are thick, each a mesh of its own, on a long palm.
    Stubs,
    /// Longer ones that almost touch along their whole length, each closed by itself.
    Touching,
    /// One skin over the whole hand, with a groove between neighbouring fingers.
    Fused,
    /// One block without any groove.
    Mitten,
}

/// Where the fingers stand across the hand, from the little one at the back to the index finger.
const ROW: [f64; 4] = [-2.3, -0.77, 0.77, 2.3];

/// A finger that is closed by itself, with a round tip.
fn finger(root: DVec3, way: DVec3, long: f64, thick: f64) -> Mesh {
    let path = [
        (root, thick * 0.9, thick * 0.9),
        (root + way * long * 0.45, thick, thick),
        (root + way * (long - thick * 0.7), thick * 0.95, thick * 0.95),
        (root + way * (long - thick * 0.25), thick * 0.7, thick * 0.7),
        (root + way * long, thick * 0.3, thick * 0.3),
    ];
    let u = DVec3::Y.reject_from(way).normalize();
    tube(8, &path, u, way.cross(u), true)
}

/// The fingers as one skin: across the hand it goes up and down with them.
fn fused(from: f64, long: [f64; 4], grooves: bool) -> Mesh {
    let radius = 0.8;
    // The places of one ring: over the back of the fingers from the little one, and back under them.
    let mut ring: Vec<(f64, f64, f64)> = Vec::new();
    for (i, z) in ROW.iter().enumerate() {
        for degrees in [150.0f64, 120.0, 90.0, 60.0, 30.0] {
            let (sin, cos) = degrees.to_radians().sin_cos();
            ring.push((z - radius * cos.abs().copysign(-cos), if grooves { radius * sin } else { radius }, long[i]));
        }
        if i < 3 {
            ring.push((z + 0.77, if grooves { 0.18 } else { radius }, (long[i] + long[i + 1]) / 2.0));
        }
    }
    let under: Vec<_> = ring.iter().rev().map(|(z, y, long)| (*z, -y, *long)).collect();
    ring.extend(under);
    let mut out = Mesh::default();
    // The last rings draw together over each finger by itself, which rounds its tip.
    let rows = [(0.0, 1.0), (0.3, 1.0), (0.55, 1.0), (0.78, 0.95), (0.92, 0.75), (1.0, 0.3)];
    for (share, size) in rows {
        for (z, y, long) in &ring {
            let lobe = ROW.iter().min_by(|a, b| (*a - z).abs().total_cmp(&(*b - z).abs())).unwrap();
            // A mitten rounds off as a whole.
            let z = if grooves { lobe + (z - lobe) * size } else { z * (0.4 + 0.6 * size) };
            out.points.push(WRIST + v(from + share * long, y * size, z));
        }
    }
    let count = ring.len() as u32;
    for row in 0..rows.len() as u32 - 1 {
        for k in 0..count {
            let at = |r: u32, k: u32| r * count + k % count;
            out.triangles.extend([
                [at(row, k), at(row + 1, k + 1), at(row, k + 1)],
                [at(row, k), at(row + 1, k), at(row + 1, k + 1)],
            ]);
        }
    }
    for (row, first) in [(0, true), (rows.len() as u32 - 1, false)] {
        let middle = out.points.len() as u32;
        let sum: DVec3 = (0..count).map(|k| out.points[(row * count + k) as usize]).sum();
        out.points.push(sum / f64::from(count));
        for k in 0..count {
            let (a, b) = (row * count + k, row * count + (k + 1) % count);
            out.triangles.push(if first { [middle, a, b] } else { [middle, b, a] });
        }
    }
    out
}

/// The pieces of the hand of the left side, the arm level: the palm and what sticks out of it, the
/// thumb last.
fn hand(kind: Hands) -> (Mesh, Vec<Mesh>) {
    let ring = |x: f64, tall: f64, half: f64| (WRIST + DVec3::X * x, tall, half);
    let palm_end = if kind == Hands::Stubs { 8.7 } else { 6.2 };
    let palm =
        tube(8, &[ring(-0.5, 2.0, 2.2), ring(2.8, 1.3, 3.2), ring(palm_end, 0.9, 3.2)], DVec3::Y, DVec3::Z, true);
    let mut out: Vec<Mesh> = match kind {
        // Short and thick: a little over their own width stands out of the palm.
        Hands::Stubs => {
            (0..4).map(|i| finger(WRIST + v(7.4, 0.0, ROW[i]), DVec3::X, [2.5, 3.1, 3.3, 2.9][i], 0.74)).collect()
        }
        Hands::Touching => {
            (0..4).map(|i| finger(WRIST + v(5.4, 0.0, ROW[i]), DVec3::X, [4.0, 4.7, 4.9, 4.5][i], 0.79)).collect()
        }
        Hands::Fused => vec![fused(5.4, [4.0, 4.7, 4.9, 4.5], true)],
        Hands::Mitten => vec![fused(5.4, [4.0, 4.7, 4.9, 4.5], false)],
    };
    let thumb = v(0.45, -0.2, 0.87).normalize();
    out.push(finger(WRIST + v(3.0, -0.5, 2.0), thumb, 3.4, 0.9));
    (palm, out)
}

fn mirrored(one: &Mesh) -> Mesh {
    Mesh {
        points: one.points.iter().map(|p| v(-p.x, p.y, p.z)).collect(),
        triangles: one.triangles.iter().map(|t| [t[0], t[2], t[1]]).collect(),
    }
}

/// A band over a shoulder, from the belt at the front to the belt at the back.
fn strap(x: f64) -> Mesh {
    let out = 0.5;
    let mut path = Vec::new();
    for y in [39.0, 44.0, 50.0, 56.0] {
        path.push(v(x, y, front(y, x) + out));
    }
    path.extend([v(x, 59.3, 3.0), v(x, 59.6, 0.0), v(x, 59.3, -3.0)]);
    for y in [56.0, 50.0, 44.0, 39.0] {
        path.push(v(x, y, -front(y, x) - out));
    }
    let mut mesh = Mesh::default();
    for (k, p) in path.iter().enumerate() {
        let way = (path[(k + 1).min(path.len() - 1)] - path[k.saturating_sub(1)]).normalize();
        let flat = DVec3::X.cross(way).normalize() * 0.2;
        for (side, lift) in [(-0.9, -1.0), (0.9, -1.0), (0.9, 1.0), (-0.9, 1.0)] {
            mesh.points.push(*p + DVec3::X * side + flat * lift);
        }
        if k > 0 {
            let start = (k as u32 - 1) * 4;
            for i in 0..4 {
                let (a, b) = (start + i, start + (i + 1) % 4);
                mesh.triangles.extend([[a, b, b + 4], [a, b + 4, a + 4]]);
            }
        }
    }
    mesh
}

/// The shirt and its two sleeves. The sleeves begin at the very places of the side faces of the shirt.
/// How far the sleeve begins beside the shirt.
const APART: f64 = 0.15;

fn shirt() -> (Mesh, Mesh) {
    let rows = [(34.0, 11.0, 8.6), (42.0, 10.8, 8.8), (50.0, 12.0, 9.4), (56.0, 10.0, 8.0), (58.5, 6.0, 5.4)];
    let mut body = up(8, &rows, false);
    // The side face between the third and the fourth row is the arm hole of each side. Of the eight
    // places of a row, the last and the first are at the left side.
    let at = |row: u32, k: u32| row * 8 + k % 8;
    let holes = [(1, 2), (5, 6)];
    let _ = holes;
    let side_of = |t: &[u32; 3], a: u32, b: u32| {
        let face = [at(2, a), at(2, b), at(3, a), at(3, b)];
        t.iter().all(|i| face.contains(i))
    };
    let left: Vec<u32> = (0..8).filter(|k| body.points[at(2, *k) as usize].x > 10.0).collect();
    body.triangles.retain(|t| !(left.len() == 2 && side_of(t, left[0], left[1])));
    let (a, b) = (left[0], left[1]);
    let hole = [
        body.points[at(2, a) as usize],
        body.points[at(2, b) as usize],
        body.points[at(3, b) as usize],
        body.points[at(3, a) as usize],
    ];
    let other: Vec<u32> = (0..8).filter(|k| body.points[at(2, *k) as usize].x < -10.0).collect();
    body.triangles.retain(|t| !(other.len() == 2 && side_of(t, other[0], other[1])));
    // Four corners and the middles between them, then round rings along the arm.
    let mut sleeve = Mesh::default();
    let first: Vec<DVec3> = (0..8).map(|k| (hole[k / 2] + hole[(k / 2 + k % 2) % 4]) / 2.0).collect();
    let middle: DVec3 = hole.iter().sum::<DVec3>() / 4.0;
    // As some exporters write it, the sleeve begins a hair beside the shirt and not in the same places.
    sleeve.points.extend(first.iter().map(|p| *p + v(APART, 0.0, 0.0)));
    for (x, r) in [(14.0, 4.6), (18.0, 4.3)] {
        for p in &first {
            let out = (*p - middle) * v(0.0, 1.0, 1.0);
            sleeve.points.push(hang(v(x, 52.0, 0.0) + out.normalize_or_zero() * r));
        }
    }
    for row in 0..2u32 {
        for k in 0..8u32 {
            let p = |r: u32, k: u32| r * 8 + k % 8;
            sleeve
                .triangles
                .extend([[p(row, k), p(row, k + 1), p(row + 1, k + 1)], [p(row, k), p(row + 1, k + 1), p(row + 1, k)]]);
        }
    }
    (body, sleeve)
}

pub fn pieces(hands: Hands) -> Vec<Piece> {
    let mut out = Vec::new();
    let (shirt, sleeve) = shirt();
    out.push(piece("zk_shirt_32", shirt));
    let mut trousers = up(8, &[(26.0, 9.5, 6.8), (31.0, 10.6, 8.0), (35.0, 10.4, 8.0)], true);
    let leg = [(30.0, 5.4, 5.6), (24.0, 5.0, 5.6), (17.0, 4.4, 5.6), (10.0, 4.0, 5.4), (4.0, 3.8, 5.0)];
    let path: Vec<_> = leg.iter().map(|(y, r, d)| (v(6.3, *y, 0.0), *r, *d)).collect();
    both(&mut trousers, &tube(8, &path, DVec3::X, DVec3::Z, true));
    out.push(piece("zk_trousers", trousers));
    let foot = [(-4.0, 3.0, 4.0), (3.0, 3.2, 4.6), (10.0, 2.0, 4.0)];
    let path: Vec<_> = foot.iter().map(|(z, tall, across)| (v(6.6, 3.2, *z), *across, *tall)).collect();
    let mut feet = Mesh::default();
    both(&mut feet, &tube(8, &path, DVec3::X, DVec3::Y, true));
    out.push(piece("zk_shoes", feet));
    out.push(piece("zk_neck_65", up(8, &[(55.0, 4.6, 4.6), (64.0, 4.6, 4.6)], true)));
    out.push(piece(
        "zk_head",
        up(10, &[(61.0, 9.0, 9.0), (67.0, 16.0, 15.0), (78.0, 19.0, 18.0), (90.0, 17.0, 16.0), (98.0, 9.0, 9.0)], true),
    ));
    let arm: Vec<_> =
        [(13.0, 3.6), (20.0, 3.2), (25.0, 2.9), (30.0, 2.3)].iter().map(|(x, r)| (v(*x, 52.0, 0.0), *r, *r)).collect();
    let arm = tube(8, &arm, DVec3::Y, DVec3::Z, true);
    let (palm, fingers) = hand(hands);
    for (side, flip) in [("l", false), ("r", true)] {
        let turn = |m: &Mesh| if flip { mirrored(&hung(m)) } else { hung(m) };
        // The sleeve is made hanging, for it begins at the shirt.
        let side_of = |m: &Mesh| if flip { mirrored(m) } else { m.clone() };
        let number = |l: u32, r: u32| if flip { r } else { l };
        out.push(piece(&format!("zk_arm_{}", number(40, 54)), turn(&arm)));
        out.push(piece(&format!("zk_sleeve_{}", number(38, 52)), side_of(&sleeve)));
        out.push(piece(&format!("zk_palm_{}", number(41, 55)), turn(&palm)));
        for (i, finger) in fingers.iter().enumerate() {
            let name = if i + 1 == fingers.len() { format!("zk_thumb_{side}") } else { format!("zk_finger_{side}{i}") };
            out.push(piece(&name, turn(finger)));
        }
        let ring = |x: f64, r: f64| (v(x, 52.0, 0.0), r, r);
        let cover = tube(8, &[ring(17.0, 4.6), ring(19.5, 4.2)], DVec3::Y, DVec3::Z, false);
        out.push(piece(&format!("zk_cover_{}", number(49, 63)), turn(&cover)));
        let cuff = tube(8, &[ring(27.0, 3.2), ring(29.4, 3.1)], DVec3::Y, DVec3::Z, false);
        out.push(piece(&format!("zk_cuff_{}", number(39, 53)), turn(&cuff)));
        let x = if flip { -5.0 } else { 5.0 };
        out.push(hard(&format!("zk_pocket_{}", number(48, 62)), on_front(x, 42.5, 0.1, v(2.2, 2.4, 0.5)), "shirt"));
        out.push(hard(&format!("zk_flap_{}", number(14, 29)), on_front(x, 44.6, 1.15, v(2.3, 0.8, 0.2)), "shirt"));
        out.push(hard(&format!("zk_snap_{}", number(15, 30)), on_front(x, 44.4, 1.6, v(0.45, 0.45, 0.25)), "shirt"));
        out.push(piece(&format!("zk_strap_{}", number(47, 61)), strap(if flip { -7.0 } else { 7.0 })));
    }
    out.push(piece("zk_collar_67", up(8, &[(58.5, 6.0, 5.4), (60.3, 5.6, 5.2)], false)));
    // The top of an undershirt shows in the collar. The shirt covers the rest, which reaches down
    // to behind the badge.
    let lies = [52.0, 56.0, 58.5].map(|y| (v(2.4, y, front(y, 2.4) - 0.15), 1.8, 0.1));
    out.push(piece("zk_undershirt_66", tube(8, &lies, DVec3::X, DVec3::Z, true)));
    out.push(hard("zk_button_64", on_front(3.6, 54.2, 0.1, v(0.6, 0.6, 0.35)), "shirt"));
    // A badge on the chest with a patch and four paw prints on it. It is pinned on, so it stands a
    // little off the cloth, and what is stacked on it stands off farther.
    // It is nearer to the left arm than to the spine.
    out.push(hard("zk_badge_72", disc(6.4, 51.0, 1.4, 2.6, 1.6), "shirt"));
    out.push(hard("zk_patch_73", disc(6.4, 50.2, 3.0, 1.1, 0.8), "shirt"));
    for (k, (x, y)) in [(5.2, 51.3), (5.9, 52.2), (6.9, 52.2), (7.6, 51.3)].into_iter().enumerate() {
        out.push(hard(&format!("zk_paw_{}", 74 + k), disc(x, y, 3.0, 0.55, 0.9), "shirt"));
    }
    out.push(hard("zk_stud_70", on_front(-3.0, 53.0, 0.1, v(0.5, 0.5, 0.35)), "shirt"));
    out.push(hard("zk_button_50", on_front(0.0, 47.0, 0.1, v(0.7, 0.7, 0.35)), "shirt"));
    out.push(piece("zk_belt", up(8, &[(35.0, 11.8, 9.5), (38.5, 11.6, 9.4)], false)));
    // A clip and the mount of the net sit on the belt.
    out.push(hard("zk_clip_146", block(v(4.0, 36.8, 9.3), v(0.9, 1.4, 0.4)), "belt"));
    out.push(hard("zk_mount_165", block(v(9.2, 37.0, 6.4), v(1.2, 1.6, 0.6)), "belt"));
    // A catching net hangs from the belt over the left thigh: a hoop, a handle and thin strips.
    let at = |i: f64, j: f64| v(7.5 + i * 1.3, 32.5 - j * 2.6, 13.0 + j * 0.3);
    for i in 0..4 {
        for j in 0..3 {
            let n = 149 + i * 3 + j;
            out.push(hard(&format!("zk_mesh_{n}"), block(at(f64::from(i), f64::from(j)), v(0.16, 1.05, 0.16)), "belt"));
        }
    }
    for j in 0..4 {
        out.push(hard(&format!("zk_weave_{}", 161 + j), block(at(1.5, f64::from(j) - 0.5), v(2.2, 0.16, 0.2)), "belt"));
    }
    out.push(hard("zk_hoop_148", block(v(9.45, 34.0, 12.9), v(2.6, 0.3, 0.3)), "belt"));
    out.push(hard("zk_handle_147", block(v(9.45, 36.4, 11.5), v(0.35, 2.3, 1.8)), "belt"));
    out
}

/// Every triangle of a mesh cut into four, `times` over, with the new corners shared.
fn finer(mesh: &Mesh, times: u32) -> Mesh {
    let mut out = mesh.clone();
    for _ in 0..times {
        let mut middles = std::collections::HashMap::new();
        let mut triangles = Vec::new();
        for [a, b, c] in std::mem::take(&mut out.triangles) {
            let mut middle = |i: u32, j: u32| {
                *middles.entry((i.min(j), i.max(j))).or_insert_with(|| {
                    out.points.push((out.points[i as usize] + out.points[j as usize]) / 2.0);
                    out.points.len() as u32 - 1
                })
            };
            let (ab, bc, ca) = (middle(a, b), middle(b, c), middle(c, a));
            triangles.extend([[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]]);
        }
        out.triangles = triangles;
    }
    out
}

/// The character with a dense body, over a hundred thousand triangles, and hundreds of small things
/// on it.
fn heavy() -> Vec<Piece> {
    let mut all = pieces(Hands::Stubs);
    for p in &mut all {
        let times = match p.name.as_str() {
            "zk_shirt_32" => 5,
            "zk_trousers" | "zk_head" | "zk_undershirt_66" => 3,
            n if n.starts_with("zk_arm") || n.starts_with("zk_sleeve") || n.starts_with("zk_strap") => 3,
            _ => 1,
        };
        p.mesh = finer(&p.mesh, times);
    }
    for row in 0..12 {
        for k in 0..20 {
            let (x, y) = (-4.3 + 0.45 * f64::from(k), 38.0 + 1.2 * f64::from(row));
            let stud = finer(&on_front(x, y, 0.1, v(0.15, 0.15, 0.1)), 1);
            all.push(hard(&format!("zk_stud_{}", 200 + row * 20 + k), stud, "shirt"));
        }
    }
    all
}

/// Writes the character and its rig file into a folder. As one mesh, all the pieces are islands of it.
pub fn character(folder: &Path, one_mesh: bool, hands: Hands) -> AutoRig {
    written(folder, one_mesh, pieces(hands))
}

fn written(folder: &Path, one_mesh: bool, all: Vec<Piece>) -> AutoRig {
    let model = folder.join("layered.glb");
    let color = |name: &str| match name {
        n if n.contains("shirt") || n.contains("sleeve") || n.contains("collar") => [0.15, 0.35, 0.55],
        n if n.contains("arm") || n.contains("palm") || n.contains("finger") || n.contains("thumb") => [0.8, 0.55, 0.4],
        n if n.contains("neck") || n.contains("head") => [0.8, 0.55, 0.4],
        n if n.contains("badge") || n.contains("snap") || n.contains("stud") || n.contains("button") => [0.8, 0.6, 0.1],
        n if n.contains("paw") || n.contains("patch") => [0.7, 0.1, 0.1],
        n if n.contains("mesh") || n.contains("weave") => [0.8, 0.8, 0.8],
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
    let arm = |x: f64| {
        let p = hang(v(x, 52.0, 0.0));
        (p.x, p.y)
    };
    let ((elbow, below), (wrist, lower)) = (arm(20.0), arm(30.0));
    for (name, left, up) in [
        ("hips", 0.0, 34.0),
        ("chest", 0.0, 46.0),
        ("head", 0.0, 64.0),
        ("upper_arm_l", 11.0, 52.0),
        ("lower_arm_l", elbow, below),
        ("hand_l", wrist, lower),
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

const RUN: &str = include_str!("layered-run.toml");

/// In a run the clothes stay on the body, and nothing else is wrong with it either.
#[test]
fn the_character_runs_with_its_clothes_in_place() {
    let mut wrong = Vec::new();
    for one_mesh in [false, true] {
        let folder = tempfile::tempdir().unwrap();
        let rig = character(folder.path(), one_mesh, Hands::Stubs);
        rig.save(&rig.bind(&|_| ()).unwrap()).unwrap();
        let (_, saved) = Character::load(&folder.path().join("character.toml")).unwrap();
        let clip = folder.path().join("run.toml");
        std::fs::write(&clip, RUN).unwrap();
        let clip = Clip::load(&clip, &saved).unwrap();
        let report = check(&clip, &saved, &solve(&clip, &saved));
        let failed = report.checks.iter().filter(|c| !c.passed());
        wrong.extend(failed.map(|c| format!("one mesh {one_mesh}: {}", c.what)));
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Where the sleeve begins beside the shirt, both move alike, so no seam gapes or turns jagged.
#[test]
fn a_seam_of_two_pieces_moves_as_one() {
    let folder = tempfile::tempdir().unwrap();
    let rig = character(folder.path(), false, Hands::Stubs);
    let bound = bound(&rig, false);
    let all = pieces(Hands::Stubs);
    let of = |name: &str| all.iter().position(|p| p.name == name).unwrap();
    let shirt = of("zk_shirt_32");
    for sleeve in ["zk_sleeve_38", "zk_sleeve_52"] {
        // The first ring of the sleeve has a place at every corner of the arm hole of the shirt.
        for k in (0..8).step_by(2) {
            let at = all[of(sleeve)].mesh.points[k];
            let points = &all[shirt].mesh.points;
            let near = |p: &usize, q: &usize| points[*p].distance(at).total_cmp(&points[*q].distance(at));
            let corner = (0..points.len()).min_by(near).unwrap();
            assert!(points[corner].distance(at) < 0.3);
            let (a, b) = (&bound[of(sleeve)].1[k], &bound[shirt].1[corner]);
            let has = |bone: &str| a.iter().filter(|w| w.0 == bone).map(|w| w.1).sum::<f32>();
            let apart: f32 = b.iter().map(|w| (w.1 - has(&w.0)).max(0.0)).sum();
            assert!(apart < 0.05, "{sleeve} at {k} is {apart} apart from the shirt: {a:?} {b:?}");
        }
    }
}

/// Binds the heavy character and prints how long that takes. Writes it where `LAYERED_OUT` says.
#[test]
#[ignore = "takes long, to measure"]
fn a_heavy_character_is_bound_in_good_time() {
    let folder = tempfile::tempdir().unwrap();
    let to = std::env::var("LAYERED_OUT").map(std::path::PathBuf::from);
    let folder = to.as_deref().unwrap_or(folder.path());
    let all = heavy();
    let triangles: usize = all.iter().map(|p| p.mesh.triangles.len()).sum();
    let rig = written(folder, false, all);
    let start = std::time::Instant::now();
    rig.bind(&|_| ()).unwrap();
    println!("{triangles} triangles bound in {:.1} s", start.elapsed().as_secs_f64());
}

/// Writes the character where `LAYERED_OUT` says, to look at it with the program.
#[test]
#[ignore = "writes files to look at"]
fn write_the_character() {
    let folder = std::env::var("LAYERED_OUT").unwrap();
    let hands = match std::env::var("LAYERED_HANDS").as_deref() {
        Ok("touching") => Hands::Touching,
        Ok("fused") => Hands::Fused,
        Ok("mitten") => Hands::Mitten,
        _ => Hands::Stubs,
    };
    character(Path::new(&folder), std::env::var("ONE_MESH").is_ok(), hands);
    std::fs::write(Path::new(&folder).join("run.toml"), RUN).unwrap();
}

/// The bones that move one point, by name, and how much each.
type Named = Vec<(String, f32)>;

/// The weights of every point of a piece, by the names of the bones, after binding.
fn bound(rig: &AutoRig, one_mesh: bool) -> Vec<(String, Vec<Named>)> {
    let binding = rig.bind(&|_| ()).unwrap();
    let all = pieces(Hands::Stubs);
    // One mesh has the points of all pieces in a row.
    let mut rest = binding.weights[0].as_slice();
    all.iter()
        .enumerate()
        .map(|(i, piece)| {
            let weights = if one_mesh {
                let (own, after) = rest.split_at(piece.mesh.points.len());
                rest = after;
                own
            } else {
                &binding.weights[i]
            };
            let named = |w: &[(u16, f32); 4]| {
                w.iter().filter(|w| w.1 > 0.0).map(|w| (binding.bones[usize::from(w.0)].name.clone(), w.1)).collect()
            };
            (piece.name.clone(), weights.iter().map(named).collect())
        })
        .collect()
}

/// What is stacked on the chest, in a pocket or in a net moves as one thing with one place under it,
/// so it can neither sink in, nor be crushed, nor come apart.
#[test]
fn what_is_stacked_on_a_piece_moves_with_it() {
    for one_mesh in [false, true] {
        stacks_move_together(one_mesh);
    }
}

fn stacks_move_together(one_mesh: bool) {
    let folder = tempfile::tempdir().unwrap();
    let bound = bound(&character(folder.path(), one_mesh, Hands::Stubs), one_mesh);
    let of = |starts: &[&str]| -> Vec<&Named> {
        let chosen = bound.iter().filter(|p| starts.iter().any(|s| p.0.starts_with(s)));
        chosen.flat_map(|p| &p.1).collect()
    };
    for stack in [
        &["zk_badge", "zk_patch", "zk_paw"][..],
        &["zk_pocket_48", "zk_flap_14", "zk_snap_15"],
        &["zk_pocket_62", "zk_flap_29", "zk_snap_30"],
        &["zk_mesh", "zk_weave", "zk_hoop", "zk_handle"],
    ] {
        let all = of(stack);
        // The share of the weights that two points do not have in common.
        let apart = |a: &[(String, f32)], b: &[(String, f32)]| {
            let has = |bone: &str| b.iter().filter(|w| w.0 == bone).map(|w| w.1).sum::<f32>();
            a.iter().map(|w| (w.1 - has(&w.0)).max(0.0)).sum::<f32>()
        };
        let most = all.iter().map(|w| apart(w, all[0])).fold(0.0, f32::max);
        assert!(most <= 0.25, "{stack:?} is bound apart by {most}, one mesh: {one_mesh}");
    }
}

/// The weights of the shirt where its front is at a place seen from the front.
fn shirt_behind(bound: &[(String, Vec<Named>)], x: f64, y: f64) -> Named {
    let all = pieces(Hands::Stubs);
    let shirt = all.iter().position(|p| p.name == "zk_shirt_32").unwrap();
    let mesh = &all[shirt].mesh;
    for t in &mesh.triangles {
        let [a, b, c] = t.map(|i| mesh.points[i as usize]);
        let area = |p: DVec3, q: DVec3, r: DVec3| (q.x - p.x) * (r.y - p.y) - (q.y - p.y) * (r.x - p.x);
        let here = v(x, y, 0.0);
        let whole = area(a, b, c);
        let share = [area(here, b, c) / whole, area(a, here, c) / whole, area(a, b, here) / whole];
        if a.z > 0.0 && whole.abs() > 1e-9 && share.iter().all(|s| *s >= -1e-9) {
            let mut out: Named = Vec::new();
            for (corner, share) in t.iter().zip(share) {
                for (bone, weight) in &bound[shirt].1[*corner as usize] {
                    match out.iter_mut().find(|o| o.0 == *bone) {
                        Some(o) => o.1 += weight * share as f32,
                        None => out.push((bone.clone(), weight * share as f32)),
                    }
                }
            }
            return out;
        }
    }
    panic!("no shirt at {x} {y}");
}

/// The share of the weights that two points do not have in common.
fn apart(a: &[(String, f32)], b: &[(String, f32)]) -> f32 {
    let has = |bone: &str| b.iter().filter(|w| w.0 == bone).map(|w| w.1).sum::<f32>();
    a.iter().map(|w| (w.1 - has(&w.0)).max(0.0)).sum()
}

/// Things that only come near each other are not one: the undershirt that the shirt covers stays with
/// what is around it, and the badge in front of it goes with the shirt right behind it.
#[test]
fn what_only_comes_near_a_badge_does_not_move_with_it() {
    for one_mesh in [false, true] {
        let folder = tempfile::tempdir().unwrap();
        let bound = bound(&character(folder.path(), one_mesh, Hands::Stubs), one_mesh);
        let of = |name: &str| &bound.iter().find(|p| p.0 == name).unwrap().1;
        // The top of the undershirt is in the collar, high above the badge.
        // The third ring of eight.
        for top in &of("zk_undershirt_66")[16..24] {
            let arm: f32 = top.iter().filter(|w| w.0.contains("arm") || w.0.starts_with("clavicle")).map(|w| w.1).sum();
            assert!(arm < 0.25, "one mesh {one_mesh}: the undershirt goes with the arm: {top:?}");
        }
        let behind = shirt_behind(&bound, 6.4, 51.0);
        for name in ["zk_badge_72", "zk_patch_73", "zk_paw_74", "zk_paw_77"] {
            let far = apart(&of(name)[0], &behind);
            assert!(
                far < 0.2,
                "one mesh {one_mesh}: {name} is {far} from the shirt behind: {:?} {behind:?}",
                of(name)[0]
            );
        }
    }
}

/// A finger that is a mesh of its own goes with its own chain and with the hand at its root, and with
/// no other finger. A short one does not bend in three places, and its root stays on the palm.
#[test]
fn a_finger_of_its_own_mesh_follows_its_own_chain() {
    let folder = tempfile::tempdir().unwrap();
    let rig = character(folder.path(), false, Hands::Stubs);
    let bound = bound(&rig, false);
    let digit = |bone: &str| ["thumb", "index", "middle", "ring", "pinky"].into_iter().find(|d| bone.starts_with(d));
    let mut all = Vec::new();
    for (name, weights) in bound.iter().filter(|p| p.0.starts_with("zk_finger") || p.0.starts_with("zk_thumb")) {
        let side = if name.contains("_l") { "l" } else { "r" };
        let mut bones: Vec<&str> = weights.iter().flatten().filter(|w| w.1 > 0.02).map(|w| w.0.as_str()).collect();
        bones.sort_unstable();
        bones.dedup();
        let mut digits: Vec<&str> = bones.iter().filter_map(|b| digit(b)).collect();
        digits.dedup();
        assert_eq!(digits.len(), 1, "{name} is moved by {bones:?}");
        let hand = format!("hand_{side}");
        assert!(bones.iter().all(|b| *b == hand || digit(b).is_some()), "{name} is moved by {bones:?}");
        assert!(bones.len() <= 3, "{name} is short and bends at {bones:?}");
        // Somewhere it is nearly all hand, where it meets the palm.
        assert!(weights.iter().any(|w| w.iter().any(|w| w.0 == hand && w.1 > 0.9)), "{name} has no root");
        all.push((side, digits[0]));
    }
    all.sort_unstable();
    all.dedup();
    assert_eq!(all.len(), 10, "{all:?}");
    // The palm is moved by no finger.
    for (name, weights) in bound.iter().filter(|p| p.0.starts_with("zk_palm")) {
        assert!(weights.iter().flatten().all(|w| w.1 < 0.02 || digit(&w.0).is_none()), "{name}");
    }
    let fists = rig.bind(&|_| ()).unwrap().poses.into_iter().find(|p| p.name == "fists").unwrap();
    assert!(fists.fingers.is_empty() && fists.open.is_empty(), "{:?} {:?}", fists.fingers, fists.open);
}

/// Fingers in one block are none: the hand is said to be whole, and nothing is taken and thrown away.
#[test]
fn a_block_is_not_taken_for_fingers_that_tear_it() {
    for hands in [Hands::Fused, Hands::Mitten] {
        let folder = tempfile::tempdir().unwrap();
        let bound = character(folder.path(), true, hands).bind(&|_| ()).unwrap();
        let whole: Vec<_> = bound.whole.iter().map(|w| (w.side, w.why)).collect();
        assert_eq!(whole, [("l", Why::NotFound), ("r", Why::NotFound)]);
        assert!(!bound.regions.iter().any(|line| line.contains("tore the skin")), "{:?}", bound.regions);
    }
}

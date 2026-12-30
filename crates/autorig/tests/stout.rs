//! A character as wide as it is short: a big head, a round trunk, short arms held out and a little
//! up from shoulders at its sides, and no skin under the shirt. Its height is 100.

use std::path::Path;

use animwright_autorig::{AutoRig, Joint, Kind, RigFile};
use glam::DVec3;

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

/// The rows of the trunk: height, half width, half depth.
const TRUNK: [(f64, f64, f64); 8] = [
    (28.0, 15.0, 12.0),
    (33.0, 18.5, 15.0),
    (39.0, 20.0, 16.5),
    (45.0, 20.0, 16.5),
    (51.0, 19.0, 15.5),
    (56.0, 17.0, 13.5),
    (60.0, 12.0, 10.0),
    (63.0, 7.0, 6.5),
];

/// How far forward the front of the shirt is at a height and a place across.
fn front(y: f64, x: f64) -> f64 {
    let k = TRUNK.windows(2).position(|w| y <= w[1].0).unwrap_or(TRUNK.len() - 2);
    let (a, b) = (TRUNK[k], TRUNK[k + 1]);
    let t = (y - a.0) / (b.0 - a.0);
    let (across, deep) = (a.1 + (b.1 - a.1) * t, a.2 + (b.2 - a.2) * t);
    deep * (1.0 - (x / across).powi(2)).max(0.0).sqrt()
}

/// A round puffy thing that faces forward, its back `out` above the cloth of the shirt.
fn disc(x: f64, y: f64, out: f64, radius: f64, thick: f64) -> Mesh {
    let low = front(y, x);
    let ring = |z: f64, r: f64| (v(x, y, low + out + z), r, r);
    let rim =
        [ring(0.0, radius * 0.7), ring(thick * 0.3, radius), ring(thick * 0.7, radius), ring(thick, radius * 0.6)];
    tube(12, &rim, DVec3::X, DVec3::Y, true)
}

const SHOULDER: DVec3 = v(8.0, 49.0, 0.0);
const ELBOW: DVec3 = v(23.0, 60.0, 0.0);
const WRIST: DVec3 = v(34.0, 66.0, 0.0);

struct Piece {
    name: String,
    mesh: Mesh,
}

fn piece(name: &str, mesh: Mesh) -> Piece {
    Piece { name: name.into(), mesh }
}

fn pieces() -> Vec<Piece> {
    let mut out = vec![piece("zk_shirt_32", up(16, &TRUNK, false))];
    let mut legs = up(12, &[(22.0, 12.0, 10.0), (27.0, 15.5, 12.5), (31.0, 16.5, 13.0)], true);
    let leg = tube(
        8,
        &[(v(8.0, 26.0, 0.0), 6.5, 6.5), (v(8.5, 14.0, 0.0), 5.5, 5.5), (v(9.0, 4.0, 0.0), 5.0, 5.0)],
        DVec3::X,
        DVec3::Z,
        true,
    );
    both(&mut legs, &leg);
    out.push(piece("zk_trousers", legs));
    let mut feet = Mesh::default();
    both(&mut feet, &block(v(9.0, 2.5, 3.0), v(5.0, 2.5, 8.0)));
    out.push(piece("zk_shoes", feet));
    out.push(piece(
        "zk_head",
        up(
            12,
            &[(61.0, 8.0, 8.0), (68.0, 19.0, 17.0), (80.0, 23.0, 21.0), (92.0, 19.0, 17.0), (100.0, 8.0, 8.0)],
            true,
        ),
    ));
    let way = (WRIST - SHOULDER).normalize();
    let across = DVec3::Z.cross(way);
    let along = |from: DVec3, to: DVec3, a: f64, b: f64, closed: bool| {
        tube(
            10,
            &[(from, a, a), ((from + to) / 2.0, (a + b) / 2.0, (a + b) / 2.0), (to, b, b)],
            across,
            DVec3::Z,
            closed,
        )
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
        let number = |l: u32, r: u32| if flip { r } else { l };
        let sleeve = along(SHOULDER - way * 1.5, ELBOW, 6.0, 4.6, false);
        out.push(piece(&format!("zk_sleeve_{}", number(38, 52)), turn(sleeve)));
        out.push(piece(&format!("zk_arm_{}", number(40, 54)), turn(along(ELBOW - way, WRIST, 4.0, 3.2, true))));
        let hand = along(WRIST - way * 0.5, WRIST + way * 8.0, 3.8, 3.0, true);
        out.push(piece(&format!("zk_hand_{side}"), turn(hand)));
    }
    out.push(piece("zk_belt", up(16, &[(31.0, 18.2, 14.8), (34.5, 19.6, 16.0)], false)));
    // A badge on the left of the chest with a patch and paws.
    out.push(piece("zk_badge_72", disc(9.0, 49.0, 0.3, 3.0, 1.4)));
    out.push(piece("zk_patch_73", disc(9.0, 48.0, 1.7, 1.3, 0.6)));
    for (k, (x, y)) in [(7.3, 49.9), (8.3, 51.0), (9.7, 51.0), (10.7, 49.9)].into_iter().enumerate() {
        out.push(piece(&format!("zk_paw_{}", 74 + k), disc(x, y, 1.7, 0.6, 0.8)));
    }
    // A catching net that hangs from the belt before the left hip: a mount, a clip, a handle, a
    // hoop of thin wire and the strands of the net.
    let z = front(32.5, 11.0) - 8.0;
    out.push(piece("zk_clip_146", block(v(11.0, 33.0, z + 1.9), v(0.9, 1.3, 0.4))));
    out.push(piece("zk_mount_165", block(v(12.0, 32.6, z + 1.2), v(1.3, 1.6, 0.8))));
    out.push(piece("zk_handle_147", block(v(12.0, 28.9, z + 2.4), v(0.25, 2.6, 0.5))));
    let mut hoop = Mesh::default();
    let ring = |k: u32| {
        let turn = f64::from(k) / 12.0 * std::f64::consts::TAU;
        v(12.0 + 3.8 * turn.cos(), 23.0 + 3.8 * turn.sin(), z + 3.2)
    };
    for k in 0..=12 {
        let at = ring(k % 12);
        let out_of = (at - v(12.0, 23.0, z + 3.2)).normalize();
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
    hoop.points.truncate(48);
    out.push(piece("zk_hoop_148", hoop));
    for i in 0..4 {
        let x = 9.6 + f64::from(i) * 1.6;
        out.push(piece(&format!("zk_mesh_{}", 149 + i), block(v(x, 23.0, z + 3.2), v(0.14, 3.7, 0.14))));
    }
    for j in 0..3 {
        let y = 21.2 + f64::from(j) * 1.8;
        out.push(piece(&format!("zk_weave_{}", 161 + j), block(v(12.0, y, z + 3.2), v(3.7, 0.14, 0.18))));
    }
    out
}

/// Writes the character and its rig file into a folder. As one mesh, all the pieces are islands of it.
fn character(folder: &Path, one_mesh: bool) -> AutoRig {
    let model = folder.join("stout.glb");
    let color = |name: &str| match name {
        n if n.contains("shirt") || n.contains("sleeve") => [0.15, 0.35, 0.55],
        n if n.contains("arm") || n.contains("hand") || n.contains("head") => [0.8, 0.55, 0.4],
        n if n.contains("badge") => [0.8, 0.6, 0.1],
        n if n.contains("paw") || n.contains("patch") => [0.7, 0.1, 0.1],
        n if n.contains("mesh") || n.contains("weave") || n.contains("hoop") => [0.85, 0.85, 0.85],
        _ => [0.25, 0.12, 0.05],
    };
    let all = pieces();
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
        ("hips", v(0.0, 31.0, 0.0)),
        ("chest", v(0.0, 43.0, 0.0)),
        ("head", v(0.0, 64.0, 0.0)),
        ("upper_arm_l", SHOULDER),
        ("lower_arm_l", ELBOW),
        ("hand_l", WRIST),
        ("upper_leg_l", v(8.0, 26.0, 0.0)),
        ("lower_leg_l", v(8.5, 14.0, 0.0)),
        ("foot_l", v(9.0, 4.0, 0.0)),
        ("toes_l", v(9.0, 2.0, 7.0)),
    ] {
        let joint = Joint { left: at.x, up: at.y, forward: Some(at.z), ..Joint::default() };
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
    character(Path::new(&folder), std::env::var("ONE_MESH").is_ok());
}

/// The bones that move one point, by name, and how much each.
type Named = Vec<(String, f32)>;

/// The weights of every point of a piece, by the names of the bones, after binding.
fn bound(rig: &AutoRig) -> Vec<(String, Vec<Named>)> {
    let binding = rig.bind(&|_| ()).unwrap();
    let mut rest = binding.weights.concat().into_iter();
    let bones = binding.bones;
    pieces()
        .into_iter()
        .map(|p| {
            let weights = rest.by_ref().take(p.mesh.points.len());
            let named = weights.map(|w| {
                w.iter().filter(|w| w.1 > 0.0).map(|(b, w)| (bones[usize::from(*b)].name.clone(), *w)).collect()
            });
            (p.name, named.collect())
        })
        .collect()
}

/// The front of the chest is moved by the trunk, hardly by an arm and not at all by the pelvis.
#[test]
fn the_chest_goes_with_the_spine() {
    for one_mesh in [false, true] {
        let folder = tempfile::tempdir().unwrap();
        let bound = bound(&character(folder.path(), one_mesh));
        let all = pieces();
        let (mut worst, mut moved) = ((0.0f32, 0.0f32), 0.0f64);
        for (piece, (name, weights)) in all.iter().zip(&bound) {
            for (p, w) in piece.mesh.points.iter().zip(weights) {
                let chest = p.z > 8.0 && p.y > 40.0 && p.y < 54.0 && p.x.abs() < 13.0;
                if !chest || !(name.contains("shirt") || name.contains("badge") || name.contains("paw")) {
                    continue;
                }
                let of = |bone: &str| w.iter().filter(|w| w.0.starts_with(bone)).map(|w| w.1).sum::<f32>();
                // Both arms swung forward as far as in a run, by the shoulders alone.
                for (bone, weight) in w.iter().filter(|w| w.0.starts_with("upperarm") || w.0.starts_with("lowerarm")) {
                    let at = if bone.ends_with("_l") { SHOULDER } else { v(-SHOULDER.x, SHOULDER.y, SHOULDER.z) };
                    let swung = glam::DQuat::from_rotation_x(-45f64.to_radians()) * (*p - at);
                    moved = moved.max(f64::from(*weight) * swung.distance(*p - at));
                }
                worst = (worst.0.max(of("upperarm") + of("lowerarm")), worst.1.max(of("pelvis")));
            }
        }
        println!("one mesh {one_mesh}: arm {:.2}, pelvis {:.2}, the swing moves it {moved:.1}", worst.0, worst.1);
        assert!(moved < 1.0, "one mesh {one_mesh}: the swing of the arms moves the chest by {moved}");
        assert!(worst.0 < 0.15 && worst.1 < 0.05, "one mesh {one_mesh}: arm {}, pelvis {}", worst.0, worst.1);
    }
}

/// The hoop, the strands and the weave of the net stay one hard thing, though the belly comes a
/// little through them then. Bent by the weights under each point they would look far worse.
#[test]
fn the_net_keeps_its_shape() {
    for one_mesh in [false, true] {
        let folder = tempfile::tempdir().unwrap();
        let bound = bound(&character(folder.path(), one_mesh));
        let net: Vec<_> =
            bound.iter().filter(|(n, _)| ["hoop", "mesh", "weave"].iter().any(|k| n.contains(k))).collect();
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
    }
}

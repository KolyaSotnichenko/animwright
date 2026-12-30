//! A character as wide as it is short, drawn after the measures of a real one: a big head, a round
//! trunk, short arms held out level from shoulder joints deep inside it at the height of the neck,
//! and no skin under the shirt. Its height is 100.

use std::path::Path;

use animwright_autorig::{AutoRig, Joint, Kind, Region, RigFile, Side, Stroke};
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

/// The rows of the shirt: height, half its width and half its depth.
const SHIRT: [(f64, f64, f64); 7] = [
    (46.9, 16.5, 13.8),
    (52.0, 17.8, 14.75),
    (58.0, 17.8, 14.75),
    (64.0, 17.6, 14.4),
    (68.0, 16.0, 12.8),
    (72.0, 12.5, 10.0),
    (75.1, 7.5, 6.5),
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
fn on_shirt(x: f64, y: f64, forward: bool) -> (DVec3, DVec3) {
    let z = if forward { front(y, x) } else { 2.0 * BACK - front(y, x) };
    let out = v(x / 4.0, (y - 62.0).max(0.0), z - BACK).normalize();
    (v(x, y, z) + out * 0.7, out)
}

/// A flat band along a path, this wide to each side.
fn ribbon(path: &[(DVec3, DVec3)], half: f64) -> Mesh {
    let mut out = Mesh::default();
    for (at, up) in path {
        out.points.extend(
            [(-half, -0.3), (half, -0.3), (half, 0.3), (-half, 0.3)].map(|(a, b)| *at + DVec3::X * a + *up * b),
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

/// The shirt open where the arms go through it.
fn with_armholes(mut shirt: Mesh) -> Mesh {
    let way = (ELBOW - SHOULDER).normalize();
    let open = |t: &[u32; 3]| {
        let middle = t.iter().map(|i| shirt.points[*i as usize]).sum::<DVec3>() / 3.0;
        let from = v(middle.x.abs(), middle.y, middle.z) - SHOULDER;
        middle.x.abs() > 11.0 && (from - way * from.dot(way)).length() < 6.0
    };
    let kept: Vec<[u32; 3]> = shirt.triangles.iter().copied().filter(|t| !open(t)).collect();
    let mut number = vec![u32::MAX; shirt.points.len()];
    let mut points = Vec::new();
    shirt.triangles = kept
        .iter()
        .map(|t| {
            t.map(|i| {
                if number[i as usize] == u32::MAX {
                    number[i as usize] = points.len() as u32;
                    points.push(shirt.points[i as usize]);
                }
                number[i as usize]
            })
        })
        .collect();
    shirt.points = points;
    shirt
}

struct Piece {
    name: String,
    mesh: Mesh,
}

fn piece(name: &str, mesh: Mesh) -> Piece {
    Piece { name: name.into(), mesh }
}

fn pieces() -> Vec<Piece> {
    pieces_with(SHOULDER.x)
}

/// The same with sleeves that begin `from` this far from the middle.
fn pieces_with(from: f64) -> Vec<Piece> {
    let rows: Vec<_> = (0..RINGS)
        .map(|k| {
            let y = 46.9 + (75.1 - 46.9) * k as f64 / (RINGS - 1) as f64;
            (y, girth(y).0, girth(y).1)
        })
        .collect();
    let mut out = vec![piece("zk_shirt_32", round(SIDES as u32, &rows, false))];
    let mut legs = round(12, &[(33.0, 11.0, 9.0), (37.0, 14.5, 12.0), (42.0, 16.0, 13.5), (47.5, 16.0, 13.5)], true);
    let leg = tube(
        8,
        &[(v(8.0, 36.0, BACK), 6.5, 6.5), (v(8.5, 20.0, BACK), 5.5, 5.5), (v(9.0, 5.0, BACK), 5.0, 5.0)],
        DVec3::X,
        DVec3::Z,
        true,
    );
    both(&mut legs, &leg);
    out.push(piece("zk_trousers", legs));
    let mut feet = Mesh::default();
    both(&mut feet, &block(v(9.0, 3.0, 1.5), v(5.0, 3.0, 8.0)));
    out.push(piece("zk_shoes", feet));
    let skull = [(69.0, 7.0, 7.0), (76.0, 18.0, 16.0), (86.0, 22.0, 20.0), (95.0, 18.0, 16.0), (100.0, 8.0, 8.0)];
    out.push(piece("zk_head", round(12, &skull, true)));
    let way = (ELBOW - SHOULDER).normalize();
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
        // Real sleeves begin inside the shirt. More rings than the forearm, to fold at the armhole.
        let start = SHOULDER.lerp(ELBOW, (from - SHOULDER.x) / (ELBOW.x - SHOULDER.x));
        let rings: Vec<_> = (0..7)
            .map(|k| {
                let t = f64::from(k) / 6.0;
                (start.lerp(ELBOW, t), 5.5 - 0.9 * t, 5.5 - 0.9 * t)
            })
            .collect();
        let sleeve = tube(10, &rings, across, DVec3::Z, false);
        out.push(piece(&format!("zk_sleeve_{}", number(38, 52)), turn(sleeve)));
        let forearm = along(ELBOW - DVec3::X, WRIST, 4.0, 3.2, true);
        out.push(piece(&format!("zk_arm_{}", number(40, 54)), turn(forearm)));
        let hand = along(WRIST - DVec3::X * 0.5, WRIST + DVec3::X * 8.0, 3.8, 3.0, true);
        out.push(piece(&format!("zk_hand_{side}"), turn(hand)));
    }
    out.push(piece("zk_belt", round(16, &[(45.5, 16.9, 14.3), (49.0, 17.5, 14.8)], false)));
    // A badge on the left of the chest with a patch and paws.
    out.push(piece("zk_badge_72", disc(8.0, 64.7, -0.2, 3.2, 1.3)));
    out.push(piece("zk_patch_73", disc(8.0, 63.7, 1.1, 1.3, 0.6)));
    for (k, (x, y)) in [(6.2, 65.6), (7.3, 66.7), (8.7, 66.7), (9.8, 65.6)].into_iter().enumerate() {
        out.push(piece(&format!("zk_paw_{}", 74 + k), disc(x, y, 1.1, 0.6, 0.8)));
    }
    // A catching net that hangs from the belt before the left hip: a mount, a clip, a handle, a
    // hoop of thin wire and the strands of the net.
    let z = 8.6 - 3.2;
    out.push(piece("zk_clip_146", block(v(11.0, 43.0, z + 1.9), v(0.9, 1.3, 0.4))));
    out.push(piece("zk_mount_165", block(v(12.0, 42.6, z + 1.2), v(1.3, 1.6, 0.8))));
    out.push(piece("zk_handle_147", block(v(12.0, 38.9, z + 2.4), v(0.25, 2.6, 0.5))));
    let mut hoop = Mesh::default();
    let ring = |k: u32| {
        let turn = f64::from(k) / 12.0 * std::f64::consts::TAU;
        v(12.0 + 5.0 * turn.cos(), 33.0 + 5.0 * turn.sin(), z + 3.2)
    };
    for k in 0..=12 {
        let at = ring(k % 12);
        let out_of = (at - v(12.0, 33.0, z + 3.2)).normalize();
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
    for i in 0..12 {
        let aside = -4.4 + f64::from(i) * 0.8;
        let half = (25.0 - aside * aside).sqrt();
        let strand = block(v(12.0 + aside, 33.0, z + 3.2), v(0.14, half, 0.14));
        out.push(piece(&format!("zk_mesh_{}", 149 + i), strand));
    }
    for j in 0..4 {
        let y = 30.0 + f64::from(j) * 2.0;
        let half = (25.0 - (y - 33.0) * (y - 33.0)).sqrt();
        out.push(piece(&format!("zk_weave_{}", 161 + j), block(v(12.0, y, z + 3.2), v(half, 0.14, 0.18))));
    }
    out
}

/// The character with all that the real one wears besides: armholes in the shirt where the
/// sleeves go in, straps over the shoulders, the tips of a collar and a radio on the hip.
fn worn() -> Vec<Piece> {
    let mut out = pieces();
    out[0].mesh = with_armholes(out[0].mesh.clone());
    // A radio on the right hip: a case with a screen and a grill of two bars on it.
    out.push(piece("zk_radio_135", block(v(-13.0, 41.5, 7.4), v(2.6, 5.5, 1.8))));
    out.push(piece("zk_screen_136", block(v(-13.0, 43.6, 9.4), v(1.6, 1.2, 0.25))));
    for (k, y) in [(140, 40.4), (141, 39.2)] {
        out.push(piece(&format!("zk_grill_{k}"), block(v(-13.0, y, 9.45), v(1.6, 0.25, 0.3))));
    }
    out.push(piece("zk_buckle_34", block(v(0.0, 47.2, 13.2), v(2.0, 1.4, 0.4))));
    // Straps over the shoulders, from the chest to the back, and the two tips of a collar.
    for (name, x) in [("zk_strap_47", -7.6), ("zk_strap_61", 7.6)] {
        let mut path: Vec<(DVec3, DVec3)> = (0..12).map(|k| on_shirt(x, 52.0 + f64::from(k) * 1.9, true)).collect();
        path.extend((0..9).rev().map(|k| on_shirt(x, 58.0 + f64::from(k) * 1.9, false)));
        out.push(piece(name, ribbon(&path, 1.2)));
    }
    for (name, x) in [("zk_collar_67", 3.4), ("zk_collar_68", -3.4)] {
        let path: Vec<(DVec3, DVec3)> = (0..5).map(|k| on_shirt(x, 68.0 + f64::from(k) * 1.6, true)).collect();
        out.push(piece(name, ribbon(&path, 2.0)));
    }
    out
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
fn bound(rig: &AutoRig) -> Vec<(String, Vec<Named>)> {
    bound_as(rig, pieces())
}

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
        let bound = bound(&character(folder.path(), one_mesh, 1.0));
        let parts = ["hoop", "mesh", "weave", "handle", "clip", "mount"];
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
                "zk_belt" => (0..2).map(|k| (k * 16, 16)).collect(),
                "zk_trousers" => (0..4).map(|k| (k * 12, 12)).collect(),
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

/// A sleeve that begins anywhere inside the shirt: where it comes out it moves as the shirt does,
/// a little farther along the arm it follows the arm.
#[test]
fn a_sleeve_follows_its_arm() {
    let mut wrong = Vec::new();
    for from in [SHOULDER.x, 14.0, 16.5] {
        let folder = tempfile::tempdir().unwrap();
        let rig = written(folder.path(), false, 1.0, pieces_with(from));
        let binding = rig.bind(&|_| ()).unwrap();
        let weights = binding.weights.concat();
        let mut rest = weights.iter();
        let all: Vec<(String, Vec<(DVec3, Named)>)> = pieces_with(from)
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
        for (name, points) in all.iter().filter(|a| a.0.contains("sleeve")) {
            let out: Vec<_> = points.iter().filter(|(p, _)| out_of(*p) > 3.0).collect();
            let least = out.iter().map(|w| of(&w.1)).fold(1.0, f32::min);
            // Where it comes out of the shirt, both move nearly alike.
            let apart = points
                .iter()
                .filter(|(p, _)| out_of(*p).abs() < 1.0)
                .map(|(p, w)| {
                    let near = all[0].1.iter().min_by(|a, b| a.0.distance(*p).total_cmp(&b.0.distance(*p))).unwrap();
                    (of(w) - of(&near.1)).abs()
                })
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
    all.push(piece("zk_helmet", round(12, &rows, false)));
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
    let folder = tempfile::tempdir().unwrap();
    let bound = bound_as(&written(folder.path(), false, 1.0, worn()), worn());
    worn().into_iter().zip(bound).map(|(p, b)| Told { name: p.name, mesh: p.mesh, weights: b.1 }).collect()
}

fn share(w: &Named, of: &[&str]) -> f32 {
    w.iter().filter(|w| of.iter().any(|k| w.0.starts_with(k))).map(|w| w.1).sum()
}

/// Half the sum of how two points differ in what moves them.
fn apart(a: &Named, b: &Named) -> f32 {
    a.iter().map(|w| (w.1 - b.iter().find(|o| o.0 == w.0).map_or(0.0, |o| o.1)).max(0.0)).sum()
}

/// The shirt goes with an arm only at the edge of its armhole, and not far from there.
#[test]
fn the_shirt_follows_the_arm_only_at_its_armhole() {
    let all = told();
    let shirt = &all[0];
    let mut edges = std::collections::HashMap::<(u32, u32), u32>::new();
    for t in &shirt.mesh.triangles {
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            *edges.entry((a.min(b), a.max(b))).or_default() += 1;
        }
    }
    let at = |i: u32| shirt.mesh.points[i as usize];
    let rim: Vec<DVec3> = edges
        .iter()
        .filter(|e| *e.1 == 1)
        .flat_map(|e| [at(e.0.0), at(e.0.1)])
        .filter(|p| p.x.abs() > 10.0 && p.y > 55.0 && p.y < 74.0)
        .collect();
    assert!(rim.len() > 8, "no armholes");
    let (mut most, mut spine) = (0f32, 1f32);
    for (p, w) in shirt.mesh.points.iter().zip(&shirt.weights) {
        if rim.iter().all(|r| r.distance(*p) > 2.0) {
            most = most.max(share(w, &["upperarm"]));
        }
        if (p.x - 7.9).abs() < 2.0 && (p.y - 65.0).abs() < 2.0 && p.z > BACK {
            spine = spine.min(share(w, &["spine", "clavicle"]));
        }
    }
    println!("away from the armholes the arm has {most:.2} at most, under the badge the spine {spine:.2}");
    assert!(most < 0.1 && spine > 0.8, "arm {most}, spine {spine}");
}

/// A sleeve has nothing of the head, the neck or the pelvis.
#[test]
fn a_sleeve_has_nothing_of_the_head_or_the_pelvis() {
    for t in told().iter().filter(|t| t.name.contains("sleeve")) {
        let worst = t.weights.iter().map(|w| share(w, &["head", "neck", "pelvis"])).fold(0.0, f32::max);
        println!("{}: {worst:.2}", t.name);
        assert!(worst < 0.02, "{} {worst}", t.name);
    }
}

/// Straps and the tips of a collar go with the shirt under each of their points.
#[test]
fn what_lies_along_the_shirt_goes_with_it() {
    let all = told();
    let shirt = &all[0];
    let mut wrong = Vec::new();
    for t in all.iter().filter(|t| t.name.contains("strap") || t.name.contains("collar")) {
        let mut worst = 0f32;
        for (p, w) in t.mesh.points.iter().zip(&t.weights) {
            let near = (0..shirt.weights.len()).min_by(|a, b| {
                shirt.mesh.points[*a].distance_squared(*p).total_cmp(&shirt.mesh.points[*b].distance_squared(*p))
            });
            worst = worst.max(apart(w, &shirt.weights[near.unwrap()]));
            assert!(share(w, &["lowerarm", "hand"]) < 0.01, "{}: {w:?}", t.name);
        }
        println!("{}: {worst:.2} from the shirt at most, {:?}", t.name, t.weights[0]);
        if worst > 0.25 {
            wrong.push(format!("{} {worst}", t.name));
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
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
    let belt = [at("zk_belt", 45.5), at("zk_belt", 49.0)];
    let lerp = |y: f32| {
        let t = (y - 45.5) / 3.5;
        std::array::from_fn::<f32, 4, _>(|k| belt[0][k] + (belt[1][k] - belt[0][k]) * t)
    };
    let shirt = 46.9 + (75.1 - 46.9) / (RINGS - 1) as f64;
    let mut wrong = Vec::new();
    for (name, y, is) in [
        ("shirt hem", 46.9, at("zk_shirt_32", 46.9)),
        ("shirt above", shirt, at("zk_shirt_32", shirt)),
        ("trouser top", 47.5, at("zk_trousers", 47.5)),
        ("buckle", 47.2, chain(&of("zk_buckle_34").weights[0])),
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

/// A radio, its screen and its grill are one hard thing.
#[test]
fn a_radio_stays_together() {
    let all = told();
    let parts: Vec<&Told> =
        all.iter().filter(|t| ["radio", "screen", "grill"].iter().any(|k| t.name.contains(k))).collect();
    let one = &parts[0].weights[0];
    for t in &parts {
        let worst = t.weights.iter().map(|w| apart(w, one)).fold(0.0, f32::max);
        println!("{}: {worst:.2} apart, {:?}", t.name, t.weights[0]);
    }
    assert!(parts.iter().flat_map(|t| &t.weights).all(|w| apart(w, one) < 0.02));
}

//! Test poses: they bend the new skeleton hard, to show where the skin is bound badly.

use std::collections::HashMap;

use animwright_core::shell::{self, Damage, Layers};
use glam::{Quat, Vec3};

use crate::bind::{Cut, Weights};
use crate::draw::Frame;
use crate::file::{Kind, RigFile};
use crate::fingers::{self, DIGITS};
use crate::joints::Bone;
use crate::model::Model;
use crate::region::Regions;

/// An edge longer than this many times its length looks torn. Well bound people reach about 4 at the
/// neck and in the armpits, where nobody sees it, and skin without soft borders between bones 5 to 18.
const TORN: f32 = 5.0;
/// Shorter edges than this stretch many times without anyone seeing it, in parts of the height.
const GRAIN: f32 = 0.006;
pub const FISTS: &str = "fists";
/// Skin between two fingers may become as long as a finger. A hand that stretches more in a fist has
/// something else taken for fingers.
pub const RUINED: f32 = 13.0;

pub struct TestPose {
    pub name: &'static str,
    /// Points of every surface in this pose, in the order of the model.
    pub points: Vec<Vec<Vec3>>,
    pub torn: Vec<Torn>,
    /// What goes wrong between the separate pieces of the model.
    pub damage: Vec<Damage>,
    /// What is wrong with a finger in a fist, such as `thumb_l hardly moves`.
    pub fingers: Vec<String>,
    /// The hands, `hand_l` or `hand_r`, that a fist hardly closes.
    pub open: Vec<&'static str>,
    /// Where to look at it from. Empty when the whole body matters.
    pub(crate) views: Vec<Frame>,
    /// Triangles that would stand in front of what the pose shows.
    pub(crate) hidden: Cut,
}

impl TestPose {
    /// How many times longer the worst edge of one hand became.
    pub fn worst(&self, side: &str) -> f32 {
        let of_hand = |t: &&Torn| fingers::is_finger(&t.bone, side) || t.bone == format!("hand_{side}");
        self.torn.iter().filter(of_hand).map(|t| t.worst).fold(0.0, f32::max)
    }
}

/// Stretched skin near one bone.
#[derive(Debug, Clone, PartialEq)]
pub struct Torn {
    pub bone: String,
    pub edges: usize,
    /// How many times longer the worst edge became.
    pub worst: f32,
}

type Turns = HashMap<usize, Quat>;

#[allow(clippy::too_many_arguments)]
pub fn poses(
    file: &RigFile,
    model: &Model,
    bones: &[Bone],
    weights: &[Vec<Weights>],
    cut: &Cut,
    layers: &Layers,
    regions: Option<&Regions>,
    // The fingers that are pieces of their own.
    pieces: &[(String, &[usize])],
) -> Vec<TestPose> {
    let mut named: Vec<(&'static str, Turns)> = match file.kind {
        Kind::Biped => biped(bones),
        Kind::Creature => creature(file, bones),
    };
    let swing = swing(file, bones);
    if !swing.is_empty() {
        named.push(("swing", swing));
    }
    let flat: Vec<Weights> = weights.iter().flatten().copied().collect();
    let bone_of = |p: usize| bones[flat[p][0].0 as usize].name.clone();
    let digit = |b: &&Bone| ["l", "r"].iter().any(|side| fingers::is_finger(&b.name, side));
    let fingers: Vec<Vec3> = bones.iter().filter(digit).map(|b| b.at).collect();
    // Hair and cloth with bones of their own move apart from the body by design.
    let swings = |p: usize| regions.is_some_and(|r| p < r.of_point.len() && r.is_woven(p));
    let mut poses: Vec<TestPose> = named
        .into_iter()
        .map(|(name, turns)| {
            let (points, _) = skin(model, bones, weights, &place(bones, &turns));
            let torn = torn(model, bones, weights, &points, cut, GRAIN);
            let damage = if name == "swing" {
                Vec::new()
            } else {
                let all: Vec<Vec3> = points.iter().flatten().copied().collect();
                let alone = |p: usize| (flat[p][0].1 >= shell::ALONE).then_some(usize::from(flat[p][0].0));
                layers.damage(&all, cut, &bone_of, &alone, &swings, &fingers)
            };
            TestPose {
                name,
                points,
                torn,
                damage,
                open: Vec::new(),
                fingers: Vec::new(),
                views: Vec::new(),
                hidden: Cut::new(),
            }
        })
        .collect();
    poses.extend(fists(model, bones, weights, cut, pieces));
    poses
}

/// Where every point of the model is in each pose of the whole body, without the swinging one.
pub fn postures(file: &RigFile, model: &Model, bones: &[Bone], weights: &[Vec<Weights>]) -> Vec<Vec<Vec<Vec3>>> {
    let named = match file.kind {
        Kind::Biped => biped(bones),
        Kind::Creature => creature(file, bones),
    };
    named.into_iter().map(|(_, turns)| skin(model, bones, weights, &place(bones, &turns)).0).collect()
}

/// Where every point of a two-legged model is in the middle of a long step. None for another kind.
pub fn stride(file: &RigFile, model: &Model, bones: &[Bone], weights: &[Vec<Weights>]) -> Vec<Vec<Vec<Vec3>>> {
    if file.kind != Kind::Biped {
        return Vec::new();
    }
    let index = |name: String| bones.iter().position(|b| b.name == name).unwrap_or(0);
    let mut turns = Turns::new();
    for (side, forward) in [("l", -40.0), ("r", 30.0)] {
        turns.insert(index(format!("thigh_{side}")), pitch(forward));
        turns.insert(index(format!("calf_{side}")), pitch(30.0));
    }
    vec![skin(model, bones, weights, &place(bones, &turns)).0]
}

/// Whether an edge of this length looks torn at that one.
pub fn is_torn(before: f32, now: f32, height: f32) -> bool {
    now / before.max(height * GRAIN) > TORN
}

/// Both hands closed, seen from close by with the arms held out, away from the body.
fn fists(
    model: &Model,
    bones: &[Bone],
    weights: &[Vec<Weights>],
    cut: &Cut,
    pieces: &[(String, &[usize])],
) -> Option<TestPose> {
    let index = |name: &str| bones.iter().position(|b| b.name == name);
    let mut turns = Turns::new();
    let mut hands = Vec::new();
    for (side, sign) in [("l", 1.0f32), ("r", -1.0)] {
        let of = |name: &str| index(&format!("{name}_{side}"));
        let Some(((arm, elbow), hand)) = of("upperarm").zip(of("lowerarm")).zip(of("hand")) else { continue };
        let fingers: Vec<[usize; 3]> = DIGITS
            .iter()
            .filter_map(|digit| {
                let first = of(&format!("{digit}_01"))?;
                Some([first, first + 1, first + 2])
            })
            .collect();
        let long: Vec<&[usize; 3]> = fingers.iter().filter(|f| !bones[f[0]].name.starts_with("thumb")).collect();
        let (Some(first), Some(last)) = (long.first(), long.last()) else { continue };
        let thumb = fingers.iter().find(|f| bones[f[0]].name.starts_with("thumb"));
        let at = |bone: usize| bones[bone].at;
        let knuckles = long.iter().map(|f| at(f[0])).sum::<Vec3>() / long.len() as f32;
        let ahead = (knuckles - at(hand)).normalize_or(Vec3::X * sign);
        // From the index finger to the little one, or away from the thumb of a mitten.
        let across = match thumb {
            Some(thumb) if first[0] == last[0] => at(first[0]) - at(thumb[0]),
            _ => at(last[0]) - at(first[0]),
        };
        let across = (across - ahead * across.dot(ahead)).normalize_or(Vec3::NEG_Z);
        let palm = ahead.cross(across) * -sign;
        for finger in &fingers {
            let is_thumb = thumb == Some(finger);
            // A thumb closes towards a place before the palm, as it does in animations.
            let size = (knuckles - at(hand)).length();
            let before = at(hand) + ahead * size * 0.75 + palm * size * 0.45;
            let way = (at(finger[2]) - at(finger[0])).normalize_or(ahead);
            let to = if is_thumb { (before - at(finger[0])).normalize_or(palm) } else { palm };
            let hinge = way.cross(to).normalize_or(across);
            let bend: [f32; 3] = if is_thumb { [15.0, 40.0, 50.0] } else { [75.0, 90.0, 55.0] };
            for (bone, bend) in finger.iter().zip(bend) {
                turns.insert(*bone, Quat::from_axis_angle(hinge, bend.to_radians()));
            }
        }
        let out = (at(elbow) - at(arm)).normalize_or(Vec3::X * sign);
        turns.insert(arm, Quat::from_rotation_arc(out, Vec3::X * sign));
        hands.push((hand, knuckles - at(hand), ahead, across, palm));
    }
    if hands.is_empty() {
        return None;
    }
    let placed = place(bones, &turns);
    let (points, sunk) = skin(model, bones, weights, &placed);
    let mut torn = torn(model, bones, weights, &points, cut, GRAIN / 4.0);
    torn.retain(|t| DIGITS.iter().any(|d| t.bone.starts_with(&format!("{d}_0"))) || t.bone.starts_with("hand_"));
    let views = hands.iter().flat_map(|(hand, middle, ahead, across, palm)| {
        let (at, turn) = placed[*hand];
        let center = at + turn * *middle - Vec3::Y * sunk;
        let size = middle.length() * 3.6;
        // Into the palm, and from the side of the thumb.
        [[*across, *ahead, across.cross(*ahead)], [*palm, *ahead, palm.cross(*ahead)]].map(|axes| {
            let axes = axes.map(|a| turn * a);
            let toward = if axes[2].dot(turn * (*palm - *across)) < 0.0 { -1.0 } else { 1.0 };
            Frame { axes: [axes[0] * toward, axes[1], axes[2] * toward], center, size }
        })
    });
    let views = views.collect();
    // Sleeves and everything else that is not the arm would hide the hand.
    let arm = |w: &Weights| {
        let name = &bones[w[0].0 as usize].name;
        name.starts_with("hand_")
            || name.starts_with("lowerarm_")
            || ["l", "r"].iter().any(|side| fingers::is_finger(name, side))
    };
    let hidden =
        model.parts.iter().zip(weights).map(|(part, weights)| {
            part.triangles.iter().map(|t| !t.iter().all(|i| arm(&weights[*i as usize]))).collect()
        });
    let hidden = hidden.collect();
    let open = still_open(model, bones, weights, &points, &placed, sunk, pieces);
    let fingers = faults(model, bones, weights, &points, &placed, sunk, pieces);
    Some(TestPose { name: FISTS, points, torn, damage: Vec::new(), open, fingers, views, hidden })
}

/// The hands whose fingers did not close in a fist: their tips came less than a third of a finger
/// closer to the palm, or they bend so near their tips that only those could.
fn still_open(
    model: &Model,
    bones: &[Bone],
    weights: &[Vec<Weights>],
    posed: &[Vec<Vec3>],
    placed: &[(Vec3, Quat)],
    sunk: f32,
    // A finger that is a piece of its own has its knuckle where the piece leaves the palm, however far.
    pieces: &[(String, &[usize])],
) -> Vec<&'static str> {
    /// A finger is this share of the way from the wrist to its tip, the palm reaches this far, and a
    /// knuckle beyond that one is too far out.
    const FINGER: f32 = 0.45;
    const PALM: f32 = 0.35;
    const KNUCKLE: f32 = 0.7;
    let mut open = Vec::new();
    for (side, hand_name) in [("l", "hand_l"), ("r", "hand_r")] {
        let Some(hand) = bones.iter().position(|b| b.name == hand_name) else { continue };
        let wrist = bones[hand].at;
        let (at, turn) = placed[hand];
        let (mut fingers, mut stiff) = (0, 0);
        for digit in DIGITS.iter().filter(|d| **d != "thumb") {
            let Some(first) = bones.iter().position(|b| b.name == format!("{digit}_01_{side}")) else { continue };
            // The point of the skin of this finger that is farthest from the wrist is its tip.
            let points = model.parts.iter().zip(weights).zip(posed);
            let tip = points
                .flat_map(|((part, weights), posed)| part.points.iter().zip(weights).zip(posed))
                .filter(|((_, w), _)| (first..first + 3).contains(&(w[0].0 as usize)))
                .map(|((rest, _), now)| (*rest, *now))
                .max_by(|a, b| a.0.distance_squared(wrist).total_cmp(&b.0.distance_squared(wrist)));
            fingers += 1;
            let own = pieces.iter().any(|p| p.0 == format!("{digit}_{side}"));
            let Some((rest, now)) = tip else {
                stiff += 1;
                continue;
            };
            let long = rest.distance(wrist);
            let palm = (rest - wrist) * PALM;
            let came = rest.distance(wrist + palm) - (now + Vec3::Y * sunk).distance(at + turn * palm);
            // A stub comes only so much closer as it is long.
            let enough = (long * FINGER / 3.0).min(rest.distance(bones[first].at) * 0.3);
            let way = (rest - wrist).normalize_or_zero();
            if came < enough || !own && (bones[first].at - wrist).dot(way) > long * KNUCKLE {
                stiff += 1;
            }
        }
        if stiff * 2 > fingers {
            open.push(hand_name);
        }
    }
    open
}

/// A tip moves at least this share of the length of its finger in a fist, seen from the hand.
const MOVES: f32 = 0.5;
/// What is wrong with single fingers in a fist: one that hardly moves, and a piece of its own that
/// goes into the palm.
fn faults(
    model: &Model,
    bones: &[Bone],
    weights: &[Vec<Weights>],
    posed: &[Vec<Vec3>],
    placed: &[(Vec3, Quat)],
    sunk: f32,
    pieces: &[(String, &[usize])],
) -> Vec<String> {
    let rest: Vec<Vec3> = model.parts.iter().flat_map(|p| p.points.iter().copied()).collect();
    let now: Vec<Vec3> = posed.iter().flatten().copied().collect();
    let strongest: Vec<usize> = weights.iter().flatten().map(|w| usize::from(w[0].0)).collect();
    let mut triangles = Vec::new();
    let mut base = 0;
    for part in &model.parts {
        triangles.extend(part.triangles.iter().map(|t| t.map(|i| base + i as usize)));
        base += part.points.len();
    }
    let mut out = Vec::new();
    for side in ["l", "r"] {
        let Some(hand) = bones.iter().position(|b| b.name == format!("hand_{side}")) else { continue };
        let (wrist, (at, turn)) = (bones[hand].at, placed[hand]);
        // Where a point of the fist would be if the hand itself had not moved.
        let back = |p: Vec3| wrist + turn.inverse() * (p + Vec3::Y * sunk - at);
        let palm: Vec<[usize; 3]> =
            triangles.iter().copied().filter(|t| t.iter().all(|i| strongest[*i] == hand)).collect();
        for digit in DIGITS {
            let name = format!("{digit}_{side}");
            let Some(first) = bones.iter().position(|b| b.name == format!("{digit}_01_{side}")) else { continue };
            let own = (0..rest.len()).filter(|i| (first..first + 3).contains(&strongest[*i]));
            let from = bones[first].at;
            let Some(tip) =
                own.max_by(|a, b| rest[*a].distance_squared(from).total_cmp(&rest[*b].distance_squared(from)))
            else {
                out.push(format!("{name} hardly moves"));
                continue;
            };
            if back(now[tip]).distance(rest[tip]) < rest[tip].distance(from) * MOVES {
                out.push(format!("{name} hardly moves"));
            }
            let Some((_, piece)) = pieces.iter().find(|p| p.0 == name) else { continue };
            // The points of its tip.
            let tip_of: Vec<usize> = piece.iter().copied().filter(|i| strongest[*i] == first + 2).collect();
            let places = |of: &[[usize; 3]], at: &dyn Fn(usize) -> Vec3| -> Vec<[Vec3; 3]> {
                of.iter().map(|t| t.map(at)).collect()
            };
            let shut: Vec<Vec3> = tip_of.iter().map(|i| back(now[*i])).collect();
            let open: Vec<Vec3> = tip_of.iter().map(|i| rest[*i]).collect();
            let palms = (places(&palm, &|k| rest[k]), places(&palm, &|k| back(now[k])));
            if hidden(&open, &shut, &palms.0, &palms.1, (bones[first + 2].at, rest[tip])) {
                out.push(format!("{name} goes into the palm"));
            }
        }
    }
    out
}

/// Whether the tip of a finger is mostly inside the palm when closed: most of its points are deeper
/// under the surface than half the width of the finger. One that rests on the palm, or presses a
/// little into it, is what a fist is. `bone` is the middle line of the tip.
fn hidden(open: &[Vec3], shut: &[Vec3], palm: &[[Vec3; 3]], closed: &[[Vec3; 3]], bone: (Vec3, Vec3)) -> bool {
    let mut across: Vec<f32> = open.iter().map(|p| line_distance(*p, bone)).collect();
    across.sort_by(f32::total_cmp);
    let Some(half) = across.get(across.len() / 2).copied() else { return false };
    // How deep a point is under the nearest face of the palm, which looks outwards.
    let depth = |p: Vec3, palm: &[[Vec3; 3]]| {
        let near = palm.iter().map(|[a, b, c]| {
            let share = shell::nearest(p, *a, *b, *c);
            let on = *a * share[0] + *b * share[1] + *c * share[2];
            (p.distance(on), (on - p).dot((*b - *a).cross(*c - *a).normalize_or_zero()))
        });
        near.min_by(|a, b| a.0.total_cmp(&b.0)).map_or(0.0, |n| if n.1 > n.0 * 0.5 { n.0 } else { 0.0 })
    };
    let sunk = open.iter().zip(shut).filter(|(open, shut)| depth(**open, palm) == 0.0 && depth(**shut, closed) > half);
    sunk.count() * 2 > open.len()
}

fn line_distance(p: Vec3, (a, b): (Vec3, Vec3)) -> f32 {
    let along = b - a;
    let t = ((p - a).dot(along) / along.length_squared().max(1e-12)).clamp(0.0, 1.0);
    p.distance(a + along * t)
}

fn pitch(degrees: f32) -> Quat {
    Quat::from_rotation_x(degrees.to_radians())
}

fn biped(bones: &[Bone]) -> Vec<(&'static str, Turns)> {
    let index = |name: &str| bones.iter().position(|b| b.name == name).unwrap_or(0);
    let at = |name: &str| bones[index(name)].at;
    let mut squat = Turns::new();
    let mut raised = Turns::new();
    let mut turned = Turns::new();
    for (side, sign) in [("l", 1.0f32), ("r", -1.0)] {
        let of = |name: &str| format!("{name}_{side}");
        squat.insert(index(&of("thigh")), Quat::from_rotation_z(sign * 0.2) * pitch(-85.0));
        squat.insert(index(&of("calf")), pitch(120.0));
        squat.insert(index(&of("foot")), pitch(-35.0));
        // Arms start anywhere between hanging and level, so they turn to a direction, not by an angle.
        let arm = (at(&of("lowerarm")) - at(&of("upperarm"))).normalize_or(Vec3::X * sign);
        let to = |x: f32, y: f32, z: f32| Quat::from_rotation_arc(arm, Vec3::new(x * sign, y, z).normalize());
        squat.insert(index(&of("upperarm")), to(0.25, 0.0, 1.0));
        raised.insert(index(&of("upperarm")), to(0.3, 1.0, 0.0));
        turned.insert(index(&of("upperarm")), to(0.45, -1.0, 0.0));
        let forearm = Quat::from_rotation_arc(Vec3::NEG_Y, Vec3::new(0.0, 0.0, 1.0));
        let down = to(0.45, -1.0, 0.0);
        turned.insert(index(&of("lowerarm")), down.inverse() * forearm * down);
    }
    for name in ["spine_01", "spine_02", "spine_03"] {
        squat.insert(index(name), pitch(8.0));
        turned.insert(index(name), Quat::from_rotation_y(18f32.to_radians()));
    }
    turned.insert(index("head"), Quat::from_rotation_y(-45f32.to_radians()));
    raised.insert(index("head"), pitch(-25.0));
    vec![("squat", squat), ("arms up", raised), ("turn", turned)]
}

fn creature(file: &RigFile, bones: &[Bone]) -> Vec<(&'static str, Turns)> {
    let (mut legs, mut curl, mut lift) = (Turns::new(), Turns::new(), Turns::new());
    for part in &file.parts {
        let chain: Vec<usize> = part.bones.iter().filter_map(|n| bones.iter().position(|b| b.name == *n)).collect();
        let count = chain.len().max(1) as f32;
        for (i, bone) in chain.iter().enumerate() {
            match part.kind.as_str() {
                "leg" => {
                    let bend = [-35.0, 60.0, -45.0][i % 3];
                    legs.insert(*bone, pitch(bend));
                }
                "wing" => {
                    let sign = if part.name.ends_with("_r") { -1.0 } else { 1.0 };
                    lift.insert(*bone, Quat::from_rotation_z(sign * 60f32.to_radians() / count));
                }
                _ => {
                    curl.insert(*bone, Quat::from_rotation_y(70f32.to_radians() / count));
                    lift.insert(*bone, pitch(-50.0 / count));
                }
            }
        }
    }
    [("legs bent", legs), ("curled left", curl), ("raised", lift)].into_iter().filter(|p| !p.1.is_empty()).collect()
}

/// Everything that has bones of its own swings to one side, so that what it takes along shows.
fn swing(file: &RigFile, bones: &[Bone]) -> Turns {
    let own = |bone: &Bone, name: &str| {
        bone.name
            .strip_prefix(name)
            .and_then(|n| n.strip_prefix('_'))
            .is_some_and(|n| n.chars().all(|c| c.is_ascii_digit() || c == '_'))
    };
    let turns = |(i, bone): (usize, &Bone)| {
        if let Some(region) = file.regions.iter().find(|r| !r.chains.is_empty() && own(bone, &r.name)) {
            return Some((i, Quat::from_rotation_z((45.0 / region.bones.unwrap_or(4) as f32).to_radians())));
        }
        file.soft.iter().any(|s| own(bone, &s.name)).then(|| (i, pitch(12.0)))
    };
    bones.iter().enumerate().filter_map(turns).collect()
}

/// Where every bone is and how it is turned.
fn place(bones: &[Bone], turns: &Turns) -> Vec<(Vec3, Quat)> {
    let mut placed: Vec<(Vec3, Quat)> = Vec::new();
    for (i, bone) in bones.iter().enumerate() {
        let own = turns.get(&i).copied().unwrap_or(Quat::IDENTITY);
        // Parents always come before their children.
        placed.push(match bone.parent {
            Some(p) => (placed[p].0 + placed[p].1 * (bone.at - bones[p].at), placed[p].1 * own),
            None => (bone.at, own),
        });
    }
    placed
}

/// The skin in a pose, standing on the ground, and how far it was above it.
fn skin(model: &Model, bones: &[Bone], weights: &[Vec<Weights>], placed: &[(Vec3, Quat)]) -> (Vec<Vec<Vec3>>, f32) {
    let mut points: Vec<Vec<Vec3>> = model
        .parts
        .iter()
        .zip(weights)
        .map(|(part, weights)| {
            let move_point = |(p, w): (&Vec3, &Weights)| {
                w.iter()
                    .map(|(b, w)| (placed[*b as usize].0 + placed[*b as usize].1 * (*p - bones[*b as usize].at)) * *w)
                    .sum()
            };
            part.points.iter().zip(weights).map(move_point).collect()
        })
        .collect();
    let low = points.iter().flatten().map(|p: &Vec3| p.y).fold(f32::INFINITY, f32::min);
    points.iter_mut().flatten().for_each(|p| p.y -= low);
    (points, low)
}

fn torn(
    model: &Model,
    bones: &[Bone],
    weights: &[Vec<Weights>],
    points: &[Vec<Vec3>],
    cut: &Cut,
    grain: f32,
) -> Vec<Torn> {
    let mut found: HashMap<u16, (usize, f32)> = HashMap::new();
    for (p, ((part, weights), moved)) in model.parts.iter().zip(weights).zip(points).enumerate() {
        let left_out = |t: &usize| cut.get(p).is_some_and(|c| c[*t]);
        for (_, t) in part.triangles.iter().enumerate().filter(|(i, _)| !left_out(i)) {
            for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                let (a, b) = (a as usize, b as usize);
                let before = part.points[a].distance(part.points[b]).max(model.height * grain);
                let ratio = moved[a].distance(moved[b]) / before;
                if ratio > TORN {
                    let entry = found.entry(weights[a][0].0).or_default();
                    entry.0 += 1;
                    entry.1 = entry.1.max(ratio);
                }
            }
        }
    }
    let mut torn: Vec<Torn> = found
        .into_iter()
        // A few edges in an armpit always stretch.
        .filter(|(_, (edges, worst))| *edges >= 3 || *worst > TORN * 2.0)
        .map(|(b, (edges, worst))| Torn { bone: bones[b as usize].name.clone(), edges, worst })
        .collect();
    torn.sort_by(|a, b| b.edges.cmp(&a.edges).then_with(|| a.bone.cmp(&b.bone)));
    torn
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AutoRig, RigFile};

    #[test]
    fn only_a_bad_binding_is_called_torn() {
        let folder = tempfile::tempdir().unwrap();
        let model = folder.path().join("Knight.glb");
        std::fs::copy(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/knight/Knight.glb"), &model).unwrap();
        let mut file = RigFile::new(&model).unwrap();
        file.replace_skeleton = true;
        let path = RigFile::beside(&model);
        file.save(&path).unwrap();
        let mut rig = AutoRig::open(&path, Kind::Biped).unwrap();
        rig.guess().unwrap();
        let bound = rig.bind(&|_| ()).unwrap();
        let torn = |poses: &[TestPose]| poses.iter().map(|p| p.torn.len()).sum::<usize>();
        // Each point follows only its strongest bone, so the skin opens at every joint.
        let strongest = |w: &Weights| w.iter().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap().0;
        let hard: Vec<Vec<Weights>> = bound
            .weights
            .iter()
            .map(|part| part.iter().map(|w| [(strongest(w), 1.0), (0, 0.0), (0, 0.0), (0, 0.0)]).collect())
            .collect();
        let layers = crate::layers(&rig.model, |_| false);
        let hard = poses(&rig.file, &rig.model, &bound.bones, &hard, &Cut::new(), &layers, None, &[]);
        assert_eq!((torn(&bound.poses), torn(&hard) > 5), (0, true));
    }

    #[test]
    fn a_hand_whose_fingers_tear_moves_as_a_whole() {
        let folder = tempfile::tempdir().unwrap();
        let model = folder.path().join("human.glb");
        std::fs::copy(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/human/human.glb"), &model).unwrap();
        let mut file = RigFile::new(&model).unwrap();
        file.replace_skeleton = true;
        file.hide = vec!["Sword".into()];
        let path = RigFile::beside(&model);
        file.save(&path).unwrap();
        let mut rig = AutoRig::open(&path, Kind::Biped).unwrap();
        rig.guess().unwrap();
        let mut bound = rig.bind(&|_| ()).unwrap();
        let count = |bones: &[Bone], side: &str| bones.iter().filter(|b| fingers::is_finger(&b.name, side)).count();
        assert_eq!((count(&bound.bones, "l"), count(&bound.bones, "r")), (15, 15));
        // The tips of the left hand stay with the palm while the rest of the fingers closes.
        let at = |name: &str| bound.bones.iter().position(|b| b.name == name).unwrap() as u16;
        let (palm, tips) = (at("hand_l"), DIGITS[1..5].iter().map(|d| at(&format!("{d}_03_l"))).collect::<Vec<_>>());
        for weights in bound.weights.iter_mut().flatten().filter(|w| tips.contains(&w[0].0)) {
            *weights = [(palm, 1.0), (0, 0.0), (0, 0.0), (0, 0.0)];
        }
        let (model, weights) = rig.patched(&bound);
        let layers = crate::layers(&rig.model, |_| false);
        let poses = self::poses(&rig.file, &model, &bound.bones, &weights, &bound.cut, &layers, None, &[]);
        drop((model, weights));
        bound.poses = poses;

        let marked = |given| {
            let mut hands = crate::fingers::Hands::default();
            hands.given = given;
            hands
        };
        // Whoever wrote the fingers has seen them.
        rig.keep_whole(&mut bound, &marked([true, false]), &layers, None);
        assert_eq!((count(&bound.bones, "l"), count(&bound.bones, "r")), (15, 15));
        rig.keep_whole(&mut bound, &marked([false, false]), &layers, None);
        assert_eq!((count(&bound.bones, "l"), count(&bound.bones, "r")), (0, 15));
        assert!(bound.regions.iter().any(|r| r.contains("found on hand_l tore the skin")), "{:?}", bound.regions);
        assert!(bound.poses.iter().all(|p| p.torn.is_empty()));
    }

    #[test]
    fn a_finger_that_rests_on_the_palm_does_not_go_into_it() {
        // A palm with its top at 0, and the tip of a finger that lies along it: eight points around
        // each of five places.
        let c = |x: i32, y: i32, z: i32| Vec3::new(x as f32 * 4.0, y as f32 * 2.0 - 2.0, z as f32 * 4.0);
        let sides = [
            [c(-1, 1, -1), c(-1, 1, 1), c(1, 1, 1), c(1, 1, -1)],
            [c(-1, -1, -1), c(1, -1, -1), c(1, -1, 1), c(-1, -1, 1)],
        ];
        let palm: Vec<[Vec3; 3]> = sides.iter().flat_map(|s| [[s[0], s[1], s[2]], [s[0], s[2], s[3]]]).collect();
        let radius = 0.5;
        let finger = |height: f32| -> Vec<Vec3> {
            (0..40)
                .map(|i| {
                    let around = (i % 8) as f32 * std::f32::consts::FRAC_PI_4;
                    Vec3::new((i / 8) as f32 * 0.4, height + around.sin() * radius, around.cos() * radius)
                })
                .collect()
        };
        let open = finger(3.0);
        let bone = (Vec3::new(0.0, 3.0, 0.0), Vec3::new(1.6, 3.0, 0.0));
        let goes_in = |height: f32| hidden(&open, &finger(height), &palm, &palm, bone);
        // On it, pressed into it by a third of its width, and half sunk.
        assert!(!goes_in(radius) && !goes_in(radius / 3.0) && !goes_in(0.0));
        // Under it.
        assert!(goes_in(-radius * 1.6));
    }
}

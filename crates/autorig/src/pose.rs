//! Test poses: they bend the new skeleton hard, to show where the skin is bound badly.

use std::collections::HashMap;

use glam::{Quat, Vec3};

use crate::bind::{Cut, Weights};
use crate::file::{Kind, RigFile};
use crate::joints::Bone;
use crate::model::Model;

/// An edge longer than this many times its length looks torn. Well bound people reach about 4 at the
/// neck and in the armpits, where nobody sees it, and skin without soft borders between bones 5 to 18.
const TORN: f32 = 5.0;

pub struct TestPose {
    pub name: &'static str,
    /// Points of every surface in this pose, in the order of the model.
    pub points: Vec<Vec<Vec3>>,
    pub torn: Vec<Torn>,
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

pub fn poses(file: &RigFile, model: &Model, bones: &[Bone], weights: &[Vec<Weights>], cut: &Cut) -> Vec<TestPose> {
    let mut named: Vec<(&'static str, Turns)> = match file.kind {
        Kind::Biped => biped(bones),
        Kind::Creature => creature(file, bones),
    };
    let swing = swing(file, bones);
    if !swing.is_empty() {
        named.push(("swing", swing));
    }
    named
        .into_iter()
        .map(|(name, turns)| {
            let points = skin(model, bones, weights, &turns);
            let torn = torn(model, bones, weights, &points, cut);
            TestPose { name, points, torn }
        })
        .collect()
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

fn skin(model: &Model, bones: &[Bone], weights: &[Vec<Weights>], turns: &Turns) -> Vec<Vec<Vec3>> {
    let mut placed: Vec<(Vec3, Quat)> = Vec::new();
    for (i, bone) in bones.iter().enumerate() {
        let own = turns.get(&i).copied().unwrap_or(Quat::IDENTITY);
        // Parents always come before their children.
        placed.push(match bone.parent {
            Some(p) => (placed[p].0 + placed[p].1 * (bone.at - bones[p].at), placed[p].1 * own),
            None => (bone.at, own),
        });
    }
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
    points
}

fn torn(model: &Model, bones: &[Bone], weights: &[Vec<Weights>], points: &[Vec<Vec3>], cut: &Cut) -> Vec<Torn> {
    let mut found: HashMap<u16, (usize, f32)> = HashMap::new();
    for (p, ((part, weights), moved)) in model.parts.iter().zip(weights).zip(points).enumerate() {
        let left_out = |t: &usize| cut.get(p).is_some_and(|c| c[*t]);
        for (_, t) in part.triangles.iter().enumerate().filter(|(i, _)| !left_out(i)) {
            for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                let (a, b) = (a as usize, b as usize);
                // Very short edges stretch many times without anyone seeing it.
                let before = part.points[a].distance(part.points[b]).max(model.height * 0.006);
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
        let hard = poses(&rig.file, &rig.model, &bound.bones, &hard, &Cut::new());
        assert_eq!((torn(&bound.poses), torn(&hard) > 5), (0, true));
    }
}

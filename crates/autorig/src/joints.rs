//! From places marked in the rig file to a skeleton in 3D.

use std::collections::{BTreeMap, HashMap};

use anyhow::{Result, bail};
use glam::Vec3;

use crate::file::{Joint, Kind, RigFile};
use crate::legs;
use crate::limbs::{self, Limb};
use crate::model::Model;
use crate::volume::Volume;

/// The places to mark on a two-legged body, with what the joint is.
pub const BIPED: [(&str, &str); 17] = [
    ("hips", "middle of the pelvis, a little above the legs"),
    ("chest", "middle of the ribcage, at the lower tips of the shoulder blades"),
    ("head", "base of the skull, where the head nods"),
    ("upper_arm_l", "shoulder"),
    ("lower_arm_l", "elbow"),
    ("hand_l", "wrist"),
    ("upper_leg_l", "hip joint, inside the body"),
    ("lower_leg_l", "knee"),
    ("foot_l", "ankle"),
    ("toes_l", "ball of the foot, where the toes bend"),
    ("upper_arm_r", "shoulder"),
    ("lower_arm_r", "elbow"),
    ("hand_r", "wrist"),
    ("upper_leg_r", "hip joint, inside the body"),
    ("lower_leg_r", "knee"),
    ("foot_r", "ankle"),
    ("toes_r", "ball of the foot"),
];

/// Bones of a two-legged result: Unreal's name, parent, and the mark they come from.
const BONES: [(&str, &str, &str); 23] = [
    ("root", "", ""),
    ("pelvis", "root", "hips"),
    ("spine_01", "pelvis", ""),
    ("spine_02", "spine_01", ""),
    ("spine_03", "spine_02", "chest"),
    ("neck_01", "spine_03", ""),
    ("head", "neck_01", "head"),
    ("clavicle_l", "spine_03", ""),
    ("upperarm_l", "clavicle_l", "upper_arm_l"),
    ("lowerarm_l", "upperarm_l", "lower_arm_l"),
    ("hand_l", "lowerarm_l", "hand_l"),
    ("clavicle_r", "spine_03", ""),
    ("upperarm_r", "clavicle_r", "upper_arm_r"),
    ("lowerarm_r", "upperarm_r", "lower_arm_r"),
    ("hand_r", "lowerarm_r", "hand_r"),
    ("thigh_l", "pelvis", "upper_leg_l"),
    ("calf_l", "thigh_l", "lower_leg_l"),
    ("foot_l", "calf_l", "foot_l"),
    ("ball_l", "foot_l", "toes_l"),
    ("thigh_r", "pelvis", "upper_leg_r"),
    ("calf_r", "thigh_r", "lower_leg_r"),
    ("foot_r", "calf_r", "foot_r"),
    ("ball_r", "foot_r", "toes_r"),
];

/// The marks that are joined by a line in pictures.
const LINKS: [(&str, &str); 16] = [
    ("hips", "chest"),
    ("chest", "head"),
    ("chest", "upper_arm_l"),
    ("upper_arm_l", "lower_arm_l"),
    ("lower_arm_l", "hand_l"),
    ("chest", "upper_arm_r"),
    ("upper_arm_r", "lower_arm_r"),
    ("lower_arm_r", "hand_r"),
    ("hips", "upper_leg_l"),
    ("upper_leg_l", "lower_leg_l"),
    ("lower_leg_l", "foot_l"),
    ("foot_l", "toes_l"),
    ("hips", "upper_leg_r"),
    ("upper_leg_r", "lower_leg_r"),
    ("lower_leg_r", "foot_r"),
    ("foot_r", "toes_r"),
];

/// A marked joint in 3D.
#[derive(Debug, Clone)]
pub struct Mark {
    pub name: String,
    pub parent: Option<String>,
    pub at: Vec3,
    /// Reasons to look at this joint again. Empty when nothing is wrong.
    pub doubts: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct Bone {
    pub name: String,
    pub parent: Option<usize>,
    pub at: Vec3,
    /// Lines inside the body that belong to this bone.
    pub lines: Vec<(Vec3, Vec3)>,
}

/// Name of the same thing on the other side: `leg_l` and `leg_r`, `leg_l_2` and `leg_r_2`.
fn mirrored(name: &str) -> Option<String> {
    let swap = |from: &str, to: &str| match name.strip_suffix(from) {
        Some(start) => Some(format!("{start}{to}")),
        None => name.contains(&format!("{from}_")).then(|| name.replacen(&format!("{from}_"), &format!("{to}_"), 1)),
    };
    swap("_l", "_r").or_else(|| swap("_r", "_l"))
}

fn is_left(name: &str) -> bool {
    name.ends_with("_l") || name.contains("_l_")
}

/// The joints of the file, with every `_r` that is missing taken from its `_l`.
fn complete(file: &RigFile) -> BTreeMap<String, Joint> {
    let mut joints = file.joints.clone();
    for (name, joint) in &file.joints {
        let Some(other) = is_left(name).then(|| mirrored(name)).flatten() else { continue };
        joints.entry(other).or_insert_with(|| Joint {
            left: -joint.left,
            parent: joint.parent.as_ref().map(|p| mirrored(p).unwrap_or(p.clone())),
            ..joint.clone()
        });
    }
    joints
}

/// Names of the joints that a two-legged body still needs.
pub fn missing(file: &RigFile) -> Vec<&'static str> {
    if file.kind == Kind::Creature {
        return Vec::new();
    }
    let joints = complete(file);
    BIPED.iter().map(|b| b.0).filter(|n| !joints.contains_key(*n)).collect()
}

/// Places the joints that the file marks, in 3D, and says which look wrong.
pub fn marks(file: &RigFile, model: &Model, volume: &Volume) -> Result<Vec<Mark>> {
    let joints = complete(file);
    if file.kind == Kind::Biped
        && let Some(name) = joints.keys().find(|n| !BIPED.iter().any(|b| b.0 == **n))
    {
        let known: Vec<&str> = BIPED.iter().map(|b| b.0).collect();
        bail!("unknown joint \"{name}\", a two-legged body has: {}", known.join(", "));
    }
    let mut marks = Vec::new();
    for (name, joint) in &joints {
        let mut doubts: Vec<String> = joint.doubt.iter().cloned().collect();
        let mut at = model.place(joint.left, joint.forward.unwrap_or(0.0), joint.up);
        // A front and a hind leg are on one line, so a joint with a depth belongs to the one it is in.
        let run = match joint.forward {
            Some(_) => volume.runs(at, 2).into_iter().find(|r| r.0 <= at.z && at.z <= r.1),
            None => thickest(volume, at, 2),
        };
        match (joint.forward, run) {
            (None, Some((from, to))) => at.z = (from + to) / 2.0,
            (None, None) => doubts.push("outside the body, seen from the front".into()),
            (Some(_), _) if !volume.is_solid(at) => doubts.push("outside the body".into()),
            (Some(_), Some((from, to))) => {
                // Compared with the thinnest side, because a long body is deep and a joint may be near its end.
                let across = (0..2).filter_map(|axis| thickest(volume, at, axis)).map(|r| r.1 - r.0);
                let thickness = across.fold(to - from, f32::min);
                if (at.z - from).min(to - at.z) < 0.15 * thickness {
                    doubts.push("close to the surface, seen from the side".into());
                }
            }
            _ => {}
        }
        let parent = match file.kind {
            Kind::Biped => LINKS.iter().find(|l| l.1 == name).map(|l| l.0.to_owned()),
            Kind::Creature => joint.parent.clone(),
        };
        marks.push(Mark { name: name.clone(), parent, at, doubts });
    }
    compare(&mut marks, file.kind, model.height);
    if file.kind == Kind::Biped {
        marks.sort_by_key(|m| BIPED.iter().position(|b| b.0 == m.name));
    }
    Ok(marks)
}

/// The longest solid stretch through a place: the body rather than a strap or a cape.
fn thickest(volume: &Volume, at: Vec3, axis: usize) -> Option<(f32, f32)> {
    volume.runs(at, axis).into_iter().max_by(|a, b| (a.1 - a.0).total_cmp(&(b.1 - b.0)))
}

/// Compares joints with their neighbours and with the other side.
fn compare(marks: &mut [Mark], kind: Kind, height: f32) {
    let at: HashMap<String, Vec3> = marks.iter().map(|m| (m.name.clone(), m.at)).collect();
    let length = |mark: &str, parent: &Option<String>| {
        Some(at.get(mark)?.distance(*at.get(parent.as_ref()?)?)).filter(|l| *l > 0.0)
    };
    for mark in marks.iter_mut() {
        let own = length(&mark.name, &mark.parent);
        if mark.parent.as_ref().is_some_and(|p| at.contains_key(p)) && own.is_none_or(|l| l < height * 0.004) {
            mark.doubts.push(format!("in the same place as {}", mark.parent.as_deref().unwrap_or_default()));
        }
        if let Some(other) = mirrored(&mark.name)
            && let (Some(own), Some(other)) =
                (own, length(&other, &mark.parent.as_ref().map(|p| mirrored(p).unwrap_or(p.clone()))))
            && (own / other).max(other / own) > 1.25
            && (own - other).abs() > height * 0.015
        {
            mark.doubts.push(format!("the bone to it is {:.0}% of the other side's", own / other * 100.0));
        }
        if kind == Kind::Biped {
            let above = |a: &str| at.get(a).is_some_and(|p| p.y <= mark.at.y);
            let order = match mark.name.as_str() {
                "lower_leg_l" => above("upper_leg_l"),
                "lower_leg_r" => above("upper_leg_r"),
                "foot_l" => above("lower_leg_l"),
                "foot_r" => above("lower_leg_r"),
                _ => false,
            };
            if order {
                mark.doubts.push("above the joint that it hangs from".into());
            }
            let side = mark.name.ends_with("_l") && mark.at.x < 0.0 || mark.name.ends_with("_r") && mark.at.x > 0.0;
            if side {
                mark.doubts.push("on the wrong side: _l is the character's own left".into());
            }
        }
    }
}

/// The skeleton of the result.
pub fn skeleton(file: &RigFile, marks: &[Mark], model: &Model, volume: &Volume) -> Result<Vec<Bone>> {
    let mut bones = match file.kind {
        Kind::Biped => biped(file, marks)?,
        Kind::Creature => creature(file, marks)?,
    };
    let children: Vec<Vec<Vec3>> =
        (0..bones.len()).map(|i| bones.iter().filter(|b| b.parent == Some(i)).map(|b| b.at).collect()).collect();
    let mut back = Vec::new();
    for i in 0..bones.len() {
        let at = bones[i].at;
        let parent = bones[i].parent.map(|p| bones[p].at);
        bones[i].lines = match children[i].as_slice() {
            // The root stands on the ground and moves the whole character. It holds no skin.
            _ if file.kind == Kind::Biped && i == 0 => Vec::new(),
            [] => vec![(at, tip(&bones[i].name, at, parent, model, volume))],
            children => children.iter().map(|c| (at, *c)).collect(),
        };
        if file.kind == Kind::Biped {
            match bones[i].name.as_str() {
                // The seat and the hem of a shirt hang between the legs and must not follow either of them.
                "pelvis" => {
                    let low = children[i].iter().map(|c| c.y).fold(at.y, f32::min) - model.height * 0.03;
                    bones[i].lines.push((at, at.with_y(low)));
                }
                // The heel and the sole are below the ankle, as near to the shin as to the foot.
                "foot_l" | "foot_r" => {
                    // The toes stay flat while the heel lifts, so all that is ahead of the ball has to be
                    // theirs, or it would dip into the ground. That moves their border a little back.
                    let Some(ball) = children[i].first().copied() else { continue };
                    let border = at.lerp(ball, 0.75);
                    bones[i].lines = vec![(at, border), (at, at.with_y(at.y * 0.15))];
                    if let Some(toes) = bones.iter().find(|b| b.parent == Some(i)) {
                        back.push((toes.name.clone(), border, ball));
                    }
                }
                _ => {}
            }
        }
    }
    for (toes, border, ball) in back {
        let bone = bones.iter_mut().find(|b| b.name == toes);
        bone.into_iter().for_each(|b| b.lines.extend([(border, ball), (ball, ball.with_y(ball.y * 0.3))]));
    }
    Ok(bones)
}

fn biped(file: &RigFile, marks: &[Mark]) -> Result<Vec<Bone>> {
    let missing = missing(file);
    if !missing.is_empty() {
        bail!("these joints are not marked yet: {}", missing.join(", "));
    }
    let of = |name: &str| marks.iter().find(|m| m.name == name).map(|m| m.at).unwrap_or_default();
    let (hips, chest, head) = (of("hips"), of("chest"), of("head"));
    let shoulders = (of("upper_arm_l") + of("upper_arm_r")) / 2.0;
    // The neck starts at the level of the shoulders, but always between the chest and the head.
    let neck = ((shoulders.y - chest.y) / (head.y - chest.y).max(1e-6)).clamp(0.35, 0.75);
    let neck = chest.lerp(head, neck);
    let mut bones: Vec<Bone> = Vec::new();
    for (name, parent, mark) in BONES {
        let at = match name {
            "root" => Vec3::new(hips.x, 0.0, hips.z),
            "spine_01" => hips.lerp(chest, 0.3),
            "spine_02" => hips.lerp(chest, 0.65),
            "neck_01" => neck,
            "clavicle_l" => neck.lerp(of("upper_arm_l"), 0.2),
            "clavicle_r" => neck.lerp(of("upper_arm_r"), 0.2),
            _ => of(mark),
        };
        let parent = bones.iter().position(|b| b.name == parent);
        bones.push(Bone { name: name.into(), parent, at, lines: Vec::new() });
    }
    Ok(bones)
}

fn creature(file: &RigFile, marks: &[Mark]) -> Result<Vec<Bone>> {
    if marks.is_empty() {
        bail!("no joints are marked yet");
    }
    let mut bones: Vec<Bone> = Vec::new();
    let mut waiting: Vec<&Mark> = marks.iter().collect();
    while !waiting.is_empty() {
        let before = waiting.len();
        waiting.retain(|m| {
            let parent = m.parent.as_ref().map(|p| bones.iter().position(|b| b.name == *p));
            if parent == Some(None) {
                return true;
            }
            bones.push(Bone { name: m.name.clone(), parent: parent.flatten(), at: m.at, lines: Vec::new() });
            false
        });
        if waiting.len() == before {
            let first = waiting[0];
            bail!("joint {} hangs from {}, which does not lead to a root", first.name, first.parent.as_ref().unwrap());
        }
    }
    let roots: Vec<&str> = bones.iter().filter(|b| b.parent.is_none()).map(|b| b.name.as_str()).collect();
    if roots.len() > 1 {
        bail!("only one joint may have no parent, but these have none: {}", roots.join(", "));
    }
    for part in &file.parts {
        if let Some(name) = part.bones.iter().chain(&part.toes).find(|n| !bones.iter().any(|b| b.name == **n)) {
            bail!("part {} names the joint {name}, which is not marked", part.name);
        }
    }
    Ok(bones)
}

/// Where the last bone of a limb ends: just inside the surface.
fn tip(name: &str, at: Vec3, parent: Option<Vec3>, model: &Model, volume: &Volume) -> Vec3 {
    let mut along = (at - parent.unwrap_or(at)).normalize_or(Vec3::Y);
    if name == "head" {
        along = Vec3::Y;
    } else if name.starts_with("ball") {
        along = Vec3::new(along.x, 0.0, along.z).normalize_or(Vec3::Z);
    }
    let step = volume.cell * 0.5;
    let mut end = at;
    let mut gap = 0.0;
    // Fingers leave small gaps, which do not end a hand.
    while gap < model.height * 0.015 {
        let next = end + along * (step + gap);
        if volume.is_solid(next) {
            end = next;
            gap = 0.0;
        } else {
            gap += step;
        }
    }
    let inside = at.lerp(end, 0.9);
    if inside.distance(at) < step { at + along * model.height * 0.02 } else { inside }
}

/// A first guess for a two-legged body. It is meant to be looked at and corrected, not trusted.
pub fn guess(model: &Model, volume: &Volume) -> BTreeMap<String, Joint> {
    let h = model.height;
    let depth = limbs::depth(volume);
    let limbs = limbs::limbs(volume, &depth);
    let shape = Slices::new(volume, &depth, h);
    let arms = arms(&limbs, &shape);
    let found = arms.iter().flatten().count() > 0;
    let shoulders: Vec<f32> = arms.iter().flatten().map(|a| a[0].y).collect();
    let shoulder = match shoulders.as_slice() {
        [] => h * USUAL_SHOULDER,
        list => list.iter().sum::<f32>() / list.len() as f32,
    };
    let crotch = shape.crotch(shoulder);
    // A big head on a short body also has short legs.
    let stout = ((0.72 - shoulder / h) / 0.27).clamp(0.0, 1.0);
    let usual = shoulder * (0.6 - 0.27 * stout);
    let hidden = crotch.is_none_or(|c| c < usual - shoulder * 0.12);
    let crotch = crotch.filter(|_| !hidden).unwrap_or(usual);
    let hip = crotch + shoulder * (0.06 + 0.07 * stout);
    let legs = legs::legs(volume, &depth, h, crotch * 0.93);
    // The middle of the trunk from front to back: where the arms begin, or else above the legs.
    let thighs: Vec<f32> = legs.iter().flatten().filter_map(|l| Some(l.at(crotch * 0.9, h * 0.02)?.z)).collect();
    let depths: Vec<f32> = arms.iter().flatten().map(|a| a[0].z).collect();
    let mean = |list: &[f32]| (!list.is_empty()).then(|| list.iter().sum::<f32>() / list.len() as f32);
    let middle = mean(&depths);
    let trunk = middle.or_else(|| mean(&thighs));
    let neck = shape.neck(shoulder, middle);
    let head = neck.map_or(shoulder + (h - shoulder) * 0.35, |n| n.y + h * 0.015);
    let head = Vec3::new(0.0, head.max(shoulder + (h - shoulder) * 0.1), neck.unwrap_or_default().z);
    let hips = hip + shoulder * 0.035;

    let mut out: BTreeMap<String, Joint> = BTreeMap::new();
    let round = |v: f32| (f64::from(v / h) * 1000.0).round() / 10.0;
    let mut put = |name: String, at: Vec3, deep: bool, doubt: Option<&str>| {
        let forward = deep.then(|| round(at.z));
        let doubt = doubt.map(String::from);
        out.insert(name, Joint { left: round(at.x), up: round(at.y), forward, doubt, ..Joint::default() });
    };
    let covered = hidden.then_some("the legs are hidden here, so this is only where they usually are");
    put("hips".into(), Vec3::Y * hips, false, covered);
    let chest = shoulder - (shoulder - hips) * 0.3;
    put("chest".into(), Vec3::Y * chest, false, None);
    let unsure = neck.is_none().then_some("no neck was found, so this is only where it usually is");
    put("head".into(), head, neck.is_some(), unsure);
    for (suffix, side, arm, leg) in [("l", 1.0f32, arms[0], 0), ("r", -1.0, arms[1], 1)] {
        let leg = legs.as_ref().map(|l| &l[leg]);
        let ankle = (shape.ankle(side, hip) + h * 0.01).clamp(hip * (0.085 + 0.18 * stout), hip * (0.2 + 0.1 * stout));
        let knee = ankle + (hip - ankle) * 0.51;
        let on_leg = |y: f32| leg.and_then(|l| l.at(y, h * 0.015));
        // Without a leg to follow, the thickest thing on this side stands for it.
        let seen = |y: f32| shape.leg(y, side);
        let ankle_x = on_leg(ankle * 1.3).map(|p| p.x).or_else(|| seen(ankle * 1.4)).unwrap_or(side * h * 0.06);
        let thigh = on_leg(crotch * 0.9).filter(|_| !hidden);
        let hip_x = thigh.map(|p| p.x).or_else(|| seen(crotch * 0.93)).unwrap_or(ankle_x) * 0.95;
        let shin = on_leg(knee).filter(|_| !hidden);
        let knee_x = match shin {
            Some(p) => p.x,
            None if hidden => (hip_x + ankle_x) / 2.0,
            None => seen(knee).unwrap_or(ankle_x),
        };
        let hip_at = Vec3::new(hip_x, hip, thigh.map_or(0.0, |p| p.z));
        put(format!("upper_leg_{suffix}"), hip_at, thigh.is_some(), covered);
        let knee_at = Vec3::new(knee_x, knee, shin.map_or(0.0, |p| p.z));
        put(format!("lower_leg_{suffix}"), knee_at, shin.is_some(), covered);
        // At the ankle the foot already begins, so its middle lies in front of the shin that stands on it.
        let depth = |up: f32| {
            let near = on_leg(up).map(|p| p.z);
            let at = Vec3::new(ankle_x, up, 0.0);
            let runs = volume.runs(at, 2);
            let off = |r: &(f32, f32), z: f32| (r.0 - z).max(z - r.1).max(0.0);
            let own = match near {
                Some(z) => runs.into_iter().min_by(|a, b| off(a, z).total_cmp(&off(b, z))),
                None => thickest(volume, at, 2),
            };
            own.map(|(back, front)| (back + front) / 2.0)
        };
        let back = [ankle, ankle * 1.3, ankle * 1.6].into_iter().filter_map(depth).min_by(f32::total_cmp);
        put(format!("foot_{suffix}"), Vec3::new(ankle_x, ankle, back.unwrap_or_default()), back.is_some(), None);
        let (toes_x, ball) = match leg.and_then(|l| l.ball(volume.cell)) {
            Some(ball) => (ball.x, Some(ball.y)),
            None => {
                let x = seen(h * 0.015).unwrap_or(ankle_x);
                let sole = thickest(volume, Vec3::new(x, h * 0.015, 0.0), 2);
                (x, sole.map(|(heel, toe)| heel + (toe - heel) * 0.68))
            }
        };
        let toes = Vec3::new(toes_x, h * 0.015, ball.unwrap_or_default());
        put(format!("toes_{suffix}"), toes, ball.is_some(), None);

        // Where the arm cannot be told, it hangs a little away from the body, the same on both sides.
        let usual = [(0.09, 0.0), (0.16, -0.12), (0.23, -0.23)]
            .map(|(x, y)| Vec3::new(x * h * side, shoulder + y * h, trunk.unwrap_or_default()));
        let unsure = arm.is_none().then_some(match found {
            true => "no arm was found on this side, so this is only a place to start from",
            false => "the arms could not be told from what is around them, so this is only a place to start from",
        });
        for (name, at) in ["upper_arm", "lower_arm", "hand"].iter().zip(arm.unwrap_or(usual)) {
            put(format!("{name}_{suffix}"), at, arm.is_some() || trunk.is_some(), unsure);
        }
    }
    out
}

/// How high the shoulders of most bodies are, in shares of the height.
const USUAL_SHOULDER: f32 = 0.78;

/// Whether a shoulder can be at this place. Above this there is only the head, and a shoulder
/// that is hardly higher than the legs part is a lock of hair or the tip of a sleeve.
fn can_be_a_shoulder(at: Vec3, crotch: Option<f32>, height: f32) -> bool {
    at.y < height * 0.86 && crotch.is_none_or(|c| at.y > c * 1.3) && at.x.abs() < height * 0.22
}

/// Whether two arms can belong to one body. A body may be posed, but its shoulders stay a pair.
fn pair(left: &Arm, right: &Arm, height: f32) -> bool {
    let (l, r) = (left[0], right[0]);
    (l.y - r.y).abs() < height * 0.08 && (l.x + r.x).abs() < height * 0.08 && (l.z - r.z).abs() < height * 0.1
}

/// Shoulder, elbow and wrist.
type Arm = [Vec3; 3];

/// The two limbs that are most like arms, and like each other.
fn arms(limbs: &[Limb], shape: &Slices) -> [Option<Arm>; 2] {
    let h = shape.height;
    let across = Vec3::new(-1.0, 1.0, 1.0);
    let crotch = shape.crotch(h * USUAL_SHOULDER);
    let mut found: Vec<(f32, Arm, f32)> = Vec::new();
    for side in [1.0, -1.0] {
        let own = (0..limbs.len()).flat_map(|i| arm(limbs, i, side, h));
        let own = own.filter(|(_, arm)| can_be_a_shoulder(arm[0], crotch, h));
        found.extend(own.map(|(score, arm)| (score, arm, side)));
    }
    let unlike = |a: &Arm, b: &Arm| (0..3).map(|i| a[i].distance(b[i] * across)).sum::<f32>() / h;
    let mut best: Option<(f32, Arm, Arm)> = None;
    let mut offer = |score: f32, left: Arm, right: Arm| {
        if best.is_none_or(|b| score > b.0) {
            best = Some((score, left, right));
        }
    };
    for (score, arm, side) in &found {
        for (other_score, other, _) in found.iter().filter(|f| *side > 0.0 && f.2 < 0.0) {
            if pair(arm, other, h) {
                offer((score + other_score) / (1.0 + 30.0 * unlike(arm, other)), *arm, *other);
            }
        }
        // Something may hide the other arm. It is there if the body is.
        let other = arm.map(|p| p * across);
        if other[1..].iter().all(|p| shape.volume.is_solid(*p)) {
            let [left, right] = if *side > 0.0 { [*arm, other] } else { [other, *arm] };
            offer(*score, left, right);
        }
    }
    match best {
        Some((_, left, right)) => [Some(left), Some(right)],
        // Two arms that do not fit together are not to be trusted, one alone may well be one.
        None => {
            let [left, right] = [1.0, -1.0].map(|side| {
                let own = found.iter().filter(|f| f.2 == side);
                own.max_by(|a, b| a.0.total_cmp(&b.0)).map(|f| f.1)
            });
            match (left, right) {
                (Some(_), Some(_)) => [None, None],
                one => one.into(),
            }
        }
    }
}

/// The arms that a limb may be, one for every place where it could meet the trunk, and how likely they are.
fn arm(limbs: &[Limb], limb: usize, side: f32, h: f32) -> Vec<(f32, Arm)> {
    let tip = limbs[limb].tip();
    if tip.x * side < h * 0.05 || tip.y < h * 0.12 {
        return Vec::new();
    }
    let way = limbs::inwards(limbs, limb);
    let mut arc = vec![0.0];
    way.windows(2).for_each(|w| arc.push(arc[arc.len() - 1] + w[0].0.distance(w[1].0)));
    let median = |from: f32, to: f32| {
        let own = way.iter().zip(&arc).filter(|(_, a)| (from..=to).contains(*a));
        let mut own: Vec<f32> = own.map(|(w, _)| w.1).collect();
        own.sort_by(f32::total_cmp);
        own.get(own.len() / 2).copied()
    };
    // An arm grows where it meets the trunk, more than a forearm grows above the wrist.
    let part = h * 0.03;
    let growth = |i: usize| {
        let before = median(arc[i] - part * 3.0, arc[i] - part)?;
        Some(median(arc[i] + part, arc[i] + part * 2.5)? / before)
    };
    let place = |end: f32, share: f32| way[arc.iter().position(|a| *a >= end * (1.0 - share)).unwrap_or(0)].0;
    let joints = |end: f32| [place(end, 0.0), place(end, 0.35), place(end, 0.715)];
    // Long and round. The rim of a hat or a strand of hair is long and thin.
    let likely = |end: f32| {
        let own = way.iter().zip(&arc).filter(|(_, a)| (end * 0.1..end * 0.9).contains(*a));
        let mut own: Vec<f32> = own.map(|(w, _)| w.1).collect();
        own.sort_by(f32::total_cmp);
        end * own.get(own.len() / 4).copied().unwrap_or_default().powi(2)
    };
    let growths: Vec<f32> = (0..way.len()).map(|i| growth(i).unwrap_or(0.0)).collect();
    let mut found = Vec::new();
    for (i, most) in growths.iter().enumerate() {
        let near = |j: &usize| (arc[*j] - arc[i]).abs() < part * 1.5;
        if *most < 1.2 || (0..way.len()).filter(near).any(|j| growths[j] > *most) {
            continue;
        }
        let start = (0..=i).rev().take_while(|j| growths[*j] >= most * 0.9).last().unwrap_or(i);
        let end = arc[start];
        let Some(thick) = median(end * 0.3, end * 0.8).filter(|_| end > h * 0.15) else { continue };
        // Farther in is the spine, not a shoulder.
        if way[start].0.x * side < (thick * 1.5).max(h * 0.045) {
            continue;
        }
        found.push((likely(end) * (most - 1.0).min(0.6), joints(end)));
    }
    // A stout arm is as thick as the trunk is deep, and does not grow at all.
    if let Some(thick) = median(0.0, h * 0.2)
        && let Some(i) = way.iter().position(|w| w.0.x * side < (thick * 1.8).max(h * 0.07))
        && arc[i] > h * 0.15
    {
        found.push((likely(arc[i]) * 0.15, joints(arc[i])));
    }
    found
}

/// The body cut into slices from the feet to the head.
struct Slices<'a> {
    volume: &'a Volume,
    depth: &'a [f32],
    height: f32,
}

impl<'a> Slices<'a> {
    fn new(volume: &'a Volume, depth: &'a [f32], height: f32) -> Self {
        Self { volume, depth, height }
    }

    fn levels(&self) -> impl DoubleEndedIterator<Item = f32> {
        let step = self.volume.cell;
        (0..(self.height / step) as usize).map(move |i| (i as f32 + 0.5) * step)
    }

    /// How much is solid from the front to the back, at a place seen from the front.
    fn thick(&self, x: f32, y: f32) -> f32 {
        self.volume.runs(Vec3::new(x, y, 0.0), 2).iter().map(|r| r.1 - r.0).sum()
    }

    /// The middle of the leg on one side at a height, seen from the front.
    fn leg(&self, y: f32, side: f32) -> Option<f32> {
        let cell = self.volume.cell;
        let columns: Vec<f32> =
            (0..(self.height * 0.25 / cell) as usize).map(|i| self.thick((i as f32 + 0.5) * cell * side, y)).collect();
        let thickest = (0..columns.len()).max_by(|a, b| columns[*a].total_cmp(&columns[*b]))?;
        let own = |i: &usize| columns[*i] > columns[thickest] * 0.4;
        let from = (0..=thickest).rev().take_while(own).last()?;
        let to = (thickest..columns.len()).take_while(own).last()?;
        Some((from + to + 1) as f32 / 2.0 * cell * side)
    }

    /// Where the legs part. Thighs that touch are still much thinner between them than in the middle of each.
    fn crotch(&self, shoulder: f32) -> Option<f32> {
        let cell = self.volume.cell;
        let parted = |y: f32| {
            let most = |from: f32, to: f32| {
                let steps = ((to - from) / cell).ceil() as usize;
                (0..=steps).map(|i| self.thick(from + (to - from) * i as f32 / steps as f32, y)).fold(0.0, f32::max)
            };
            let middle = (-2..=2).map(|i| self.thick(i as f32 * cell, y)).fold(f32::INFINITY, f32::min);
            let reach = self.height * 0.15;
            middle < 0.6 * most(cell, reach).min(most(-reach, -cell))
        };
        self.levels().filter(|y| *y < shoulder * 0.75).rfind(|y| parted(*y))
    }

    /// The thinnest place between the shoulders and something thicker above.
    fn neck(&self, shoulder: f32, middle: Option<f32>) -> Option<Vec3> {
        let volume = self.volume;
        // The largest ball at a height does not see a collar, and above the shoulders it is not in the hair behind.
        let near = |z: f32| middle.is_none_or(|m| (z - m).abs() < self.height * 0.06);
        let ball = |y: f32| {
            let reach = (self.height * 0.05 / volume.cell) as i32;
            let start = |i: i32| volume.cube(Vec3::new(i as f32 * volume.cell, y, volume.origin.z));
            let slice =
                (-reach..=reach).filter_map(start).flat_map(|[x, y, _]| (0..volume.size[2]).map(move |z| [x, y, z]));
            let size = |c: &[usize; 3]| self.depth[volume.index(*c)];
            let slice = slice.filter(|c| near(volume.center(*c).z));
            slice.max_by(|a, b| size(a).total_cmp(&size(b))).map(|c| (volume.center(c), size(&c)))
        };
        let high = shoulder + (self.height - shoulder) * 0.6;
        let mut most = 0f32;
        let mut best: Option<(Vec3, f32)> = None;
        for (at, size) in self.levels().rev().take_while(|y| *y > shoulder).filter_map(ball) {
            if at.y < high && size < most * 0.9 && best.is_none_or(|b| size < b.1) {
                best = Some((at, size));
            }
            most = most.max(size);
        }
        best.map(|b| b.0)
    }

    /// Where the shin meets the foot: below it the body is longer from the heel to the toes.
    fn ankle(&self, side: f32, hip: f32) -> f32 {
        let long = |y: f32| {
            let cell = self.volume.cell;
            let steps = (self.height * 0.2 / cell) as usize;
            (1..steps)
                .filter_map(|i| {
                    let runs = self.volume.runs(Vec3::new(i as f32 * cell * side, y, 0.0), 2);
                    Some(runs.last()?.1 - runs.first()?.0)
                })
                .fold(0.0, f32::max)
        };
        let mut shin: Vec<f32> = self.levels().filter(|y| (hip * 0.2..hip * 0.4).contains(y)).map(long).collect();
        shin.sort_by(f32::total_cmp);
        let shin = shin.get(shin.len() / 2).copied().unwrap_or_default();
        self.levels().filter(|y| *y < hip * 0.25).rfind(|y| long(*y) > shin * 1.25).unwrap_or(hip * 0.05)
    }
}

/// True when the feet point backwards, so `facing` is probably wrong.
pub fn looks_away(marks: &[Mark], volume: &Volume) -> bool {
    let of = |name: &str| marks.iter().find(|m| m.name == name).map(|m| m.at);
    let mut sum = 0.0;
    for (foot, toes) in [("foot_l", "toes_l"), ("foot_r", "toes_r")] {
        let (Some(ankle), Some(toes)) = (of(foot), of(toes)) else { return false };
        let shin = thickest(volume, ankle + Vec3::Y * ankle.y * 0.4, 2);
        let sole = thickest(volume, Vec3::new(toes.x, toes.y, 0.0), 2);
        let (Some(shin), Some(sole)) = (shin, sole) else { return false };
        // How much farther the sole goes in front of the shin than behind it.
        sum += (sole.1 - shin.1) - (shin.0 - sole.0);
    }
    sum < -volume.cell * 4.0
}

/// Pairs of joints to join by a line in a picture.
pub fn links(marks: &[Mark]) -> Vec<(Vec3, Vec3)> {
    let of = |name: &str| marks.iter().find(|m| m.name == name).map(|m| m.at);
    marks.iter().filter_map(|m| Some((of(m.parent.as_deref()?)?, m.at))).collect()
}

/// Name in the result of a joint of the rig file.
pub fn result_name<'a>(file: &RigFile, joint: &'a str) -> &'a str {
    match file.kind {
        Kind::Biped => BONES.iter().find(|b| b.2 == joint).map_or(joint, |b| b.0),
        Kind::Creature => joint,
    }
}

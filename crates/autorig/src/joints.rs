//! From places marked in the rig file to a skeleton in 3D.

use std::collections::{BTreeMap, HashMap};

use anyhow::{Result, bail};
use glam::Vec3;

use crate::file::{Joint, Kind, RigFile};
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
    let (mut back, mut lower) = (Vec::new(), Vec::new());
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
                    // A belt or a hem lies beside the hip sockets, so the legs begin a little below them.
                    let is_thigh = |b: &usize| bones[*b].name.starts_with("thigh");
                    let thighs: Vec<usize> = (0..bones.len()).filter(is_thigh).collect();
                    for thigh in thighs {
                        let Some(knee) = children[thigh].first() else { continue };
                        let socket = bones[thigh].at;
                        let border = socket.lerp(*knee, 0.12);
                        bones[i].lines.push((socket, border));
                        lower.push((thigh, vec![(border, *knee)]));
                    }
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
    for (thigh, lines) in lower {
        bones[thigh].lines = lines;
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

/// A first guess for a two-legged body with its arms away from it. It is meant
/// to be looked at and corrected, not trusted.
pub fn guess(model: &Model, volume: &Volume) -> BTreeMap<String, Joint> {
    let h = model.height;
    let shape = Silhouette::new(volume);
    let central = |y: f32| shape.across(y).into_iter().find(|r| r.0 <= 0.0 && r.1 >= 0.0);
    let wide = |y: f32| central(y).map_or(0.0, |r| r.1 - r.0);
    let heights: Vec<f32> = (1..=100).map(|i| h * i as f32 / 100.0).collect();

    // Between the legs nothing is in the middle.
    let crotch = heights.iter().rfind(|y| **y < h * 0.6 && central(**y).is_none()).copied();
    let crotch = crotch.filter(|y| *y > h * 0.05).map_or(h * 0.46, |y| y + h * 0.005);
    // The farthest place on each side is a hand.
    let hand = |side: f32| {
        let far = |y: f32| shape.across(y).into_iter().map(|r| if side > 0.0 { r.1 } else { -r.0 }).fold(0.0, f32::max);
        heights.iter().filter(|y| **y > crotch * 0.6).map(|y| (far(*y), *y)).max_by(|a, b| a.0.total_cmp(&b.0)).unwrap()
    };
    let hands = [hand(1.0), hand(-1.0)];
    // The neck is the narrowest place with something wider above it.
    let low = crotch + (h - crotch) * 0.4;
    let level = hands[0].1.max(hands[1].1);
    let mut above = 0f32;
    let mut neck = None;
    for y in heights.iter().rev().filter(|y| **y > low) {
        let width = wide(*y);
        if width < above * 0.9 && neck.is_none_or(|(w, _)| width < w) {
            neck = Some((width, *y));
        }
        above = above.max(width);
        // Level arms make everything below them look wide.
        if *y < level && width > h * 0.5 {
            break;
        }
    }
    let neck = neck.map_or(crotch + (h - crotch) * 0.75, |n| n.1);
    let trunk = neck - crotch;

    let mut out: BTreeMap<String, Joint> = BTreeMap::new();
    let round = |v: f32| (f64::from(v / h) * 1000.0).round() / 10.0;
    let mut put = |name: String, x: f32, y: f32, z: Option<f32>| {
        out.insert(name, Joint { left: round(x), up: round(y), forward: z.map(round), ..Joint::default() });
    };
    let hips = crotch + trunk * 0.27;
    put("hips".into(), 0.0, hips, None);
    put("chest".into(), 0.0, hips + (neck - hips) * 0.58, None);
    put("head".into(), 0.0, neck + h * 0.01, None);
    for (suffix, side, (far, far_y)) in [("l", 1.0f32, hands[0]), ("r", -1.0, hands[1])] {
        let leg = |y: f32| {
            let runs = shape.across(y);
            let own = runs.iter().filter(|r| (r.0 + r.1) * side > 0.0 && r.0 * r.1 >= 0.0);
            own.max_by(|a, b| (a.1 - a.0).total_cmp(&(b.1 - b.0))).map(|r| (r.0 + r.1) / 2.0)
        };
        let ankle = (h * 0.06).min(crotch * 0.4);
        let ankle_x = leg(ankle * 1.4).unwrap_or(side * h * 0.06);
        let hip = (leg(crotch * 0.93).unwrap_or(ankle_x) * 0.9, crotch + trunk * 0.19);
        let knee = ankle + (hip.1 - ankle) * 0.51;
        put(format!("upper_leg_{suffix}"), hip.0, hip.1, None);
        put(format!("lower_leg_{suffix}"), leg(knee).unwrap_or((hip.0 + ankle_x) / 2.0), knee, None);
        put(format!("foot_{suffix}"), ankle_x, ankle, None);
        let toes = Vec3::new(leg(h * 0.015).unwrap_or(ankle_x), h * 0.015, 0.0);
        let ball = thickest(volume, toes, 2).map(|(heel, toe)| heel + (toe - heel) * 0.68);
        put(format!("toes_{suffix}"), toes.x, toes.y, ball);

        // The arm is thin until it meets the torso.
        let arm = |x: f32, near: f32| {
            let away = |r: &(f32, f32)| (r.0 - near).max(near - r.1).max(0.0);
            shape.upright(x * side).into_iter().min_by(|a, b| away(a).total_cmp(&away(b)))
        };
        let steps: Vec<f32> = (0..60).map(|i| far * (1.0 - i as f32 / 60.0)).collect();
        let mut path: Vec<(f32, f32)> = Vec::new();
        let mut thick: Vec<f32> = Vec::new();
        for x in steps {
            let near = path.last().map_or(far_y, |p| p.1);
            let Some(run) = arm(x, near) else { continue };
            let width = run.1 - run.0;
            let mut sorted = thick.clone();
            sorted.sort_by(f32::total_cmp);
            // Compared with the body too, because fingers are thinner than the arm.
            if path.len() > 6 && width > trunk * 0.33 && width > sorted[sorted.len() / 2] * 1.3 {
                break;
            }
            path.push((x, (run.0 + run.1) / 2.0));
            thick.push(width);
        }
        let inner = path.last().map_or(h * 0.1, |p| p.0);
        // The last steps already lean towards the torso.
        let shoulder = path.len().checked_sub(4).map_or((h * 0.1, neck - trunk * 0.13), |i| path[i]);
        let shoulder = (inner * 0.92, shoulder.1.min(neck));
        let length = far - shoulder.0;
        let at = |t: f32| {
            let x = shoulder.0 + length * t;
            let nearest = path.iter().min_by(|a, b| (a.0 - x).abs().total_cmp(&(b.0 - x).abs()));
            (x * side, nearest.map_or(shoulder.1, |p| p.1))
        };
        let (elbow, wrist) = (at(0.38), at(0.74));
        put(format!("upper_arm_{suffix}"), shoulder.0 * side, shoulder.1, None);
        put(format!("lower_arm_{suffix}"), elbow.0, elbow.1, None);
        put(format!("hand_{suffix}"), wrist.0, wrist.1, None);
    }
    out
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

/// The body from the front. Thin things, such as a cape or a held blade, are left out.
struct Silhouette<'a> {
    volume: &'a Volume,
    filled: Vec<bool>,
}

impl<'a> Silhouette<'a> {
    fn new(volume: &'a Volume) -> Self {
        let [width, height, depth] = volume.size;
        let filled = (0..width * height)
            .map(|i| (0..depth).filter(|z| volume.solid[volume.index([i % width, i / width, *z])]).count() >= 4)
            .collect();
        Self { volume, filled }
    }

    /// Solid stretches at a height, from right to left.
    fn across(&self, y: f32) -> Vec<(f32, f32)> {
        self.runs(0, 1, y)
    }

    /// Solid stretches at a distance from the middle, upwards.
    fn upright(&self, x: f32) -> Vec<(f32, f32)> {
        self.runs(1, 0, x)
    }

    fn runs(&self, along: usize, fixed: usize, at: f32) -> Vec<(f32, f32)> {
        let Volume { origin, cell, size, .. } = self.volume;
        let line = ((at - origin[fixed]) / cell).floor();
        if line < 0.0 || line as usize >= size[fixed] {
            return Vec::new();
        }
        let mut runs: Vec<(f32, f32)> = Vec::new();
        let mut open = false;
        for i in 0..size[along] {
            let (x, y) = if along == 0 { (i, line as usize) } else { (line as usize, i) };
            let solid = self.filled[y * size[0] + x];
            let from = origin[along] + i as f32 * cell;
            match (solid, open) {
                (true, false) => runs.push((from, from + cell)),
                (true, true) => runs.last_mut().unwrap().1 = from + cell,
                _ => {}
            }
            open = solid;
        }
        runs
    }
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

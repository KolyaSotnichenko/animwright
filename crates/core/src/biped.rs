//! Bodies with two legs and two arms: how their bones are found, posed and solved.

use std::collections::{BTreeMap, HashMap};

use glam::{DMat3, DVec3};

use crate::clip::Channel;
use crate::math::{authored, frame, swing, turn, two_bone};
use crate::rig::{Bone, Foot, Rig, RigBone, Side};
use crate::skeleton::{Joints, nearest_axis};
use crate::solve::{Frame, Placed};
use crate::{Error, Result};

/// Everything a pose can set. Directions and offsets are `[left, forward, up]`,
/// turns are `[pitch forward, yaw left, roll left]` in degrees.
const CHANNELS: &[(&str, &[f64])] = &[
    // Offset of the hips from the rest pose, in model units.
    ("hips", &[0.0, 0.0, 0.0]),
    ("hips_turn", &[0.0, 0.0, 0.0]),
    ("spine", &[0.0, 0.0, 0.0]),
    ("chest", &[0.0, 0.0, 0.0]),
    ("head", &[0.0, 0.0, 0.0]),
    // Direction from shoulder to wrist, relative to the chest.
    ("arm_r", &[-0.45, 0.1, -1.0]),
    ("arm_l", &[0.45, 0.1, -1.0]),
    // Arm extension: 1 is fully straight.
    ("reach_r", &[0.93]),
    ("reach_l", &[0.93]),
    // Where the elbow points while the arm hangs down.
    ("elbow_r", &[-0.5, -1.0, -0.3]),
    ("elbow_l", &[0.5, -1.0, -0.3]),
    // Direction of the weapon, relative to the chest.
    ("weapon", &[-0.1, 1.0, 0.1]),
    ("hand_l", &[0.0, 0.0, 0.0]),
    // Offset of the foot from its rest place on the ground.
    ("foot_r", &[0.0, 0.0, 0.0]),
    ("foot_l", &[0.0, 0.0, 0.0]),
    // [heel lift (negative lifts the toes), yaw left] in degrees.
    ("foot_r_turn", &[0.0, 0.0]),
    ("foot_l_turn", &[0.0, 0.0]),
    ("knee_r", &[-0.15, 1.0, 0.0]),
    ("knee_l", &[0.15, 1.0, 0.0]),
];

pub(crate) fn channels() -> Vec<Channel> {
    let parts = |name: &str| -> &[&'static str] {
        match name {
            "foot_r_turn" | "foot_l_turn" => &["pitch", "yaw"],
            "hips_turn" | "spine" | "chest" | "head" | "hand_l" => &["pitch", "yaw", "roll"],
            "reach_r" | "reach_l" => &[],
            _ => &["left", "forward", "up"],
        }
    };
    let row = |name: &str| match name {
        "weapon" => Some("weapon".to_owned()),
        "hand_l" => Some("arm_l".to_owned()),
        _ => {
            let (part, side) = name.trim_end_matches("_turn").rsplit_once('_')?;
            match part {
                "arm" | "reach" | "elbow" => Some(format!("arm_{side}")),
                "foot" | "knee" => Some(format!("foot_{side}")),
                _ => None,
            }
        }
    };
    let channel = |(name, default): &(&str, &[f64])| Channel {
        name: (*name).to_owned(),
        default: default.to_vec(),
        parts: parts(name).to_vec(),
        row: row(name),
    };
    CHANNELS.iter().map(channel).collect()
}

pub(crate) fn bones(names: &HashMap<Bone, String>) -> Vec<RigBone> {
    let bone = |bone: Bone| RigBone { bone, name: bone.name(), node: names.get(&bone).cloned(), parent: parent(bone) };
    Bone::biped().into_iter().map(bone).collect()
}

pub(crate) fn feet(joints: &HashMap<Bone, DVec3>) -> Vec<Foot> {
    let foot = |side: Side| Foot {
        name: format!("foot_{}", side.suffix()),
        bone: Bone::Toes(side),
        sole: joints[&Bone::Toes(side)],
    };
    Side::BOTH.into_iter().map(foot).collect()
}

fn parent(bone: Bone) -> Option<Bone> {
    Some(match bone {
        Bone::Hips | Bone::Part(_) => return None,
        Bone::Spine | Bone::UpperLeg(_) => Bone::Hips,
        Bone::Chest => Bone::Spine,
        Bone::Head | Bone::UpperArm(_) => Bone::Chest,
        Bone::LowerArm(side) => Bone::UpperArm(side),
        Bone::Hand(side) => Bone::LowerArm(side),
        Bone::LowerLeg(side) => Bone::UpperLeg(side),
        Bone::Foot(side) => Bone::LowerLeg(side),
        Bone::Toes(side) => Bone::Foot(side),
    })
}

/// Many models do without these. The engine then puts the joint where it would be.
pub fn may_miss(bone: Bone) -> bool {
    matches!(bone, Bone::Spine | Bone::Toes(_))
}

/// What the makers of models call each bone, best guess first. The side is compared separately.
fn known_names(bone: Bone) -> &'static [&'static str] {
    match bone {
        Bone::Hips => &["hips", "pelvis", "hip"],
        Bone::Spine | Bone::Chest | Bone::Part(_) => &[],
        Bone::Head => &["head"],
        Bone::UpperArm(_) => &["upperarm", "uparm", "armupper", "arm", "shoulder"],
        Bone::LowerArm(_) => &["lowerarm", "forearm", "loarm", "armlower", "elbow"],
        // The bone at the wrist joint. KayKit puts a second one, "hand", after it.
        Bone::Hand(_) => &["wrist", "hand", "palm"],
        Bone::UpperLeg(_) => &["upperleg", "thigh", "upleg", "legupper", "leg", "hip"],
        Bone::LowerLeg(_) => &["lowerleg", "calf", "shin", "loleg", "leglower", "knee", "leg"],
        Bone::Foot(_) => &["ankle", "foot"],
        Bone::Toes(_) => &["toes", "toebase", "ball", "toe", "toe0", "foot"],
    }
}

/// Words that programs put before every name of a skeleton.
const PREFIXES: [&str; 14] =
    ["mixamorig", "bip", "bip01", "bip001", "valvebiped", "cc", "base", "j", "c", "def", "b", "bn", "jnt", "bone"];

/// `"mixamorig:LeftForeArm"` is `("forearm", Some(Left))`.
pub(crate) fn read_name(name: &str) -> (String, Option<Side>) {
    let letters: Vec<char> = name.chars().collect();
    let mut words: Vec<String> = vec![String::new()];
    for (i, c) in letters.iter().enumerate() {
        let before = i.checked_sub(1).map(|b| letters[b]);
        let starts = c.is_uppercase()
            && before.is_some_and(|b| {
                b.is_lowercase() || (b.is_uppercase() && letters.get(i + 1).is_some_and(|n| n.is_lowercase()))
            });
        if starts || !c.is_alphanumeric() {
            words.push(String::new());
        }
        if c.is_alphanumeric() {
            words.last_mut().expect("never empty").extend(c.to_lowercase());
        }
    }
    let mut side = None;
    let mut base = String::new();
    for word in words.iter().filter(|w| !w.is_empty()) {
        match word.as_str() {
            "l" | "left" => side = Some(Side::Left),
            "r" | "right" => side = Some(Side::Right),
            w if PREFIXES.contains(&w) || (w.starts_with("mixamorig") && w.len() < 12) => {}
            w => base.push_str(w),
        }
    }
    if side.is_none() {
        for (word, found) in [("left", Side::Left), ("right", Side::Right)] {
            if let Some(rest) = base.strip_prefix(word).or_else(|| base.strip_suffix(word)) {
                return (rest.to_owned(), Some(found));
            }
        }
    }
    (base, side)
}

fn side_of(bone: Bone) -> Option<Side> {
    match bone {
        Bone::UpperArm(s)
        | Bone::LowerArm(s)
        | Bone::Hand(s)
        | Bone::UpperLeg(s)
        | Bone::LowerLeg(s)
        | Bone::Foot(s)
        | Bone::Toes(s) => Some(s),
        Bone::Hips | Bone::Spine | Bone::Chest | Bone::Head | Bone::Part(_) => None,
    }
}

/// Finds which joint is which bone, by the names that `character.toml` gives, by common names, and for
/// the trunk by what hangs from what. Also returns the bones that are needed and were not found.
pub(crate) fn find(joints: &Joints, given: &BTreeMap<String, String>) -> Result<(HashMap<Bone, usize>, Vec<Bone>)> {
    let mut found: HashMap<Bone, usize> = HashMap::new();
    let mut absent = Vec::new();
    for (role, name) in given {
        let Some(bone) = Bone::named(role) else {
            let known: Vec<_> = Bone::biped().iter().map(|b| b.name()).collect();
            return Err(Error::Invalid(format!("unknown bone \"{role}\", there are: {}", known.join(", "))));
        };
        if name.is_empty() {
            absent.push(bone);
            continue;
        }
        let Some(node) = joints.all.iter().find(|i| joints.names[**i] == name) else {
            return Err(Error::Invalid(format!("[bones] {role}: the model has no bone \"{name}\"")));
        };
        found.insert(bone, *node);
    }

    let read: Vec<(usize, String, Option<Side>)> = joints
        .all
        .iter()
        .map(|&i| {
            let (base, side) = read_name(joints.names[i]);
            (i, base, side)
        })
        .collect();
    // The more telling names come first, so that "leg" is left for whichever half still needs it.
    let order = |side: Side| {
        [
            Bone::UpperArm(side),
            Bone::LowerArm(side),
            Bone::Hand(side),
            Bone::LowerLeg(side),
            Bone::UpperLeg(side),
            Bone::Foot(side),
            Bone::Toes(side),
        ]
    };
    for bone in [Bone::Head].into_iter().chain(Side::BOTH.into_iter().flat_map(order)) {
        if found.contains_key(&bone) || absent.contains(&bone) {
            continue;
        }
        let free = |i: usize| !found.values().any(|f| *f == i);
        let mut best = None;
        for name in known_names(bone) {
            best = read
                .iter()
                .filter(|(i, base, side)| base == name && *side == side_of(bone) && free(*i))
                .min_by_key(|(i, ..)| joints.line(*i).count());
            // "Leg" may be either half: it is the upper one when a knee hangs from it.
            if let (Some((i, ..)), Bone::UpperLeg(side), "leg") = (best, bone, *name)
                && !found.get(&Bone::LowerLeg(side)).is_some_and(|l| joints.line(*l).any(|p| p == *i))
            {
                best = None;
            }
            if best.is_some() {
                break;
            }
        }
        if let Some((i, ..)) = best {
            found.insert(bone, *i);
        }
    }

    // A limb whose lower half has an unusual name is still a chain.
    for side in Side::BOTH {
        for (above, bone) in [
            (Bone::UpperArm(side), Bone::LowerArm(side)),
            (Bone::LowerArm(side), Bone::Hand(side)),
            (Bone::UpperLeg(side), Bone::LowerLeg(side)),
            (Bone::LowerLeg(side), Bone::Foot(side)),
        ] {
            let Some(&from) = found.get(&above).filter(|_| !found.contains_key(&bone)) else { continue };
            let below = |i: usize| joints.all.iter().filter(|j| joints.line(**j).any(|p| p == i)).count();
            let next = joints.all.iter().filter(|i| joints.parents[**i] == Some(from)).max_by_key(|i| below(**i));
            if let Some(&next) = next.filter(|n| !found.values().any(|f| f == *n)) {
                found.insert(bone, next);
            }
        }
    }

    let all = |bones: &[Bone]| bones.iter().map(|b| found.get(b).copied()).collect::<Option<Vec<_>>>();
    let [r, l] = Side::BOTH;
    let hips = {
        let hangs = all(&[Bone::UpperLeg(r), Bone::UpperLeg(l), Bone::Head]);
        let common = hangs.and_then(|h| joints.common(&h));
        let named = known_names(Bone::Hips)
            .iter()
            .find_map(|n| read.iter().find(|(_, base, side)| base == n && side.is_none()).map(|(i, ..)| *i));
        common.or(named)
    };
    if let Some(node) = hips {
        found.entry(Bone::Hips).or_insert(node);
    }
    if !found.contains_key(&Bone::Chest) {
        let arms = [r, l].iter().map(|s| found.get(&Bone::UpperArm(*s)).copied()).collect::<Option<Vec<_>>>();
        let common = arms.and_then(|a| joints.common(&a));
        if let Some(node) = common.filter(|n| !found.values().any(|f| f == n)) {
            found.insert(Bone::Chest, node);
        }
    }
    if let (Some(hips), Some(chest)) = (found.get(&Bone::Hips), found.get(&Bone::Chest))
        && !found.contains_key(&Bone::Spine)
        && !absent.contains(&Bone::Spine)
    {
        let between: Vec<usize> = joints.line(*chest).skip(1).take_while(|i| i != hips).collect();
        // Counted from the hips. The line runs the other way.
        if joints.line(*chest).any(|i| i == *hips) && !between.is_empty() {
            found.insert(Bone::Spine, between[between.len() - 1 - between.len() / 2]);
        }
    }
    let missing = Bone::biped().into_iter().filter(|b| !found.contains_key(b) && !may_miss(*b)).collect();
    Ok((found, missing))
}

/// The turn that makes the character stand up and face forward, in glTF's space, where +Y is up,
/// +Z is forward and +X is the character's left.
pub(crate) fn facing(at: &dyn Fn(Bone) -> Option<DVec3>) -> DMat3 {
    let [r, l] = Side::BOTH;
    let (Some(hips), Some(head), Some(right), Some(left)) =
        (at(Bone::Hips), at(Bone::Head), at(Bone::UpperLeg(r)), at(Bone::UpperLeg(l)))
    else {
        return DMat3::IDENTITY;
    };
    let up = nearest_axis(head - hips, |_| true);
    let left = nearest_axis(left - right, |a| a.dot(up) == 0.0);
    DMat3::from_cols(left, up, left.cross(up)).transpose()
}

/// Puts the joints that the model does not have where they would be.
pub(crate) fn fill(joints: &mut HashMap<Bone, DVec3>, surface: &HashMap<Bone, Vec<DVec3>>) {
    let middle = (joints[&Bone::Hips] + joints[&Bone::Chest]) / 2.0;
    joints.entry(Bone::Spine).or_insert(middle);
    for side in Side::BOTH {
        let ankle = joints[&Bone::Foot(side)];
        let sole = surface.get(&Bone::Foot(side)).into_iter().flatten();
        let tip = sole.map(|p| p.y).fold(ankle.y - ankle.z.abs(), f64::min);
        // The ball of the foot is about two thirds of the way from the ankle to the tip.
        let ball = DVec3::new(ankle.x, ankle.y + (tip - ankle.y) * 0.65, ankle.z * 0.25);
        joints.entry(Bone::Toes(side)).or_insert(ball);
    }
}

pub(crate) fn solve_frame(pose: &dyn Fn(&str) -> Vec<f64>, rig: &Rig) -> Frame {
    let rest = |bone: Bone| rig.joints[&bone];
    let mut bones: HashMap<Bone, Placed> = HashMap::new();
    let mut foot_missed_by = Vec::new();
    let mut weapon_tip = None;

    let attach = |parent: &Placed, from: Bone, to: Bone| parent.position + parent.turn * (rest(to) - rest(from));
    let hips =
        Placed { position: rest(Bone::Hips) + authored(&pose("hips")), turn: turn(&pose("hips_turn")), size: 1.0 };
    let mut parent = (Bone::Hips, hips);
    bones.insert(Bone::Hips, hips);
    for (bone, channel) in [(Bone::Spine, "spine"), (Bone::Chest, "chest"), (Bone::Head, "head")] {
        let placed = Placed {
            position: attach(&parent.1, parent.0, bone),
            turn: parent.1.turn * turn(&pose(channel)),
            size: 1.0,
        };
        bones.insert(bone, placed);
        parent = (bone, placed);
    }
    let chest = bones[&Bone::Chest];

    for side in Side::BOTH {
        let s = side.suffix();
        let (upper, lower, hand) = (Bone::UpperArm(side), Bone::LowerArm(side), Bone::Hand(side));
        let root = attach(&chest, Bone::Chest, upper);
        let (a, b) = (rig.length(upper, lower), rig.length(lower, hand));
        let direction = authored(&pose(&format!("arm_{s}"))).normalize_or(DVec3::NEG_Z);
        let target = root + chest.turn * direction * pose(&format!("reach_{s}"))[0] * (a + b);
        // The elbow hint is given for a hanging arm and travels with the arm, so
        // the elbow never flips when the arm passes through the hint.
        let hanging = hanging(side);
        let hint = authored(&pose(&format!("elbow_{s}")));
        let pole = chest.turn * (swing(hanging, direction) * (hint - hanging * hint.dot(hanging)));
        let limb = two_bone(root, target, a, b, pole);
        let still = [rest(upper), rest(lower), rest(hand)];
        let bent = bend_turns(root, &limb.middle, &limb.end, pole, still, elbow_at_rest(still));
        bones.insert(upper, Placed { position: root, turn: bent[0], size: 1.0 });
        bones.insert(lower, Placed { position: limb.middle, turn: bent[1], size: 1.0 });

        let mut hand_turn = bent[1];
        match (&rig.weapon, side) {
            (Some(weapon), Side::Right) => {
                let forearm = limb.end - limb.middle;
                let aim = chest.turn * authored(&pose("weapon"));
                hand_turn = frame(aim, forearm) * frame(weapon.tip - weapon.grip, DVec3::X * side.sign()).transpose();
                weapon_tip = Some(limb.end + hand_turn * (weapon.tip - rest(hand)));
            }
            _ => hand_turn *= turn(&pose(&format!("hand_{s}"))),
        }
        bones.insert(hand, Placed { position: limb.end, turn: hand_turn, size: 1.0 });

        let (upper, lower, foot, toes) =
            (Bone::UpperLeg(side), Bone::LowerLeg(side), Bone::Foot(side), Bone::Toes(side));
        let root = attach(&hips, Bone::Hips, upper);
        let (a, b) = (rig.length(upper, lower), rig.length(lower, foot));
        let foot_turn = pose(&format!("foot_{s}_turn"));
        let yaw = DMat3::from_rotation_z(foot_turn[1].to_radians());
        let heel_up = DMat3::from_rotation_x(foot_turn[0].max(0.0).to_radians());
        let toes_up = DMat3::from_rotation_x(foot_turn[0].min(0.0).to_radians());
        // The foot rolls over the ball or over the heel, both on the ground.
        let ground = rest(foot) * DVec3::new(1.0, 1.0, 0.0);
        let ball = rest(toes) - ground;
        let heel = DVec3::new(0.0, (rest(foot).y - rest(toes).y) * 0.78, 0.0);
        let ankle = ball + heel_up * (DVec3::Z * rest(foot).z - ball);
        let ankle = heel + toes_up * (ankle - heel);
        let target = ground + authored(&pose(&format!("foot_{s}"))) + yaw * ankle;
        let half_yaw = DMat3::from_rotation_z(((pose("hips_turn")[1] + foot_turn[1]) / 2.0).to_radians());
        let hint = half_yaw * authored(&pose(&format!("knee_{s}"))) * DVec3::new(1.0, 1.0, 0.0);
        let pole = swing(DVec3::NEG_Z, (target - root).normalize_or(DVec3::NEG_Z)) * hint;
        let limb = two_bone(root, target, a, b, pole);
        let bent =
            bend_turns(root, &limb.middle, &limb.end, pole, [rest(upper), rest(lower), rest(foot)], DVec3::NEG_Y);
        foot_missed_by.push(limb.missed_by.max(0.0));
        bones.insert(upper, Placed { position: root, turn: bent[0], size: 1.0 });
        bones.insert(lower, Placed { position: limb.middle, turn: bent[1], size: 1.0 });
        let foot_placed = Placed { position: limb.end, turn: yaw * toes_up * heel_up, size: 1.0 };
        bones.insert(foot, foot_placed);
        bones.insert(toes, Placed { position: attach(&foot_placed, foot, toes), turn: yaw * toes_up, size: 1.0 });
    }
    Frame { bones, weapon_tip, foot_missed_by, shapes: Vec::new() }
}

/// The channels that keep the model as it was made. A character in the usual rest pose does not need
/// them, but one that was sculpted with an arm held up does.
pub fn own_pose(rig: &Rig) -> Vec<(String, Vec<f64>)> {
    let rest = |bone: Bone| rig.joints[&bone];
    let show = |v: DVec3| vec![v.x, -v.y, v.z];
    let mut out = Vec::new();
    for side in Side::BOTH {
        let s = side.suffix();
        let (upper, lower, hand) = (Bone::UpperArm(side), Bone::LowerArm(side), Bone::Hand(side));
        let along = rest(hand) - rest(upper);
        let direction = along.normalize_or(DVec3::NEG_Z);
        let pole = elbow_at_rest([rest(upper), rest(lower), rest(hand)]);
        let pole = pole.reject_from_normalized(direction).normalize_or_zero();
        let elbow = swing(hanging(side), direction).transpose() * pole;
        out.push((format!("arm_{s}"), show(direction)));
        out.push((format!("reach_{s}"), vec![along.length() / (rig.length(upper, lower) + rig.length(lower, hand))]));
        out.push((format!("elbow_{s}"), show(elbow)));
    }
    out
}

/// How a character stands straight, whatever stance the model was made in.
pub struct Upright {
    /// The channels that bring the feet under the hip sockets.
    pub feet: Vec<(String, Vec<f64>)>,
    /// How far the hips can then go from their rest place before a leg is straight.
    pub highest: f64,
    /// How far they have to roll to the left for both legs to be straight at that height. A model that
    /// was made with its weight on one leg has leaning hips, and with them one leg stays bent.
    pub roll: f64,
}

pub fn upright(rig: &Rig) -> Upright {
    let rest = |bone: Bone| rig.joints[&bone];
    let hips = rest(Bone::Hips);
    let socket = |side: Side, roll: f64| hips + turn(&[0.0, 0.0, roll]) * (rest(Bone::UpperLeg(side)) - hips);
    let highest = |side: Side, roll: f64| {
        let (upper, lower, foot) = (Bone::UpperLeg(side), Bone::LowerLeg(side), Bone::Foot(side));
        rig.length(upper, lower) + rig.length(lower, foot) - (socket(side, roll) - rest(foot)).z
    };
    // Rolling to the left lifts the right socket, so the right leg needs to go up less and less.
    let (mut low, mut high) = (-15.0, 15.0);
    for _ in 0..30 {
        let middle = (low + high) / 2.0;
        if highest(Side::Right, middle) > highest(Side::Left, middle) { low = middle } else { high = middle }
    }
    let roll = if low.abs() < 1.0 { 0.0 } else { low };
    let foot = |side: Side| {
        let off = socket(side, roll) - rest(Bone::Foot(side));
        (format!("foot_{}", side.suffix()), vec![off.x, -off.y, 0.0])
    };
    Upright {
        feet: Side::BOTH.map(foot).to_vec(),
        highest: highest(Side::Left, roll).min(highest(Side::Right, roll)),
        roll,
    }
}

/// Where an arm that hangs points, for which the elbow channels are written.
fn hanging(side: Side) -> DVec3 {
    DVec3::new(side.sign() * 0.5, -0.1, -1.0).normalize()
}

/// Where the elbow points in the model itself: straight back, as in the usual rest poses, unless the
/// model was made with an arm that is clearly bent another way, such as a hand held up.
fn elbow_at_rest([shoulder, elbow, hand]: [DVec3; 3]) -> DVec3 {
    let along = (hand - shoulder).normalize_or(DVec3::NEG_Z);
    let aside = (elbow - shoulder).reject_from_normalized(along);
    if aside.length() > 0.2 * shoulder.distance(hand) { aside.normalize() } else { DVec3::Y }
}

/// Turns of both limb bones, sharing one hinge so neither twists on its own.
fn bend_turns(root: DVec3, middle: &DVec3, end: &DVec3, pole: DVec3, rest: [DVec3; 3], rest_pole: DVec3) -> [DMat3; 2] {
    let hinge = (*end - root).normalize_or(DVec3::NEG_Z).cross(pole);
    let bone = |from: DVec3, to: DVec3, rest_from: DVec3, rest_to: DVec3| {
        let along = to - from;
        frame(along, hinge.cross(along)) * frame(rest_to - rest_from, rest_pole).transpose()
    };
    [bone(root, *middle, rest[0], rest[1]), bone(*middle, *end, rest[1], rest[2])]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_arm_bent_in_the_model_is_not_twisted_there() {
        let [shoulder, elbow, hand] =
            [DVec3::new(0.1, 0.0, 1.35), DVec3::new(0.22, -0.02, 1.2), DVec3::new(0.35, -0.16, 1.35)];
        let pole = elbow_at_rest([shoulder, elbow, hand]);
        let turns = bend_turns(shoulder, &elbow, &hand, pole, [shoulder, elbow, hand], pole);
        assert!(turns.iter().all(|t| (*t - DMat3::IDENTITY).to_cols_array().iter().all(|v| v.abs() < 1e-9)));
        assert_eq!(elbow_at_rest([DVec3::ZERO, DVec3::new(0.0, 0.01, -0.3), DVec3::new(0.0, 0.0, -0.6)]), DVec3::Y);
    }

    #[test]
    fn names_of_many_programs_are_read() {
        for (name, base, side) in [
            ("mixamorig:LeftForeArm", "forearm", Some(Side::Left)),
            ("mixamorig1_RightUpLeg", "upleg", Some(Side::Right)),
            ("thigh_l", "thigh", Some(Side::Left)),
            ("upperarm.r", "upperarm", Some(Side::Right)),
            ("Bip01 L UpperArm", "upperarm", Some(Side::Left)),
            ("J_Bip_R_LowerLeg", "lowerleg", Some(Side::Right)),
            ("J_Bip_C_Hips", "hips", None),
            ("CC_Base_L_Calf", "calf", Some(Side::Left)),
            ("DEF-upper_arm.L", "upperarm", Some(Side::Left)),
            ("lefthand", "hand", Some(Side::Left)),
            ("LThigh", "thigh", Some(Side::Left)),
            ("ik_foot_l", "ikfoot", Some(Side::Left)),
            ("spine_02", "spine02", None),
            ("hand.l", "hand", Some(Side::Left)),
            ("foot.R", "foot", Some(Side::Right)),
            ("lowerleg_R", "lowerleg", Some(Side::Right)),
            ("armLeft", "arm", Some(Side::Left)),
            ("Right_Leg", "leg", Some(Side::Right)),
        ] {
            assert_eq!(read_name(name), (base.to_owned(), side), "{name}");
        }
    }
}

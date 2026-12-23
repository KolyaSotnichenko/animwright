use std::collections::HashMap;

use glam::{DMat3, DVec3};

use crate::clip::{CHANNELS, Clip};
use crate::math::{Curve, authored, frame, swing, turn, two_bone};
use crate::rig::{Bone, Rig, Side};

/// Where a bone is and how it is turned away from the rest pose.
#[derive(Debug, Clone, Copy)]
pub struct Placed {
    pub position: DVec3,
    pub turn: DMat3,
}

#[derive(Debug, Clone)]
pub struct Frame {
    pub bones: HashMap<Bone, Placed>,
    pub weapon_tip: Option<DVec3>,
    /// How far each foot target was out of reach.
    pub foot_missed_by: HashMap<Side, f64>,
}

#[derive(Debug, Clone)]
pub struct Motion {
    /// `clip.frames + 1` frames, both ends included.
    pub frames: Vec<Frame>,
}

pub fn solve(clip: &Clip, rig: &Rig) -> Motion {
    let last = clip.frames as f64;
    let period = clip.looped.then_some(last);
    let curves: HashMap<&str, (Curve, f64)> = CHANNELS
        .iter()
        .map(|(name, default)| {
            let mut keys = clip.channel_keys(name);
            if keys.is_empty() {
                keys.push((0.0, default.to_vec()));
            }
            (*name, (Curve::new(&keys, period), clip.lag.get(*name).copied().unwrap_or(0.0)))
        })
        .collect();
    let frames = (0..=clip.frames)
        .map(|f| {
            let pose = |name: &str| {
                let (curve, lag) = &curves[name];
                let at = f as f64 - lag;
                curve.at(if clip.looped { at.rem_euclid(last) } else { at.clamp(0.0, last) })
            };
            solve_frame(&pose, rig)
        })
        .collect();
    Motion { frames }
}

fn solve_frame(pose: &dyn Fn(&str) -> Vec<f64>, rig: &Rig) -> Frame {
    let rest = |bone: Bone| rig.joints[&bone];
    let mut bones: HashMap<Bone, Placed> = HashMap::new();
    let mut foot_missed_by = HashMap::new();
    let mut weapon_tip = None;

    let attach = |parent: &Placed, from: Bone, to: Bone| parent.position + parent.turn * (rest(to) - rest(from));
    let hips = Placed { position: rest(Bone::Hips) + authored(&pose("hips")), turn: turn(&pose("hips_turn")) };
    let mut parent = (Bone::Hips, hips);
    bones.insert(Bone::Hips, hips);
    for (bone, channel) in [(Bone::Spine, "spine"), (Bone::Chest, "chest"), (Bone::Head, "head")] {
        let placed = Placed { position: attach(&parent.1, parent.0, bone), turn: parent.1.turn * turn(&pose(channel)) };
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
        let hanging = DVec3::new(side.sign() * 0.5, -0.1, -1.0).normalize();
        let hint = authored(&pose(&format!("elbow_{s}")));
        let pole = chest.turn * (swing(hanging, direction) * (hint - hanging * hint.dot(hanging)));
        let limb = two_bone(root, target, a, b, pole);
        let bent = bend_turns(root, &limb.middle, &limb.end, pole, [rest(upper), rest(lower), rest(hand)], DVec3::Y);
        bones.insert(upper, Placed { position: root, turn: bent[0] });
        bones.insert(lower, Placed { position: limb.middle, turn: bent[1] });

        let mut hand_turn = bent[1];
        match (&rig.weapon, side) {
            (Some(weapon), Side::Right) => {
                let forearm = limb.end - limb.middle;
                let aim = chest.turn * authored(&pose("weapon"));
                hand_turn = frame(aim, forearm) * frame(weapon.tip - weapon.grip, DVec3::X * side.sign()).transpose();
                weapon_tip = Some(limb.end + hand_turn * (weapon.tip - rest(hand)));
            }
            (_, Side::Left) => hand_turn *= turn(&pose("hand_l")),
            _ => {}
        }
        bones.insert(hand, Placed { position: limb.end, turn: hand_turn });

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
        foot_missed_by.insert(side, limb.missed_by.max(0.0));
        bones.insert(upper, Placed { position: root, turn: bent[0] });
        bones.insert(lower, Placed { position: limb.middle, turn: bent[1] });
        let foot_placed = Placed { position: limb.end, turn: yaw * toes_up * heel_up };
        bones.insert(foot, foot_placed);
        bones.insert(toes, Placed { position: attach(&foot_placed, foot, toes), turn: yaw * toes_up });
    }
    Frame { bones, weapon_tip, foot_missed_by }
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

use std::collections::HashMap;

use glam::{DMat3, DVec3};

use crate::clip::Clip;
use crate::math::Curve;
use crate::rig::{Bone, Kind, Rig};
use crate::{biped, creature};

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
    /// How far each foot target was out of reach, in the order of `Rig::feet`.
    pub foot_missed_by: Vec<f64>,
}

#[derive(Debug, Clone)]
pub struct Motion {
    /// `clip.frames + 1` frames, both ends included.
    pub frames: Vec<Frame>,
}

impl Motion {
    /// The model as it was made, without any clip.
    pub fn at_rest(rig: &Rig) -> Self {
        let placed = |bone: &Bone| Placed { position: rig.joints[bone], turn: DMat3::IDENTITY };
        let frame = Frame {
            bones: rig.bones.iter().map(|b| (b.bone, placed(&b.bone))).collect(),
            weapon_tip: rig.weapon.as_ref().map(|w| w.tip),
            foot_missed_by: vec![0.0; rig.feet.len()],
        };
        Self { frames: vec![frame.clone(), frame] }
    }
}

pub fn solve(clip: &Clip, rig: &Rig) -> Motion {
    let last = clip.frames as f64;
    let period = clip.looped.then_some(last);
    let curves: HashMap<&str, (Curve, f64)> = rig
        .channels
        .iter()
        .map(|channel| {
            let mut keys = clip.channel_keys(channel);
            if keys.is_empty() {
                keys.push((0.0, channel.default.clone()));
            }
            let lag = clip.lag.get(&channel.name).copied().unwrap_or(0.0);
            (channel.name.as_str(), (Curve::new(&keys, period), lag))
        })
        .collect();
    let frames = (0..=clip.frames)
        .map(|f| {
            let earlier = |name: &str, delay: f64| {
                let (curve, lag) = &curves[name];
                let at = f as f64 - lag - delay;
                curve.at(if clip.looped { at.rem_euclid(last) } else { at.clamp(0.0, last) })
            };
            match rig.kind {
                Kind::Biped => biped::solve_frame(&|name| earlier(name, 0.0), rig),
                Kind::Creature => {
                    creature::solve_frame(&earlier, &|part| clip.trail.get(part).copied().unwrap_or(0.0), rig)
                }
            }
        })
        .collect();
    Motion { frames }
}

use std::collections::HashMap;

use glam::{DMat3, DVec3};

use crate::base::{Layer, corrections};
use crate::biped;
use crate::clip::Clip;
use crate::math::Curve;
use crate::rig::{Bone, Kind, Rig};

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
    let layer = Layer::of(clip, rig);
    let fade = clip.base.as_ref().map_or(0.0, |b| b.fade);
    let changes: HashMap<&str, Curve> = layer
        .iter()
        .flat_map(|layer| {
            rig.channels.iter().filter_map(|channel| {
                let name = channel.name.as_str();
                Some((name, corrections(layer, name, &clip.channel_keys(channel), fade, last)?))
            })
        })
        .collect();
    let frames = (0..=clip.frames)
        .map(|f| {
            let pose = |name: &str| {
                let (curve, lag) = &curves[name];
                let at = f as f64 - lag;
                let at = if clip.looped { at.rem_euclid(last) } else { at.clamp(0.0, last) };
                let Some(mut value) = layer.as_ref().and_then(|l| l.at(name, at)) else { return curve.at(at) };
                if let Some(change) = changes.get(name) {
                    value.iter_mut().zip(change.at(at)).for_each(|(v, c)| *v += c);
                }
                value
            };
            match rig.kind {
                Kind::Biped => biped::solve_frame(&pose, rig),
            }
        })
        .collect();
    Motion { frames }
}

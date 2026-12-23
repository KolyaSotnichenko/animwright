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
    let curves = Curves::of(clip, rig);
    let frames = (0..=clip.frames)
        .map(|f| {
            let pose = |name: &str| curves.at(name, f as f64);
            match rig.kind {
                Kind::Biped => biped::solve_frame(&pose, rig),
            }
        })
        .collect();
    Motion { frames }
}

/// The value of every channel at one frame, as it could be written into a key.
pub fn pose_at(clip: &Clip, rig: &Rig, frame: f64) -> Vec<(String, Vec<f64>)> {
    let curves = Curves::of(clip, rig);
    rig.channels.iter().map(|c| (c.name.clone(), curves.at(&c.name, frame))).collect()
}

/// Every channel of a clip over time.
struct Curves<'a> {
    keys: HashMap<&'a str, (Curve, f64)>,
    layer: Option<Layer>,
    /// What the keys change in the recording.
    changes: HashMap<&'a str, Curve>,
    looped: bool,
    last: f64,
}

impl<'a> Curves<'a> {
    fn of(clip: &Clip, rig: &'a Rig) -> Self {
        let last = clip.frames as f64;
        let period = clip.looped.then_some(last);
        let layer = Layer::of(clip, rig);
        let fade = clip.base.as_ref().map_or(0.0, |b| b.fade);
        let (mut all, mut changes) = (HashMap::new(), HashMap::new());
        for channel in &rig.channels {
            let name = channel.name.as_str();
            let mut keys = clip.channel_keys(channel);
            if let Some(change) = layer.as_ref().and_then(|l| corrections(l, name, &keys, fade, last)) {
                changes.insert(name, change);
            }
            if keys.is_empty() {
                keys.push((0.0, channel.default.clone()));
            }
            all.insert(name, (Curve::new(&keys, period), clip.lag.get(name).copied().unwrap_or(0.0)));
        }
        Self { keys: all, layer, changes, looped: clip.looped, last }
    }

    fn at(&self, name: &str, frame: f64) -> Vec<f64> {
        let (curve, lag) = &self.keys[name];
        let at = frame - lag;
        let at = if self.looped { at.rem_euclid(self.last) } else { at.clamp(0.0, self.last) };
        let Some(mut value) = self.layer.as_ref().and_then(|l| l.at(name, at)) else { return curve.at(at) };
        if let Some(change) = self.changes.get(name) {
            value.iter_mut().zip(change.at(at)).for_each(|(v, c)| *v += c);
        }
        value
    }
}

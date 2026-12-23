use std::collections::HashMap;

use glam::{DMat3, DVec3};

use crate::clip::Clip;
use crate::math::{Curve, Ease};
use crate::rig::{Bone, Kind, Rig};
use crate::{biped, creature, detail, object};

/// Where a bone is and how it is turned away from the rest pose.
#[derive(Debug, Clone, Copy)]
pub struct Placed {
    pub position: DVec3,
    pub turn: DMat3,
    /// 1 at rest. Only parts of objects change it.
    pub size: f64,
}

impl Placed {
    /// Where a point of the bone is, given by its offset from the joint at rest.
    pub fn carry(&self, offset: DVec3) -> DVec3 {
        self.position + self.turn * offset * self.size
    }
}

#[derive(Debug, Clone)]
pub struct Frame {
    pub bones: HashMap<Bone, Placed>,
    pub weapon_tip: Option<DVec3>,
    /// How far each foot target was out of reach, in the order of `Rig::feet`.
    pub foot_missed_by: Vec<f64>,
    /// How strong each blend shape is, in the order of `Mesh::shapes`.
    pub shapes: Vec<f64>,
}

#[derive(Debug, Clone)]
pub struct Motion {
    /// `clip.frames + 1` frames, both ends included.
    pub frames: Vec<Frame>,
}

impl Motion {
    /// The model as it was made, without any clip.
    pub fn at_rest(rig: &Rig) -> Self {
        let placed = |bone: &Bone| Placed { position: rig.joints[bone], turn: DMat3::IDENTITY, size: 1.0 };
        let frame = Frame {
            bones: rig.bones.iter().map(|b| (b.bone, placed(&b.bone))).collect(),
            weapon_tip: rig.weapon.as_ref().map(|w| w.tip),
            foot_missed_by: vec![0.0; rig.feet.len()],
            shapes: vec![0.0; rig.mesh.shapes.len()],
        };
        Self { frames: vec![frame.clone(), frame] }
    }
}

/// The value of every channel at any moment of a clip.
pub(crate) struct Curves<'a> {
    clip: &'a Clip,
    curves: HashMap<&'a str, Channel>,
}

struct Channel {
    curve: Curve,
    lag: f64,
    /// How much the value grows with every loop.
    advance: Option<Vec<f64>>,
}

impl<'a> Curves<'a> {
    pub fn new(clip: &'a Clip, rig: &'a Rig) -> Self {
        let last = clip.frames as f64;
        let curve = |channel: &'a crate::clip::Channel| {
            let mut keys = clip.channel_keys(channel);
            if keys.is_empty() {
                keys.push((0.0, channel.default.clone(), Ease::Smooth));
            }
            let advance = clip.advance.get(&channel.name).map(|v| v.to_vec());
            let lag = clip.lag.get(&channel.name).copied().unwrap_or(0.0);
            let curve = Curve::eased(&keys, clip.looped.then_some(last), advance.as_deref());
            (channel.name.as_str(), Channel { curve, lag, advance })
        };
        Self { clip, curves: rig.channels.iter().map(curve).collect() }
    }

    pub fn at(&self, name: &str, frame: f64) -> Vec<f64> {
        let Channel { curve, lag, advance } = &self.curves[name];
        let (at, last) = (frame - lag, self.clip.frames as f64);
        if !self.clip.looped {
            return curve.at(at.clamp(0.0, last));
        }
        let mut value = curve.at(at.rem_euclid(last));
        if let Some(advance) = advance {
            let loops = at.div_euclid(last);
            value.iter_mut().zip(advance).for_each(|(v, a)| *v += a * loops);
        }
        value
    }
}

pub fn solve(clip: &Clip, rig: &Rig) -> Motion {
    let curves = Curves::new(clip, rig);
    let mut frames: Vec<Frame> = (0..=clip.frames)
        .map(|f| {
            let earlier = |name: &str, delay: f64| curves.at(name, f as f64 - delay);
            match rig.kind {
                Kind::Biped => biped::solve_frame(&|name| earlier(name, 0.0), rig),
                Kind::Creature => {
                    creature::solve_frame(&earlier, &|part| clip.trail.get(part).copied().unwrap_or(0.0), rig)
                }
                Kind::Object => object::solve_frame(&|name| earlier(name, 0.0), rig),
            }
        })
        .collect();
    detail::solve(&|f, name| curves.at(name, f as f64), clip, rig, &mut frames);
    Motion { frames }
}

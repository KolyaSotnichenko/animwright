use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::anatomy::PartKind;
use crate::creature::Part;
use crate::detail::speech::Say;
use crate::math::Ease;
use crate::rig::{Kind, Rig};
use crate::{Error, Result};

/// No game clip is longer than two minutes at 60 frames per second. A longer one is a mistake
/// that would keep the checks busy for hours.
pub const MOST_FRAMES: usize = 7200;
pub const MOST_FPS: f64 = 240.0;

/// Says what a clip file must hold, when the reader only named what it missed.
pub fn explain(error: &impl std::fmt::Display) -> String {
    let text = error.to_string();
    if !text.contains("missing field") {
        return text;
    }
    format!(
        "{}\na clip file needs `name`, `frames` and at least one [[key]] with its `frame`, call `guide` for the format",
        text.trim_end()
    )
}

/// The limits of `frames` and `fps`, the same for every kind of clip.
pub fn check_length(frames: usize, fps: f64) -> std::result::Result<(), String> {
    if !(1..=MOST_FRAMES).contains(&frames) {
        return Err(format!("frames must be from 1 to {MOST_FRAMES}, not {frames}"));
    }
    if !(fps > 0.0 && fps <= MOST_FPS) {
        return Err(format!("fps must be above 0 and at most {MOST_FPS}, not {fps}"));
    }
    Ok(())
}

/// One thing that a pose can set. Which ones there are depends on the character.
#[derive(Debug, Clone, PartialEq)]
pub struct Channel {
    pub name: String,
    pub default: Vec<f64>,
    /// Names of the numbers, such as "left" or "yaw". Empty when there is only one number.
    pub parts: Vec<&'static str>,
    /// The row of the timeline that shows its keys. None for those that move the whole body.
    pub row: Option<String>,
}

pub type Pose = BTreeMap<String, Value>;

/// A channel value: `reach_r = 0.8` and `reach_r = [0.8]` mean the same.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(untagged)]
pub enum Value {
    One(f64),
    Many(Vec<f64>),
}

impl Value {
    pub fn to_vec(&self) -> Vec<f64> {
        match self {
            Value::One(v) => vec![*v],
            Value::Many(v) => v.clone(),
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Key {
    pub frame: f64,
    /// Name of a pose from the `[pose]` section.
    pub pose: Option<String>,
    /// Name of the phase that starts here, such as "wind-up" or "hit".
    pub phase: Option<String>,
    /// How everything keyed here goes on to its next key, or how some of its channels do.
    pub ease: Option<Eases>,
    /// Channels that differ from the named pose, or the only channels keyed here.
    #[serde(default, skip_serializing_if = "Pose::is_empty")]
    pub set: Pose,
}

/// `ease = "linear"`, or `ease = { door_turn = "in" }` for some channels only.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(untagged)]
pub enum Eases {
    All(Ease),
    Some(BTreeMap<String, Ease>),
}

/// What the clip must satisfy. Checked again after every edit.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields, default)]
pub struct Require {
    /// Frame at which the striking part must be moving fastest, give or take one.
    pub hit_frame: Option<usize>,
    /// What strikes: "weapon", which is the default, or a body part such as "foot_r" or "hand_l".
    pub hit_with: Option<String>,
    /// How fast any other movement of the striking part may be, compared with the strike.
    pub max_rival_speed: Option<f64>,
    /// Model units. All limits below have defaults in `check`.
    pub max_foot_slide: Option<f64>,
    pub max_below_ground: Option<f64>,
    pub max_reach_miss: Option<f64>,
    /// Degrees per frame, for any limb bone.
    pub max_limb_turn: Option<f64>,
    /// Degrees, for any joint of a finger.
    pub max_finger_bend: Option<f64>,
    /// Degrees that the eyes may turn away from the direction of the head.
    pub max_eye_turn: Option<f64>,
    /// How deep the body may stick into cloth, or into what lies over it, in model units.
    pub max_cloth_overlap: Option<f64>,
    /// How deep one part of an object may get into another. Model units.
    pub max_overlap: Option<f64>,
}

impl Require {
    /// The name of a limit that nothing could be compared with.
    fn wrong_limit(&self) -> Option<&'static str> {
        [
            ("max_rival_speed", self.max_rival_speed),
            ("max_foot_slide", self.max_foot_slide),
            ("max_below_ground", self.max_below_ground),
            ("max_reach_miss", self.max_reach_miss),
            ("max_limb_turn", self.max_limb_turn),
            ("max_finger_bend", self.max_finger_bend),
            ("max_eye_turn", self.max_eye_turn),
            ("max_cloth_overlap", self.max_cloth_overlap),
            ("max_overlap", self.max_overlap),
        ]
        .into_iter()
        .find(|(_, limit)| limit.is_some_and(|v| !(v.is_finite() && v >= 0.0)))
        .map(|(name, _)| name)
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Clip {
    pub name: String,
    /// Index of the last frame. In a loop it repeats frame 0.
    pub frames: usize,
    #[serde(default = "default_fps")]
    pub fps: f64,
    #[serde(default, rename = "loop")]
    pub looped: bool,
    /// The character stays in place while the ground moves, as in a run cycle.
    #[serde(default)]
    pub in_place: bool,
    #[serde(default)]
    pub require: Require,
    /// Frames by which a channel trails the rest of the body.
    #[serde(default)]
    pub lag: BTreeMap<String, f64>,
    /// Creatures only: frames by which each bone of a part trails the bone before it, so that a wave runs along it.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub trail: BTreeMap<String, f64>,
    /// Loops only: how much a channel grows with every loop, such as 360 for a wheel that keeps turning.
    #[serde(default, skip_serializing_if = "Pose::is_empty")]
    pub advance: Pose,
    #[serde(default)]
    pub pose: BTreeMap<String, Pose>,
    #[serde(rename = "key")]
    pub keys: Vec<Key>,
    /// Words that the mouth follows.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub say: Vec<Say>,
    /// What `animwright vary` may change.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub vary: Vec<Vary>,
}

/// One thing to try different values for.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Vary {
    pub name: String,
    pub change: Change,
    /// Smallest and largest value to try.
    pub range: [f64; 2],
    /// Frames of the keys to change.
    pub keys: Vec<f64>,
    /// Channel components such as "hips_turn.yaw", "foot_l.forward" or "reach_r".
    /// Not used by `move`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub channels: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Change {
    /// Multiplies the value: 1 leaves it as it is.
    Scale,
    /// Adds to the value: 0 leaves it as it is.
    Add,
    /// Moves the keys by this many frames: 0 leaves them in place.
    Move,
}

impl Vary {
    /// `frames` are those of the clip's keys. Whether the channels exist depends on the character.
    pub fn validate(&self, frames: &[f64]) -> Result<()> {
        let invalid = |message: &str| Err(Error::Invalid(format!("vary \"{}\": {message}", self.name)));
        if self.range.iter().any(|v| !v.is_finite()) || self.range[0] > self.range[1] {
            return invalid("range must be [smallest, largest]");
        }
        if let Some(frame) = self.keys.iter().find(|k| !frames.contains(k)) {
            return invalid(&format!("there is no key at frame {frame}"));
        }
        if self.keys.is_empty() || (self.channels.is_empty() != (self.change == Change::Move)) {
            return invalid("needs keys, and channels unless change is \"move\"");
        }
        Ok(())
    }

    /// The new value of a number for a value from `range`. `move` changes frames, not numbers.
    pub fn changed(&self, number: f64, value: f64) -> f64 {
        let changed = if self.change == Change::Scale { number * value } else { number + value };
        (changed * 1e4).round() / 1e4
    }
}

fn default_fps() -> f64 {
    30.0
}

impl Clip {
    /// Reads a clip for a character. The error says what is wrong and in which file.
    pub fn load(path: &Path, rig: &Rig) -> Result<Self> {
        let text = crate::read_text(path)?;
        Self::parse(&text)
            .and_then(|clip| clip.fits(rig).map(|()| clip))
            .map_err(|e| Error::Invalid(format!("{}: {e}", path.display())))
    }

    /// Reads a clip without knowing whose it is. Call `fits` before solving it.
    pub fn parse(text: &str) -> Result<Self> {
        let clip: Self = toml::from_str(text).map_err(|e| Error::Invalid(explain(&e)))?;
        clip.validate()?;
        Ok(clip)
    }

    pub fn to_toml(&self) -> Result<String> {
        toml::to_string(self).map_err(|e| Error::Invalid(e.to_string()))
    }

    pub(crate) fn validate(&self) -> Result<()> {
        let invalid = |message: String| Err(Error::Invalid(message));
        check_length(self.frames, self.fps).map_err(Error::Invalid)?;
        if let Some(name) = self.require.wrong_limit() {
            return invalid(format!("require: {name} must be a number, 0 or more"));
        }
        if let Some((name, _)) = self.lag.iter().find(|(_, frames)| !frames.is_finite()) {
            return invalid(format!("lag: {name} needs a finite number of frames"));
        }
        if self.keys.is_empty() {
            return invalid("the clip has no [[key]]".into());
        }
        let frames: Vec<f64> = self.keys.iter().map(|k| k.frame).collect();
        for vary in &self.vary {
            vary.validate(&frames)?;
        }
        if !self.advance.is_empty() && !self.looped {
            return invalid("advance is for a clip with loop = true".into());
        }
        let last = self.frames as f64;
        for say in &self.say {
            if !(say.from >= 0.0 && say.to > say.from && say.to <= last && say.loud.is_finite()) {
                return invalid(format!("say \"{}\": needs from and to inside the clip (0 to {last})", say.text));
            }
        }
        for pair in self.keys.windows(2) {
            if pair[1].frame <= pair[0].frame {
                return invalid(format!("key at frame {} must come after frame {}", pair[1].frame, pair[0].frame));
            }
        }
        for key in &self.keys {
            let place = format!("key at frame {}", key.frame);
            if !(0.0..=last).contains(&key.frame) {
                return invalid(format!("{place} is outside the clip (0 to {last})"));
            }
            if self.looped && key.frame == last {
                return invalid(format!("{place}: in a loop the last frame repeats frame 0, remove this key"));
            }
            if let Some(name) = &key.pose
                && !self.pose.contains_key(name)
            {
                let known: Vec<_> = self.pose.keys().map(String::as_str).collect();
                return invalid(format!("{place}: no pose \"{name}\", there are: {}", known.join(", ")));
            }
        }
        Ok(())
    }

    /// Whether everything that the clip names exists in this character.
    pub fn fits(&self, rig: &Rig) -> Result<()> {
        if let Some(name) = &self.require.hit_with
            && name != "weapon"
            && rig.find(name).is_none()
        {
            let known: Vec<_> = rig.bones.iter().map(|b| b.name.as_str()).collect();
            return Err(Error::Invalid(format!(
                "require: hit_with \"{name}\" is not weapon or one of: {}",
                known.join(", ")
            )));
        }
        let strikes = self.require.hit_frame.is_some() && rig.kind != Kind::Biped;
        if strikes && self.require.hit_with.is_none() {
            return Err(Error::Invalid("require: hit_frame needs hit_with, the part that strikes".into()));
        }
        fits("advance", &self.advance, rig)?;
        for (name, pose) in &self.pose {
            fits(&format!("pose \"{name}\""), pose, rig)?;
        }
        for key in &self.keys {
            fits(&format!("key at frame {}", key.frame), &key.set, rig)?;
            if let Some(Eases::Some(some)) = &key.ease
                && let Some(name) = some.keys().find(|n| rig.channel(n).is_none())
            {
                return Err(unknown_channel(&format!("ease at frame {}", key.frame), name, rig));
            }
        }
        if !self.say.is_empty() && rig.channel("jaw").is_none() && rig.channel("lips").is_none() {
            return Err(Error::Invalid("the clip has [[say]], but this character has no mouth that can move".into()));
        }
        for name in self.lag.keys() {
            rig.channel(name).ok_or_else(|| unknown_channel("lag", name, rig))?;
        }
        for (name, step) in &self.trail {
            let bends = |p: &&Part| p.kind != PartKind::Leg && p.bones.len() > 1;
            let known: Vec<&str> =
                rig.plan.iter().flat_map(|p| &p.parts).filter(bends).map(|p| p.name.as_str()).collect();
            if !known.contains(&name.as_str()) || !step.is_finite() {
                return Err(Error::Invalid(format!(
                    "trail: \"{name}\" needs a finite number and must be one of: {}",
                    known.join(", ")
                )));
            }
        }
        for vary in &self.vary {
            if let Some(bad) = vary.channels.iter().find(|c| rig.component(c).is_none()) {
                return Err(Error::Invalid(format!(
                    "vary \"{}\": unknown channel part \"{bad}\". Write it like \"hips.up\", \"chest.yaw\" or \"reach_r\"",
                    vary.name
                )));
            }
        }
        Ok(())
    }

    /// What strikes in this clip, as it is called in `hit_with`.
    pub fn striker(&self) -> &str {
        self.require.hit_with.as_deref().unwrap_or("weapon")
    }

    /// Keys of one channel, with the named pose and its overrides merged. A named pose is a whole
    /// pose: a channel that it leaves out is at its default there, not on the way between other keys.
    pub fn channel_keys(&self, channel: &Channel) -> Vec<(f64, Vec<f64>, Ease)> {
        self.keys
            .iter()
            .filter_map(|key| {
                let ease = match &key.ease {
                    None => Ease::Smooth,
                    Some(Eases::All(ease)) => *ease,
                    Some(Eases::Some(some)) => some.get(&channel.name).copied().unwrap_or_default(),
                };
                if let Some(value) = key.set.get(&channel.name) {
                    return Some((key.frame, value.to_vec(), ease));
                }
                let pose = &self.pose[key.pose.as_ref()?];
                let value = pose.get(&channel.name).map_or_else(|| channel.default.clone(), Value::to_vec);
                Some((key.frame, value, ease))
            })
            .collect()
    }
}

fn unknown_channel(place: &str, name: &str, rig: &Rig) -> Error {
    let known: Vec<_> = rig.channels.iter().map(|c| c.name.as_str()).collect();
    Error::Invalid(format!("{place}: unknown channel \"{name}\", there are: {}", known.join(", ")))
}

fn fits(place: &str, pose: &Pose, rig: &Rig) -> Result<()> {
    for (name, value) in pose {
        let count = rig.channel(name).ok_or_else(|| unknown_channel(place, name, rig))?.default.len();
        let value = value.to_vec();
        if value.len() != count || value.iter().any(|v| !v.is_finite()) {
            return Err(Error::Invalid(format!("{place}: {name} needs {count} finite number(s)")));
        }
    }
    Ok(())
}

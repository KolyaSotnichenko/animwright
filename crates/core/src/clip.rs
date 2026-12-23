use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::rig::Bone;
use crate::{Error, Result};

/// Everything a pose can set. Directions and offsets are `[left, forward, up]`,
/// turns are `[pitch forward, yaw left, roll left]` in degrees.
pub const CHANNELS: &[(&str, &[f64])] = &[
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
    /// Channels that differ from the named pose, or the only channels keyed here.
    #[serde(default, skip_serializing_if = "Pose::is_empty")]
    pub set: Pose,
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
    #[serde(default)]
    pub pose: BTreeMap<String, Pose>,
    #[serde(rename = "key")]
    pub keys: Vec<Key>,
    /// What `aviato vary` may change.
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

/// Finds `"hips_turn.yaw"`: the channel and the index of its component.
pub fn component(path: &str) -> Option<(&str, usize)> {
    let Some((name, part)) = path.split_once('.') else {
        return (channel(path)?.len() == 1).then_some((path, 0));
    };
    let parts: &[&str] = match name {
        "foot_r_turn" | "foot_l_turn" => &["pitch", "yaw"],
        "hips_turn" | "spine" | "chest" | "head" | "hand_l" => &["pitch", "yaw", "roll"],
        "reach_r" | "reach_l" => return None,
        _ => &["left", "forward", "up"],
    };
    channel(name)?;
    Some((name, parts.iter().position(|p| *p == part)?))
}

fn default_fps() -> f64 {
    30.0
}

impl Clip {
    pub fn load(path: &Path) -> Result<Self> {
        let text = crate::read_text(path)?;
        Self::parse(&text).map_err(|e| Error::Invalid(format!("{}: {e}", path.display())))
    }

    pub fn parse(text: &str) -> Result<Self> {
        let clip: Self = toml::from_str(text)?;
        clip.validate()?;
        Ok(clip)
    }

    pub fn to_toml(&self) -> Result<String> {
        toml::to_string(self).map_err(|e| Error::Invalid(e.to_string()))
    }

    pub(crate) fn validate(&self) -> Result<()> {
        let invalid = |message: String| Err(Error::Invalid(message));
        if self.frames == 0 {
            return invalid("frames must be at least 1".into());
        }
        if !(self.fps.is_finite() && self.fps > 0.0) {
            return invalid("fps must be above 0".into());
        }
        if self.keys.is_empty() {
            return invalid("the clip has no [[key]]".into());
        }
        for (name, pose) in &self.pose {
            validate_pose(&format!("pose \"{name}\""), pose)?;
        }
        if let Some(name) = &self.require.hit_with
            && name != "weapon"
            && Bone::named(name).is_none()
        {
            let known: Vec<_> = Bone::all().iter().map(|b| b.name()).collect();
            return invalid(format!("require: hit_with \"{name}\" is not weapon or one of: {}", known.join(", ")));
        }
        for name in self.lag.keys() {
            channel(name).ok_or_else(|| unknown_channel("lag", name))?;
        }
        for vary in &self.vary {
            let place = format!("vary \"{}\"", vary.name);
            if vary.range.iter().any(|v| !v.is_finite()) || vary.range[0] > vary.range[1] {
                return invalid(format!("{place}: range must be [smallest, largest]"));
            }
            for frame in &vary.keys {
                if !self.keys.iter().any(|k| k.frame == *frame) {
                    return invalid(format!("{place}: there is no key at frame {frame}"));
                }
            }
            if let Some(bad) = vary.channels.iter().find(|c| component(c).is_none()) {
                return invalid(format!(
                    "{place}: unknown channel part \"{bad}\". Write it like \"hips.up\", \"chest.yaw\" or \"reach_r\""
                ));
            }
            if vary.keys.is_empty() || (vary.channels.is_empty() != (vary.change == Change::Move)) {
                return invalid(format!("{place}: needs keys, and channels unless change is \"move\""));
            }
        }
        let last = self.frames as f64;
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
            validate_pose(&place, &key.set)?;
        }
        Ok(())
    }

    /// What strikes in this clip, as it is called in `hit_with`.
    pub fn striker(&self) -> &str {
        self.require.hit_with.as_deref().unwrap_or("weapon")
    }

    /// Keys of one channel, with the named pose and its overrides merged. A named pose is a whole
    /// pose: a channel that it leaves out is at its default there, not on the way between other keys.
    pub fn channel_keys(&self, name: &str) -> Vec<(f64, Vec<f64>)> {
        self.keys
            .iter()
            .filter_map(|key| {
                if let Some(value) = key.set.get(name) {
                    return Some((key.frame, value.to_vec()));
                }
                let pose = &self.pose[key.pose.as_ref()?];
                let value = pose.get(name).map(Value::to_vec).or_else(|| channel(name).map(<[f64]>::to_vec))?;
                Some((key.frame, value))
            })
            .collect()
    }
}

pub fn channel(name: &str) -> Option<&'static [f64]> {
    CHANNELS.iter().find(|(n, _)| *n == name).map(|(_, default)| *default)
}

fn unknown_channel(place: &str, name: &str) -> Error {
    let known: Vec<_> = CHANNELS.iter().map(|(n, _)| *n).collect();
    Error::Invalid(format!("{place}: unknown channel \"{name}\", there are: {}", known.join(", ")))
}

fn validate_pose(place: &str, pose: &Pose) -> Result<()> {
    for (name, value) in pose {
        let default = channel(name).ok_or_else(|| unknown_channel(place, name))?;
        let value = value.to_vec();
        if value.len() != default.len() || value.iter().any(|v| !v.is_finite()) {
            return Err(Error::Invalid(format!("{place}: {name} needs {} finite number(s)", default.len())));
        }
    }
    Ok(())
}

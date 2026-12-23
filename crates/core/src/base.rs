//! Recorded motion under the poses of a clip, such as motion taken from a video.
//!
//! A recording is turned into the same channels that poses are written in. That carries it over to
//! a character of any proportions, and lets a pose change one channel and leave the rest as recorded.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use glam::{DMat3, DQuat, DVec3, EulerRot};
use serde::{Deserialize, Serialize};

use crate::biped::{ankle, hanging};
use crate::math::{Curve, swing};
use crate::rig::{Bone, Rig, Side};
use crate::{Error, Result};

pub const FORMAT: &str = "aviato-recording-1";

/// The `[base]` section of a clip.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Base {
    /// Recording file, relative to the folder of the clip or to one above it.
    pub recording: PathBuf,
    /// Frame of the recording at frame 0 of the clip.
    #[serde(default)]
    pub from: f64,
    /// 2 plays the recording twice as fast. Turns slow motion into real time.
    #[serde(default = "one")]
    pub speed: f64,
    /// Frames over which a changed pose returns to the recording, on both sides of its key.
    #[serde(default = "default_fade")]
    pub fade: f64,
    /// Channels to leave out, so that they stay at rest or follow the keys alone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skip: Vec<String>,
    #[serde(skip)]
    pub(crate) data: Option<Arc<Recording>>,
}

fn one() -> f64 {
    1.0
}

fn default_fade() -> f64 {
    4.0
}

/// Motion of a person as a file: `aviato video` writes it, and any other tool may.
///
/// Axes are those of glTF, in metres: +X is the person's left, +Y is up, +Z is forward.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct Recording {
    pub format: String,
    pub fps: f64,
    /// What made it, for example "GEM-X".
    #[serde(default)]
    pub made_by: String,
    #[serde(default)]
    pub video: Option<Video>,
    /// Names of the points below: engine bone names, of which `REQUIRED` must be there.
    pub bones: Vec<String>,
    /// Where each point is when the person stands upright on the ground at the origin, facing forward.
    pub rest: Vec<[f64; 3]>,
    /// `[frame][bone]`
    pub positions: Vec<Vec<[f64; 3]>>,
    /// `[frame][bone]`: how far the bone is turned from the rest pose, as a quaternion `[x, y, z, w]`.
    pub turns: Vec<Vec<[f64; 4]>>,
    /// How sure it is that a foot stands still, 0 to 1 per frame. Keys are "foot_r" and "foot_l".
    #[serde(default)]
    pub contacts: BTreeMap<String, Vec<f64>>,
    /// Share of the frames in which the legs are in the picture. Unseen legs are guesses.
    #[serde(default = "one")]
    pub legs_seen: f64,
}

/// The part of a video that a recording was made from.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct Video {
    pub file: PathBuf,
    /// Seconds.
    pub start: f64,
    pub duration: f64,
    pub fps: f64,
}

pub const REQUIRED: [&str; 18] = [
    "hips",
    "spine",
    "chest",
    "head",
    "upper_arm_r",
    "lower_arm_r",
    "hand_r",
    "upper_leg_r",
    "lower_leg_r",
    "foot_r",
    "toes_r",
    "upper_arm_l",
    "lower_arm_l",
    "hand_l",
    "upper_leg_l",
    "lower_leg_l",
    "foot_l",
    "toes_l",
];

impl Recording {
    pub fn load(path: &Path) -> Result<Self> {
        let bad = |what: String| Error::Invalid(format!("{}: {what}", path.display()));
        let recording: Self =
            serde_json::from_slice(&crate::read(path)?).map_err(|e| bad(format!("not a recording: {e}")))?;
        recording.validate().map_err(|e| bad(e.to_string()))?;
        Ok(recording)
    }

    pub fn validate(&self) -> Result<()> {
        let invalid = |what: String| Err(Error::Invalid(what));
        if self.format != FORMAT {
            return invalid(format!("format is \"{}\", this version reads \"{FORMAT}\"", self.format));
        }
        if !(self.fps.is_finite() && self.fps > 0.0) {
            return invalid("fps must be above 0".into());
        }
        if self.positions.len() < 2 || self.turns.len() != self.positions.len() {
            return invalid("needs at least 2 frames, with as many turns as positions".into());
        }
        if let Some(missing) = REQUIRED.iter().find(|n| !self.bones.iter().any(|b| b == *n)) {
            return invalid(format!("has no bone \"{missing}\""));
        }
        let count = self.bones.len();
        let whole = self.rest.len() == count
            && self.positions.iter().all(|f| f.len() == count)
            && self.turns.iter().all(|f| f.len() == count)
            && self.contacts.values().all(|c| c.len() == self.positions.len());
        let finite = self.rest.iter().chain(self.positions.iter().flatten()).flatten().all(|v| v.is_finite())
            && self.turns.iter().flatten().all(|q| DQuat::from_array(*q).length() > 0.5);
        if !(whole && finite) {
            return invalid("a frame has missing or broken values".into());
        }
        Ok(())
    }

    /// Index of the last frame.
    pub fn last(&self) -> usize {
        self.positions.len() - 1
    }

    pub fn index(&self, bone: &str) -> usize {
        self.bones.iter().position(|b| b == bone).expect("checked when the recording was read")
    }

    /// Place of a point in engine space.
    pub fn at(&self, frame: usize, bone: usize) -> DVec3 {
        engine(self.positions[frame][bone])
    }

    fn turn(&self, frame: usize, bone: usize) -> DMat3 {
        let q = DQuat::from_array(self.turns[frame][bone]).normalize();
        // The same turn, seen from axes that are themselves turned.
        DMat3::from_quat(DQuat::from_xyzw(q.x, -q.z, q.y, q.w))
    }
}

fn engine([x, y, z]: [f64; 3]) -> DVec3 {
    DVec3::new(x, -z, y)
}

impl Base {
    /// Finds and reads the recording. Versions and variants of a clip are kept in folders of their
    /// own, so it is looked for in every folder above the clip too.
    pub(crate) fn open(&mut self, clip: &Path) -> Result<()> {
        let Some(path) = find_above(clip, &self.recording) else {
            return Err(Error::Invalid(format!(
                "base: there is no recording {} beside the clip or in a folder above it",
                self.recording.display()
            )));
        };
        self.data = Some(Arc::new(Recording::load(&path)?));
        Ok(())
    }

    pub(crate) fn validate(&self) -> Result<()> {
        if !(self.speed.is_finite() && self.speed > 0.0 && self.from.is_finite() && self.from >= 0.0) {
            return Err(Error::Invalid("base: speed must be above 0, and from must not be below 0".into()));
        }
        if !(self.fade.is_finite() && self.fade >= 1.0) {
            return Err(Error::Invalid("base: fade must be at least 1".into()));
        }
        Ok(())
    }
}

/// A video that shows how the motion should look, beside the clip.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Reference {
    /// Relative to the folder of the clip or to one above it.
    pub video: PathBuf,
    /// Second of the video at frame 0 of the clip.
    #[serde(default)]
    pub start: f64,
    /// 2 plays the video twice as fast. Turns slow motion into real time.
    #[serde(default = "one")]
    pub speed: f64,
}

impl Reference {
    pub(crate) fn validate(&self) -> Result<()> {
        if !(self.speed.is_finite() && self.speed > 0.0 && self.start.is_finite() && self.start >= 0.0) {
            return Err(Error::Invalid("reference: speed must be above 0, and start must not be below 0".into()));
        }
        Ok(())
    }

    /// Second of the video that belongs to a frame of the clip.
    pub fn second(&self, clip: &crate::Clip, frame: f64) -> f64 {
        self.start + frame / clip.fps * self.speed
    }

    /// The video file of a clip that is kept at `clip`.
    pub fn find(&self, clip: &Path) -> Option<PathBuf> {
        find_above(clip, &self.video)
    }
}

impl crate::Clip {
    /// The video named in the clip, or the one that its recording was made from.
    pub fn shown_beside(&self) -> Option<Reference> {
        self.reference.clone().or_else(|| {
            let base = self.base.as_ref()?;
            let recording = base.data.as_ref()?;
            let video = recording.video.as_ref()?;
            Some(Reference {
                video: video.file.clone(),
                start: video.start + base.from / recording.fps,
                speed: base.speed,
            })
        })
    }
}

/// A file named in a clip, in the clip's folder or in any folder above.
fn find_above(clip: &Path, file: &Path) -> Option<PathBuf> {
    let clip = std::path::absolute(clip).unwrap_or_else(|_| clip.to_owned());
    clip.ancestors().skip(1).map(|folder| folder.join(file)).find(|p| p.is_file())
}

/// The recording as channel values, one for each frame of the clip.
pub(crate) struct Layer {
    channels: HashMap<String, Vec<Vec<f64>>>,
}

impl Layer {
    /// `None` when the clip has no base.
    pub fn of(clip: &crate::Clip, rig: &Rig) -> Option<Self> {
        let base = clip.base.as_ref()?;
        let recording = base.data.as_ref()?;
        let mut channels = fit(recording, rig);
        let step = base.speed * recording.fps / clip.fps;
        for values in channels.values_mut() {
            *values = (0..=clip.frames).map(|f| sample(values, base.from + f as f64 * step)).collect();
        }
        if clip.in_place || clip.looped {
            stay_in_place(&mut channels, clip.frames);
        }
        if clip.looped {
            channels.values_mut().for_each(|values| close_loop(values));
        }
        channels.retain(|name, _| !base.skip.contains(name));
        Some(Self { channels })
    }

    pub fn at(&self, channel: &str, frame: f64) -> Option<Vec<f64>> {
        Some(sample(self.channels.get(channel)?, frame))
    }
}

/// The value at each key is exactly what the key says. Around it the difference from the recording
/// fades out, so everything that was not changed keeps the detail of the recording.
pub(crate) fn corrections(
    layer: &Layer,
    channel: &str,
    keys: &[(f64, Vec<f64>)],
    fade: f64,
    last: f64,
) -> Option<Curve> {
    let mut out: Vec<(f64, Vec<f64>)> = Vec::new();
    for (i, (frame, value)) in keys.iter().enumerate() {
        let recorded = layer.at(channel, *frame)?;
        let nothing = vec![0.0; value.len()];
        match i.checked_sub(1).map(|before| keys[before].0) {
            // Close to an end of the clip the change simply holds until that end.
            None if *frame > fade => out.push((frame - fade, nothing.clone())),
            Some(before) if frame - before > 2.0 * fade => {
                out.push((before + fade, nothing.clone()));
                out.push((frame - fade, nothing.clone()));
            }
            _ => {}
        }
        let change = value.iter().zip(&recorded).map(|(wanted, is)| {
            let off = wanted - is;
            if is_turn(channel) { off - 360.0 * (off / 360.0).round() } else { off }
        });
        out.push((*frame, change.collect()));
        if i + 1 == keys.len() && last - frame > fade {
            out.push((frame + fade, nothing));
        }
    }
    (!out.is_empty()).then(|| Curve::new(&out, None))
}

fn is_turn(channel: &str) -> bool {
    matches!(channel, "hips_turn" | "spine" | "chest" | "head" | "hand_l" | "foot_r_turn" | "foot_l_turn")
}

fn sample(values: &[Vec<f64>], at: f64) -> Vec<f64> {
    let at = at.clamp(0.0, (values.len() - 1) as f64);
    let (i, t) = (at.floor() as usize, at.fract());
    let next = &values[(i + 1).min(values.len() - 1)];
    values[i].iter().zip(next).map(|(a, b)| a + (b - a) * t).collect()
}

/// Takes the way that the person covered out of the hips and the feet, so that the clip ends above
/// the place where it began.
fn stay_in_place(channels: &mut HashMap<String, Vec<Vec<f64>>>, frames: usize) {
    let Some(hips) = channels.get("hips") else { return };
    let way: Vec<f64> = (0..2).map(|d| hips[frames][d] - hips[0][d]).collect();
    for name in ["hips", "foot_r", "foot_l"] {
        for (f, value) in channels.get_mut(name).into_iter().flatten().enumerate() {
            for d in 0..2 {
                value[d] -= way[d] * f as f64 / frames as f64;
            }
        }
    }
}

/// Bends the last quarter towards the first frame, which the last frame of a loop repeats.
fn close_loop(values: &mut [Vec<f64>]) {
    let last = values.len() - 1;
    let gap: Vec<f64> = values[0].iter().zip(&values[last]).map(|(a, b)| a - b).collect();
    let start = last - (last / 4).max(1).min(last);
    for (f, value) in values.iter_mut().enumerate().skip(start) {
        let t = (f - start) as f64 / (last - start) as f64;
        let share = t * t * (3.0 - 2.0 * t);
        value.iter_mut().zip(&gap).for_each(|(v, g)| *v += g * share);
    }
}

/// Channel values that put the character where the person was, frame by frame.
pub fn fit(recording: &Recording, rig: &Rig) -> HashMap<String, Vec<Vec<f64>>> {
    let count = recording.positions.len();
    let bone = |name: &str| recording.index(name);
    let rest = |name: &str| engine(recording.rest[bone(name)]);
    let length = |a: &str, b: &str| rest(a).distance(rest(b));
    // Steps and the height of the hips are measured in legs.
    let leg = length("upper_leg_r", "lower_leg_r") + length("lower_leg_r", "foot_r");
    let rig_leg = rig.length(Bone::UpperLeg(Side::Right), Bone::LowerLeg(Side::Right))
        + rig.length(Bone::LowerLeg(Side::Right), Bone::Foot(Side::Right));
    let scale = rig_leg / leg;
    let mut out: HashMap<String, Vec<Vec<f64>>> = HashMap::new();
    let mut set = |name: String, values: Vec<Vec<f64>>| {
        out.insert(name, values);
    };

    let turns = |name: &str| -> Vec<DMat3> { (0..count).map(|f| recording.turn(f, bone(name))).collect() };
    let (hips, spine, chest, head) = (turns("hips"), turns("spine"), turns("chest"), turns("head"));
    let relative = |a: &[DMat3], b: &[DMat3]| a.iter().zip(b).map(|(a, b)| a.transpose() * *b).collect::<Vec<_>>();
    set("hips_turn".into(), angles(&hips));
    set("spine".into(), angles(&relative(&hips, &spine)));
    set("chest".into(), angles(&relative(&spine, &chest)));
    set("head".into(), angles(&relative(&chest, &head)));
    let hips_yaw: Vec<f64> = angles(&hips).iter().map(|a| a[1]).collect();
    let moved = |f: usize, name: &str| (recording.at(f, bone(name)) - rest(name)) * scale;
    set("hips".into(), (0..count).map(|f| channel(moved(f, "hips"))).collect());

    for side in Side::BOTH {
        let s = side.suffix();
        let named = |part: &str| format!("{part}_{s}");
        let (upper, lower, hand) = (named("upper_arm"), named("lower_arm"), named("hand"));
        let arm = length(&upper, &lower) + length(&lower, &hand);
        let (mut directions, mut reaches, mut elbows) = (Vec::new(), Vec::new(), Vec::new());
        for (f, chest) in chest.iter().enumerate() {
            let at = |name: &str| recording.at(f, bone(name));
            let to_chest = chest.transpose();
            let to_hand = to_chest * (at(&hand) - at(&upper));
            let direction = to_hand.normalize_or(DVec3::NEG_Z);
            directions.push(channel(direction));
            reaches.push(vec![(to_hand.length() / arm).clamp(0.2, 1.0)]);
            let off = aside(to_chest * (at(&lower) - at(&upper)), direction);
            elbows.push((swing(hanging(side), direction).transpose() * off, arm));
        }
        set(format!("arm_{s}"), directions);
        set(format!("reach_{s}"), reaches);
        set(format!("elbow_{s}"), steady(&elbows, DVec3::Y));

        let (upper, lower, foot) = (named("upper_leg"), named("lower_leg"), named("foot"));
        let foot_turns: Vec<Vec<f64>> = foot_angles(&turns(&foot));
        let (mut feet, mut knees) = (Vec::new(), Vec::new());
        for f in 0..count {
            let at = |name: &str| recording.at(f, bone(name));
            let [pitch, yaw] = foot_turns[f][..] else { unreachable!() };
            // The rig's ankle moves when its foot rolls. What is left is the step itself.
            let rolled = DMat3::from_rotation_z(yaw.to_radians()) * ankle(rig, side, pitch);
            let flat = ankle(rig, side, 0.0);
            feet.push(channel(flat + moved(f, &foot) - rolled));
            let along = (at(&foot) - at(&upper)).normalize_or(DVec3::NEG_Z);
            let off = swing(DVec3::NEG_Z, along).transpose() * aside(at(&lower) - at(&upper), along);
            let half_yaw = DMat3::from_rotation_z(((hips_yaw[f] + yaw) / 2.0).to_radians());
            knees.push((half_yaw.transpose() * off * DVec3::new(1.0, 1.0, 0.0), leg));
        }
        set(format!("foot_{s}"), feet);
        set(format!("foot_{s}_turn"), foot_turns);
        set(format!("knee_{s}"), steady(&knees, DVec3::NEG_Y));
    }
    out
}

/// Engine space to `[left, forward, up]`.
fn channel(v: DVec3) -> Vec<f64> {
    vec![v.x, -v.y, v.z]
}

/// The part of `v` across `direction`.
fn aside(v: DVec3, direction: DVec3) -> DVec3 {
    v - direction * v.dot(direction)
}

/// `[pitch, yaw, roll]` in degrees, without jumps from one frame to the next.
fn angles(turns: &[DMat3]) -> Vec<Vec<f64>> {
    let mut last = [0.0; 3];
    turns
        .iter()
        .map(|turn| {
            let (yaw, pitch, roll) = turn.to_euler(EulerRot::ZXY);
            let near = |values: [f64; 3]| {
                let mut out = [0.0; 3];
                for d in 0..3 {
                    out[d] = values[d] - 360.0 * ((values[d] - last[d]) / 360.0).round();
                }
                let far: f64 = out.iter().zip(&last).map(|(a, b)| (a - b).abs()).sum();
                (far, out)
            };
            let [pitch, yaw, roll] = [pitch, yaw, roll].map(f64::to_degrees);
            // Every turn can be written in two ways.
            let (one, other) = (near([pitch, yaw, roll]), near([180.0 - pitch, yaw + 180.0, roll + 180.0]));
            last = if one.0 <= other.0 { one.1 } else { other.1 };
            last.to_vec()
        })
        .collect()
}

/// `[heel lift, yaw]` in degrees.
fn foot_angles(turns: &[DMat3]) -> Vec<Vec<f64>> {
    let mut last = 0.0;
    turns
        .iter()
        .map(|turn| {
            let toes = *turn * DVec3::NEG_Y;
            let level = toes.truncate().length();
            // A foot that points straight down has no yaw of its own.
            if level > 0.15 {
                let yaw = toes.x.atan2(-toes.y).to_degrees();
                last = yaw - 360.0 * ((yaw - last) / 360.0).round();
            }
            vec![(-toes.z).atan2(level).to_degrees(), last]
        })
        .collect()
}

/// Directions in which a joint bends. A straight limb does not show one, so it takes the direction
/// from the frames around it, or `usual` if they do not show one either.
fn steady(bends: &[(DVec3, f64)], usual: DVec3) -> Vec<Vec<f64>> {
    const REACH: isize = 12;
    let weigh = |i: usize, sigma: f64| {
        let mut sum = DVec3::ZERO;
        for step in -REACH..=REACH {
            let Some((off, _)) = i.checked_add_signed(step).and_then(|j| bends.get(j)) else { continue };
            sum += *off * (-(step as f64 / sigma).powi(2) / 2.0).exp();
        }
        sum
    };
    let mut last = usual;
    (0..bends.len())
        .map(|i| {
            let (off, length) = bends[i];
            let clear = (off.length() / length / 0.06).clamp(0.0, 1.0);
            let around = weigh(i, 4.0);
            let mixed = off.normalize_or_zero() * clear + around.normalize_or_zero() * (1.0 - clear);
            last = mixed.try_normalize().unwrap_or(last);
            channel(last)
        })
        .collect()
}

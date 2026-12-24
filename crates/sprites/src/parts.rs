//! A character made of separate pictures, and its clips.
//!
//! Everything is measured in pixels of one common drawing that shows the whole figure at rest:
//! x to the right, y down. In clips the offsets are `[right, up]`.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use animwright_core::clip::{Vary, check_length, explain};
use animwright_core::math::Curve;
use anyhow::{Context, Result, bail};
use glam::{DAffine2, DMat2, DVec2};
use image::RgbaImage;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::atlas::{Atlas, Strip};
use crate::picture::{Paper, bounds};
use crate::settings::{Direction, Settings, begins, thin};

/// Value of `kind` in the `character.toml` of such a character.
pub const KIND: &str = "parts";

/// Whether this `character.toml` describes a character made of parts. Reads nothing else.
pub fn is_puppet(character: &Path) -> bool {
    #[derive(Deserialize)]
    struct Head {
        kind: Option<String>,
    }
    let text = std::fs::read_to_string(character).unwrap_or_default();
    toml::from_str::<Head>(&text).is_ok_and(|h| h.kind.as_deref() == Some(KIND))
}

/// The `character.toml` of a character made of parts.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Drawing {
    pub kind: String,
    /// Where the figure looks: "right", the default, or another direction.
    #[serde(default = "right")]
    pub facing: Direction,
    /// The point on the ground under the figure. Without it, the middle of the lowest edge.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ground: Option<[f64; 2]>,
    /// From the front to the back, as layers in a drawing program.
    #[serde(rename = "part")]
    pub parts: Vec<Part>,
    #[serde(default, rename = "limb", skip_serializing_if = "Vec::is_empty")]
    pub limbs: Vec<Limb>,
}

/// Farther than any drawing goes, in pixels.
const FARTHEST: f64 = 100_000.0;

impl Drawing {
    fn check_numbers(&self) -> Result<()> {
        let good = |point: &[f64; 2]| point.iter().all(|v| v.abs() <= FARTHEST);
        let points = self.ground.iter().map(|p| ("ground".to_owned(), p));
        let parts = self.parts.iter().flat_map(|p| {
            [(format!("part \"{}\": at", p.name), &p.at), (format!("part \"{}\": pivot", p.name), &p.pivot)]
        });
        let tips = self.limbs.iter().map(|l| (format!("limb \"{}\": tip", l.name), &l.tip));
        if let Some((what, _)) = points.chain(parts).chain(tips).find(|(_, point)| !good(point)) {
            bail!("{what} needs two numbers from -{FARTHEST} to {FARTHEST}");
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Part {
    pub name: String,
    /// A PNG, relative to this file.
    pub image: PathBuf,
    /// Other pictures that a pose may show instead, by name. They lie in the same place.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub images: BTreeMap<String, PathBuf>,
    /// Where the top left corner of the picture lies in the common drawing.
    #[serde(default)]
    pub at: [f64; 2],
    /// The point it turns around, in the common drawing.
    pub pivot: [f64; 2],
    /// The part that carries it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
}

/// Two parts that bend like a leg or an arm, so that their end goes where a pose puts it.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Limb {
    pub name: String,
    /// The upper and the lower part. A third one, such as a foot, keeps its own angle at the end.
    pub parts: Vec<String>,
    /// The end of the lower part, in the common drawing.
    pub tip: [f64; 2],
    /// Where the joint points: "right", the default, or "left".
    #[serde(default)]
    pub bend: Bend,
    /// It stands on the ground at rest, so it must not slide there.
    #[serde(default)]
    pub stands: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Bend {
    #[default]
    Right,
    Left,
}

fn right() -> Direction {
    Direction::Right
}

/// What a pose may say about a part. A number alone is its turn.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(untagged)]
pub enum Value {
    Turn(f64),
    /// End of a limb, or the whole figure for `root`: offset from rest, `[right, up]`.
    Offset([f64; 2]),
    Full(Full),
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields, default)]
pub struct Full {
    /// Degrees clockwise, relative to the parent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turn: Option<f64>,
    /// Offset of the pivot, `[right, up]` along the parent.
    #[serde(rename = "move", skip_serializing_if = "Option::is_none")]
    pub moved: Option<[f64; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scale: Option<[f64; 2]>,
    /// Draw it right in front of this part, until another key says otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub over: Option<String>,
    /// Draw it right behind this part.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub under: Option<String>,
    /// Show this one of the part's `images`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
}

pub type Pose = BTreeMap<String, Value>;

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Key {
    pub frame: f64,
    pub pose: Option<String>,
    pub phase: Option<String>,
    #[serde(default, skip_serializing_if = "Pose::is_empty")]
    pub set: Pose,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields, default)]
pub struct Require {
    /// Frame at which `hit_with` must be moving fastest, give or take one.
    pub hit_frame: Option<usize>,
    /// The part that strikes.
    pub hit_with: Option<String>,
    /// Pixels of the drawing. A fiftieth of the figure's height if left out.
    pub max_slide: Option<f64>,
    pub max_reach_miss: Option<f64>,
    pub max_below_ground: Option<f64>,
    /// Degrees per frame, for any part.
    pub max_turn: Option<f64>,
}

/// A clip of a character made of parts. It is written like a 3D clip, but its channels are the
/// parts, the limbs and `root`.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PuppetClip {
    pub name: String,
    pub frames: usize,
    #[serde(default = "default_fps")]
    pub fps: f64,
    #[serde(default, rename = "loop")]
    pub looped: bool,
    #[serde(default)]
    pub in_place: bool,
    #[serde(default)]
    pub require: Require,
    #[serde(default)]
    pub lag: BTreeMap<String, f64>,
    #[serde(default)]
    pub pose: BTreeMap<String, Pose>,
    #[serde(rename = "key")]
    pub keys: Vec<Key>,
    /// What `animwright vary` may change.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub vary: Vec<Vary>,
}

impl PuppetClip {
    pub fn to_toml(&self) -> Result<String> {
        Ok(toml::to_string(self)?)
    }
}

fn default_fps() -> f64 {
    30.0
}

/// A loaded character.
pub struct Puppet {
    pub drawing: Drawing,
    /// Pictures of each part by name, the usual one under "".
    images: Vec<HashMap<String, RgbaImage>>,
    /// Every part after its parent.
    order: Vec<usize>,
    pub ground: DVec2,
    /// Height of the figure at rest.
    pub height: f64,
    /// The point of each part that is farthest from its pivot.
    ends: Vec<DVec2>,
}

/// One part in one frame.
#[derive(Debug, Clone)]
pub struct Placed {
    pub part: usize,
    /// Takes a point of the common drawing at rest to where it is now.
    pub place: DAffine2,
    pub image: String,
}

#[derive(Debug, Clone)]
pub struct PuppetFrame {
    /// From the back to the front.
    pub parts: Vec<Placed>,
    /// End of each limb, in the order of the limbs.
    pub tips: Vec<DVec2>,
    /// How far each limb is from where the pose puts it.
    pub missed_by: Vec<f64>,
}

impl PuppetFrame {
    pub fn placed(&self, part: usize) -> DAffine2 {
        self.parts.iter().find(|p| p.part == part).map_or(DAffine2::IDENTITY, |p| p.place)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Measured {
    /// "hit", "slide", "ground", "reach" or "turn", as for 3D clips.
    pub kind: &'static str,
    pub what: String,
    pub from: usize,
    pub to: usize,
    pub value: f64,
    pub limit: f64,
    pub passed: bool,
}

#[derive(Debug, Clone)]
pub struct PuppetReport {
    pub checks: Vec<Measured>,
    pub fastest: Option<usize>,
}

impl PuppetReport {
    pub fn passed(&self) -> bool {
        self.checks.iter().all(|c| c.passed)
    }

    /// How much of the limits is used up, all checks together.
    pub fn strain(&self) -> f64 {
        self.checks.iter().map(|c| c.value / c.limit.max(1e-9)).sum()
    }
}

impl Puppet {
    pub fn load(character: &Path) -> Result<Self> {
        let shown = character.display();
        let text = std::fs::read_to_string(character).with_context(|| format!("cannot read {shown}"))?;
        let drawing: Drawing = toml::from_str(&text)
            .map_err(|e| {
                let mut error = e.to_string();
                if error.contains("missing field") {
                    error = format!(
                        "{}\na character of parts needs kind = \"parts\" and [[part]] sections with `name`, `image` and `pivot`",
                        error.trim_end()
                    );
                }
                anyhow::anyhow!(error)
            })
            .with_context(|| format!("cannot use {shown}"))?;
        let folder = character.parent().unwrap_or(Path::new(""));
        Self::build(drawing, |path| {
            let path = folder.join(path);
            Ok(image::open(&path).with_context(|| format!("cannot read the picture {}", path.display()))?.to_rgba8())
        })
        .with_context(|| format!("cannot use {shown}"))
    }

    pub(crate) fn build(drawing: Drawing, read: impl Fn(&Path) -> Result<RgbaImage>) -> Result<Self> {
        if drawing.kind != KIND {
            bail!("kind is not \"{KIND}\"");
        }
        drawing.check_numbers()?;
        let index = |name: &str| drawing.parts.iter().position(|p| p.name == name);
        let mut names: Vec<&str> = vec!["root"];
        for name in drawing.parts.iter().map(|p| &p.name).chain(drawing.limbs.iter().map(|l| &l.name)) {
            if names.contains(&name.as_str()) {
                bail!("the name \"{name}\" is used twice, or is \"root\"");
            }
            names.push(name);
        }
        let mut order: Vec<usize> = Vec::new();
        for part in &drawing.parts {
            if let Some(parent) = &part.parent
                && index(parent).is_none()
            {
                bail!("part \"{}\": there is no part \"{parent}\" to carry it", part.name);
            }
        }
        while order.len() < drawing.parts.len() {
            let ready = (0..drawing.parts.len()).find(|i| {
                let parent = drawing.parts[*i].parent.as_deref().and_then(index);
                !order.contains(i) && parent.is_none_or(|p| order.contains(&p))
            });
            order.push(ready.context("some parts carry each other in a circle")?);
        }
        for limb in &drawing.limbs {
            let place = format!("limb \"{}\"", limb.name);
            if !(2..=3).contains(&limb.parts.len()) {
                bail!("{place} needs two parts, or three with a foot");
            }
            for pair in limb.parts.windows(2) {
                let lower = index(&pair[1]).with_context(|| format!("{place}: there is no part \"{}\"", pair[1]))?;
                if drawing.parts[lower].parent.as_ref() != Some(&pair[0]) {
                    bail!("{place}: \"{}\" must have \"{}\" as its parent", pair[1], pair[0]);
                }
            }
        }

        let mut images = Vec::new();
        let mut ends = Vec::new();
        let mut low = DVec2::INFINITY;
        let mut high = DVec2::NEG_INFINITY;
        for part in &drawing.parts {
            let mut own = HashMap::from([(String::new(), read(&part.image)?)]);
            for (name, path) in &part.images {
                own.insert(name.clone(), read(path)?);
            }
            let image = &own[""];
            let [left, top, right, bottom] = bounds(image)
                .with_context(|| format!("the picture of part \"{}\" is empty", part.name))?
                .map(f64::from);
            let at = DVec2::from(part.at);
            low = low.min(at + DVec2::new(left, top));
            high = high.max(at + DVec2::new(right, bottom));
            let pivot = DVec2::from(part.pivot);
            let end = image
                .enumerate_pixels()
                .filter(|(_, _, p)| p[3] >= 128)
                .map(|(x, y, _)| at + DVec2::new(f64::from(x) + 0.5, f64::from(y) + 0.5))
                .max_by(|a, b| a.distance_squared(pivot).total_cmp(&b.distance_squared(pivot)));
            ends.push(end.unwrap_or(pivot));
            images.push(own);
        }
        if drawing.parts.is_empty() {
            bail!("there is no [[part]]");
        }
        let ground = drawing.ground.map_or(DVec2::new((low.x + high.x) / 2.0, high.y), DVec2::from);
        let height = (ground.y - low.y).max(1.0);
        Ok(Self { drawing, images, order, ground, height, ends })
    }

    pub fn part(&self, name: &str) -> Option<usize> {
        self.drawing.parts.iter().position(|p| p.name == name)
    }

    pub fn image(&self, part: usize) -> &RgbaImage {
        &self.images[part][""]
    }

    /// All the pictures of a part by name, the usual one under "".
    pub fn images(&self, part: usize) -> &HashMap<String, RgbaImage> {
        &self.images[part]
    }

    pub fn describe(&self) -> String {
        let mut lines = vec![format!(
            "a character of {} parts, {:.0} px high, looks {}, stands at [{:.0}, {:.0}]. Parts from the front to the back:",
            self.drawing.parts.len(),
            self.height,
            self.drawing.facing.name(),
            self.ground.x,
            self.ground.y
        )];
        for (part, end) in self.drawing.parts.iter().zip(&self.ends) {
            let [x, y] = part.pivot;
            let parent = part.parent.as_deref().unwrap_or("nothing");
            let length = end.distance(DVec2::from(part.pivot));
            let mut line = format!("{:<14} pivot [{x:.0}, {y:.0}]  length {length:.0}  carried by {parent}", part.name);
            if !part.images.is_empty() {
                line.push_str(&format!("  images {}", part.images.keys().cloned().collect::<Vec<_>>().join(", ")));
            }
            lines.push(line);
        }
        for limb in &self.drawing.limbs {
            let joints = self.limb_rest(limb);
            let reach = joints[0].distance(joints[1]) + joints[1].distance(joints[2]);
            lines.push(format!(
                "limb {:<9} {}  reach {reach:.0}{}",
                limb.name,
                limb.parts.join(" > "),
                if limb.stands { "  stands on the ground" } else { "" }
            ));
        }
        lines.join("\n")
    }

    /// Hip, knee and ankle of a limb at rest.
    fn limb_rest(&self, limb: &Limb) -> [DVec2; 3] {
        let pivot = |i: usize| self.part(&limb.parts[i]).map_or(DVec2::ZERO, |p| self.drawing.parts[p].pivot.into());
        [pivot(0), pivot(1), limb.tip.into()]
    }

    /// Reads a clip and checks that this character has everything that it moves.
    pub fn clip(&self, path: &Path) -> Result<PuppetClip> {
        let text = std::fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
        self.parse(&text).with_context(|| format!("cannot use {}", path.display()))
    }

    pub fn parse(&self, text: &str) -> Result<PuppetClip> {
        let clip: PuppetClip = toml::from_str(text).map_err(|e| anyhow::anyhow!(explain(&e)))?;
        self.validate(&clip)?;
        Ok(clip)
    }

    pub(crate) fn validate(&self, clip: &PuppetClip) -> Result<()> {
        check_length(clip.frames, clip.fps).map_err(anyhow::Error::msg)?;
        let require = &clip.require;
        let limits = [
            ("max_slide", require.max_slide),
            ("max_reach_miss", require.max_reach_miss),
            ("max_below_ground", require.max_below_ground),
            ("max_turn", require.max_turn),
        ];
        if let Some((name, _)) = limits.iter().find(|(_, v)| v.is_some_and(|v| !(v.is_finite() && v >= 0.0))) {
            bail!("require: {name} must be a number, 0 or more");
        }
        if clip.keys.is_empty() {
            bail!("the clip has no [[key]]");
        }
        let last = clip.frames as f64;
        for pair in clip.keys.windows(2) {
            if pair[1].frame <= pair[0].frame {
                bail!("key at frame {} must come after frame {}", pair[1].frame, pair[0].frame);
            }
        }
        for (name, pose) in &clip.pose {
            self.check_pose(&format!("pose \"{name}\""), pose)?;
        }
        for key in &clip.keys {
            let place = format!("key at frame {}", key.frame);
            if !(0.0..=last).contains(&key.frame) {
                bail!("{place} is outside the clip (0 to {last})");
            }
            if clip.looped && key.frame == last {
                bail!("{place}: in a loop the last frame repeats frame 0, remove this key");
            }
            if let Some(name) = &key.pose
                && !clip.pose.contains_key(name)
            {
                bail!(
                    "{place}: no pose \"{name}\", there are: {}",
                    clip.pose.keys().cloned().collect::<Vec<_>>().join(", ")
                );
            }
            self.check_pose(&place, &key.set)?;
        }
        for name in clip.lag.keys() {
            self.check_channel("lag", name)?;
        }
        if clip.lag.values().any(|v| !v.is_finite()) {
            bail!("lag needs finite numbers");
        }
        if let Some(name) = &clip.require.hit_with
            && self.part(name).is_none()
        {
            bail!("require: hit_with \"{name}\" is not a part of this character");
        }
        if clip.require.hit_frame.is_some() && clip.require.hit_with.is_none() {
            bail!("require: hit_frame needs hit_with, the part that strikes");
        }
        let frames: Vec<f64> = clip.keys.iter().map(|k| k.frame).collect();
        for vary in &clip.vary {
            vary.validate(&frames)?;
            for channel in &vary.channels {
                self.component(channel).with_context(|| format!("vary \"{}\"", vary.name))?;
            }
        }
        Ok(())
    }

    fn channels(&self) -> Vec<&str> {
        let parts = self.drawing.parts.iter().map(|p| p.name.as_str());
        std::iter::once("root").chain(self.drawing.limbs.iter().map(|l| l.name.as_str())).chain(parts).collect()
    }

    fn check_channel(&self, place: &str, name: &str) -> Result<()> {
        if !self.channels().contains(&name) {
            bail!("{place}: this character has no \"{name}\", there are: {}", self.channels().join(", "));
        }
        Ok(())
    }

    /// The channel and the place in `numbers` that a path such as "head", "head.up" or "leg_r.right" means.
    pub(crate) fn component<'a>(&self, path: &'a str) -> Result<(&'a str, usize)> {
        if self.part(path).is_some() {
            return Ok((path, 0));
        }
        let (name, number) = path.rsplit_once('.').unwrap_or((path, ""));
        self.check_channel(&format!("\"{path}\""), name)?;
        let number = match number {
            "right" => 1,
            "up" => 2,
            "turn" if self.part(name).is_some() => 0,
            "width" if self.part(name).is_some() => 3,
            "height" if self.part(name).is_some() => 4,
            _ if self.part(name).is_some() => {
                bail!("\"{path}\": write {name}.turn, .right, .up, .width or .height")
            }
            _ => bail!("\"{path}\": write {name}.right or {name}.up"),
        };
        Ok((name, number))
    }

    fn check_pose(&self, place: &str, pose: &Pose) -> Result<()> {
        for (name, value) in pose {
            self.check_channel(place, name)?;
            let part = self.part(name);
            let numbers = match value {
                Value::Turn(turn) if part.is_some() => vec![*turn],
                Value::Offset(offset) if part.is_none() => offset.to_vec(),
                Value::Full(full) if part.is_some() => {
                    for other in [&full.over, &full.under].into_iter().flatten() {
                        if self.part(other).is_none() || other == name {
                            bail!("{place}: {name} cannot lie over or under \"{other}\"");
                        }
                    }
                    if let (Some(image), Some(part)) = (&full.image, part)
                        && !self.images[part].contains_key(image)
                    {
                        bail!("{place}: {name} has no picture \"{image}\" in its images");
                    }
                    let pairs = [full.moved, full.scale].into_iter().flatten().flatten();
                    pairs.chain(full.turn).collect()
                }
                _ if part.is_some() => {
                    bail!("{place}: {name} is a part, give it a turn or {{ turn = .., move = [right, up] }}")
                }
                _ => bail!("{place}: {name} needs an offset [right, up]"),
            };
            if numbers.iter().any(|n| !n.is_finite()) {
                bail!("{place}: {name} needs finite numbers");
            }
        }
        Ok(())
    }

    pub fn solve(&self, clip: &PuppetClip) -> Vec<PuppetFrame> {
        let last = clip.frames as f64;
        // A named pose is a whole pose: what it leaves out is at rest there.
        let keyed = |name: &str| -> Vec<(f64, Option<&Value>)> {
            let own = clip.keys.iter().filter_map(|key| match (key.set.get(name), &key.pose) {
                (Some(own), _) => Some((key.frame, Some(own))),
                (None, Some(pose)) => Some((key.frame, clip.pose[pose].get(name))),
                (None, None) => None,
            });
            own.collect()
        };
        let curves: HashMap<&str, Curve> = self
            .channels()
            .into_iter()
            .map(|name| {
                let mut keys: Vec<(f64, Vec<f64>)> = keyed(name).iter().map(|(f, v)| (*f, numbers(*v))).collect();
                if keys.is_empty() {
                    keys.push((0.0, numbers(None)));
                }
                (name, Curve::new(&keys, clip.looped.then_some(last)))
            })
            .collect();
        let steps: Vec<Vec<(f64, Option<&Value>)>> = self.drawing.parts.iter().map(|p| keyed(&p.name)).collect();
        (0..=clip.frames)
            .map(|frame| {
                let at = |name: &str| {
                    let at = frame as f64 - clip.lag.get(name).copied().unwrap_or(0.0);
                    curves[name].at(if clip.looped { at.rem_euclid(last) } else { at.clamp(0.0, last) })
                };
                // Order and pictures do not blend: they hold until the next key of the part.
                let now = if clip.looped { frame % clip.frames } else { frame } as f64;
                let held: Vec<Option<&Full>> = steps
                    .iter()
                    .map(|keys| {
                        let before = keys.iter().rev().find(|(f, _)| *f <= now);
                        match before.or(if clip.looped { keys.last() } else { None })?.1? {
                            Value::Full(full) => Some(full),
                            _ => None,
                        }
                    })
                    .collect();
                self.solve_frame(&at, &held)
            })
            .collect()
    }

    fn solve_frame(&self, at: &dyn Fn(&str) -> Vec<f64>, held: &[Option<&Full>]) -> PuppetFrame {
        let parts = &self.drawing.parts;
        let root = at("root");
        let root = DAffine2::from_translation(DVec2::new(root[1], -root[2]));
        let mut places = vec![root; parts.len()];
        let mut tips = vec![DVec2::ZERO; self.drawing.limbs.len()];
        let mut missed_by = vec![0.0; self.drawing.limbs.len()];
        for &i in &self.order {
            let part = &parts[i];
            let parent = part.parent.as_deref().and_then(|p| self.part(p)).map_or(root, |p| places[p]);
            let values = at(&part.name);
            let pivot = DVec2::from(part.pivot);
            let moved = pivot + DVec2::new(values[1], -values[2]);
            let mut place = parent
                * DAffine2::from_translation(moved)
                * DAffine2::from_scale_angle_translation(
                    DVec2::new(values[3], values[4]),
                    values[0].to_radians(),
                    DVec2::ZERO,
                )
                * DAffine2::from_translation(-pivot);
            for (l, limb) in self.drawing.limbs.iter().enumerate() {
                let [hip, knee, ankle] = self.limb_rest(limb);
                let on = |turn: f64, from: DVec2, to: DVec2| {
                    DAffine2::from_translation(to)
                        * DAffine2::from_mat2(DMat2::from_angle(turn))
                        * DAffine2::from_translation(-from)
                };
                if limb.parts[0] == part.name {
                    let start = parent.transform_point2(moved);
                    let offset = at(&limb.name);
                    let target = ankle + DVec2::new(offset[1], -offset[2]);
                    let [a, b] = [hip.distance(knee), knee.distance(ankle)];
                    let away = target - start;
                    let length = away.length().clamp((a - b).abs() + 1e-6, (a + b) * 0.9999);
                    let straight = away.normalize_or(DVec2::Y);
                    let cos = ((a * a + length * length - b * b) / (2.0 * a * length)).clamp(-1.0, 1.0);
                    // y points down, so for a limb that hangs a joint to the right is counterclockwise.
                    let bend = if limb.bend == Bend::Right { -1.0 } else { 1.0 };
                    let middle = start + DMat2::from_angle(bend * cos.acos()) * straight * a;
                    let end = start + straight * length;
                    tips[l] = end;
                    missed_by[l] = end.distance(target);
                    place = on((knee - hip).angle_to(middle - start), hip, start);
                } else if limb.parts[1] == part.name {
                    let start = parent.transform_point2(knee);
                    place = on((ankle - knee).angle_to(tips[l] - start), knee, start);
                } else if limb.parts.get(2) == Some(&part.name) {
                    let start = parent.transform_point2(pivot);
                    place = on(values[0].to_radians(), pivot, start);
                }
            }
            places[i] = place;
        }
        let mut layers: Vec<usize> = (0..parts.len()).rev().collect();
        for i in (0..parts.len()).rev() {
            let Some(full) = held[i] else { continue };
            let Some((other, front)) =
                full.over.as_ref().map(|o| (o, true)).or(full.under.as_ref().map(|u| (u, false)))
            else {
                continue;
            };
            layers.retain(|l| *l != i);
            if let Some(near) = layers.iter().position(|l| parts[*l].name == *other) {
                layers.insert(near + usize::from(front), i);
            }
        }
        let parts = layers
            .into_iter()
            .map(|part| {
                let image = held[part].and_then(|f| f.image.clone()).unwrap_or_default();
                Placed { part, place: places[part], image }
            })
            .collect();
        PuppetFrame { parts, tips, missed_by }
    }

    /// Mean distance between the same points of two motions: both ends of every part.
    pub(crate) fn difference(&self, a: &[PuppetFrame], b: &[PuppetFrame]) -> f64 {
        let points = |frames: &[PuppetFrame]| -> Vec<DVec2> {
            let parts = self.drawing.parts.iter().zip(&self.ends).enumerate();
            let rest: Vec<(usize, DVec2)> = parts.flat_map(|(i, (p, e))| [(i, p.pivot.into()), (i, *e)]).collect();
            frames.iter().flat_map(|f| rest.iter().map(|(i, p)| f.placed(*i).transform_point2(*p))).collect()
        };
        let (a, b) = (points(a), points(b));
        a.iter().zip(&b).map(|(a, b)| a.distance(*b)).sum::<f64>() / a.len().max(1) as f64
    }

    /// Whether the end of this limb is on the ground.
    pub fn stands(&self, limb: usize, frame: &PuppetFrame) -> bool {
        frame.tips[limb].y > self.drawing.limbs[limb].tip[1] - self.height / 100.0
    }

    pub fn check(&self, clip: &PuppetClip, frames: &[PuppetFrame]) -> PuppetReport {
        let mut checks = Vec::new();
        let small = self.height / 50.0;
        let mut add = |kind, what: String, from: usize, to: usize, value: f64, limit: f64| {
            checks.push(Measured { kind, what, from, to, value, limit, passed: value <= limit });
        };
        for (l, limb) in self.drawing.limbs.iter().enumerate() {
            let missed = frames.iter().map(|f| f.missed_by[l]).enumerate().max_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((frame, value)) = missed {
                let what = format!("{} is out of reach", limb.name);
                add("reach", what, frame, frame, value, clip.require.max_reach_miss.unwrap_or(small));
            }
            if limb.stands {
                let on = |f: &PuppetFrame| self.stands(l, f);
                let (mut start, mut worst) = (0, (0, 0, 0.0));
                while start < frames.len() {
                    let length = frames[start..].iter().take_while(|f| on(f)).count();
                    let stand = &frames[start..start + length];
                    let steps: Vec<f64> = stand.windows(2).map(|w| w[1].tips[l].x - w[0].tips[l].x).collect();
                    // When the figure runs in place, the ground moves evenly under it.
                    let ground = if clip.in_place && !steps.is_empty() {
                        steps.iter().sum::<f64>() / steps.len() as f64
                    } else {
                        0.0
                    };
                    let slide: f64 = steps.iter().map(|s| (s - ground).abs()).sum();
                    if slide > worst.2 {
                        worst = (start, start + length - 1, slide);
                    }
                    start += length.max(1);
                }
                let limit = clip.require.max_slide.unwrap_or(small);
                add("slide", format!("{} slides on the ground", limb.name), worst.0, worst.1, worst.2, limit);
            }
        }
        let deep = (0..self.drawing.parts.len())
            .flat_map(|part| frames.iter().enumerate().map(move |(i, f)| (part, i, f)))
            .map(|(part, frame, f)| {
                (part, frame, (f.placed(part).transform_point2(self.ends[part]).y - self.ground.y).max(0.0))
            })
            .max_by(|a, b| a.2.total_cmp(&b.2));
        if let Some((part, frame, value)) = deep {
            let what = format!("{} is below the ground", self.drawing.parts[part].name);
            add("ground", what, frame, frame, value, clip.require.max_below_ground.unwrap_or(small));
        }
        let turned = (0..self.drawing.parts.len())
            .flat_map(|part| frames.windows(2).enumerate().map(move |(i, w)| (part, i + 1, w)))
            .map(|(part, frame, w)| {
                let axis = |f: &PuppetFrame| f.placed(part).matrix2.x_axis;
                (part, frame, axis(&w[0]).angle_to(axis(&w[1])).abs().to_degrees())
            })
            .filter(|t| t.2.is_finite())
            .max_by(|a, b| a.2.total_cmp(&b.2));
        if let Some((part, frame, value)) = turned {
            let what = format!("{} snaps round in one frame", self.drawing.parts[part].name);
            add("turn", what, frame, frame, value, clip.require.max_turn.unwrap_or(120.0));
        }
        let path = self.strike_path(clip, frames);
        let speeds = path.windows(2).map(|w| w[0].distance(w[1])).enumerate();
        let fastest = speeds.max_by(|a, b| a.1.total_cmp(&b.1)).map(|(i, _)| i + 1);
        if let (Some(wanted), Some(frame)) = (clip.require.hit_frame, fastest) {
            let what = format!("the strike is at frame {frame}, not {wanted}");
            add("hit", what, frame, frame, frame.abs_diff(wanted) as f64, 1.0);
        }
        PuppetReport { checks, fastest }
    }

    /// Where the end of the striking part is in every frame.
    pub fn strike_path(&self, clip: &PuppetClip, frames: &[PuppetFrame]) -> Vec<DVec2> {
        let Some(part) = clip.require.hit_with.as_deref().and_then(|n| self.part(n)) else { return Vec::new() };
        frames.iter().map(|f| f.placed(part).transform_point2(self.ends[part])).collect()
    }

    /// Space that a frame takes to the left, right, up and down of the point on the ground.
    fn reach(&self, frame: &PuppetFrame) -> [f64; 4] {
        frame.parts.iter().fold([0.0f64; 4], |r, placed| {
            let image = &self.images[placed.part][&placed.image];
            let Some([left, top, right, bottom]) = bounds(image).map(|b| b.map(f64::from)) else { return r };
            let at = DVec2::from(self.drawing.parts[placed.part].at);
            [(left, top), (right, top), (left, bottom), (right, bottom)].into_iter().fold(r, |r, (x, y)| {
                let p = placed.place.transform_point2(at + DVec2::new(x, y)) - self.ground;
                [r[0].max(-p.x), r[1].max(p.x), r[2].max(-p.y), r[3].max(p.y)]
            })
        })
    }

    /// The same for all these frames together.
    pub fn reach_of(&self, frames: &[&PuppetFrame]) -> [f64; 4] {
        let largest = |a: [f64; 4], b: [f64; 4]| std::array::from_fn(|i| a[i].max(b[i]));
        frames.iter().map(|f| self.reach(f)).fold([0.0; 4], largest)
    }

    /// Draws a frame with the ground point at `pivot`. `scale` is pixels per pixel of the drawing.
    pub fn draw(&self, frame: &PuppetFrame, cell: u32, pivot: DVec2, scale: f64, crisp: bool) -> RgbaImage {
        let mut paper = Paper::new([cell; 2], scale);
        let view = DAffine2::from_translation(pivot)
            * DAffine2::from_scale(DVec2::splat(scale))
            * DAffine2::from_translation(-self.ground);
        for placed in &frame.parts {
            let at = DAffine2::from_translation(self.drawing.parts[placed.part].at.into());
            // Small pixels of a large drawing blend; large ones stay sharp.
            let sharp = crisp && scale >= 1.0;
            paper.put(&self.images[placed.part][&placed.image], view * placed.place * at, sharp);
        }
        paper.finish(crisp)
    }

    /// The scale, the cell and the pivot in which all these frames fit.
    pub(crate) fn fit(&self, frames: &[&PuppetFrame], settings: &Settings) -> Result<(f64, u32, [u32; 2])> {
        let scale = settings.height() / self.height;
        let (cell, pivot) = settings.cell(self.reach_of(frames).map(|r| r * scale))?;
        Ok((scale, cell, pivot))
    }

    /// Draws a clip as sprites. They have the one direction in which the figure is drawn.
    pub fn bake(&self, clip: &PuppetClip, settings: &Settings) -> Result<Atlas> {
        settings.validate()?;
        let motion = self.solve(clip);
        let phases = clip.keys.iter().filter(|k| k.phase.is_some()).map(|k| k.frame.round() as usize);
        let important: Vec<usize> = clip.require.hit_frame.into_iter().chain(phases).collect();
        let kept = thin(clip.frames, clip.looped, settings.frames, &important);
        let frames: Vec<&PuppetFrame> = kept.iter().map(|k| &motion[k.0]).collect();
        let (scale, cell, pivot) = self.fit(&frames, settings)?;
        let at = DVec2::new(f64::from(pivot[0]), f64::from(pivot[1]));
        let drawn = frames.par_iter().map(|f| self.draw(f, cell, at, scale, settings.pixel)).collect();
        let limbs = self.drawing.limbs.iter().enumerate().filter(|(_, limb)| limb.stands);
        let steps = limbs.map(|(l, limb)| {
            let on: Vec<bool> = motion.iter().map(|f| self.stands(l, f)).collect();
            (limb.name.clone(), begins(&on, &kept, clip.looped))
        });
        let atlas = Atlas {
            steps: steps.collect(),
            name: clip.name.clone(),
            strips: vec![Strip { direction: Some(self.drawing.facing), frames: drawn }],
            cell: [cell; 2],
            pivot,
            durations: kept.iter().map(|k| k.1 as f64 * 1000.0 / clip.fps).collect(),
            looped: clip.looped,
            hit: clip.require.hit_frame.and_then(|hit| kept.iter().position(|k| k.0 == hit)),
            pixels_per_unit: None,
            pixel: settings.pixel,
        };
        Ok(atlas.finish(settings.colors))
    }
}

/// Turn, offset and scale. For a limb and `root` only the offset means something.
pub(crate) fn numbers(value: Option<&Value>) -> Vec<f64> {
    let (turn, moved, scale) = match value {
        None => (0.0, [0.0; 2], [1.0; 2]),
        Some(Value::Turn(turn)) => (*turn, [0.0; 2], [1.0; 2]),
        Some(Value::Offset(offset)) => (0.0, *offset, [1.0; 2]),
        Some(Value::Full(f)) => (f.turn.unwrap_or(0.0), f.moved.unwrap_or_default(), f.scale.unwrap_or([1.0; 2])),
    };
    vec![turn, moved[0], moved[1], scale[0], scale[1]]
}

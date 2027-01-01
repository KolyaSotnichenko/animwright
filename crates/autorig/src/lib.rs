//! Gives a skeleton to a model that has none.
//!
//! The joints are marked in a text file beside the model, by the agent or by
//! the person. From it this crate places them in 3D, binds the skin and writes
//! an ordinary skinned GLB, which the rest of Animwright reads like any other.

mod bind;
mod digits;
mod draft;
mod draw;
mod dress;
mod file;
mod fingers;
mod joints;
mod legs;
mod limbs;
mod model;
mod patch;
mod pieces;
mod pose;
mod region;
mod stubs;
mod volume;
mod write;

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use glam::Vec3;
use image::RgbImage;

pub use animwright_core::shell::{Damage, Harm};
pub use bind::{Cut, Weights};
pub use draw::{Painter, Plain, Shown, describe};
pub use file::{Facing, Joint, Kind, Part, Region, RigFile, Side, Soft, Stroke, Up};
pub use fingers::{Finger, Whole, Why};
pub use joints::{BIPED, Bone, Mark};
pub use limbs::Limb;
pub use model::Model;
pub use pose::{TestPose, Torn};

use animwright_core::shell::{Layers, Surface};
use region::Regions;
use volume::Volume;

/// A model, its rig file and the joints that the file marks.
pub struct AutoRig {
    pub path: PathBuf,
    pub file: RigFile,
    pub model: Model,
    volume: Volume,
}

pub struct Bound {
    pub bones: Vec<Bone>,
    /// For every point of every surface of the model.
    pub weights: Vec<Vec<Weights>>,
    pub poses: Vec<TestPose>,
    /// Triangles that are left out, because they only stuck two parts together that now move apart.
    pub cut: Cut,
    /// New skin where a part had grown onto the body and left a hole.
    patch: Option<patch::Patch>,
    /// What the regions of the file became, and what is odd about them and the hands.
    pub regions: Vec<String>,
    /// The hands that move as a whole, and why.
    pub whole: Vec<Whole>,
    /// Whether thin pieces lie over the body, which the checks of clips then watch.
    shells: bool,
}

/// How to look at the model. Everything may be left out.
#[derive(Debug, Clone, Default)]
pub struct Sight {
    /// A joint, a region's bone or a place `left,forward,up` to look at closely.
    pub near: Option<String>,
    pub from: Vec<Side>,
    pub cut: Option<f64>,
    /// Leave out the joints and the colours of the regions.
    pub plain: bool,
}

pub struct Picture {
    pub image: RgbImage,
    /// About the regions: how large they are, their colour in the picture, and what is odd.
    pub regions: Vec<String>,
    /// The fingers in the words of the rig file, so that a wrong one can be copied and corrected.
    pub fingers: Vec<String>,
    /// What was seen of the hand that was looked at closely, and why it was taken for a finger or not.
    pub why: Vec<String>,
}

impl AutoRig {
    /// Opens a rig file, or a model. A model without a rig file gets one, with
    /// guessed joints. One that has a skeleton gets it too, and is then refused
    /// until the file says to replace the skeleton.
    pub fn open(path: &Path, kind: Kind) -> Result<Self> {
        let is_model = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("glb"));
        let at = if is_model { RigFile::beside(path) } else { path.to_owned() };
        if !is_model || at.exists() {
            let file = RigFile::load(&at)?;
            let (model, volume) = read(&at, &file)?;
            return Ok(Self { path: at, file, model, volume });
        }
        // A model with a skeleton gets joints and a file too, so that saying yes to a new one is all that is left.
        let rigged = model::has_skeleton(path);
        let mut file = RigFile { kind, replace_skeleton: rigged, ..RigFile::new(path)? };
        let (mut model, mut volume) = read(&at, &file)?;
        // A new file says `+z`. Many models look another way, and the feet tell which.
        let by_feet = (kind == Kind::Biped).then(|| legs::facing(&volume, &limbs::depth(&volume), model.height));
        if let Some(facing) = by_feet.flatten().filter(|f| *f != file.facing) {
            file.facing = facing;
            // Two copies of a large model need not be in memory at once.
            drop((model, volume));
            (model, volume) = read(&at, &file)?;
            model
                .notes
                .push("`facing` is set by where the feet point; change it if the model looks another way".into());
        }
        file.joints = first(kind, &model, &volume);
        if rigged {
            file.replace_skeleton = false;
            file.save_offering_a_new_skeleton(&at)?;
            bail!("{}", model::has_skeleton_already(&at));
        }
        file.save(&at)?;
        Ok(Self { path: at, file, model, volume })
    }

    /// Replaces all joints with a new guess, for example after `facing` was corrected.
    pub fn guess(&mut self) -> Result<()> {
        self.file.joints = first(self.file.kind, &self.model, &self.volume);
        self.file.save(&self.path)
    }

    pub fn marks(&self) -> Result<Vec<Mark>> {
        joints::marks(&self.file, &self.model, &self.volume)
    }

    /// The middle lines of everything that sticks out of the body, longest way first.
    pub fn limbs(&self) -> Vec<Limb> {
        limbs::limbs(&self.volume, &limbs::depth(&self.volume))
    }

    /// What the agent or the person should know besides the joints.
    pub fn notes(&self) -> Result<Vec<String>> {
        let mut notes = self.model.notes.clone();
        if self.file.kind == Kind::Biped && joints::looks_away(&self.marks()?, &self.volume) {
            notes.push(
                "the feet point backwards: if the model looks away, change `facing` and guess the joints again".into(),
            );
        }
        let (across, along) = (self.volume.mirrors(0), self.volume.mirrors(2));
        if along > 0.85 && along > across + 0.15 {
            notes.push(
                "the front and the back of this body are alike and its sides are not, so it probably looks to one side: check the pictures, change `facing` and guess the joints again"
                    .into(),
            );
        }
        Ok(notes)
    }

    /// The fingers of the left and the right hand, as the file marks them or as they are found.
    pub fn fingers(&self) -> Result<[Vec<Finger>; 2]> {
        Ok(fingers::all(&self.file, &self.model, &self.marks()?, &|_| false)?.fingers)
    }

    pub fn missing(&self) -> Vec<&'static str> {
        joints::missing(&self.file)
    }

    /// Moves one joint, as the person does in the window, and saves the file.
    /// What the mover does not name stays as it is. A moved joint is no longer in doubt.
    pub fn move_joint(&mut self, name: &str, left: Option<f64>, forward: Option<f64>, up: Option<f64>) -> Result<()> {
        let marks = self.marks()?;
        let Some(mark) = marks.iter().find(|m| m.name == name) else { bail!("there is no joint \"{name}\"") };
        let [old_left, _, old_up] = self.model.percent(mark.at);
        let joint = self.file.joints.entry(name.to_owned()).or_insert_with(|| Joint {
            left: old_left,
            up: old_up,
            parent: mark.parent.clone().filter(|_| self.file.kind == Kind::Creature),
            ..Joint::default()
        });
        joint.left = left.unwrap_or(joint.left);
        joint.up = up.unwrap_or(joint.up);
        joint.forward = forward.or(joint.forward);
        joint.doubt = None;
        self.file.save(&self.path)
    }

    /// The model with rulers, joints and regions.
    pub fn picture(&self, sight: &Sight) -> Result<Picture> {
        let marks = self.marks()?;
        let painter = Painter::new(&self.model)?;
        let mut chains = Vec::new();
        let mut fingers = Vec::new();
        let mut why: [Vec<String>; 2] = Default::default();
        let (mut legend, mut lines) = (Vec::new(), Vec::new());
        // A stroke in the wrong place is easiest to correct on a picture that shows it.
        let regions = if sight.plain { Ok(None) } else { self.regions(&painter, &marks) };
        let regions = regions.unwrap_or_else(|error| {
            lines.push(format!("? the regions are not shown: {error:#}"));
            None
        });
        if let Some(regions) = &regions {
            chains = regions.lines();
            legend = regions.describe(&self.file, self.model.height);
            let named = |(r, about): (usize, &String)| {
                format!("region {about}, {}", draw::color_name(r, regions.body as usize))
            };
            lines.extend(legend.iter().enumerate().map(named));
            lines.extend(regions.notes.iter().map(|n| format!("? {n}")));
        }
        if !sight.plain {
            let mut soft = Vec::new();
            // A place that is odd is told by `bind`; here the joints may still be missing.
            if let Ok(mut bones) = joints::skeleton(&self.file, &marks, &self.model, &self.volume) {
                let own = bones.len();
                region::soft_bones(&self.file, &self.model, &mut bones)?;
                soft.extend(bones[own..].as_chunks::<2>().0.iter().map(|b| (b[0].at, b[1].at)));
            }
            chains.extend(soft);
            let loose = |i: usize| regions.as_ref().is_some_and(|r| r.is_woven(i));
            let hands = fingers::all(&self.file, &self.model, &marks, &loose)?;
            why = hands.why;
            for (side, all) in ["l", "r"].iter().zip(&hands.fingers) {
                fingers.extend(all.iter().map(|f| f.describe(side, &self.model)));
                chains.extend(all.iter().flat_map(|f| f.at.windows(2)).map(|w| (w[0], w[1])));
            }
        }
        let near = sight.near.as_deref().map(|name| self.find(name, &marks)).transpose()?;
        let strokes: Vec<(Side, Vec<Vec3>)> = match sight.plain {
            false => self.file.regions.iter().flat_map(|r| &r.paint).map(|s| (s.from, self.path(s))).collect(),
            true => Vec::new(),
        };
        let shown = Shown {
            strokes: &strokes,
            near,
            from: &sight.from,
            cut: sight.cut,
            regions: regions.as_ref().map(|r| (r.of_point.as_slice(), r.body)),
            chains: &chains,
            legend: &legend,
        };
        let marks = if sight.plain { &[][..] } else { &marks };
        let why = match sight.near.as_deref() {
            Some("hand_l") => std::mem::take(&mut why[0]),
            Some("hand_r") => std::mem::take(&mut why[1]),
            _ => Vec::new(),
        };
        Ok(Picture { image: painter.marks(marks, &shown), regions: lines, fingers, why })
    }

    /// A stroke in space. Its depth means nothing.
    fn path(&self, stroke: &Stroke) -> Vec<Vec3> {
        stroke.at.iter().map(|at| stroke.from.place(*at, self.model.height)).collect()
    }

    /// A joint by its name, the middle of a region, or a place written as `left,forward,up`.
    fn find(&self, near: &str, marks: &[Mark]) -> Result<Vec3> {
        if let Some(mark) = marks.iter().find(|m| m.name == near) {
            return Ok(mark.at);
        }
        if let Some(soft) = self.file.soft.iter().find(|s| s.name == near) {
            return Ok(self.model.place(soft.left, soft.forward, soft.up));
        }
        let numbers: Vec<f64> = near.split(',').filter_map(|n| n.trim().parse().ok()).collect();
        match numbers.as_slice() {
            [left, forward, up] => Ok(self.model.place(*left, *forward, *up)),
            _ => bail!("there is no joint \"{near}\". A place is written as left,forward,up, such as 5,12,75"),
        }
    }

    fn regions(&self, painter: &Painter, marks: &[Mark]) -> Result<Option<Regions>> {
        if self.file.regions.is_empty() {
            return Ok(None);
        }
        let bones = joints::skeleton(&self.file, marks, &self.model, &self.volume)?;
        region::check_names(&self.file, &bones)?;
        Regions::new(&self.file, &self.model, &self.volume, painter, &bones)
    }

    /// Builds the skeleton and binds the skin. `progress` goes from 0 to 1.
    pub fn bind(&self, progress: &(dyn Fn(f32) + Sync)) -> Result<Bound> {
        let marks = self.marks()?;
        for (node, joint) in &self.file.rigid {
            if !marks.iter().any(|m| m.name == *joint) {
                bail!("rigid: \"{node}\" follows \"{joint}\", which is not a joint of this file");
            }
        }
        let mut bones = joints::skeleton(&self.file, &marks, &self.model, &self.volume)?;
        region::check_names(&self.file, &bones)?;
        let regions = match self.file.regions.as_slice() {
            [] => None,
            _ => Regions::new(&self.file, &self.model, &self.volume, &Painter::new(&self.model)?, &bones)?,
        };
        if let Some(regions) = &regions {
            regions.bones(&self.file, &mut bones);
        }
        region::soft_bones(&self.file, &self.model, &mut bones)?;
        let loose = |i: usize| regions.as_ref().is_some_and(|r| r.is_woven(i));
        let hands = fingers::all(&self.file, &self.model, &marks, &loose)?;
        fingers::bones(&hands.fingers, &mut bones);
        let layers = layers(&self.model, |name| self.file.rigid.contains_key(name));
        let bind::Binding { weights, cut } =
            bind::bind(&self.file, &self.model, &self.volume, &bones, regions.as_ref(), (&hands, &layers), progress)?;
        let mut about = Vec::new();
        let mut patch = None;
        if let Some(regions) = &regions {
            let colors = Painter::new(&self.model)?.colors();
            patch = patch::close(&self.model, regions, &weights, &cut, &colors)?;
            about = regions.describe(&self.file, self.model.height);
            about.extend(regions.notes.iter().map(|n| format!("? {n}")));
            let count = cut.iter().flatten().filter(|c| **c).count();
            if count > 0 {
                let pairs = regions.parted(&self.file, &self.model, &cut);
                about.push(format!("{count} triangles left out that only stuck parts together: {}", pairs.join(", ")));
            }
        }
        if let Some(patch) = &patch {
            about.push(format!("{} holes under such parts closed with new skin, \"{}\"", patch.holes, patch::NAME));
        }
        let mut bound = Bound {
            bones,
            weights,
            poses: Vec::new(),
            cut,
            regions: about,
            whole: hands.whole.clone(),
            patch,
            shells: layers.any(),
        };
        let (model, weights) = self.patched(&bound);
        let pieces = hands.pieces();
        let poses =
            pose::poses(&self.file, &model, &bound.bones, &weights, &bound.cut, &layers, regions.as_ref(), &pieces);
        drop((model, weights));
        bound.poses = poses;
        self.keep_whole(&mut bound, &hands, &layers, regions.as_ref());
        Ok(bound)
    }

    /// A hand whose skin tears when it closes had something else taken for fingers. It is better whole.
    fn keep_whole(&self, bound: &mut Bound, hands: &fingers::Hands, layers: &Layers, regions: Option<&Regions>) {
        let Some(fists) = bound.poses.iter().find(|p| p.name == pose::FISTS) else { return };
        let sides = ["l", "r"].into_iter().zip(&hands.given);
        let torn: Vec<(&'static str, f32)> = sides
            .filter(|(_, given)| !**given)
            .map(|(side, _)| (side, fists.worst(side)))
            .filter(|(_, worst)| *worst > pose::RUINED)
            .collect();
        if torn.is_empty() {
            return;
        }
        for (side, worst) in torn {
            let patched = bound.patch.iter_mut().flat_map(|p| &mut p.weights);
            fingers::fold(side, &mut bound.bones, bound.weights.iter_mut().flatten().chain(patched));
            // What was taken for fingers with no air around it was none: the hand is a mitten or a block.
            if hands.block[usize::from(side == "r")] {
                bound.whole.push(Whole { side, why: Why::NotFound });
                continue;
            }
            bound.whole.push(Whole { side, why: Why::Torn });
            bound.regions.push(format!(
                "? the fingers found on hand_{side} tore the skin (up to {worst:.0}x), so this hand moves as a whole: \
                 look at it with `near = \"hand_{side}\"` and write its fingers in [fingers] if it has any"
            ));
        }
        let (model, weights) = self.patched(bound);
        let pieces = hands.pieces();
        bound.poses = pose::poses(&self.file, &model, &bound.bones, &weights, &bound.cut, layers, regions, &pieces);
    }

    /// The model and its weights together with the new skin.
    fn patched<'a>(&'a self, bound: &'a Bound) -> (Cow<'a, Model>, Cow<'a, [Vec<Weights>]>) {
        let Some(patch) = &bound.patch else {
            return (Cow::Borrowed(&self.model), Cow::Borrowed(&bound.weights));
        };
        let mut model = self.model.clone();
        model.parts.push(patch.surface.clone());
        model.textures.push(patch.picture.clone());
        let weights = bound.weights.iter().chain([&patch.weights]).cloned().collect();
        (Cow::Owned(model), Cow::Owned(weights))
    }

    pub fn test_picture(&self, bound: &Bound) -> Result<RgbImage> {
        Ok(Painter::new(&self.patched(bound).0)?.poses(&bound.poses, &bound.cut))
    }

    /// Writes the model with its skeleton, and a character.toml when the folder has none.
    pub fn save(&self, bound: &Bound) -> Result<Saved> {
        let folder = self.path.parent().unwrap_or(Path::new(""));
        let model = folder.join(&self.file.output);
        if model == folder.join(&self.file.model) {
            bail!("output must not be the model itself, or the original would be lost");
        }
        let bytes = write::glb(&self.file, &self.model, bound)?;
        std::fs::write(&model, bytes).with_context(|| format!("cannot write {}", model.display()))?;
        let character = folder.join("character.toml");
        let new_character = !character.exists();
        if new_character {
            std::fs::write(&character, self.character(bound)?)
                .with_context(|| format!("cannot write {}", character.display()))?;
        }
        Ok(Saved { model, character, new_character })
    }

    /// Everything with bones of its own, for the engine to swing.
    fn cloth(&self) -> Vec<Cloth> {
        let hung = self.file.regions.iter().filter(|r| !r.chains.is_empty()).map(|r| Cloth {
            name: r.name.clone(),
            bones: (1..=r.chains.len()).map(|c| format!("{}_{c}_1", r.name)).collect(),
            grown: true,
            stiffness: r.stiffness.unwrap_or(0.45),
            air: r.air.unwrap_or(0.35),
        });
        let soft = self.file.soft.iter().map(|s| Cloth {
            name: s.name.clone(),
            bones: vec![format!("{}_1", s.name)],
            grown: true,
            stiffness: s.stiffness.unwrap_or(0.5),
            air: s.air.unwrap_or(0.0),
        });
        hung.chain(soft).collect()
    }

    /// Text of a character.toml for the result.
    pub fn character(&self, bound: &Bound) -> Result<String> {
        #[derive(serde::Serialize)]
        struct Character<'a> {
            model: &'a Path,
            #[serde(skip_serializing_if = "Option::is_none")]
            kind: Option<&'a str>,
            #[serde(skip_serializing_if = "Option::is_none")]
            root: Option<&'a str>,
            #[serde(rename = "part", skip_serializing_if = "<[Part]>::is_empty")]
            parts: &'a [Part],
            #[serde(rename = "cloth", skip_serializing_if = "Vec::is_empty")]
            cloth: Vec<Cloth>,
        }
        let creature = self.file.kind == Kind::Creature;
        Ok(toml::to_string(&Character {
            model: &self.file.output,
            kind: creature.then_some("creature"),
            root: creature.then(|| bound.bones[0].name.as_str()),
            parts: &self.file.parts,
            cloth: self.cloth(),
        })?)
    }
}

#[derive(serde::Serialize)]
struct Cloth {
    name: String,
    bones: Vec<String>,
    grown: bool,
    stiffness: f64,
    air: f64,
}

pub struct Saved {
    pub model: PathBuf,
    pub character: PathBuf,
    /// False when the folder already had one, which is never overwritten.
    pub new_character: bool,
}

/// The joints that a new rig file starts with.
fn first(kind: Kind, model: &Model, volume: &Volume) -> BTreeMap<String, Joint> {
    match kind {
        Kind::Biped => joints::guess(model, volume),
        Kind::Creature => draft::draft(model, volume),
    }
}

fn read(at: &Path, file: &RigFile) -> Result<(Model, Volume)> {
    let path = at.parent().unwrap_or(Path::new("")).join(&file.model);
    let bytes = std::fs::read(&path).with_context(|| format!("cannot read {}", path.display()))?;
    let model = Model::read(bytes, file, at)?;
    let volume = Volume::new(&model, |name| file.rigid.contains_key(name));
    Ok((model, volume))
}

/// What lies over what in the model. `held` names nodes that are hard things of their own.
fn layers(model: &model::Model, held: impl Fn(&str) -> bool) -> Layers {
    let mut surfaces = Vec::new();
    for p in &model.parts {
        let (name, points, triangles) = (p.name.as_str(), p.points.clone(), p.triangles.clone());
        surfaces.push(Surface { name, points, triangles, held: held(&p.name) });
    }
    Layers::new(&surfaces, model.height)
}

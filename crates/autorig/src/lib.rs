//! Gives a skeleton to a model that has none.
//!
//! The joints are marked in a text file beside the model, by the agent or by
//! the person. From it this crate places them in 3D, binds the skin and writes
//! an ordinary skinned GLB, which the rest of Animwright reads like any other.

mod bind;
mod draw;
mod file;
mod joints;
mod model;
mod pose;
mod volume;
mod write;

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use image::RgbImage;

pub use bind::Weights;
pub use draw::{Painter, Plain, describe};
pub use file::{Facing, Joint, Kind, Part, RigFile, Up};
pub use joints::{BIPED, Bone, Mark};
pub use model::Model;
pub use pose::{TestPose, Torn};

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
}

impl AutoRig {
    /// Opens a rig file, or a model. A model without a rig file gets one, with
    /// guessed joints when `kind` has two legs.
    pub fn open(path: &Path, kind: Kind) -> Result<Self> {
        let is_model = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("glb"));
        let at = if is_model { RigFile::beside(path) } else { path.to_owned() };
        if !is_model || at.exists() {
            let file = RigFile::load(&at)?;
            let (model, volume) = read(&at, &file)?;
            return Ok(Self { path: at, file, model, volume });
        }
        let mut file = RigFile { kind, ..RigFile::new(path)? };
        let (model, volume) = read(&at, &file)?;
        if kind == Kind::Biped {
            file.joints = joints::guess(&model, &volume);
        }
        file.save(&at)?;
        Ok(Self { path: at, file, model, volume })
    }

    /// Replaces all joints of a two-legged body with a new guess, for example
    /// after `facing` was corrected.
    pub fn guess(&mut self) -> Result<()> {
        if self.file.kind != Kind::Biped {
            bail!("joints can be guessed only for a two-legged body");
        }
        self.file.joints = joints::guess(&self.model, &self.volume);
        self.file.save(&self.path)
    }

    pub fn marks(&self) -> Result<Vec<Mark>> {
        joints::marks(&self.file, &self.model, &self.volume)
    }

    /// What the agent or the person should know besides the joints.
    pub fn notes(&self) -> Result<Vec<String>> {
        let mut notes = self.model.notes.clone();
        if self.file.kind == Kind::Biped && joints::looks_away(&self.marks()?, &self.volume) {
            notes.push(
                "the feet point backwards: if the model looks away, change `facing` and guess the joints again".into(),
            );
        }
        Ok(notes)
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

    /// The model from the front and the side with rulers and joints. `near` is
    /// a joint to look at closely.
    pub fn picture(&self, near: Option<&str>) -> Result<RgbImage> {
        let marks = self.marks()?;
        let near = match near {
            Some(name) => {
                Some(marks.iter().find(|m| m.name == name).with_context(|| format!("there is no joint \"{name}\""))?.at)
            }
            None => None,
        };
        Ok(Painter::new(&self.model)?.marks(&marks, near))
    }

    /// Builds the skeleton and binds the skin. `progress` goes from 0 to 1.
    pub fn bind(&self, progress: &(dyn Fn(f32) + Sync)) -> Result<Bound> {
        let marks = self.marks()?;
        for (node, joint) in &self.file.rigid {
            if !marks.iter().any(|m| m.name == *joint) {
                bail!("rigid: \"{node}\" follows \"{joint}\", which is not a joint of this file");
            }
        }
        let bones = joints::skeleton(&self.file, &marks, &self.model, &self.volume)?;
        let weights = bind::bind(&self.file, &self.model, &self.volume, &bones, progress);
        let poses = pose::poses(&self.file, &self.model, &bones, &weights);
        Ok(Bound { bones, weights, poses })
    }

    pub fn test_picture(&self, bound: &Bound) -> Result<RgbImage> {
        Ok(Painter::new(&self.model)?.poses(&bound.poses))
    }

    /// Writes the model with its skeleton, and a character.toml when the folder has none.
    pub fn save(&self, bound: &Bound) -> Result<Saved> {
        let folder = self.path.parent().unwrap_or(Path::new(""));
        let model = folder.join(&self.file.output);
        if model == folder.join(&self.file.model) {
            bail!("output must not be the model itself, or the original would be lost");
        }
        let bytes = write::glb(&self.file, &self.model, &bound.bones, &bound.weights)?;
        std::fs::write(&model, bytes).with_context(|| format!("cannot write {}", model.display()))?;
        let character = folder.join("character.toml");
        let new_character = !character.exists();
        if new_character {
            std::fs::write(&character, self.character(bound)?)
                .with_context(|| format!("cannot write {}", character.display()))?;
        }
        Ok(Saved { model, character, new_character })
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
        }
        let creature = self.file.kind == Kind::Creature;
        Ok(toml::to_string(&Character {
            model: &self.file.output,
            kind: creature.then_some("creature"),
            root: creature.then(|| bound.bones[0].name.as_str()),
            parts: &self.file.parts,
        })?)
    }
}

pub struct Saved {
    pub model: PathBuf,
    pub character: PathBuf,
    /// False when the folder already had one, which is never overwritten.
    pub new_character: bool,
}

fn read(at: &Path, file: &RigFile) -> Result<(Model, Volume)> {
    let path = at.parent().unwrap_or(Path::new("")).join(&file.model);
    let bytes = std::fs::read(&path).with_context(|| format!("cannot read {}", path.display()))?;
    let model = Model::read(bytes, file)?;
    let volume = Volume::new(&model, |name| file.rigid.contains_key(name));
    Ok((model, volume))
}

//! The rig file: where the joints of a model are, as text that the agent and
//! the window both edit.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    Biped,
    Creature,
}

/// The axis of the file along which the model looks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Facing {
    #[default]
    #[serde(rename = "+z")]
    PlusZ,
    #[serde(rename = "-z")]
    MinusZ,
    #[serde(rename = "+x")]
    PlusX,
    #[serde(rename = "-x")]
    MinusX,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Up {
    #[default]
    Y,
    /// A model that lies on its back because its program counts Z as up.
    Z,
}

/// A place in percent of the model's height: `left` of the middle of the body,
/// `forward` of its centre and `up` from the ground.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Joint {
    pub left: f64,
    pub up: f64,
    /// The middle of the body at this place when it is left out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub forward: Option<f64>,
    /// Joint that this one hangs from. Two-legged bodies do not need it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// Why whoever placed the joint is not sure of it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub doubt: Option<String>,
}

/// How a creature moves, copied to its character.toml.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Part {
    pub name: String,
    pub kind: String,
    pub bones: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub toes: Option<String>,
    /// Whether the last bone of a leg is a foot that lies on the ground.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub foot: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RigFile {
    /// The model without a skeleton, a GLB beside this file.
    pub model: PathBuf,
    /// The model with the skeleton, which `bind` writes.
    pub output: PathBuf,
    #[serde(default)]
    pub kind: Kind,
    #[serde(default)]
    pub facing: Facing,
    #[serde(default)]
    pub up: Up,
    /// Height of the result in metres. The model's own when it is left out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<f64>,
    /// Throw away the skeleton that the model already has.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub replace_skeleton: bool,
    /// Nodes to leave out, such as a stand under the figure.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hide: Vec<String>,
    /// Hard things that follow one joint without bending: node = "joint".
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub rigid: BTreeMap<String, String>,
    #[serde(default)]
    pub joints: BTreeMap<String, Joint>,
    #[serde(default, rename = "part", skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<Part>,
}

impl RigFile {
    /// The rig file that belongs to a model: `hero.glb` has `hero.rig.toml`.
    pub fn beside(model: &Path) -> PathBuf {
        model.with_extension("rig.toml")
    }

    pub fn new(model: &Path) -> Result<Self> {
        let Some(stem) = model.file_stem().and_then(|s| s.to_str()) else { bail!("{} is not a file", model.display()) };
        Ok(Self {
            model: model.file_name().unwrap_or_default().into(),
            output: format!("{stem}-rigged.glb").into(),
            ..Self::default()
        })
    }

    pub fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
        let file: Self = toml::from_str(&text).with_context(|| format!("in {}", path.display()))?;
        let numbers = file.joints.iter().flat_map(|(n, j)| [j.left, j.up, j.forward.unwrap_or(0.0)].map(|v| (n, v)));
        for (name, value) in numbers {
            if !value.is_finite() || value.abs() > 1000.0 {
                bail!("joint {name} is far outside the model: {value} percent of its height");
            }
        }
        if file.height.is_some_and(|h| !h.is_finite() || h <= 0.0) {
            bail!("height must be above zero");
        }
        Ok(file)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let text = format!(
            "# Joints in percent of the model's height: left of the middle of the body, up from the ground,\n\
             # forward of the centre. Without `forward` a joint sits in the middle of the body.\n\
             # A missing `_r` joint mirrors its `_l` one. `doubt = \"why\"` marks a place you are not sure of.\n{}",
            toml::to_string(self)?
        );
        std::fs::write(path, text).with_context(|| format!("cannot write {}", path.display()))
    }
}

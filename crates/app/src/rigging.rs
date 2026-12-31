//! Giving a skeleton to the model that is being added: its pictures, its joints and the test poses.

use std::path::{Path, PathBuf};

use animwright_autorig::{AutoRig, Bound, Damage, Facing, Harm, Kind, Painter, Whole, Why};
use anyhow::{Context, Result};
use serde_json::{Value, json};

use crate::session::jpeg;

const PIXELS: u32 = 900;
const POSE_PIXELS: u32 = 520;

pub struct Rigging {
    rig: AutoRig,
    bound: Option<Bound>,
}

impl Rigging {
    /// Works on a copy in `folder`, so that nothing appears beside the person's own model.
    pub fn open(model: &Path, folder: &Path) -> Result<Self> {
        if folder.exists() {
            std::fs::remove_dir_all(folder).with_context(|| format!("cannot clear {}", folder.display()))?;
        }
        std::fs::create_dir_all(folder).with_context(|| format!("cannot create {}", folder.display()))?;
        let copy = folder.join("model.glb");
        std::fs::copy(model, &copy).with_context(|| format!("cannot read {}", model.display()))?;
        Ok(Self { rig: AutoRig::open(&copy, Kind::Biped)?, bound: None })
    }

    /// The model from two sides, and its joints.
    pub fn view(&self) -> Result<Value> {
        let plain = Painter::new(&self.rig.model)?.plain(PIXELS);
        Ok(json!({
            "front": jpeg(&plain.pictures[0])?,
            "side": jpeg(&plain.pictures[1])?,
            "center": plain.center,
            "size": plain.size,
            "joints": self.joints()?,
        }))
    }

    /// Places are left, forward and up in percent of the height.
    pub fn joints(&self) -> Result<Value> {
        let marks = self.rig.marks()?;
        let joint = |m: &animwright_autorig::Mark| {
            json!({
                "name": m.name,
                "parent": m.parent,
                "at": self.rig.model.percent(m.at),
                "doubts": m.doubts,
            })
        };
        let backwards = self.rig.notes()?.iter().any(|n| n.contains("point backwards"));
        Ok(json!({ "list": marks.iter().map(joint).collect::<Vec<_>>(), "backwards": backwards }))
    }

    pub fn move_joint(
        &mut self,
        name: &str,
        left: Option<f64>,
        forward: Option<f64>,
        up: Option<f64>,
    ) -> Result<Value> {
        self.bound = None;
        self.rig.move_joint(name, left, forward, up)?;
        self.joints()
    }

    /// Turns the model by a quarter and guesses the joints again.
    pub fn turn(&mut self) -> Result<Value> {
        self.bound = None;
        let file = &mut self.rig.file;
        file.facing = match file.facing {
            Facing::PlusZ => Facing::PlusX,
            Facing::PlusX => Facing::MinusZ,
            Facing::MinusZ => Facing::MinusX,
            Facing::MinusX => Facing::PlusZ,
        };
        file.joints.clear();
        file.save(&self.rig.path)?;
        self.rig = AutoRig::open(&self.rig.path, Kind::Biped)?;
        self.rig.guess()?;
        self.view()
    }

    /// Binds the body to the bones and shows how it bends.
    pub fn bind(&mut self, progress: &(dyn Fn(f32) + Sync)) -> Result<Value> {
        let bound = self.rig.bind(progress)?;
        let painter = Painter::new(&self.rig.model)?;
        let mut poses = Vec::new();
        for pose in &bound.poses {
            let pictures = painter.pose(pose, &bound.cut, POSE_PIXELS).iter().map(jpeg).collect::<Result<Vec<_>>>()?;
            let torn: Vec<&str> = pose.torn.iter().map(|t| t.bone.as_str()).collect();
            let damage: Vec<Value> = pose.damage.iter().map(damage).collect();
            poses.push(json!({
                "name": pose.name, "pictures": pictures, "torn": torn, "damage": damage,
                "open": pose.open, "fingers": pose.fingers,
            }));
        }
        let whole: Vec<Value> = bound.whole.iter().map(whole).collect();
        self.bound = Some(bound);
        Ok(json!({ "poses": poses, "whole": whole }))
    }

    /// Writes the model with its bones. From here on it is a model like any other.
    pub fn save(&self) -> Result<PathBuf> {
        let bound = self.bound.as_ref().context("the body is not bound yet")?;
        Ok(self.rig.save(bound)?.model)
    }

    /// Keeps the joints beside the new character, so that they can be corrected later.
    pub fn keep(&self, folder: &Path, name: &str) -> Result<()> {
        let original = format!("{name}-original.glb");
        let from = self.rig.path.with_file_name(&self.rig.file.model);
        std::fs::copy(&from, folder.join(&original)).with_context(|| format!("cannot write {original}"))?;
        let mut file = self.rig.file.clone();
        file.model = original.into();
        file.output = format!("{name}.glb").into();
        file.save(&folder.join(format!("{name}.rig.toml")))
    }
}

/// What went wrong with a piece, for the window to say in its own language.
fn damage(damage: &Damage) -> Value {
    let harm = match damage.harm {
        Harm::Through => "through",
        Harm::Lifted => "lifted",
        Harm::Apart => "apart",
        Harm::Crushed => "crushed",
    };
    let other = damage.other.as_ref().map(|(piece, at)| json!({ "piece": piece, "at": at }));
    json!({ "harm": harm, "piece": damage.piece, "at": damage.at, "other": other })
}

/// A hand without fingers, and why.
fn whole(hand: &Whole) -> Value {
    let why = match hand.why {
        Why::NotFound => "not found",
        Why::NoHand => "no hand",
        Why::AsSaid => "as said",
        Why::Torn => "torn",
    };
    json!({ "side": hand.side, "why": why })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_body_gets_bones_and_its_joints_are_kept() {
        let place = tempfile::tempdir().unwrap();
        // The knight's own skeleton is thrown away, as if it never had one.
        let model = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/knight/Knight.glb");
        let folder = place.path().join("work");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::copy(model, folder.join("model.glb")).unwrap();
        std::fs::write(
            folder.join("model.rig.toml"),
            "model = \"model.glb\"\noutput = \"model-rigged.glb\"\nreplace_skeleton = true\n",
        )
        .unwrap();
        let mut rig = AutoRig::open(&folder.join("model.rig.toml"), Kind::Biped).unwrap();
        rig.guess().unwrap();
        let mut rigging = Rigging { rig, bound: None };
        assert!(rigging.save().is_err());
        assert_eq!(rigging.view().unwrap()["joints"]["list"].as_array().unwrap().len(), 17);
        let moved = rigging.move_joint("hand_l", None, None, Some(33.0)).unwrap();
        let hand = moved["list"].as_array().unwrap().iter().find(|j| j["name"] == "hand_l").unwrap();
        assert!((hand["at"][2].as_f64().unwrap() - 33.0).abs() < 0.01);
        let poses = rigging.bind(&|_| ()).unwrap();
        assert_eq!(poses["poses"][0]["pictures"].as_array().unwrap().len(), 3);
        // With the left wrist moved off its hand there are no fingers there, and the window is told.
        assert_eq!(poses["whole"], json!([{ "side": "l", "why": "not found" }]));
        assert!(rigging.save().unwrap().is_file());
        rigging.keep(place.path(), "Hero").unwrap();
        assert!(place.path().join("Hero.rig.toml").is_file() && place.path().join("Hero-original.glb").is_file());
    }
}

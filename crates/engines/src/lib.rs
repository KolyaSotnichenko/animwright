//! Hands clips over to game engines other than Unreal, which has its own crate on top of `shared`.
//!
//! All clips go into one GLB. What a GLB has no place for (loops, strikes, steps) is in its
//! `extras`, and again in `animwright.json` with the places where the joints must be. Godot and Unity
//! also get what brings all that into the engine by itself; any other engine reads the two files.

use std::fs;
use std::path::{Path, PathBuf};

use animwright_core::export::Take;
use anyhow::{Context, Result, bail};
use glam::DVec3;
use serde::{Deserialize, Serialize};
use serde_json::json;

mod godot;
pub mod shared;
pub mod sprites;
mod unity;

pub use shared::{Event, Imported, Item, Options, imported};
pub use sprites::{Sheets, export_sprites};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Engine {
    Godot,
    Unity,
    /// No engine in particular: the GLB and `animwright.json` alone.
    Glb,
}

impl Engine {
    pub fn named(name: &str) -> Result<Self> {
        Ok(match name {
            "godot" => Self::Godot,
            "unity" => Self::Unity,
            "glb" => Self::Glb,
            _ => bail!("\"{name}\" is not an engine Animwright writes for: choose godot, unity or glb"),
        })
    }
}

/// `animwright.json`. Places are in metres and in glTF's axes: X to the character's left, Y up, Z forward.
#[derive(Debug, Clone, Serialize)]
struct Manifest {
    /// Tells apart the results of different exports.
    id: u64,
    engine: Engine,
    character: String,
    model: String,
    bones: Vec<String>,
    /// The joint that carries the character in clips with root motion.
    root: Option<String>,
    /// Two opposite corners of the box around the model at rest.
    corners: [[f64; 3]; 2],
    clips: Vec<Item>,
}

#[derive(Debug, Clone)]
pub struct Exported {
    pub engine: Engine,
    pub folder: PathBuf,
    pub model: PathBuf,
    /// The joint that carries the character in clips with root motion.
    pub root: Option<String>,
    pub clips: Vec<Item>,
    /// Name and reason.
    pub skipped: Vec<(String, String)>,
}

/// Writes the folder. Without `clips` it takes every accepted clip beside the character. For Godot
/// and Unity the folder must be inside the game's project.
pub fn export(engine: Engine, character: &Path, clips: &[PathBuf], out: &Path, options: &Options) -> Result<Exported> {
    let folder = std::path::absolute(out)?;
    // Before the slow part, so that a wrong folder is noticed at once.
    let home = home(engine, &folder)?;
    let mut cast = shared::gather(character, clips, options, |_| String::new(), place)?;
    cast.exporter.set_meshes_apart();
    let id = animwright_project::now();
    let model = format!("{}.glb", cast.name);
    let root = cast.exporter.root_name().map(str::to_owned);

    let takes: Vec<Take> = cast
        .clips
        .iter()
        .map(|(item, motion)| {
            let mut about = serde_json::to_value(item).expect("plain data");
            let fields = about.as_object_mut().expect("a struct");
            for only_in_manifest in ["name", "file", "joints"] {
                fields.remove(only_in_manifest);
            }
            Take {
                name: &item.name,
                motion,
                fps: item.fps,
                root_motion: item.root_motion,
                extras: json!({ "animwright": about }),
            }
        })
        .collect();
    // The id makes every export a new file, so that the engine imports it even if only a promise changed.
    let bytes = cast.exporter.clips(&takes, json!({ "animwright": { "id": id, "root": root } }));

    let manifest = Manifest {
        id,
        engine,
        character: cast.name.clone(),
        model: model.clone(),
        bones: cast.exporter.joints().map(|(name, _)| name.to_owned()).collect(),
        root: root.clone(),
        corners: cast.exporter.bounds().map(place),
        clips: cast.clips.into_iter().map(|(item, _)| Item { file: model.clone(), ..item }).collect(),
    };
    fs::create_dir_all(&folder).with_context(|| format!("cannot create {}", folder.display()))?;
    shared::write(&folder, shared::MANIFEST, &serde_json::to_vec_pretty(&manifest)?)?;
    match (engine, &home) {
        (Engine::Godot, Some(home)) => godot::prepare(home, &folder, &model, &manifest.clips)?,
        (Engine::Unity, Some(home)) => unity::prepare(home)?,
        _ => {}
    }
    // Last, because an open editor imports it as soon as it is there.
    shared::write(&folder, &model, &bytes)?;
    Ok(Exported { engine, model: folder.join(model), folder, root, clips: manifest.clips, skipped: cast.skipped })
}

/// The game's project around a folder. None if the engine needs none.
pub(crate) fn home(engine: Engine, folder: &Path) -> Result<Option<PathBuf>> {
    match engine {
        Engine::Godot => godot::project(folder).map(Some),
        Engine::Unity => unity::project(folder).map(Some),
        Engine::Glb => Ok(None),
    }
}

/// Whether `export` or `export_sprites` wrote the folder, and not the crate for Unreal, whose
/// settings have the same names.
pub fn is_ours(folder: &Path) -> bool {
    let has = |file: &str, key: &str| {
        let bytes = fs::read(folder.join(file)).unwrap_or_default();
        serde_json::from_slice::<serde_json::Value>(&bytes).is_ok_and(|v| v.get(key).is_some())
    };
    has(shared::MANIFEST, "engine") || has(sprites::SETTINGS, "name")
}

/// What the engine made of everything in the folder, and whether all is well. Missing until it has
/// imported what the folder holds now.
pub fn result(folder: &Path) -> Result<Option<(bool, String)>> {
    let mut found = Vec::new();
    for (settings, result) in [(shared::MANIFEST, shared::RESULT), (sprites::SETTINGS, sprites::RESULT)] {
        if folder.join(settings).exists() {
            found.extend(shared::read_result(folder, settings, result)?);
        }
    }
    let text: Vec<_> = found.iter().map(Imported::summary).collect();
    Ok((!found.is_empty()).then(|| (found.iter().all(Imported::passed), text.join("\n"))))
}

/// Metres in glTF's axes.
fn place(v: DVec3) -> [f64; 3] {
    [v.x, v.z, -v.y].map(|n| (n * 1e5).round() / 1e5)
}

impl Exported {
    pub fn summary(&self) -> String {
        let clips = shared::list(&self.clips, &self.skipped, None);
        let model = self.model.display();
        let travels = self.clips.iter().any(|c| c.root_motion);
        let next = match self.engine {
            Engine::Godot => godot::next(&model.to_string(), self.root.as_deref().filter(|_| travels)),
            Engine::Unity => unity::next(&model.to_string()),
            Engine::Glb => format!(
                "All clips are in {model}. Loops and events are in the \"extras\" of its animations, and in {} with the places of the joints.",
                self.folder.join(shared::MANIFEST).display()
            ),
        };
        format!("{clips}\n{next}")
    }
}

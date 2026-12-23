//! Hands clips over to Unreal Engine.
//!
//! `export` writes a folder: the character and each clip as GLB, `animwright.json` with everything
//! that a GLB cannot say (strikes, steps, montages), and a script that imports it all. The script
//! measures what Unreal made of it and leaves `imported.json`, which `imported` reads.

use std::fs;
use std::path::{Path, PathBuf};

use animwright_engines::shared::{MANIFEST, gather, list, write};
use anyhow::{Context, Result, bail};
use glam::DVec3;
use serde::Serialize;

pub use animwright_engines::shared::{Event, Imported, ImportedClip, Item, imported};

mod sprites;

pub use sprites::{SPRITE_SCRIPT_NAME, add_sprite_import, imported_sprites};

const SCRIPT: &str = include_str!("animwright_import.py");
pub const SCRIPT_NAME: &str = "animwright_import.py";

#[derive(Debug, Clone)]
pub struct Options {
    /// Unreal folder for the assets, such as `/Game/Animwright/Knight`. Named after the model if not given.
    pub to: Option<String>,
    /// Skeleton that is already in the Unreal project. Then only animations are imported.
    pub skeleton: Option<String>,
    /// Let the root bone carry a character that travels.
    pub root_motion: bool,
    /// Export clips that the person has not accepted too, as they are now.
    pub drafts: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self { to: None, skeleton: None, root_motion: true, drafts: false }
    }
}

#[derive(Debug, Clone, Serialize)]
struct Manifest {
    /// Tells apart the results of different exports.
    id: u64,
    to: String,
    character: String,
    model: String,
    /// Every joint of the model.
    bones: Vec<String>,
    /// Two opposite corners of the box around the model at rest, in centimetres.
    corners: [[f64; 3]; 2],
    skeleton: Option<String>,
    clips: Vec<Item>,
}

#[derive(Debug, Clone)]
pub struct Exported {
    pub folder: PathBuf,
    pub to: String,
    pub clips: Vec<Item>,
    /// Name and reason.
    pub skipped: Vec<(String, String)>,
}

/// Writes the folder. Without `clips` it takes every clip beside the character.
pub fn export(character_file: &Path, clips: &[PathBuf], out: &Path, options: &Options) -> Result<Exported> {
    let shared = animwright_engines::Options { root_motion: options.root_motion, drafts: options.drafts };
    let cast = gather(character_file, clips, &shared, |name| format!("A_{name}.glb"), unreal_place)?;
    let to = match &options.to {
        Some(to) => unreal_path(to)?,
        None => format!("/Game/Animwright/{}", cast.name),
    };
    let skeleton = options.skeleton.as_deref().map(unreal_path).transpose()?;

    fs::create_dir_all(out).with_context(|| format!("cannot create {}", out.display()))?;
    let exporter = &cast.exporter;
    for (item, motion) in &cast.clips {
        write(out, &item.file, &exporter.clip(&item.name, motion, item.fps, item.root_motion))?;
    }
    let items: Vec<Item> = cast.clips.into_iter().map(|(item, _)| item).collect();
    let name = cast.name;
    let model = format!("SK_{name}.glb");
    write(out, &model, &exporter.character())?;
    let manifest = Manifest {
        id: animwright_project::now(),
        to: to.clone(),
        character: name,
        model,
        bones: exporter.joints().map(|(name, _)| name.to_owned()).collect(),
        corners: exporter.bounds().map(unreal_place),
        skeleton,
        clips: items.clone(),
    };
    write(out, MANIFEST, &serde_json::to_vec_pretty(&manifest)?)?;
    write(out, SCRIPT_NAME, SCRIPT.as_bytes())?;
    // Not `canonicalize`: on Windows it gives a path that file dialogs do not take.
    Ok(Exported { folder: std::path::absolute(out)?, to, clips: items, skipped: cast.skipped })
}

/// Centimetres, with Unreal's axes.
fn unreal_place(v: DVec3) -> [f64; 3] {
    [v.x, -v.y, v.z].map(|n| (n * 1e4).round() / 100.0)
}

fn unreal_path(path: &str) -> Result<String> {
    let path = path.trim_end_matches('/');
    let good = path.starts_with("/Game/")
        && path[1..]
            .split('/')
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-' || c == '.'));
    if !good {
        bail!("\"{path}\" is not a place in an Unreal project. Write it like /Game/Characters/Knight");
    }
    Ok(path.to_owned())
}

impl Exported {
    pub fn summary(&self) -> String {
        format!(
            "{}\nIn Unreal, run {} (Tools > Execute Python Script). The assets go to {}.",
            list(&self.clips, &self.skipped, Some("montage")),
            self.folder.join(SCRIPT_NAME).display(),
            self.to
        )
    }
}

/// Everything that Unreal has imported from this folder, clips or sprites: whether all is well, and
/// what was found. Missing until a script has run on what the folder holds now.
pub fn result(folder: &Path) -> Result<Option<(bool, String)>> {
    let clips = if folder.join(MANIFEST).exists() { imported(folder)? } else { None };
    let sprites = imported_sprites(folder)?;
    let all: Vec<_> = clips
        .map(|c| (c.passed(), c.summary()))
        .into_iter()
        .chain(sprites.map(|s| (s.passed(), s.summary())))
        .collect();
    let text: Vec<_> = all.iter().map(|(_, text)| text.as_str()).collect();
    Ok((!all.is_empty()).then(|| (all.iter().all(|(ok, _)| *ok), text.join("\n"))))
}

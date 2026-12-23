//! Hands clips over to Unreal Engine.
//!
//! `export` writes a folder: the character and each clip as GLB, `aviato.json` with everything
//! that a GLB cannot say (strikes, steps, montages), and a script that imports it all. The script
//! measures what Unreal made of it and leaves `imported.json`, which `imported` reads.

use std::collections::{BTreeMap, HashSet};
use std::fmt::Write;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use aviato_core::export::{Exporter, travel};
use aviato_core::{Character, Clip, Motion, Report, Rig, check, solve};
use aviato_project::Project;
use glam::DVec3;
use serde::{Deserialize, Serialize};

mod sprites;

pub use sprites::{SPRITE_SCRIPT_NAME, add_sprite_import, imported_sprites};

const SCRIPT: &str = include_str!("aviato_import.py");
pub const SCRIPT_NAME: &str = "aviato_import.py";
const MANIFEST: &str = "aviato.json";
const RESULT: &str = "imported.json";

#[derive(Debug, Clone)]
pub struct Options {
    /// Unreal folder for the assets, such as `/Game/Aviato/Knight`. Named after the model if not given.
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

#[derive(Debug, Clone, Serialize)]
pub struct Item {
    pub name: String,
    pub file: String,
    /// The accepted version. Missing in a draft.
    pub version: Option<u32>,
    pub fps: f64,
    pub frames: usize,
    #[serde(rename = "loop")]
    pub looped: bool,
    pub root_motion: bool,
    /// The clip ends in another pose than it starts, as a death does, so its montage must not blend out.
    pub hold_end: bool,
    pub events: Vec<Event>,
    /// Where the joints must be in some frames, in Unreal's axes and centimetres.
    joints: Vec<Sample>,
    /// Requirements that the clip does not meet.
    #[serde(skip)]
    pub problems: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Event {
    pub name: String,
    pub frame: usize,
    /// Steps also keep the feet of blended walk and run cycles together.
    pub step: bool,
}

#[derive(Debug, Clone, Serialize)]
struct Sample {
    frame: usize,
    at: BTreeMap<String, [f64; 3]>,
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
    let (character, rig) =
        Character::load(character_file).with_context(|| format!("character {}", character_file.display()))?;
    let model = fs::read(&character.model).with_context(|| format!("cannot read {}", character.model.display()))?;
    let exporter = Exporter::new(&model, &character)?;
    let name = asset_name(&stem(&character.model));
    let to = match &options.to {
        Some(to) => unreal_path(to)?,
        None => format!("/Game/Aviato/{name}"),
    };
    let skeleton = options.skeleton.as_deref().map(unreal_path).transpose()?;

    let project = Project::of_character(character_file);
    let clips = match (clips, &project) {
        ([], Some(project)) => project.clips()?.iter().map(|c| project.clip_path(c)).collect::<Result<_>>()?,
        ([], None) => bail!("name the clips to export"),
        (some, _) => some.to_vec(),
    };
    let mut items = Vec::new();
    let mut files = Vec::new();
    let mut skipped = Vec::new();
    let mut names = HashSet::new();
    for path in &clips {
        let accepted = accepted(project.as_ref(), path)?;
        if accepted.is_none() && !options.drafts {
            skipped.push((stem(path), "not accepted yet".to_owned()));
            continue;
        }
        let (version, source) = match accepted {
            Some((number, file)) => (Some(number), file),
            None => (None, path.clone()),
        };
        let clip = Clip::load(&source, &rig)?;
        let name = asset_name(&stem(path));
        // Unreal does not tell apart names that differ only in case.
        if !names.insert(name.to_lowercase()) {
            bail!("two clips would be called \"{name}\" in Unreal, rename one of them");
        }
        let motion = solve(&clip, &rig);
        let item = describe(name, version, &clip, &rig, &motion, &exporter, options.root_motion);
        files.push((item.file.clone(), exporter.clip(&item.name, &motion, clip.fps, item.root_motion)));
        items.push(item);
    }
    if items.is_empty() {
        let reasons: Vec<_> = skipped.iter().map(|(name, why)| format!("{name}: {why}")).collect();
        bail!("nothing to export. {}", reasons.join(", "));
    }

    fs::create_dir_all(out).with_context(|| format!("cannot create {}", out.display()))?;
    let write = |name: &str, bytes: &[u8]| {
        let path = out.join(name);
        fs::write(&path, bytes).with_context(|| format!("cannot write {}", path.display()))
    };
    for (file, bytes) in &files {
        write(file, bytes)?;
    }
    let model = format!("SK_{name}.glb");
    write(&model, &exporter.character())?;
    let manifest = Manifest {
        id: aviato_project::now(),
        to: to.clone(),
        character: name,
        model,
        bones: exporter.joints().map(|(name, _)| name.to_owned()).collect(),
        corners: exporter.bounds().map(unreal_place),
        skeleton,
        clips: items.clone(),
    };
    write(MANIFEST, &serde_json::to_vec_pretty(&manifest)?)?;
    write(SCRIPT_NAME, SCRIPT.as_bytes())?;
    // Not `canonicalize`: on Windows it gives a path that file dialogs do not take.
    Ok(Exported { folder: std::path::absolute(out)?, to, clips: items, skipped })
}

fn accepted(project: Option<&Project>, path: &Path) -> Result<Option<(u32, PathBuf)>> {
    let Some(project) = project else { return Ok(None) };
    let Some(clip) = project.clip_name(path) else { return Ok(None) };
    let Some(number) = project.history(&clip)?.accepted else { return Ok(None) };
    Ok(Some((number, project.version_path(&clip, number)?)))
}

fn describe(
    name: String,
    version: Option<u32>,
    clip: &Clip,
    rig: &Rig,
    motion: &Motion,
    exporter: &Exporter,
    root_motion: bool,
) -> Item {
    let can_travel = root_motion && exporter.has_root();
    let report = check(clip, rig, motion);
    let last = motion.frames.len() - 1;
    let farthest = rig
        .bones
        .iter()
        .map(|b| motion.frames[0].bones[&b.bone].position.distance(motion.frames[last].bones[&b.bone].position))
        .fold(0.0, f64::max);
    let events = events(clip, rig, &report);
    Item {
        file: format!("A_{name}.glb"),
        name,
        version,
        fps: clip.fps,
        frames: clip.frames,
        looped: clip.looped,
        root_motion: can_travel && !clip.looped && !clip.in_place && travel(motion) > 0.1 * rig.height,
        hold_end: !clip.looped && farthest > 0.3 * rig.height,
        joints: samples(rig, motion, exporter, &events),
        events,
        problems: report.issues().map(|i| i.what.clone()).collect(),
    }
}

/// The strike that the clip promises, and each moment when a foot comes down.
fn events(clip: &Clip, rig: &Rig, report: &Report) -> Vec<Event> {
    let mut events: Vec<Event> =
        clip.require.hit_frame.iter().map(|f| Event { name: "Hit".into(), frame: *f, step: false }).collect();
    for (foot, on) in rig.feet.iter().zip(&report.contacts) {
        let side = foot.name.split_once('_').map_or(foot.name.as_str(), |(_, side)| side).to_uppercase();
        // The last frame of a loop is the first one again.
        let frames = if clip.looped { clip.frames } else { on.len() };
        let before = |i: usize, back: usize| match i.checked_sub(back) {
            Some(j) => on[j],
            // A foot that stands in the first frame has not just come down.
            None => !clip.looped || on[(i + frames - back % frames) % frames],
        };
        for i in 0..frames {
            // One frame off the ground is noise, not a step.
            if on[i] && !before(i, 1) && !before(i, 2) {
                events.push(Event { name: format!("Step_{side}"), frame: i, step: true });
            }
        }
    }
    events.sort_by_key(|e| e.frame);
    events
}

fn samples(rig: &Rig, motion: &Motion, exporter: &Exporter, events: &[Event]) -> Vec<Sample> {
    let last = motion.frames.len() - 1;
    let mut frames: Vec<usize> = (0..=4).map(|i| i * last / 4).chain(events.iter().map(|e| e.frame)).collect();
    frames.sort_unstable();
    frames.dedup();
    frames
        .into_iter()
        .map(|frame| Sample {
            frame,
            at: rig
                .bones
                .iter()
                .filter_map(|b| {
                    Some((
                        exporter.joint_name(b.bone)?.to_owned(),
                        unreal_place(motion.frames[frame].bones[&b.bone].position),
                    ))
                })
                .collect(),
        })
        .collect()
}

/// Centimetres, with Unreal's axes.
fn unreal_place(v: DVec3) -> [f64; 3] {
    [v.x, -v.y, v.z].map(|n| (n * 1e4).round() / 100.0)
}

fn stem(path: &Path) -> String {
    path.file_stem().unwrap_or_default().to_string_lossy().into_owned()
}

fn asset_name(name: &str) -> String {
    let name: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    if name.is_empty() { "Unnamed".into() } else { name }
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
        let mut out = String::new();
        for clip in &self.clips {
            let version = clip.version.map_or("draft".to_owned(), |v| format!("version {v}"));
            let _ = write!(out, "{}  {version}, {} frames at {} fps", clip.file, clip.frames, clip.fps);
            for (yes, what) in [
                (clip.looped, "loop"),
                (!clip.looped, "montage"),
                (clip.root_motion, "root motion"),
                (clip.hold_end, "holds its last pose"),
            ] {
                if yes {
                    let _ = write!(out, ", {what}");
                }
            }
            for event in &clip.events {
                let _ = write!(out, "\n     {} at frame {}", event.name, event.frame);
            }
            for problem in &clip.problems {
                let _ = write!(out, "\n     check failed: {problem}");
            }
            out.push('\n');
        }
        for (name, why) in &self.skipped {
            let _ = writeln!(out, "skipped {name}: {why}");
        }
        let _ = write!(
            out,
            "\nIn Unreal, run {} (Tools > Execute Python Script). The assets go to {}.",
            self.folder.join(SCRIPT_NAME).display(),
            self.to
        );
        out
    }
}

/// What the script found in Unreal after the import.
#[derive(Debug, Clone, Deserialize)]
pub struct Imported {
    id: u64,
    pub engine: String,
    pub clips: Vec<ImportedClip>,
    pub problems: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ImportedClip {
    pub name: String,
    pub asset: Option<String>,
    pub montage: Option<String>,
    /// Largest distance between a joint in Unreal and in Aviato, in centimetres.
    pub off_by: Option<f64>,
    pub off_where: Option<String>,
    pub events: Vec<String>,
    pub problems: Vec<String>,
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

/// Missing until the script has run on this very export.
pub fn imported(folder: &Path) -> Result<Option<Imported>> {
    #[derive(Deserialize)]
    struct Id {
        id: u64,
    }
    let read = |name: &str| {
        let path = folder.join(name);
        fs::read(&path).with_context(|| format!("cannot read {}", path.display()))
    };
    let wanted: Id = serde_json::from_slice(&read(MANIFEST)?).context("aviato.json is damaged")?;
    if !folder.join(RESULT).exists() {
        return Ok(None);
    }
    let found: Imported = serde_json::from_slice(&read(RESULT)?).context("imported.json is damaged")?;
    Ok((found.id == wanted.id).then_some(found))
}

impl Imported {
    pub fn passed(&self) -> bool {
        self.problems.is_empty() && self.clips.iter().all(|c| c.problems.is_empty())
    }

    pub fn summary(&self) -> String {
        let mut out = format!("Unreal {}", self.engine);
        for clip in &self.clips {
            let _ = write!(out, "\n{} {}", if clip.problems.is_empty() { "ok  " } else { "FAIL" }, clip.name);
            for asset in clip.asset.iter().chain(&clip.montage) {
                let _ = write!(out, "\n     {asset}");
            }
            if let (Some(off), Some(place)) = (clip.off_by, &clip.off_where) {
                let _ = write!(out, "\n     joints are at most {off:.2} cm off ({place})");
            }
            if !clip.events.is_empty() {
                let _ = write!(out, "\n     {}", clip.events.join(", "));
            }
            for problem in &clip.problems {
                let _ = write!(out, "\n     {problem}");
            }
        }
        for problem in &self.problems {
            let _ = write!(out, "\nFAIL {problem}");
        }
        out
    }
}

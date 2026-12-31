//! What every engine needs to know about a character's clips, and what comes back from it.

use std::collections::{BTreeMap, HashSet};
use std::fmt::Write;
use std::fs;
use std::path::{Path, PathBuf};

use animwright_core::export::{Exporter, travel};
use animwright_core::{Character, Clip, Motion, Report, Rig, check, solve};
use animwright_project::Project;
use anyhow::{Context, Result, bail};
use glam::DVec3;
use serde::{Deserialize, Serialize};

pub const MANIFEST: &str = "animwright.json";
pub const RESULT: &str = "imported.json";
/// What to do when no clip may go to the game, for a person and for an agent, on the command line and over MCP.
pub const HOW_TO_ACCEPT: &str = "A clip is accepted only by the person, with the Accept button in the Animwright window: \
an agent opens it with `show` (`animwright show <character.toml>`) and asks them. To export clips as they are \
without that, only if the person asked for it: --drafts on the command line, drafts = true over MCP, or \
\"Also clips that are not accepted\" on the Export screen of the window";

#[derive(Debug, Clone)]
pub struct Options {
    /// Let the root bone carry a character that travels.
    pub root_motion: bool,
    /// Export clips that the person has not accepted too, as they are now.
    pub drafts: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self { root_motion: true, drafts: false }
    }
}

/// What an engine has to be told about a clip.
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
    /// The clip ends in another pose than it starts, as a death does, so nothing must blend it out.
    pub hold_end: bool,
    pub events: Vec<Event>,
    /// Where the joints must be in some frames, in the axes and units of the manifest.
    pub joints: Vec<Sample>,
    /// Requirements that the clip does not meet.
    #[serde(skip)]
    pub problems: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Event {
    pub name: String,
    pub frame: usize,
    /// In seconds.
    pub time: f64,
    /// Steps also keep the feet of blended walk and run cycles together.
    pub step: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Sample {
    pub frame: usize,
    pub at: BTreeMap<String, [f64; 3]>,
}

/// A character with the clips that go to the game.
pub struct Cast {
    pub name: String,
    pub exporter: Exporter,
    pub clips: Vec<(Item, Motion)>,
    /// Name and reason.
    pub skipped: Vec<(String, String)>,
}

/// Reads and solves the accepted version of each clip. Without `clips` it takes every clip beside
/// the character. `file` names the file of a clip, `place` turns our metres into the engine's.
pub fn gather(
    character_file: &Path,
    clips: &[PathBuf],
    options: &Options,
    file: impl Fn(&str) -> String,
    place: impl Fn(DVec3) -> [f64; 3],
) -> Result<Cast> {
    let (character, rig) =
        Character::load(character_file).with_context(|| format!("character {}", character_file.display()))?;
    let model = fs::read(&character.model).with_context(|| format!("cannot read {}", character.model.display()))?;
    // The engine gets the pictures that lie beside the model, as the window shows them.
    let folder = character.model.parent().unwrap_or(Path::new(""));
    let model = animwright_core::textures::embed(&model, folder)?.0.unwrap_or(model);
    let exporter = Exporter::new(&model, &character)?;

    let project = Project::of_character(character_file);
    let clips = match (clips, &project) {
        ([], Some(project)) => project.clips()?.iter().map(|c| project.clip_path(c)).collect::<Result<_>>()?,
        ([], None) => bail!("name the clips to export"),
        (some, _) => some.to_vec(),
    };
    let mut items = Vec::new();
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
        // Engines and file systems do not always tell apart names that differ only in case.
        if !names.insert(name.to_lowercase()) {
            bail!("two clips would be called \"{name}\" in the game, rename one of them");
        }
        let motion = solve(&clip, &rig);
        let mut item = describe(name, version, &clip, &rig, &motion, &exporter, options.root_motion);
        item.file = file(&item.name);
        item.joints = samples(&rig, &motion, &exporter, &item.events, &place);
        items.push((item, motion));
    }
    if items.is_empty() {
        if skipped.is_empty() {
            bail!("nothing to export. There is no clip beside the character");
        }
        let reasons: Vec<_> = skipped.iter().map(|(name, why)| format!("{name}: {why}")).collect();
        bail!("nothing to export. {}. {HOW_TO_ACCEPT}", reasons.join(", "));
    }
    Ok(Cast { name: asset_name(&stem(&character.model)), exporter, clips: items, skipped })
}

/// The version that the person accepted: its number and its file.
pub fn accepted(project: Option<&Project>, path: &Path) -> Result<Option<(u32, PathBuf)>> {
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
    Item {
        name,
        file: String::new(),
        version,
        fps: clip.fps,
        frames: clip.frames,
        looped: clip.looped,
        root_motion: can_travel && !clip.looped && !clip.in_place && travel(motion) > 0.1 * rig.height,
        hold_end: !clip.looped && farthest > 0.3 * rig.height,
        joints: Vec::new(),
        events: events(clip, rig, &report),
        problems: report.issues().map(|i| i.what.clone()).collect(),
    }
}

/// The strike that the clip promises, and each moment when a foot comes down.
fn events(clip: &Clip, rig: &Rig, report: &Report) -> Vec<Event> {
    let event = |name: String, frame: usize, step: bool| Event { name, frame, time: frame as f64 / clip.fps, step };
    let mut events: Vec<Event> = clip.require.hit_frame.iter().map(|f| event("Hit".into(), *f, false)).collect();
    for (foot, on) in rig.feet.iter().zip(&report.contacts) {
        let side = foot.name.split_once('_').map_or(foot.name.as_str(), |(_, side)| side).to_uppercase();
        // The last frame of a loop is the first one again.
        let frames = if clip.looped { clip.frames } else { on.len() };
        let before = |i: usize, back: usize| match i.checked_sub(back) {
            Some(j) => on[j],
            // A foot that stands in the first frame has not just come down.
            None => !clip.looped || on[(i + frames - back % frames) % frames],
        };
        for (i, stands) in on.iter().take(frames).enumerate() {
            // One frame off the ground is noise, not a step.
            if *stands && !before(i, 1) && !before(i, 2) {
                events.push(event(format!("Step_{side}"), i, true));
            }
        }
    }
    events.sort_by_key(|e| e.frame);
    events
}

fn samples(
    rig: &Rig,
    motion: &Motion,
    exporter: &Exporter,
    events: &[Event],
    place: &impl Fn(DVec3) -> [f64; 3],
) -> Vec<Sample> {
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
                    Some((exporter.joint_name(b.bone)?.to_owned(), place(motion.frames[frame].bones[&b.bone].position)))
                })
                .collect(),
        })
        .collect()
}

pub fn stem(path: &Path) -> String {
    path.file_stem().unwrap_or_default().to_string_lossy().into_owned()
}

pub fn asset_name(name: &str) -> String {
    let name: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    if name.is_empty() { "Unnamed".into() } else { name }
}

pub fn write(folder: &Path, name: &str, bytes: &[u8]) -> Result<()> {
    let path = folder.join(name);
    fs::write(&path, bytes).with_context(|| format!("cannot write {}", path.display()))
}

/// A line for each clip with what lies under it, for people. `once` is what a clip that does not
/// loop becomes in this engine.
pub fn list(clips: &[Item], skipped: &[(String, String)], once: Option<&str>) -> String {
    let mut out = String::new();
    for clip in clips {
        let version = clip.version.map_or("draft".to_owned(), |v| format!("version {v}"));
        let _ = write!(out, "{}  {version}, {} frames at {} fps", clip.name, clip.frames, clip.fps);
        for (yes, what) in [
            (clip.looped, Some("loop")),
            (!clip.looped, once),
            (clip.root_motion, Some("root motion")),
            (clip.hold_end, Some("holds its last pose")),
        ] {
            if let (true, Some(what)) = (yes, what) {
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
    for (name, why) in skipped {
        let _ = writeln!(out, "skipped {name}: {why}");
    }
    out
}

/// What a script inside the engine found after the import.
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
    #[serde(default)]
    pub asset: Option<String>,
    #[serde(default)]
    pub montage: Option<String>,
    /// Largest distance between a joint in the engine and in Animwright, in centimetres.
    #[serde(default)]
    pub off_by: Option<f64>,
    #[serde(default)]
    pub off_where: Option<String>,
    pub events: Vec<String>,
    pub problems: Vec<String>,
}

/// Missing until the engine has imported this very export.
pub fn imported(folder: &Path) -> Result<Option<Imported>> {
    read_result(folder, MANIFEST, RESULT)
}

/// The result, if it belongs to what the settings say now.
pub(crate) fn read_result(folder: &Path, settings: &str, result: &str) -> Result<Option<Imported>> {
    #[derive(Deserialize)]
    struct Id {
        id: u64,
    }
    let read = |name: &str| {
        let path = folder.join(name);
        fs::read(&path).with_context(|| format!("cannot read {}", path.display()))
    };
    let wanted: Id = serde_json::from_slice(&read(settings)?).with_context(|| format!("{settings} is damaged"))?;
    if !folder.join(result).exists() {
        return Ok(None);
    }
    let found: Imported = serde_json::from_slice(&read(result)?).with_context(|| format!("{result} is damaged"))?;
    Ok((found.id == wanted.id).then_some(found))
}

impl Imported {
    pub fn passed(&self) -> bool {
        self.problems.is_empty() && self.clips.iter().all(|c| c.problems.is_empty())
    }

    pub fn summary(&self) -> String {
        // Unreal's script gives only the number.
        let unreal = self.engine.starts_with(|c: char| c.is_ascii_digit());
        let mut out = format!("{}{}", if unreal { "Unreal " } else { "" }, self.engine);
        for clip in &self.clips {
            let _ = write!(out, "\n{} {}", if clip.problems.is_empty() { "ok  " } else { "FAIL" }, clip.name);
            for asset in clip.asset.iter().chain(&clip.montage) {
                let _ = write!(out, "\n     {asset}");
            }
            // Unity writes an empty text for nothing.
            if let (Some(off), Some(place)) = (clip.off_by, clip.off_where.as_ref().filter(|w| !w.is_empty())) {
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

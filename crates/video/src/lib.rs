//! Motion from a video of a person. The only part of Aviato that wants a graphics card.
//!
//! A motion model runs as a separate program and its output is cleaned here. The result is a
//! recording and a clip that plays it, which is then changed with keys like any other.

mod clean;
mod gemx;
mod moments;
mod stills;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use anyhow::{Context, Result, bail};
use aviato_core::rig::Kind;
use aviato_core::{Character, Clip, Recording};
use aviato_project::{Project, VideoJob, VideoState, now};
use serde::{Deserialize, Serialize};

pub use clean::{Options, clean};
pub use gemx::{Gemx, HOW_TO_INSTALL, Take};
pub use moments::{Strike, strikes};
pub use stills::Stills;

/// A wish to make a clip from a video.
#[derive(Debug, Clone, Default)]
pub struct Request {
    pub character: PathBuf,
    pub video: PathBuf,
    pub clip: PathBuf,
    /// Seconds.
    pub start: f64,
    pub duration: Option<f64>,
    /// How many times slower than real life the video plays. 1 when left out.
    pub slowed: Option<f64>,
    /// `None` decides by whether the legs are in the picture.
    pub whole_body: Option<bool>,
    pub moving_camera: bool,
    /// Degrees to turn the person to the left.
    pub turn: f64,
    /// Folder of GEM-X, if it was not named before.
    pub gemx: Option<PathBuf>,
    /// The untouched motion, made earlier or on another computer. Then no model runs.
    pub motion: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct Imported {
    pub recording: PathBuf,
    /// Seconds of video.
    pub duration: f64,
    pub legs: bool,
    pub strikes: Vec<Strike>,
    /// Whether the clip existed. Then its keys were left alone.
    pub kept_clip: bool,
    /// Whether the motion was already there from last time.
    pub reused: bool,
}

/// What an earlier run was made from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Source {
    take: Take,
    size: u64,
    changed: u64,
}

/// Makes the recording and the clip. While it works, `.aviato/video/<clip>.json` says how far it is,
/// and `tell` hears the same. Return false from it to stop.
pub fn import(request: &Request, tell: &mut dyn FnMut(&str) -> bool) -> Result<Imported> {
    let Some(project) = Project::of_character(&request.character) else {
        bail!("{} is not a file named {}", request.character.display(), aviato_project::CHARACTER);
    };
    let clip = clip_name(&project, &request.clip)?;
    let mut job = VideoJob { state: VideoState::Working, started: now(), at: now(), ..VideoJob::default() };
    project.set_video_job(&clip, &job)?;
    let mut hear = |stage: &str| {
        // An empty stage only shows that the work goes on.
        if !stage.is_empty() {
            job.stage = stage.to_owned();
        }
        if !stage.is_empty() || now() - job.at > 5000 {
            job.at = now();
            let _ = project.set_video_job(&clip, &job);
        }
        tell(stage)
    };
    let result = work(request, &project, &clip, &mut hear);
    job.at = now();
    match &result {
        Ok(_) => job.state = VideoState::Done,
        Err(error) => {
            job.state = VideoState::Failed;
            job.error = Some(format!("{error:#}"));
        }
    }
    project.set_video_job(&clip, &job)?;
    result
}

/// Name of a clip that may not exist yet.
pub fn clip_name(project: &Project, clip: &Path) -> Result<String> {
    let absolute = std::path::absolute(clip)?;
    let (folder, file) = (absolute.parent().unwrap_or(&absolute), absolute.file_name().unwrap_or_default());
    // The project's own folder has its links followed, so follow them here too.
    let folder = folder.canonicalize().with_context(|| format!("there is no folder {}", folder.display()))?;
    let file = file.to_string_lossy();
    let place = if folder == project.root() {
        Some(file.to_string())
    } else {
        (folder == project.root().join("clips")).then(|| format!("clips/{file}"))
    };
    match place {
        Some(name) if name.ends_with(".toml") && file != aviato_project::CHARACTER => Ok(name),
        _ => bail!("{}: the clip must be a .toml file beside the character or in its `clips` folder", clip.display()),
    }
}

fn work(request: &Request, project: &Project, clip: &str, tell: &mut dyn FnMut(&str) -> bool) -> Result<Imported> {
    let slowed = request.slowed.unwrap_or(1.0);
    if !(0.1..=50.0).contains(&slowed) || !request.turn.is_finite() {
        bail!("slowed must be a number from 0.1 to 50, such as 2 for a video at half speed");
    }
    if request.start < 0.0 || request.duration.is_some_and(|d| d <= 0.0) {
        bail!("start must not be below 0, and duration must be above 0");
    }
    let (_, rig) = Character::load(&request.character)?;
    if rig.kind != Kind::Biped {
        bail!("motion of a person only fits characters with two legs and two arms");
    }
    let clip_path = project.clip_path(clip)?;
    let name = Path::new(clip).file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let recording_name = Path::new("motion").join(format!("{name}.json"));
    if clip_path.exists() {
        let old = Clip::parse(&fs::read_to_string(&clip_path)?).with_context(|| format!("cannot read {clip}"))?;
        if old.base.is_none_or(|b| b.recording != recording_name) {
            bail!("{clip} already exists and was not made from a video: choose another name");
        }
    }

    let (mut recording, reused) = match &request.motion {
        Some(path) => (Recording::load(path)?, true),
        None => record(request, project, clip, tell)?,
    };
    if !tell("Cleaning the motion") {
        bail!("stopped");
    }
    if let Some(video) = &mut recording.video {
        if request.motion.is_some() && request.video != Path::new("") {
            video.file = request.video.canonicalize().with_context(|| missing(&request.video))?;
        }
        // Inside the project the way to the video stays right when the folder is moved.
        if let Ok(inside) = video.file.strip_prefix(project.root()) {
            video.file = inside.to_owned();
        }
    }
    let legs = clean(&mut recording, &Options { slowed, whole_body: request.whole_body, turn: request.turn });
    recording.validate()?;
    let path = project.root().join(&recording_name);
    fs::create_dir_all(path.parent().expect("it is inside a folder"))?;
    round(&mut recording);
    aviato_project::write(&path, &serde_json::to_vec(&recording)?)?;
    let kept_clip = clip_path.exists();
    if !kept_clip {
        let text = moments::clip(&name, &recording_name, &recording, slowed, legs);
        aviato_project::write(&clip_path, text.as_bytes())?;
    }
    Clip::load(&clip_path, &rig)?;
    Ok(Imported {
        duration: recording.last() as f64 / recording.fps,
        strikes: strikes(&recording, slowed, legs),
        recording: path,
        legs,
        kept_clip,
        reused,
    })
}

fn missing(video: &Path) -> String {
    format!("there is no video {}", video.display())
}

/// The untouched motion. The same part of the same video is not run through the model again, so
/// other ways to clean it cost nothing.
fn record(
    request: &Request,
    project: &Project,
    clip: &str,
    tell: &mut dyn FnMut(&str) -> bool,
) -> Result<(Recording, bool)> {
    let video = request.video.canonicalize().with_context(|| missing(&request.video))?;
    let about = fs::metadata(&video)?;
    let changed = about.modified()?.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    let take = Take {
        video: plain(video),
        start: request.start,
        duration: request.duration,
        moving_camera: request.moving_camera,
    };
    let source = Source { take, size: about.len(), changed };
    let raw = project.video_path(clip, "raw.json")?;
    let made_from = project.video_path(clip, "source.json")?;
    let before: Option<Source> = fs::read(&made_from).ok().and_then(|b| serde_json::from_slice(&b).ok());
    if before.as_ref() == Some(&source)
        && let Ok(recording) = Recording::load(&raw)
    {
        return Ok((recording, true));
    }
    let gemx = Gemx::find(request.gemx.as_deref())?;
    // A run that breaks off must not leave a result that looks right.
    let _ = fs::remove_file(&made_from);
    fs::create_dir_all(raw.parent().expect("it is inside a folder"))?;
    gemx.run(&source.take, &raw, tell)?;
    let recording = Recording::load(&raw)?;
    aviato_project::write(&made_from, &serde_json::to_vec_pretty(&source)?)?;
    if request.gemx.is_some() {
        gemx.remember()?;
    }
    Ok((recording, false))
}

/// Windows marks full paths with `\\?\`, which many programs do not read.
fn plain(path: PathBuf) -> PathBuf {
    match path.to_str().and_then(|p| p.strip_prefix(r"\\?\")) {
        Some(short) if !short.starts_with("UNC") => PathBuf::from(short),
        _ => path,
    }
}

/// Tenths of a millimetre are enough and keep the file small.
fn round(recording: &mut Recording) {
    let to = |v: &mut f64, places: f64| *v = (*v * places).round() / places;
    recording.positions.iter_mut().flatten().flatten().for_each(|v| to(v, 1e4));
    recording.turns.iter_mut().flatten().flatten().for_each(|v| to(v, 1e5));
}

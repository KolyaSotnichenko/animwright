//! What the commands and the MCP tools have in common.

use std::fmt::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use aviato_core::{Character, Clip, Report, Rig, check, pose_at, search, solve};
use aviato_project::VariantFile;
use aviato_sprites::parts::is_puppet;
use aviato_sprites::{Atlas, Job, Puppet, PuppetClip, PuppetReport, Settings, align, bake, cut};
use aviato_video::{Imported, Request};
use aviato_view::{Renderer, View, closeup, overview, variants};
use image::RgbImage;
use serde_json::{Value, json};

const SKILL: &str = include_str!("../../../skills/aviato/SKILL.md");

/// The agent instructions without the header that skill files need.
pub fn guide() -> &'static str {
    SKILL.splitn(3, "---").nth(2).unwrap_or(SKILL).trim_start()
}

/// A character of any kind: a 3D model, or a drawing made of parts.
pub enum Figure {
    Solid(Box<Rig>),
    Flat(Box<Puppet>),
}

/// One checked clip, for people and for programs.
pub struct Checked {
    pub passed: bool,
    pub text: String,
    pub json: Value,
}

impl Figure {
    pub fn load(character: &Path) -> Result<Self> {
        if is_puppet(character) {
            return Ok(Self::Flat(Box::new(Puppet::load(character)?)));
        }
        Ok(Self::Solid(Box::new(load_rig(character)?)))
    }

    pub fn describe(&self) -> String {
        match self {
            Self::Solid(rig) => describe_rig(rig),
            Self::Flat(puppet) => puppet.describe(),
        }
    }

    pub fn check(&self, path: &Path) -> Result<Checked> {
        match self {
            Self::Solid(rig) => {
                let (clip, report) = check_clip(rig, path)?;
                let text = describe_report(&clip, rig, &report);
                Ok(Checked { passed: report.passed(), text, json: report_json(&clip, &report) })
            }
            Self::Flat(puppet) => {
                let clip = puppet.clip(path)?;
                let report = puppet.check(&clip, &puppet.solve(&clip));
                let json = json!({ "clip": clip.name, "passed": report.passed(), "fastest": report.fastest, "checks": report.checks });
                Ok(Checked { passed: report.passed(), text: describe_flat(&clip, &report), json })
            }
        }
    }

    pub fn look(&self, path: &Path, before: Option<&Path>, side: View, frames: &[usize]) -> Result<Look> {
        match self {
            Self::Solid(rig) => look(rig, path, before, side, frames),
            Self::Flat(puppet) => {
                let clip = puppet.clip(path)?;
                let motion = puppet.solve(&clip);
                let report = puppet.check(&clip, &motion);
                let before = before.map(|b| puppet.clip(b)).transpose()?.map(|old| puppet.solve(&old));
                let sheet = puppet.sheet(&clip, &motion, &report, before.as_deref(), frames);
                Ok(Look { sheet, report: describe_flat(&clip, &report) })
            }
        }
    }

    pub fn sprites(&self, path: &Path, settings: &Settings) -> Result<Atlas> {
        match self {
            Self::Solid(rig) => {
                let clip = Clip::load(path, rig)?;
                bake(rig, &clip, &solve(&clip, rig), settings)
            }
            Self::Flat(puppet) => puppet.bake(&puppet.clip(path)?, settings),
        }
    }
}

fn describe_flat(clip: &PuppetClip, report: &PuppetReport) -> String {
    let mut out = format!("{} {}", if report.passed() { "ok  " } else { "FAIL" }, clip.name);
    if let (Some(frame), Some(part)) = (report.fastest, &clip.require.hit_with) {
        let _ = write!(out, "\n     {part} is fastest at frame {frame}");
    }
    for c in report.checks.iter().filter(|c| !c.passed) {
        let _ = write!(out, "\n     frames {}-{}: {} ({:.1}, limit {:.1})", c.from, c.to, c.what, c.value, c.limit);
    }
    out
}

/// Draws a clip as sprites and writes the atlas. The settings are in `sprites.toml` beside the character.
pub fn sprites(character: &Path, clip: &Path, out: Option<&Path>) -> Result<Look> {
    let folder = character.parent().unwrap_or(Path::new(""));
    let atlas = Figure::load(character)?.sprites(clip, &Settings::load(folder)?)?;
    let saved = atlas.save(&out.map_or_else(|| folder.join("sprites"), Path::to_owned))?;
    let [width, height] = atlas.size()?;
    let report = format!(
        "{}\n{}\n{} direction(s), {} frames of {}x{} pixels, the atlas is {width}x{height}",
        saved.image.display(),
        saved.data.display(),
        atlas.strips.len(),
        atlas.durations.len(),
        atlas.cell[0],
        atlas.cell[1]
    );
    Ok(Look { sheet: atlas.sheet(), report })
}

/// Puts ready-made sprites in line and writes the atlas, beside the job unless told otherwise.
pub fn align_sprites(job: &Path, out: Option<&Path>) -> Result<Look> {
    let folder = job.parent().unwrap_or(Path::new(""));
    let aligned = align(&Job::load(job)?, folder)?;
    let saved = aligned.atlas.save(&out.map_or_else(|| folder.join("sprites"), Path::to_owned))?;
    let report = format!("{}\n{}\n{}", saved.image.display(), saved.data.display(), aligned.describe());
    Ok(Look { sheet: aligned.sheet(), report })
}

/// Makes a character of parts from a 3D one. Returns what it is made of.
pub fn cut_parts(character: &Path, out: &Path, height: u32) -> Result<String> {
    let made = cut(&load_rig(character)?, out, height)?;
    Ok(format!("{}\n{}", made.display(), Puppet::load(&made)?.describe()))
}

pub fn load_rig(path: &Path) -> Result<Rig> {
    let (_, rig) = Character::load(path).with_context(|| format!("character {}", path.display()))?;
    Ok(rig)
}

pub fn describe_rig(rig: &Rig) -> String {
    let mut out = String::new();
    for bone in &rig.bones {
        let p = rig.joints[&bone.bone];
        let _ = writeln!(
            out,
            "{:<12} {:<14} left {:>6.3}  forward {:>6.3}  up {:>6.3}",
            bone.name,
            bone.node.as_deref().unwrap_or("(imagined)"),
            p.x,
            -p.y,
            p.z
        );
    }
    let _ = match &rig.weapon {
        Some(w) => write!(out, "weapon       length {:.3}", w.tip.distance(w.grip)),
        None => write!(out, "weapon       none"),
    };
    out
}

pub fn check_clip(rig: &Rig, path: &Path) -> Result<(Clip, Report)> {
    let clip = Clip::load(path, rig)?;
    let report = check(&clip, rig, &solve(&clip, rig));
    Ok((clip, report))
}

pub fn describe_report(clip: &Clip, rig: &Rig, report: &Report) -> String {
    let mut out = format!("{} {}", if report.passed() { "ok  " } else { "FAIL" }, clip.name);
    if let Some((frame, speed)) = report.fastest {
        let _ = write!(out, "\n     {} is fastest at frame {frame}: {speed:.1} units/s", clip.striker());
    }
    for (foot, on) in rig.feet.iter().zip(&report.contacts) {
        let line: String = on.iter().map(|c| if *c { '#' } else { '.' }).collect();
        let _ = write!(out, "\n     {} {line}", foot.name);
    }
    for i in report.issues() {
        let (from, to) = (i.frames.start(), i.frames.end());
        let _ = write!(out, "\n     frames {from}-{to}: {} ({:.3}, limit {})", i.what, i.value, i.limit);
    }
    out
}

pub fn report_json(clip: &Clip, report: &Report) -> Value {
    json!({
        "clip": clip.name,
        "passed": report.passed(),
        "fastest": report.fastest.map(|(frame, speed)| json!({"frame": frame, "speed": speed})),
        "checks": report.checks.iter().map(|i| json!({
            "what": i.what, "passed": i.passed(), "from": i.frames.start(), "to": i.frames.end(),
            "value": i.value, "limit": i.limit,
        })).collect::<Vec<_>>(),
    })
}

pub struct Look {
    pub sheet: RgbImage,
    pub report: String,
}

pub fn look(rig: &Rig, path: &Path, before: Option<&Path>, side: View, frames: &[usize]) -> Result<Look> {
    let clip = Clip::load(path, rig)?;
    let motion = solve(&clip, rig);
    let report = check(&clip, rig, &motion);
    let before = before.map(|path| Clip::load(path, rig)).transpose()?.map(|old| solve(&old, rig));
    let renderer = Renderer::new(rig)?;
    let mut text = describe_report(&clip, rig, &report);
    let video = clip.shown_beside().and_then(|reference| {
        let opened = match reference.find(path) {
            Some(file) => aviato_video::Stills::open(&file).map_err(|e| format!("{e:#}")),
            None => Err(format!("there is no {}", reference.video.display())),
        };
        opened.map_err(|why| text.push_str(&format!("\nthe video is not shown: {why}"))).ok().map(|s| (reference, s))
    });
    let still = video.map(|(reference, stills)| {
        let clip = &clip;
        move |frame: usize, size: u32| {
            RgbImage::from_raw(size, size, stills.at(reference.second(clip, frame as f64), size)?)
        }
    });
    let stills = still.as_ref().map(|s| s as aviato_view::Stills);
    let sheet = match frames {
        [] => overview(&renderer, &clip, &motion, &report, before.as_ref(), side, stills),
        some => closeup(&renderer, &clip, &motion, &report, before.as_ref(), side, some, stills),
    };
    Ok(Look { sheet, report: text })
}

/// Every channel at the given frames, written as in `[key.set]`.
pub fn describe_pose(rig: &Rig, path: &Path, frames: &[usize]) -> Result<String> {
    let clip = Clip::load(path, rig)?;
    let mut out = String::new();
    for frame in frames {
        if *frame > clip.frames {
            bail!("frame {frame} is after the end, the last one is {}", clip.frames);
        }
        let _ = writeln!(out, "# frame {frame}");
        for (name, values) in pose_at(&clip, rig, *frame as f64) {
            let places = if values.iter().any(|v| v.abs() > 5.0) { 1 } else { 3 };
            let numbers: Vec<String> = values.iter().map(|v| format!("{:.places$}", v + 0.0)).collect();
            let _ = match numbers.as_slice() {
                [one] => writeln!(out, "{name} = {one}"),
                more => writeln!(out, "{name} = [{}]", more.join(", ")),
            };
        }
    }
    Ok(out)
}

pub fn describe_import(request: &Request, made: &Imported) -> String {
    let clip = request.clip.display();
    let mut out = if made.kept_clip {
        format!("cleaned the motion again. {clip} was there already, so its keys are as they were")
    } else {
        format!("wrote {clip} from {:.1} s of video", made.duration)
    };
    let _ = write!(out, "\nmotion: {}", made.recording.display());
    if made.reused {
        out.push_str(" (the model did not have to run again)");
    }
    if !made.legs {
        out.push_str(
            "\nthe legs are not in the picture, so only the upper body follows the video: pose hips and feet with keys",
        );
    }
    let slowed = request.slowed.unwrap_or(1.0);
    for strike in &made.strikes {
        let second = |frame: usize| request.start + frame as f64 / 30.0;
        let _ = write!(
            out,
            "\n{} strikes at {:.2} s of the video, {:.1} m/s, from {:.2} s to {:.2} s",
            strike.with,
            second(strike.hit),
            strike.speed,
            second(strike.start),
            second(strike.end)
        );
    }
    if slowed == 1.0 && request.slowed.is_none() {
        out.push_str("\nif the video is in slow motion, make it again with `slowed`, such as 2 for half speed");
    }
    out
}

/// The side from which the second view of a sheet looks.
pub fn side(name: Option<&str>) -> Result<View> {
    match name {
        None | Some("right") => Ok(View::Right),
        Some("left") => Ok(View::Left),
        Some(other) => bail!("side must be right or left, not \"{other}\""),
    }
}

pub struct Varied {
    pub items: Vec<VariantFile>,
    pub tried: usize,
    pub passed: usize,
    /// Missing when no variant met every requirement.
    pub sheet: Option<RgbImage>,
    pub summary: String,
}

/// Writes the kept variants as `1.toml`, `2.toml`... in `out`.
pub fn vary(rig: &Rig, path: &Path, out: &Path, count: usize, keep: usize, seed: u64) -> Result<Varied> {
    let clip = Clip::load(path, rig)?;
    let found = search(&clip, rig, count, keep, seed)?;
    let mut summary = format!("tried {}, {} met every requirement", found.tried, found.passed);
    for (what, times) in &found.discarded {
        let _ = write!(summary, "\n     {times} discarded: {what}");
    }
    if found.best.is_empty() {
        summary.push_str("\nnothing to choose from: change the ranges in [[vary]] or fix the poses first");
        return Ok(Varied { items: vec![], tried: found.tried, passed: found.passed, sheet: None, summary });
    }
    std::fs::create_dir_all(out).with_context(|| format!("cannot create {}", out.display()))?;
    let mut items = Vec::new();
    for (i, variant) in found.best.iter().enumerate() {
        let file: PathBuf = out.join(format!("{}.toml", i + 1));
        std::fs::write(&file, variant.clip.to_toml()?).with_context(|| format!("cannot write {}", file.display()))?;
        let values: Vec<(String, f64)> =
            clip.vary.iter().zip(&variant.values).map(|(v, x)| (v.name.clone(), *x)).collect();
        let listed: Vec<String> = values.iter().map(|(name, x)| format!("{name} {x:.2}")).collect();
        let _ = write!(summary, "\n#{}  {}  {}", i + 1, file.display(), listed.join("  "));
        items.push(VariantFile { file, values, rejected: None });
    }
    let sheet = Some(variants(&Renderer::new(rig)?, &clip, &found.best));
    Ok(Varied { items, tried: found.tried, passed: found.passed, sheet, summary })
}

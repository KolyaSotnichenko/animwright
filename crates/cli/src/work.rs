//! What the commands and the MCP tools have in common.

use std::fmt::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use aviato_core::{Bone, Character, Clip, Report, Rig, check, search, solve};
use aviato_view::{Renderer, overview, variants};
use image::RgbImage;
use serde_json::{Value, json};

const SKILL: &str = include_str!("../../../skills/aviato/SKILL.md");

/// The agent instructions without the header that skill files need.
pub fn guide() -> &'static str {
    SKILL.splitn(3, "---").nth(2).unwrap_or(SKILL).trim_start()
}

pub fn load_rig(path: &Path) -> Result<Rig> {
    let (_, rig) = Character::load(path).with_context(|| format!("character {}", path.display()))?;
    Ok(rig)
}

pub fn describe_rig(rig: &Rig) -> String {
    let mut out = String::new();
    for bone in Bone::all() {
        let p = rig.joints[&bone];
        let _ = writeln!(
            out,
            "{:<12} {:<14} left {:>6.3}  forward {:>6.3}  up {:>6.3}",
            bone.name(),
            rig.names[&bone],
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
    let clip = Clip::load(path)?;
    let report = check(&clip, rig, &solve(&clip, rig));
    Ok((clip, report))
}

pub fn describe_report(clip: &Clip, report: &Report) -> String {
    let mut out = format!("{} {}", if report.passed() { "ok  " } else { "FAIL" }, clip.name);
    if let Some((frame, speed)) = report.fastest {
        let _ = write!(out, "\n     weapon is fastest at frame {frame}: {speed:.1} units/s");
    }
    for (side, on) in &report.contacts {
        let line: String = on.iter().map(|c| if *c { '#' } else { '.' }).collect();
        let _ = write!(out, "\n     foot_{} {line}", side.suffix());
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

pub fn look(rig: &Rig, path: &Path, before: Option<&Path>) -> Result<Look> {
    let clip = Clip::load(path)?;
    let motion = solve(&clip, rig);
    let report = check(&clip, rig, &motion);
    let before = before.map(Clip::load).transpose()?.map(|old| solve(&old, rig));
    let sheet = overview(&Renderer::new(rig)?, &clip, &motion, &report, before.as_ref());
    Ok(Look { sheet, report: describe_report(&clip, &report) })
}

pub struct Varied {
    /// Missing when no variant met every requirement.
    pub sheet: Option<RgbImage>,
    pub summary: String,
}

/// Writes the kept variants as `1.toml`, `2.toml`... in `out`.
pub fn vary(rig: &Rig, path: &Path, out: &Path, count: usize, keep: usize, seed: u64) -> Result<Varied> {
    let clip = Clip::load(path)?;
    let found = search(&clip, rig, count, keep, seed)?;
    let mut summary = format!("tried {}, {} met every requirement", found.tried, found.passed);
    for (what, times) in &found.discarded {
        let _ = write!(summary, "\n     {times} discarded: {what}");
    }
    if found.best.is_empty() {
        summary.push_str("\nnothing to choose from: change the ranges in [[vary]] or fix the poses first");
        return Ok(Varied { sheet: None, summary });
    }
    std::fs::create_dir_all(out).with_context(|| format!("cannot create {}", out.display()))?;
    for (i, variant) in found.best.iter().enumerate() {
        let file: PathBuf = out.join(format!("{}.toml", i + 1));
        std::fs::write(&file, variant.clip.to_toml()?).with_context(|| format!("cannot write {}", file.display()))?;
        let values: Vec<String> =
            clip.vary.iter().zip(&variant.values).map(|(v, x)| format!("{} {x:.2}", v.name)).collect();
        let _ = write!(summary, "\n#{}  {}  {}", i + 1, file.display(), values.join("  "));
    }
    Ok(Varied { sheet: Some(variants(&Renderer::new(rig)?, &clip, &found.best)), summary })
}

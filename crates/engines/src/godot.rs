//! Godot 4: the import settings of the GLB, and scripts that add loops and events to its scene.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::shared::{Item, write};

const IMPORT: &str = "animwright_import.gd";
const EVENTS: &str = "animwright_events.gd";

/// The Godot project that holds the folder.
pub fn project(folder: &Path) -> Result<PathBuf> {
    match folder.ancestors().find(|f| f.join("project.godot").exists()) {
        Some(home) => Ok(home.to_owned()),
        None => bail!(
            "{} is not inside a Godot project. Write to a folder beside or below its project.godot",
            folder.display()
        ),
    }
}

pub fn prepare(home: &Path, folder: &Path, model: &str, clips: &[Item]) -> Result<()> {
    write(folder, IMPORT, include_bytes!("godot/animwright_import.gd"))?;
    write(folder, EVENTS, include_bytes!("godot/animwright_events.gd"))?;
    let place = resource(home, &folder.join(IMPORT))?;
    let settings = [
        // Godot reads the animation anew at this rate.
        ("animation/fps", rate(clips.iter().map(|c| c.fps)).to_string()),
        ("animation/trimming", "false".to_owned()),
        // A joint without a track would stay where the clip before left it.
        ("animation/remove_immutable_tracks", "false".to_owned()),
        ("import_script/path", format!("{place:?}")),
    ];
    let name = format!("{model}.import");
    let old = match fs::read_to_string(folder.join(&name)) {
        Ok(old) => old,
        Err(_) => format!(
            "[remap]\n\nimporter=\"scene\"\nimporter_version=1\ntype=\"PackedScene\"\n\n[deps]\n\nsource_file={:?}\n\n[params]\n\n",
            resource(home, &folder.join(model))?
        ),
    };
    write(folder, &name, with(&old, &settings).as_bytes())
}

/// Godot drops keys that it finds needless, which leaves fast limbs up to 20 cm off.
const EVERY_KEY: &str = r#"_subresources={"nodes": {"PATH:AnimationPlayer": {"optimizer/enabled": false}}}"#;

/// The path inside the project, as Godot writes it.
fn resource(home: &Path, path: &Path) -> Result<String> {
    let inside = path.strip_prefix(home).context("the folder is outside the project")?;
    let parts: Vec<_> = inside.components().map(|c| c.as_os_str().to_string_lossy()).collect();
    Ok(format!("res://{}", parts.join("/")))
}

/// Changes these settings and leaves the person's others alone.
fn with(old: &str, settings: &[(&str, String)]) -> String {
    let mut lines: Vec<String> = old.lines().map(str::to_owned).collect();
    if !lines.iter().any(|l| l.trim() == "[params]") {
        lines.push("[params]".into());
    }
    for (key, value) in settings {
        let line = format!("{key}={value}");
        match lines.iter().position(|l| l.strip_prefix(key).is_some_and(|rest| rest.starts_with('='))) {
            Some(i) => lines[i] = line,
            None => lines.push(line),
        }
    }
    // Anything else in there is the person's own choice, made in Godot's import window.
    match lines.iter().position(|l| l.starts_with("_subresources=")) {
        Some(i) if lines[i] == "_subresources={}" => lines[i] = EVERY_KEY.to_owned(),
        Some(_) => {}
        None => lines.push(EVERY_KEY.to_owned()),
    }
    lines.join("\n") + "\n"
}

/// The lowest rate that has a frame wherever a clip has one, or the closest that Godot allows.
fn rate(all: impl Iterator<Item = f64> + Clone) -> u32 {
    let fits = |rate: u32| all.clone().all(|fps| (f64::from(rate) / fps).fract() < 1e-6);
    (1..=120).find(|r| fits(*r)).unwrap_or(120)
}

pub fn next(model: &str, root: Option<&str>) -> String {
    let mut out = format!(
        "Godot imports {model} by itself when its window is next in front (or with `godot --headless --import`). \
Its scene has an AnimationPlayer with the clips, and a node AnimwrightEvents whose signal `event(name, clip)` tells of strikes and steps."
    );
    if let Some(root) = root {
        out += &format!(
            " For root motion, set `root_motion_track` of the AnimationPlayer or AnimationTree to the skeleton's bone \"{root}\"."
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rate_has_every_frame() {
        assert_eq!(rate([30.0, 30.0].into_iter()), 30);
        assert_eq!(rate([24.0, 60.0].into_iter()), 120);
        assert_eq!(rate([25.0, 60.0].into_iter()), 120);
    }

    #[test]
    fn settings_of_the_person_stay() {
        let old = "[remap]\nuid=\"uid://x\"\n[params]\nnodes/root_scale=2.0\nanimation/fps=30\n";
        let new = with(old, &[("animation/fps", "60".into()), ("animation/trimming", "false".into())]);
        assert_eq!(
            new,
            "[remap]\nuid=\"uid://x\"\n[params]\nnodes/root_scale=2.0\nanimation/fps=60\nanimation/trimming=false\n"
                .to_owned()
                + EVERY_KEY
                + "\n"
        );
    }
}

//! Sprite sheets for engines. Godot's resources are text, so they are written ready to use; Unity
//! makes its own from the sheets.

use std::collections::BTreeMap;
use std::fmt::Write;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::shared::{asset_name, stem, write};
use crate::{Engine, home, unity};

const SPRITE: &str = "animwright_sprite.gd";
pub(crate) const SETTINGS: &str = "animwright_sprites.json";
pub(crate) const RESULT: &str = "imported_sprites.json";

/// What is ready in the folder.
#[derive(Debug, Clone)]
pub struct Sheets {
    pub engine: Engine,
    pub folder: PathBuf,
    pub sheets: Vec<String>,
    /// The scene or prefab with all of them.
    pub scene: PathBuf,
}

/// Prepares every sheet in the folder, which must be inside the game's project.
pub fn export_sprites(engine: Engine, folder: &Path) -> Result<Sheets> {
    let folder = std::path::absolute(folder)?;
    let Some(home) = home(engine, &folder)? else {
        bail!("the sheets are ready for any engine as they are: each .json is in TexturePacker's format");
    };
    let sheets = sheets(&folder)?;
    let name = asset_name(&folder.file_name().unwrap_or_default().to_string_lossy());
    let scene = if engine == Engine::Godot {
        godot(&folder, &name, &sheets)?;
        format!("{name}.tscn")
    } else {
        let settings = json!({ "id": animwright_project::now(), "name": name, "sheets": sheets });
        unity::prepare(&home)?;
        write(&folder, SETTINGS, &serde_json::to_vec_pretty(&settings)?)?;
        format!("{name}.prefab")
    };
    Ok(Sheets { engine, scene: folder.join(scene), folder, sheets })
}

/// Names of the sprite sheets in a folder, each a `.png` with its `.json`.
pub fn sheets(folder: &Path) -> Result<Vec<String>> {
    let mut sheets = Vec::new();
    for entry in fs::read_dir(folder).with_context(|| format!("cannot open {}", folder.display()))? {
        let path = entry?.path();
        if path.extension().is_some_and(|e| e == "json") && is_sheet(&path) {
            sheets.push(stem(&path));
        }
    }
    if sheets.is_empty() {
        bail!("{} has no sprite sheets, make them with `animwright sprites`", folder.display());
    }
    sheets.sort();
    Ok(sheets)
}

fn is_sheet(path: &Path) -> bool {
    let Ok(bytes) = fs::read(path) else { return false };
    serde_json::from_slice::<Value>(&bytes)
        .is_ok_and(|v| v["meta"]["animwright"].is_object() && v["animations"].is_array())
}

#[derive(Deserialize)]
struct Sheet {
    frames: BTreeMap<String, Cell>,
    animations: Vec<Strip>,
    meta: Meta,
}

#[derive(Deserialize)]
struct Cell {
    frame: Region,
    pivot: Point,
    /// Milliseconds.
    duration: f64,
}

#[derive(Deserialize)]
struct Region {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

#[derive(Deserialize)]
struct Point {
    x: f64,
    y: f64,
}

#[derive(Deserialize)]
struct Strip {
    name: String,
    #[serde(rename = "loop")]
    looped: bool,
    frames: Vec<String>,
    hit: Option<usize>,
    #[serde(default)]
    steps: BTreeMap<String, Vec<usize>>,
}

#[derive(Deserialize)]
struct Meta {
    image: String,
    animwright: About,
}

#[derive(Deserialize)]
struct About {
    #[serde(default)]
    pixel: bool,
}

impl Cell {
    /// Pixels from the pivot to the left, top, right and bottom sides.
    fn around(&self) -> [f64; 4] {
        let (w, h) = (self.frame.w, self.frame.h);
        [self.pivot.x * w, self.pivot.y * h, (1.0 - self.pivot.x) * w, (1.0 - self.pivot.y) * h].map(f64::round)
    }
}

/// Fewest frames per second in which every duration is a whole number of frames.
fn rate(durations: &[f64]) -> u32 {
    let fits = |fps: &u32| {
        durations.iter().all(|d| {
            let run = d * f64::from(*fps) / 1000.0;
            run.round() >= 1.0 && (run - run.round()).abs() < 0.01
        })
    };
    (1..=240).find(fits).unwrap_or(60)
}

/// One set of frames with all clips and directions, and a scene that shows it. Every frame gets the
/// same size around the same pivot, so that clips with cells of different sizes stay in place.
fn godot(folder: &Path, name: &str, sheets: &[String]) -> Result<()> {
    let sheets: Vec<Sheet> = sheets
        .iter()
        .map(|s| {
            let bytes = fs::read(folder.join(format!("{s}.json")))?;
            serde_json::from_slice(&bytes).with_context(|| format!("{s}.json is damaged"))
        })
        .collect::<Result<_>>()?;
    let mut sides = [0.0_f64; 4];
    for cell in sheets.iter().flat_map(|s| s.frames.values()) {
        for (side, own) in sides.iter_mut().zip(cell.around()) {
            *side = side.max(own);
        }
    }

    let (mut textures, mut cells, mut animations) = (String::new(), String::new(), Vec::new());
    let mut events = Vec::new();
    let mut start = None;
    for (i, sheet) in sheets.iter().enumerate() {
        let _ = writeln!(textures, "[ext_resource type=\"Texture2D\" path={:?} id=\"{i}\"]", sheet.meta.image);
        let mut ids = BTreeMap::new();
        for (key, cell) in &sheet.frames {
            let id = format!("{i}_{}", ids.len());
            let own = cell.around();
            let Region { x, y, w, h } = cell.frame;
            let _ = write!(
                cells,
                "[sub_resource type=\"AtlasTexture\" id=\"{id}\"]\natlas = ExtResource(\"{i}\")\nregion = Rect2({x}, {y}, {w}, {h})\n"
            );
            let (left, top) = (sides[0] - own[0], sides[1] - own[1]);
            let (wide, high) = (sides[0] + sides[2] - w, sides[1] + sides[3] - h);
            if [left, top, wide, high] != [0.0; 4] {
                let _ = writeln!(cells, "margin = Rect2({left}, {top}, {wide}, {high})");
            }
            cells.push('\n');
            ids.insert(key, id);
        }
        for strip in &sheet.animations {
            let known = |f: &String| Some((ids.get(f)?, sheet.frames.get(f)?.duration));
            let shown: Vec<_> = strip
                .frames
                .iter()
                .map(|f| known(f).with_context(|| format!("{} has no frame {f}", sheet.meta.image)))
                .collect::<Result<_>>()?;
            let fps = rate(&shown.iter().map(|(_, d)| *d).collect::<Vec<_>>());
            let frames: Vec<_> = shown
                .iter()
                .map(|(id, d)| {
                    let long = (d * f64::from(fps) / 1000.0 * 1000.0).round() / 1000.0;
                    format!("{{\"duration\": {long:?}, \"texture\": SubResource(\"{id}\")}}")
                })
                .collect();
            animations.push(format!(
                "{{\"frames\": [{}], \"loop\": {}, \"name\": &{:?}, \"speed\": {fps}.0}}",
                frames.join(", "),
                strip.looped,
                strip.name
            ));
            if start.is_none() || strip.looped && !start.as_ref().is_some_and(|(_, l)| *l) {
                start = Some((strip.name.clone(), strip.looped));
            }
            let mut at: BTreeMap<usize, Vec<String>> = BTreeMap::new();
            if let Some(hit) = strip.hit {
                at.entry(hit).or_default().push("Hit".into());
            }
            for (foot, frames) in &strip.steps {
                let side = foot.split_once('_').map_or(foot.as_str(), |(_, side)| side).to_uppercase();
                for frame in frames {
                    at.entry(*frame).or_default().push(format!("Step_{side}"));
                }
            }
            if !at.is_empty() {
                let at: Vec<_> = at.iter().map(|(frame, names)| format!("{frame}: {names:?}")).collect();
                events.push(format!("{:?}: {{{}}}", strip.name, at.join(", ")));
            }
        }
    }
    let set = format!(
        "[gd_resource type=\"SpriteFrames\" format=3]\n\n{textures}\n{cells}[resource]\nanimations = [{}]\n",
        animations.join(", ")
    );
    let pixel = sheets.iter().all(|s| s.meta.animwright.pixel);
    let scene = format!(
        "[gd_scene format=3]\n\n[ext_resource type=\"SpriteFrames\" path=\"{name}.tres\" id=\"1\"]\n\
[ext_resource type=\"Script\" path=\"{SPRITE}\" id=\"2\"]\n\n[node name=\"{name}\" type=\"AnimatedSprite2D\"]\n{}\
sprite_frames = ExtResource(\"1\")\nanimation = &{:?}\ncentered = false\noffset = Vector2({}, {})\nscript = ExtResource(\"2\")\nevents = {{{}}}\n",
        if pixel { "texture_filter = 1\n" } else { "" },
        start.map(|(name, _)| name).unwrap_or_default(),
        -sides[0],
        -sides[1],
        events.join(", ")
    );
    write(folder, SPRITE, include_bytes!("godot/animwright_sprite.gd"))?;
    write(folder, &format!("{name}.tres"), set.as_bytes())?;
    write(folder, &format!("{name}.tscn"), scene.as_bytes())
}

impl Sheets {
    pub fn summary(&self) -> String {
        let scene = self.scene.display();
        let next = match self.engine {
            Engine::Unity => format!("Unity makes {scene} by itself when its window is next in front."),
            _ => format!(
                "Put {scene} into a Godot scene: `play(\"{}\")`, and the signal `event(name, clip)` tells of strikes and steps. Its origin is the point on the ground.",
                self.sheets[0]
            ),
        };
        format!("sheets: {}\n{next}", self.sheets.join(", "))
    }
}

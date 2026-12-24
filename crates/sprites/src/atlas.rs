use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use image::{GenericImage, RgbaImage};
use serde_json::{Map, Value, json};

use crate::picture::{bleed, reduce_colors};
use crate::settings::Direction;

/// Larger textures do not load on every device.
const LARGEST: u32 = 8192;

/// One motion in one direction.
#[derive(Debug, Clone)]
pub struct Strip {
    /// None when the sprites have only one direction and nobody said which.
    pub direction: Option<Direction>,
    pub frames: Vec<RgbaImage>,
}

/// Top left corners of the frames of each strip.
type Places = Vec<Vec<[u32; 2]>>;

/// All the sprites of one clip. Every frame has the same size and the same pivot.
#[derive(Debug, Clone)]
pub struct Atlas {
    pub name: String,
    pub strips: Vec<Strip>,
    /// Side of a frame.
    pub cell: [u32; 2],
    /// The point on the ground under the character, in pixels from the top left corner of a frame.
    pub pivot: [u32; 2],
    /// Milliseconds that each frame stays on the screen, the same in all strips.
    pub durations: Vec<f64>,
    pub looped: bool,
    /// Which of the frames is the hit.
    pub hit: Option<usize>,
    /// Frames at which each foot comes down on the ground, by the name of the foot.
    pub steps: BTreeMap<String, Vec<usize>>,
    /// Pixels in one unit of the model. None when there is no model.
    pub pixels_per_unit: Option<f64>,
    /// To be shown without smoothing.
    pub pixel: bool,
}

/// What `save` wrote.
#[derive(Debug, Clone)]
pub struct Saved {
    pub image: PathBuf,
    pub data: PathBuf,
}

fn within(size: [u32; 2]) -> Result<()> {
    if size.iter().any(|s| *s > LARGEST) {
        bail!(
            "the atlas would be {} by {} pixels, more than {LARGEST}: use smaller frames, fewer of them, or fewer directions",
            size[0],
            size[1]
        );
    }
    Ok(())
}

/// Whether so many frames will fit, to know it before they are drawn, which takes long.
pub(crate) fn fits(strips: usize, frames: usize, cell: u32) -> Result<()> {
    let columns = (frames as u32).min(LARGEST / cell.max(1)).max(1);
    within([columns * cell, strips as u32 * (frames as u32).div_ceil(columns) * cell])
}

impl Atlas {
    /// Last changes of all the frames together: the palette, and colour under the empty pixels.
    pub(crate) fn finish(mut self, colors: Option<usize>) -> Self {
        if let Some(count) = colors {
            reduce_colors(self.strips.iter_mut().flat_map(|s| &mut s.frames), count);
        }
        self.strips.iter_mut().flat_map(|s| &mut s.frames).for_each(bleed);
        self
    }

    /// Name of a strip, such as "attack_down_left".
    pub fn strip_name(&self, strip: &Strip) -> String {
        strip.direction.map_or_else(|| self.name.clone(), |d| format!("{}_{}", self.name, d.name()))
    }

    /// Places of the frames, strip by strip, and the size of the picture. A strip starts on a new
    /// row and continues on the next one when it is too long.
    fn layout(&self) -> Result<(Places, [u32; 2])> {
        let columns = (self.durations.len() as u32).min(LARGEST / self.cell[0]).max(1);
        let mut row = 0;
        let mut places = Vec::new();
        for strip in &self.strips {
            let count = strip.frames.len() as u32;
            let place = |i: u32| [i % columns * self.cell[0], (row + i / columns) * self.cell[1]];
            places.push((0..count).map(place).collect());
            row += count.div_ceil(columns);
        }
        let size = [columns * self.cell[0], row * self.cell[1]];
        within(size)?;
        Ok((places, size))
    }

    pub fn size(&self) -> Result<[u32; 2]> {
        Ok(self.layout()?.1)
    }

    pub fn image(&self) -> Result<RgbaImage> {
        let (places, [width, height]) = self.layout()?;
        let mut image = RgbaImage::new(width, height);
        for (strip, places) in self.strips.iter().zip(places) {
            for (frame, [x, y]) in strip.frames.iter().zip(places) {
                image.copy_from(frame, x, y)?;
            }
        }
        Ok(image)
    }

    /// The data beside the picture. `frames` is as in TexturePacker's "hash" files, which many
    /// engines read; `animations` and `meta.animwright` say the rest.
    pub fn data(&self, image: &str) -> Result<Value> {
        let (places, [width, height]) = self.layout()?;
        let [w, h] = self.cell;
        let pivot =
            json!({ "x": f64::from(self.pivot[0]) / f64::from(w), "y": f64::from(self.pivot[1]) / f64::from(h) });
        let mut frames = Map::new();
        let mut animations = Vec::new();
        for (strip, places) in self.strips.iter().zip(places) {
            let name = self.strip_name(strip);
            let mut names = Vec::new();
            for (i, ([x, y], duration)) in places.into_iter().zip(&self.durations).enumerate() {
                let frame = format!("{name}_{i:02}");
                frames.insert(
                    frame.clone(),
                    json!({
                        "frame": { "x": x, "y": y, "w": w, "h": h },
                        "rotated": false,
                        "trimmed": false,
                        "spriteSourceSize": { "x": 0, "y": 0, "w": w, "h": h },
                        "sourceSize": { "w": w, "h": h },
                        "pivot": pivot,
                        "duration": (duration * 1000.0).round() / 1000.0,
                    }),
                );
                names.push(frame);
            }
            animations.push(json!({
                "name": name,
                "direction": strip.direction.map(Direction::name),
                "loop": self.looped,
                "frames": names,
                "hit": self.hit,
                "steps": self.steps,
            }));
        }
        Ok(json!({
            "frames": frames,
            "animations": animations,
            "meta": {
                "app": "https://github.com/KolyaSotnichenko/animwright",
                "version": env!("CARGO_PKG_VERSION"),
                "image": image,
                "format": "RGBA8888",
                "size": { "w": width, "h": height },
                "scale": "1",
                "animwright": { "clip": self.name, "pixels_per_unit": self.pixels_per_unit, "pixel": self.pixel },
            },
        }))
    }

    /// Writes `<name>.png` and `<name>.json`.
    pub fn save(&self, folder: &Path) -> Result<Saved> {
        let file: String =
            self.name.chars().map(|c| if c.is_alphanumeric() || "-_".contains(c) { c } else { '_' }).collect();
        if file.is_empty() {
            bail!("the clip has no name to call the files by");
        }
        std::fs::create_dir_all(folder).with_context(|| format!("cannot create {}", folder.display()))?;
        let saved = Saved { image: folder.join(format!("{file}.png")), data: folder.join(format!("{file}.json")) };
        self.image()?.save(&saved.image).with_context(|| format!("cannot write {}", saved.image.display()))?;
        std::fs::write(&saved.data, serde_json::to_string_pretty(&self.data(&format!("{file}.png"))?)?)
            .with_context(|| format!("cannot write {}", saved.data.display()))?;
        Ok(saved)
    }
}

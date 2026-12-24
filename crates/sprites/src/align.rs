//! Puts ready-made sprites in line. Frames that were drawn or generated one by one stand in slightly
//! different places, and the character trembles when they are played.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use glam::{DAffine2, DVec2};
use image::{Rgba, RgbaImage, imageops};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use animwright_core::clip::MOST_FPS;

use crate::atlas::{Atlas, Strip};
use crate::picture::{Paper, VISIBLE, bounds, reduce_colors};
use crate::settings::Direction;

/// A TOML file that says which pictures to put in line and how.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Job {
    pub name: String,
    /// One picture per frame, relative to this file.
    #[serde(default)]
    pub images: Vec<PathBuf>,
    /// Or one picture with all the frames.
    pub sheet: Option<PathBuf>,
    /// Columns and rows of the sheet. Without it the drawings are found by the empty space around them.
    pub grid: Option<[u32; 2]>,
    /// How many of the sheet's frames to use, if the last cells are empty.
    pub count: Option<usize>,
    #[serde(default = "default_fps")]
    pub fps: f64,
    #[serde(default, rename = "loop")]
    pub looped: bool,
    pub hit_frame: Option<usize>,
    pub direction: Option<Direction>,
    #[serde(default)]
    pub across: Across,
    #[serde(default)]
    pub down: Down,
    /// Gives every frame the height of the usual one. Not for clips that crouch or jump.
    #[serde(default)]
    pub same_height: bool,
    /// Removes an even background. It is found by itself when the corners are solid and alike.
    #[serde(default = "yes")]
    pub clear_background: bool,
    /// Height of the usual frame in the result, in pixels. As it is, if left out.
    pub height: Option<f64>,
    #[serde(default)]
    pub pixel: bool,
    pub colors: Option<usize>,
    /// Last corrections by hand: number of the frame and `[right, up]` in pixels of the source.
    #[serde(default)]
    pub shift: BTreeMap<String, [f64; 2]>,
}

/// How frames are put in line from side to side.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Across {
    /// By what looks the same in all of them, usually the head and the body.
    #[default]
    Match,
    /// By the middle of the drawing.
    Middle,
    /// As they are in the source.
    Keep,
}

/// How frames are put in line up and down.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Down {
    /// The lowest point stands on the ground.
    #[default]
    Ground,
    /// By what looks the same in all of them.
    Match,
    /// As they are in the source, for jumps.
    Keep,
}

/// Frames of one job. More of them is a wrong number, not an animation.
const MOST_PICTURES: usize = 1024;

fn default_fps() -> f64 {
    12.0
}

fn yes() -> bool {
    true
}

/// What was done to one frame.
#[derive(Debug, Clone, Serialize)]
pub struct Moved {
    /// How far it stood from its place, `[right, up]` in pixels of the source.
    pub was_off: [f64; 2],
    /// Height of the drawing in the source.
    pub height: f64,
    pub scale: f64,
}

pub struct Aligned {
    pub atlas: Atlas,
    pub moved: Vec<Moved>,
    /// All the frames over each other, as they were and as they are.
    pub before: RgbaImage,
    pub after: RgbaImage,
}

impl Job {
    pub fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
        toml::from_str(&text)
            .map_err(|e| {
                let mut error = e.to_string();
                if error.contains("missing field") {
                    error = format!("{}\na job needs `name`, and `images` or `sheet`", error.trim_end());
                }
                anyhow::anyhow!(error)
            })
            .with_context(|| format!("cannot use {}", path.display()))
    }

    /// The frames in the source, all of one size.
    fn read(&self, folder: &Path) -> Result<Vec<RgbaImage>> {
        let open = |path: &PathBuf| {
            let path = folder.join(path);
            let image = image::open(&path).with_context(|| format!("cannot read the picture {}", path.display()))?;
            let mut image = image.to_rgba8();
            if self.clear_background {
                clear_background(&mut image);
            }
            Ok::<_, anyhow::Error>(image)
        };
        if self.images.len() > MOST_PICTURES {
            bail!("a job takes at most {MOST_PICTURES} frames");
        }
        let mut frames = match (&self.sheet, self.images.as_slice()) {
            (Some(sheet), []) => {
                let sheet = open(sheet)?;
                match self.grid {
                    Some(grid) => split(&sheet, grid)?,
                    None => find(&sheet)?,
                }
            }
            (None, [_, ..]) => self.images.par_iter().map(open).collect::<Result<_>>()?,
            _ => bail!("give either images, one per frame, or a sheet"),
        };
        if frames.len() > MOST_PICTURES {
            bail!("a job takes at most {MOST_PICTURES} frames, and there are {}", frames.len());
        }
        if let Some(count) = self.count {
            if count == 0 || count > frames.len() {
                bail!("count is {count}, but there are {} frames", frames.len());
            }
            frames.truncate(count);
        }
        if let Some(empty) = frames.iter().position(|f| bounds(f).is_none()) {
            bail!("frame {empty} is empty. If the sheet has fewer frames than cells, say how many in count");
        }
        // Pictures of different sizes stand on a common lower edge.
        let width = frames.iter().map(|f| f.width()).max().unwrap_or(1);
        let height = frames.iter().map(|f| f.height()).max().unwrap_or(1);
        for frame in &mut frames {
            if frame.dimensions() != (width, height) {
                let mut larger = RgbaImage::new(width, height);
                imageops::replace(
                    &mut larger,
                    frame,
                    i64::from((width - frame.width()) / 2),
                    i64::from(height - frame.height()),
                );
                *frame = larger;
            }
        }
        Ok(frames)
    }
}

/// `folder` is where the paths of the job start.
pub fn align(job: &Job, folder: &Path) -> Result<Aligned> {
    if !(job.fps > 0.0 && job.fps <= MOST_FPS) {
        bail!("fps must be above 0 and at most {MOST_FPS}, not {}", job.fps);
    }
    if job.height.is_some_and(|h| !(h.is_finite() && h > 0.0)) {
        bail!("height must be a number of pixels above 0");
    }
    if job.colors.is_some_and(|c| !(2..=256).contains(&c)) {
        bail!("colors must be from 2 to 256");
    }
    let mut frames = job.read(folder)?;
    let mut shift = vec![DVec2::ZERO; frames.len()];
    for (frame, [right, up]) in &job.shift {
        let place = frame.parse().ok().and_then(|i: usize| shift.get_mut(i));
        let place = place.with_context(|| format!("shift: there is no frame \"{frame}\""))?;
        if !right.is_finite() || !up.is_finite() {
            bail!("shift: frame {frame} needs two numbers");
        }
        *place = DVec2::new(*right, -up);
    }
    if job.hit_frame.is_some_and(|h| h >= frames.len()) {
        bail!("hit_frame is outside the {} frames", frames.len());
    }

    let height = |f: &RgbaImage| bounds(f).map_or(0.0, |b| f64::from(b[3] - b[1]));
    let heights: Vec<f64> = frames.iter().map(height).collect();
    let usual = median(heights.clone());
    let scales: Vec<f64> = heights.iter().map(|h| if job.same_height { usual / h } else { 1.0 }).collect();
    if job.same_height {
        frames = frames.par_iter().zip(&scales).map(|(f, scale)| resize(f, *scale)).collect();
    }

    let boxes: Vec<[f64; 4]> = frames.iter().filter_map(bounds).map(|b| b.map(f64::from)).collect();
    // The place of each frame that is its own, and that must come to the same point in all of them.
    let mut anchors: Vec<DVec2> = frames.iter().zip(&boxes).map(|(f, b)| DVec2::new(center(f), b[3])).collect();
    if job.across == Across::Match || job.down == Down::Match {
        let free = [job.across == Across::Match, job.down == Down::Match];
        match_frames(&frames, &mut anchors, free);
    }
    let middle = DVec2::new(f64::from(frames[0].width()) / 2.0, f64::from(frames[0].height()));
    for (anchor, b) in anchors.iter_mut().zip(&boxes) {
        match job.across {
            Across::Match => {}
            Across::Middle => anchor.x = (b[0] + b[2]) / 2.0,
            Across::Keep => anchor.x = middle.x,
        }
        if job.down == Down::Keep {
            anchor.y = middle.y;
        }
    }
    // The ground is under the frames that stand lowest; when frames keep their height it is one line for all.
    let lowest = boxes.iter().zip(&anchors).map(|(b, a)| b[3] - a.y).fold(f64::NEG_INFINITY, f64::max);
    // The pivot is under the middle of what the frames show together.
    let low = boxes.iter().zip(&anchors).map(|(b, a)| b[0] - a.x).collect();
    let high = boxes.iter().zip(&anchors).map(|(b, a)| b[2] - a.x).collect();
    let side = if job.across == Across::Match { (median(low) + median(high)) / 2.0 } else { 0.0 };
    for (anchor, shift) in anchors.iter_mut().zip(&shift) {
        // Whole pixels, so that pixel art stays as it was drawn.
        *anchor = (*anchor + DVec2::new(side, lowest) - *shift).round();
    }

    let scale = job.height.map_or(1.0, |h| h / usual);
    if !(0.01..=16.0).contains(&scale) {
        bail!("height would scale the frames {scale:.2} times");
    }
    let mut reach = [0.0f64; 4];
    for (b, a) in boxes.iter().zip(&anchors) {
        let own = [a.x - b[0], b[2] - a.x, a.y - b[1], b[3] - a.y];
        reach = std::array::from_fn(|i| reach[i].max(own[i] * scale));
    }
    let [left, right, up, down] = reach.map(|r| r.ceil() as u32 + 1);
    let cell = [2 * left.max(right), up + down];
    let pivot = [cell[0] / 2, up];
    let drawn: Vec<RgbaImage> =
        frames.par_iter().zip(&anchors).map(|(f, a)| lay(f, *a, cell, pivot, scale, job.pixel)).collect();
    let usual_place =
        DVec2::new(median(anchors.iter().map(|a| a.x).collect()), median(anchors.iter().map(|a| a.y).collect()));
    let before: Vec<RgbaImage> =
        frames.par_iter().map(|f| lay(f, usual_place, cell, pivot, scale, job.pixel)).collect();
    let moved = anchors
        .iter()
        .zip(&heights)
        .zip(&scales)
        .map(|((a, height), scale)| {
            let off = *a - usual_place;
            Moved { was_off: [off.x, -off.y], height: *height, scale: *scale }
        })
        .collect();
    let mut atlas = Atlas {
        name: job.name.clone(),
        durations: vec![1000.0 / job.fps; drawn.len()],
        strips: vec![Strip { direction: job.direction, frames: drawn }],
        cell,
        pivot,
        looped: job.looped,
        hit: job.hit_frame,
        steps: BTreeMap::new(),
        pixels_per_unit: None,
        pixel: job.pixel,
    };
    let after = pile(&atlas.strips[0].frames);
    if let Some(count) = job.colors {
        reduce_colors(atlas.strips.iter_mut().flat_map(|s| &mut s.frames), count);
    }
    Ok(Aligned { atlas: atlas.finish(None), moved, before: pile(&before), after })
}

impl Aligned {
    pub fn describe(&self) -> String {
        let most = |axis: usize| {
            let all = || self.moved.iter().map(move |m| m.was_off[axis]);
            all().fold(f64::NEG_INFINITY, f64::max) - all().fold(f64::INFINITY, f64::min)
        };
        let mut lines = vec![format!(
            "{} frames of {} by {} pixels. Before, they stood up to {:.0} px apart from side to side and {:.0} px up and down",
            self.moved.len(),
            self.atlas.cell[0],
            self.atlas.cell[1],
            most(0),
            most(1)
        )];
        for (i, m) in self.moved.iter().enumerate() {
            let side = match m.was_off[0] {
                x if x > 0.0 => format!("{x:.0} px too far right"),
                x if x < 0.0 => format!("{:.0} px too far left", -x),
                _ => "in place across".into(),
            };
            let up = match m.was_off[1] {
                y if y > 0.0 => format!("{y:.0} px too high"),
                y if y < 0.0 => format!("{:.0} px too low", -y),
                _ => "in place up and down".into(),
            };
            let scale = if (m.scale - 1.0).abs() > 1e-6 { format!(", scaled {:.3}", m.scale) } else { String::new() };
            lines.push(format!("frame {i}: {side}, {up}, drawing {:.0} px high{scale}", m.height));
        }
        lines.join("\n")
    }
}

fn lay(frame: &RgbaImage, anchor: DVec2, cell: [u32; 2], pivot: [u32; 2], scale: f64, crisp: bool) -> RgbaImage {
    let pivot = DVec2::new(f64::from(pivot[0]), f64::from(pivot[1]));
    if scale == 1.0 {
        // Nothing to blend: every pixel stays exactly as it was.
        let mut out = RgbaImage::new(cell[0], cell[1]);
        let at = pivot - anchor;
        imageops::replace(&mut out, frame, at.x as i64, at.y as i64);
        return out;
    }
    let mut paper = Paper::new(cell, scale);
    let place = DAffine2::from_translation(pivot)
        * DAffine2::from_scale(DVec2::splat(scale))
        * DAffine2::from_translation(-anchor);
    paper.put(frame, place, crisp && scale > 1.0);
    paper.finish(crisp)
}

fn resize(image: &RgbaImage, scale: f64) -> RgbaImage {
    let size = [image.width(), image.height()];
    // The lower edge stays, and the size of the picture too, as long as the drawing fits.
    let larger = if scale > 1.0 { size.map(|s| (f64::from(s) * scale).ceil() as u32) } else { size };
    let mut paper = Paper::new(larger, scale);
    let from = DVec2::new(f64::from(size[0]) / 2.0, f64::from(size[1]));
    let to = DVec2::new(f64::from(larger[0]) / 2.0, f64::from(larger[1]));
    let place =
        DAffine2::from_translation(to) * DAffine2::from_scale(DVec2::splat(scale)) * DAffine2::from_translation(-from);
    paper.put(image, place, false);
    paper.finish(false)
}

fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    values.get(values.len() / 2).copied().unwrap_or(0.0)
}

/// Middle of the drawing from side to side, that a raised weapon hardly moves.
fn center(image: &RgbaImage) -> f64 {
    let mut columns = vec![0u64; image.width() as usize];
    image.enumerate_pixels().filter(|(_, _, p)| p[3] >= VISIBLE).for_each(|(x, _, _)| columns[x as usize] += 1);
    let half = columns.iter().sum::<u64>() / 2;
    let mut sum = 0;
    columns
        .iter()
        .position(|c| {
            sum += c;
            sum > half
        })
        .unwrap_or(0) as f64
}

/// Moves the anchors so that the frames look most alike when they are laid over each other.
fn match_frames(frames: &[RgbaImage], anchors: &mut [DVec2], free: [bool; 2]) {
    /// Side of the pictures that are compared.
    const SMALL: f64 = 128.0;
    let largest = frames.iter().map(|f| f.width().max(f.height())).max().unwrap_or(1);
    let factor = (f64::from(largest) / SMALL).max(1.0);
    for (scale, range, rounds) in [(1.0 / factor, 14, 4), (1.0, factor.ceil() as i32, 2)] {
        if range == 1 && scale == 1.0 && factor == 1.0 {
            break;
        }
        let small: Vec<RgbaImage> = if scale == 1.0 {
            frames.to_vec()
        } else {
            let to = |v: u32| (f64::from(v) * scale).ceil() as u32;
            frames
                .par_iter()
                .map(|f| {
                    let mut paper = Paper::new([to(f.width()), to(f.height())], scale);
                    paper.put(f, DAffine2::from_scale(DVec2::splat(scale)), false);
                    paper.finish(false)
                })
                .collect()
        };
        for _ in 0..rounds {
            let at: Vec<[i32; 2]> =
                anchors.iter().map(|a| [(a.x * scale).round() as i32, (a.y * scale).round() as i32]).collect();
            let common = Common::of(&small, &at);
            let steps: Vec<[i32; 2]> =
                small.par_iter().zip(&at).map(|(f, at)| common.best(f, *at, range, free)).collect();
            for (anchor, step) in anchors.iter_mut().zip(&steps) {
                *anchor += DVec2::new(f64::from(step[0]), f64::from(step[1])) / scale;
            }
            if steps.iter().all(|s| *s == [0, 0]) {
                break;
            }
        }
    }
}

/// The mean of all the frames laid over each other.
struct Common {
    origin: [i32; 2],
    size: [i32; 2],
    /// Colour multiplied by alpha, and alpha.
    pixels: Vec<[f32; 4]>,
}

impl Common {
    fn of(frames: &[RgbaImage], anchors: &[[i32; 2]]) -> Self {
        let side = |i: usize| {
            let length = |f: &RgbaImage| if i == 0 { f.width() } else { f.height() } as i32;
            let before = anchors.iter().map(|a| a[i]).max().unwrap_or(0);
            (before, before + frames.iter().zip(anchors).map(|(f, a)| length(f) - a[i]).max().unwrap_or(0))
        };
        let ((left, width), (top, height)) = (side(0), side(1));
        let mut pixels = vec![[0f32; 4]; (width * height) as usize];
        for (frame, anchor) in frames.iter().zip(anchors) {
            for (x, y, p) in frame.enumerate_pixels().filter(|(_, _, p)| p[3] > 0) {
                let at = (y as i32 - anchor[1] + top) * width + x as i32 - anchor[0] + left;
                let sum = &mut pixels[at as usize];
                let p = premultiplied(p);
                (0..4).for_each(|c| sum[c] += p[c] / frames.len() as f32);
            }
        }
        Self { origin: [left, top], size: [width, height], pixels }
    }

    /// The step of the anchor, up to `range` pixels, with which the frame differs least.
    fn best(&self, frame: &RgbaImage, anchor: [i32; 2], range: i32, free: [bool; 2]) -> [i32; 2] {
        let visible: Vec<_> = frame
            .enumerate_pixels()
            .filter(|(_, _, p)| p[3] > 0)
            .map(|(x, y, p)| {
                (x as i32 - anchor[0] + self.origin[0], y as i32 - anchor[1] + self.origin[1], premultiplied(p))
            })
            .collect();
        let cost = |step: [i32; 2]| {
            // Pixels that the frame leaves empty cost the same wherever they are, so only the gain is counted.
            visible
                .iter()
                .map(|(x, y, p)| {
                    let (x, y) = (x - step[0], y - step[1]);
                    let inside = x >= 0 && y >= 0 && x < self.size[0] && y < self.size[1];
                    let q = if inside { self.pixels[(y * self.size[0] + x) as usize] } else { [0.0; 4] };
                    (0..4).map(|c| f64::from((p[c] - q[c]).powi(2) - q[c].powi(2))).sum::<f64>()
                })
                .sum::<f64>()
        };
        let along = |on: bool| if on { -range..=range } else { 0..=0 };
        let steps = along(free[1]).flat_map(|y| along(free[0]).map(move |x| [x, y]));
        steps
            .map(|s| (cost(s), s[0].abs() + s[1].abs(), s))
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
            .map_or([0, 0], |b| b.2)
    }
}

fn premultiplied(p: &Rgba<u8>) -> [f32; 4] {
    let a = f32::from(p[3]) / 255.0;
    [f32::from(p[0]) / 255.0 * a, f32::from(p[1]) / 255.0 * a, f32::from(p[2]) / 255.0 * a, a]
}

/// All the frames over each other: what moves is pale.
fn pile(frames: &[RgbaImage]) -> RgbaImage {
    let (width, height) = frames.first().map_or((1, 1), RgbaImage::dimensions);
    RgbaImage::from_fn(width, height, |x, y| {
        let mut sum = [0f32; 4];
        for p in frames.iter().map(|f| premultiplied(f.get_pixel(x, y))) {
            (0..4).for_each(|c| sum[c] += p[c]);
        }
        if sum[3] <= 0.0 {
            return Rgba([0; 4]);
        }
        let [r, g, b, _] = sum.map(|c| (c / sum[3] * 255.0).round() as u8);
        Rgba([r, g, b, (sum[3] / frames.len() as f32 * 255.0).round() as u8])
    })
}

/// Empties an even background, starting from the edge, so that the same colour inside the drawing stays.
fn clear_background(image: &mut RgbaImage) {
    const NEAR: i32 = 28;
    let (w, h) = image.dimensions();
    if w < 2 || h < 2 {
        return;
    }
    let corners = [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)].map(|(x, y)| *image.get_pixel(x, y));
    let near = |a: &Rgba<u8>, b: &Rgba<u8>| (0..3).all(|c| (i32::from(a[c]) - i32::from(b[c])).abs() <= NEAR);
    let color = corners[0];
    if corners.iter().any(|c| c[3] < 250 || !near(c, &color)) {
        return;
    }
    let edge = (0..w).flat_map(|x| [(x, 0), (x, h - 1)]).chain((0..h).flat_map(|y| [(0, y), (w - 1, y)]));
    let mut open: Vec<(u32, u32)> = edge.collect();
    while let Some((x, y)) = open.pop() {
        let p = image.get_pixel_mut(x, y);
        if p[3] == 0 || !near(p, &color) {
            continue;
        }
        *p = Rgba([0; 4]);
        open.extend(
            [(x.wrapping_sub(1), y), (x + 1, y), (x, y.wrapping_sub(1)), (x, y + 1)]
                .into_iter()
                .filter(|(x, y)| *x < w && *y < h),
        );
    }
}

fn split(sheet: &RgbaImage, [columns, rows]: [u32; 2]) -> Result<Vec<RgbaImage>> {
    let (w, h) = sheet.dimensions();
    // Checked before cutting: a huge grid would fill the memory with tiny frames.
    if u64::from(columns) * u64::from(rows) > MOST_PICTURES as u64 {
        bail!("grid may have at most {MOST_PICTURES} cells");
    }
    if columns == 0 || rows == 0 || w % columns != 0 || h % rows != 0 {
        bail!("a sheet of {w} by {h} pixels cannot be cut into {columns} columns and {rows} rows of equal frames");
    }
    let (w, h) = (w / columns, h / rows);
    let cells = (0..rows).flat_map(|y| (0..columns).map(move |x| (x * w, y * h)));
    Ok(cells.map(|(x, y)| imageops::crop_imm(sheet, x, y, w, h).to_image()).collect())
}

/// Finds the drawings of a sheet by the empty rows and columns between them.
fn find(sheet: &RgbaImage) -> Result<Vec<RgbaImage>> {
    let seen = |x: u32, y: u32| sheet.get_pixel(x, y)[3] >= VISIBLE;
    let mut frames = Vec::new();
    for [top, bottom] in runs(sheet.height(), |y| (0..sheet.width()).any(|x| seen(x, y))) {
        for [left, right] in runs(sheet.width(), |x| (top..bottom).any(|y| seen(x, y))) {
            frames.push(imageops::crop_imm(sheet, left, top, right - left, bottom - top).to_image());
        }
    }
    if frames.len() < 2 {
        bail!("cannot tell the frames of the sheet apart: give its grid = [columns, rows]");
    }
    Ok(frames)
}

/// Stretches for which `full` holds. Short ones, such as a spark, belong to the nearest long one.
fn runs(length: u32, full: impl Fn(u32) -> bool) -> Vec<[u32; 2]> {
    let mut found: Vec<[u32; 2]> = Vec::new();
    for i in (0..length).filter(|i| full(*i)) {
        match found.last_mut() {
            Some(last) if last[1] == i => last[1] = i + 1,
            _ => found.push([i, i + 1]),
        }
    }
    let usual = median(found.iter().map(|r| f64::from(r[1] - r[0])).collect());
    while found.len() > 1
        && let Some(i) = found.iter().position(|r| f64::from(r[1] - r[0]) < usual * 0.3)
    {
        let gap = |j: usize| if j < i { found[i][0] - found[j][1] } else { found[j][0] - found[i][1] };
        let before = i.checked_sub(1);
        let after = Some(i + 1).filter(|j| *j < found.len());
        let Some(near) = before.into_iter().chain(after).min_by_key(|j| gap(*j)) else { break };
        found[near] = [found[near][0].min(found[i][0]), found[near][1].max(found[i][1])];
        found.remove(i);
    }
    found
}

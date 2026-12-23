//! Pictures for the agent.

use aviato_view::paint::{Color, LETTER, block, line, text};
use glam::DVec2;
use image::{Rgb, RgbImage, RgbaImage};

use crate::align::Aligned;
use crate::atlas::Atlas;
use crate::parts::{Puppet, PuppetClip, PuppetFrame, PuppetReport};

const PAPER: Color = [24, 26, 29];
const INK: Color = [226, 229, 233];
const PATH: Color = [255, 150, 30];
const GROUND: Color = [90, 200, 120];
const BAD: Color = [255, 105, 90];
const GOOD: Color = [70, 190, 100];
/// Two greys under empty pixels.
const EMPTY: [Color; 2] = [[96, 100, 106], [86, 90, 96]];
/// Agents shrink pictures wider than this.
const WIDEST: u32 = 1560;
const GAP: u32 = 4;
const LABEL: u32 = 20;

/// Puts a picture on the sheet, `times` larger, over a board that shows where it is empty.
fn place(sheet: &mut RgbImage, image: &RgbaImage, x: u32, y: u32, times: f64) {
    let size = |v: u32| (f64::from(v) * times).round() as u32;
    for dy in 0..size(image.height()) {
        for dx in 0..size(image.width()) {
            let from = |v: u32, end: u32| ((f64::from(v) + 0.5) / times) as u32 % end;
            let p = image.get_pixel(from(dx, image.width()), from(dy, image.height()));
            let under = EMPTY[((dx / 8 + dy / 8) % 2) as usize];
            let a = f32::from(p[3]) / 255.0;
            let mixed = std::array::from_fn(|c| (f32::from(p[c]) * a + f32::from(under[c]) * (1.0 - a)).round() as u8);
            if x + dx < sheet.width() && y + dy < sheet.height() {
                sheet.put_pixel(x + dx, y + dy, Rgb(mixed));
            }
        }
    }
}

/// Sizes that show every pixel evenly when a picture is enlarged.
fn times(room: f64) -> f64 {
    if room >= 1.0 { room.floor().min(4.0) } else { room }
}

impl Atlas {
    /// Every direction in its own row, with the frame numbers, the hit and the ground.
    pub fn sheet(&self) -> RgbImage {
        let count = self.durations.len() as u32;
        let columns = count.min(12);
        let scale = times(f64::from((WIDEST - 8) / columns - GAP) / f64::from(self.cell[0]));
        let [w, h] = self.cell.map(|c| (f64::from(c) * scale).round() as u32);
        let rows = count.div_ceil(columns);
        let height = 34 + self.strips.len() as u32 * rows * (h + LABEL + GAP);
        let title = format!(
            "{}  {} frames of {}x{}{}",
            self.name,
            count,
            self.cell[0],
            self.cell[1],
            if self.looped { ", loop" } else { "" }
        );
        let width = (8 + columns * (w + GAP)).max(16 + title.len() as u32 * LETTER * 2);
        let mut sheet = RgbImage::from_pixel(width, height, Rgb(PAPER));
        text(&mut sheet, 8, 9, 2, INK, &title);
        for (s, strip) in self.strips.iter().enumerate() {
            for (i, frame) in strip.frames.iter().enumerate() {
                let x = 8 + i as u32 % columns * (w + GAP);
                let y = 34 + (s as u32 * rows + i as u32 / columns) * (h + LABEL + GAP);
                let hit = self.hit == Some(i);
                let mut label = format!("{i} {:.0}ms", self.durations[i]);
                if i == 0
                    && let Some(direction) = strip.direction
                {
                    label = format!("0 {}", direction.name());
                } else if hit {
                    label.push_str(" hit");
                }
                text(&mut sheet, x, y + 6, 1, if hit { PATH } else { INK }, &label);
                place(&mut sheet, frame, x, y + LABEL, scale);
                let ground = y + LABEL + (f64::from(self.pivot[1]) * scale) as u32;
                block(&mut sheet, x, ground, 6, 1, GROUND);
                block(&mut sheet, x + w - 6, ground, 6, 1, GROUND);
            }
        }
        sheet
    }
}

impl Aligned {
    /// All the frames over each other before and after, and then one by one.
    pub fn sheet(&self) -> RgbImage {
        let below = self.atlas.sheet();
        let scale = times(320.0 / f64::from(self.before.width().max(self.before.height())));
        let [w, h] = [self.before.width(), self.before.height()].map(|v| (f64::from(v) * scale).round() as u32);
        let top = LABEL + h + 2 * GAP;
        let mut sheet = RgbImage::from_pixel(below.width().max(8 + 2 * (w + 12)), top + below.height(), Rgb(PAPER));
        for (i, (label, image)) in [("all frames before", &self.before), ("after", &self.after)].into_iter().enumerate()
        {
            let x = 8 + i as u32 * (w + 12);
            text(&mut sheet, x, 6, 1, INK, label);
            place(&mut sheet, image, x, LABEL, scale);
        }
        image::imageops::replace(&mut sheet, &below, 0, i64::from(top));
        sheet
    }
}

impl Puppet {
    /// The whole clip, or only `chosen` frames, with the ground, the path of what strikes and every problem.
    /// `before` is an earlier version, shown pale behind.
    pub fn sheet(
        &self,
        clip: &PuppetClip,
        frames: &[PuppetFrame],
        report: &PuppetReport,
        before: Option<&[PuppetFrame]>,
        chosen: &[usize],
    ) -> RgbImage {
        let shown: Vec<usize> = if !chosen.is_empty() {
            chosen.iter().map(|f| (*f).min(clip.frames)).collect()
        } else {
            let last = if clip.looped { clip.frames - 1 } else { clip.frames };
            let step = (last + 1).div_ceil(24);
            let mut all: Vec<usize> = (0..=last).step_by(step).collect();
            all.extend(clip.keys.iter().map(|k| k.frame.round() as usize).chain([last]).chain(report.fastest));
            all.sort_unstable();
            all.dedup();
            all
        };
        let columns = if chosen.is_empty() { 8 } else { (shown.len() as u32).clamp(1, 4) };
        let cell = (WIDEST - 8) / if chosen.is_empty() { 8 } else { 4 } - GAP;
        let every: Vec<&PuppetFrame> = frames.iter().chain(before.unwrap_or_default()).collect();
        let ground = |scale: f64, reach: [f64; 4]| {
            DVec2::new(
                f64::from(cell) / 2.0 + (reach[0] - reach[1]) / 2.0 * scale,
                f64::from(cell) - 6.0 - reach[3] * scale,
            )
        };
        let reach = self.reach_of(&every);
        let scale = f64::from(cell - 12) / (reach[0] + reach[1]).max(reach[2] + reach[3]);
        let pivot = ground(scale, reach);
        let on_page = |p: DVec2| ((p - self.ground) * scale + pivot).to_array();

        let failed: Vec<String> = report
            .checks
            .iter()
            .filter(|c| !c.passed)
            .map(|c| format!("frames {}-{}: {} ({:.1}, limit {:.1})", c.from, c.to, c.what, c.value, c.limit))
            .collect();
        let rows = (shown.len() as u32).div_ceil(columns);
        let height = 34 + rows * (cell + LABEL + GAP) + 12 + 22 * failed.len().max(1) as u32;
        let mut sheet = RgbImage::from_pixel(8 + columns * (cell + GAP), height, Rgb(PAPER));
        let after = if before.is_some() { "  pale = before" } else { "" };
        text(&mut sheet, 8, 9, 2, INK, &format!("{}  {} frames at {} fps{after}", clip.name, clip.frames, clip.fps));
        let path = self.strike_path(clip, frames);
        for (i, frame) in shown.iter().enumerate() {
            let x = 8 + i as u32 % columns * (cell + GAP);
            let y = 34 + i as u32 / columns * (cell + LABEL + GAP);
            let phase = clip.keys.iter().find(|k| k.frame == *frame as f64).and_then(|k| k.phase.as_deref());
            let color = if report.fastest == Some(*frame) { PATH } else { INK };
            text(&mut sheet, x, y + 6, 1, color, &format!("{frame} {}", phase.unwrap_or_default()));
            let mut picture = RgbaImage::new(cell, cell);
            if let Some(old) = before.and_then(|b| b.get(*frame)) {
                picture = self.draw(old, cell, pivot, scale, false);
                picture.pixels_mut().for_each(|p| *p = image::Rgba([p[0] / 3 + 40, p[1] / 3 + 80, 230, p[3] / 2]));
            }
            image::imageops::overlay(&mut picture, &self.draw(&frames[*frame], cell, pivot, scale, false), 0, 0);
            place(&mut sheet, &picture, x, y + LABEL, 1.0);
            block(&mut sheet, x, y + LABEL + pivot.y as u32, cell, 1, GROUND);
            for w in path[..path.len().min(frame + 1)].windows(2).rev().take(5) {
                let at = |p: DVec2| {
                    let [px, py] = on_page(p);
                    [px + f64::from(x), py + f64::from(y + LABEL)]
                };
                line(&mut sheet, at(w[0]), at(w[1]), 2, PATH);
            }
        }
        let mut y = 34 + rows * (cell + LABEL + GAP) + 6;
        if failed.is_empty() {
            text(&mut sheet, 8, y, 2, GOOD, "all checks passed");
        }
        for line in failed {
            text(&mut sheet, 8, y, 2, BAD, &line);
            y += 22;
        }
        sheet
    }
}

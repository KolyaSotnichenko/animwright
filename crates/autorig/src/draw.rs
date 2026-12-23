//! Pictures of a model without a skeleton: straight from the front and the side,
//! with rulers in the same percent that the rig file uses.

use animwright_view::{Color, LETTER, fill, line, text};
use anyhow::{Context, Result};
use glam::Vec3;
use image::{GenericImage, Rgb, RgbImage};
use rayon::prelude::*;

use crate::joints::{Mark, links};
use crate::model::{Model, bounds};
use crate::pose::TestPose;

const PAPER: Color = [24, 26, 29];
/// Behind the model, for the agent.
const LIGHT: Color = [205, 212, 222];
/// Behind the model in the window, which is dark.
const DARK: Color = [41, 41, 44];
const INK: Color = [226, 229, 233];
const FAINT: Color = [150, 156, 164];
const SURE: Color = [40, 230, 120];
const DOUBT: Color = [255, 70, 60];
const BONE: Color = [255, 190, 40];

/// Two of these fit under the width at which agents shrink pictures.
const SIDE: u32 = 744;
const MARGIN: u32 = 36;
const GAP: u32 = 8;

#[derive(Clone, Copy, PartialEq)]
enum View {
    Front,
    /// From the character's right, so forward is to the right of the picture.
    Side,
    Back,
    ThreeQuarter,
}

impl View {
    fn axes(self) -> [Vec3; 3] {
        match self {
            View::Front => [Vec3::X, Vec3::Y, Vec3::Z],
            View::Side => [Vec3::Z, Vec3::Y, Vec3::NEG_X],
            View::Back => [Vec3::NEG_X, Vec3::Y, Vec3::NEG_Z],
            View::ThreeQuarter => {
                let turn = glam::Quat::from_rotation_y(0.65) * glam::Quat::from_rotation_x(-0.25);
                [turn * Vec3::X, turn * Vec3::Y, turn * Vec3::Z]
            }
        }
    }
}

struct Frame {
    axes: [Vec3; 3],
    center: Vec3,
    size: f32,
}

impl Frame {
    fn at(&self, p: Vec3) -> [f64; 3] {
        let p = p - self.center;
        [
            f64::from(0.5 + self.axes[0].dot(p) / self.size),
            f64::from(0.5 - self.axes[1].dot(p) / self.size),
            f64::from(self.axes[2].dot(p)),
        ]
    }
}

/// The model alone, for a window that draws the joints over it.
pub struct Plain {
    /// Squares from the front, where left is to the right, and from the side, where forward is to the right.
    pub pictures: [RgbImage; 2],
    /// What is in the middle of the squares: left, forward and up in percent of the height.
    pub center: [f64; 3],
    /// Width of the squares in the same percent.
    pub size: f64,
}

pub struct Painter<'a> {
    model: &'a Model,
    textures: Vec<RgbImage>,
}

impl<'a> Painter<'a> {
    pub fn new(model: &'a Model) -> Result<Self> {
        let read = |bytes: &Vec<u8>| {
            Ok(image::load_from_memory(bytes).context("cannot read a texture of the model")?.to_rgb8())
        };
        Ok(Self { model, textures: model.textures.iter().map(read).collect::<Result<_>>()? })
    }

    /// The model from the front and the side with its joints. `near` shows only
    /// the surroundings of one place, five times larger.
    pub fn marks(&self, marks: &[Mark], near: Option<Vec3>) -> RgbImage {
        let rest: Vec<Vec<Vec3>> = self.model.parts.iter().map(|p| p.points.clone()).collect();
        let (low, high) = bounds(rest.iter().flatten());
        let (center, size) = match near {
            Some(p) => (p, self.model.height * 0.24),
            None => ((low + high) / 2.0, (high - low).max_element() * 1.06),
        };
        let rows = marks.len().div_ceil(2) as u32;
        let height = MARGIN * 2 + SIDE + 10 + rows * 13 + 8;
        let mut sheet = RgbImage::from_pixel(GAP * 3 + SIDE * 2 + MARGIN, height, Rgb(PAPER));
        let views = [
            (View::Front, "FRONT: left of the character is to the right", "left"),
            (View::Side, "SIDE: the character looks to the right", "forward"),
        ];
        let pictures: Vec<RgbImage> = views
            .par_iter()
            .map(|(view, ..)| {
                let frame = Frame { axes: view.axes(), center, size };
                let mut picture = self.solid(&rest, &frame, SIDE, LIGHT);
                self.rulers(&mut picture, &frame);
                let pixel = |p: Vec3| {
                    let [x, y, _] = frame.at(p);
                    [x * f64::from(SIDE), y * f64::from(SIDE)]
                };
                let shown = |p: [f64; 2]| p.iter().all(|v| (0.0..f64::from(SIDE)).contains(v));
                for (a, b) in links(marks) {
                    let (a, b) = (pixel(a), pixel(b));
                    if shown(a) && shown(b) {
                        line(&mut picture, a, b, 2, BONE);
                    }
                }
                // The nearer joints cover the farther ones, and only they get a number.
                let depth = |i: &usize| marks[*i].at.dot(frame.axes[2]);
                let mut order: Vec<usize> = (0..marks.len()).collect();
                order.sort_by(|a, b| depth(b).total_cmp(&depth(a)));
                let mut numbered: Vec<[f64; 2]> = Vec::new();
                for i in order {
                    let mark = &marks[i];
                    let at = pixel(mark.at);
                    if shown(at) {
                        if numbered.iter().any(|n| (n[0] - at[0]).hypot(n[1] - at[1]) < 7.0) {
                            continue;
                        }
                        numbered.push(at);
                        let color = if mark.doubts.is_empty() { SURE } else { DOUBT };
                        line(&mut picture, at, at, 9, [0, 0, 0]);
                        line(&mut picture, at, at, 7, color);
                        let label = format!("{}", i + 1);
                        let (x, y) = (at[0] as u32 + 7, (at[1] as u32).saturating_sub(4));
                        text(&mut picture, x + 1, y + 1, 1, [0, 0, 0], &label);
                        text(&mut picture, x, y, 1, [255, 255, 255], &label);
                    }
                }
                picture
            })
            .collect();
        for (i, ((view, title, _), picture)) in views.iter().zip(&pictures).enumerate() {
            let x = MARGIN + i as u32 * (SIDE + GAP);
            text(&mut sheet, x, 6, 1, INK, title);
            sheet.copy_from(picture, x, MARGIN).expect("the picture fits the sheet");
            let frame = Frame { axes: view.axes(), center, size };
            for (value, at) in self.ticks(&frame, 0) {
                let label = format!("{value}");
                let left = (x + at).saturating_sub(label.len() as u32 * LETTER / 2);
                text(&mut sheet, left, MARGIN - 12, 1, FAINT, &label);
                text(&mut sheet, left, MARGIN + SIDE + 4, 1, FAINT, &label);
            }
            if i == 0 {
                for (value, at) in self.ticks(&frame, 1) {
                    text(&mut sheet, 4, MARGIN + at - 4, 1, FAINT, &format!("{value:>3}"));
                }
            }
        }
        for (i, mark) in marks.iter().enumerate() {
            let column = i as u32 / rows.max(1);
            let y = MARGIN * 2 + SIDE + 10 + (i as u32 % rows.max(1)) * 13;
            let color = if mark.doubts.is_empty() { INK } else { DOUBT };
            let mut label = describe(self.model, i, mark);
            label.truncate((SIDE / LETTER) as usize);
            text(&mut sheet, MARGIN + column * (SIDE + GAP), y, 1, color, &label);
        }
        sheet
    }

    pub fn plain(&self, pixels: u32) -> Plain {
        let rest: Vec<Vec<Vec3>> = self.model.parts.iter().map(|p| p.points.clone()).collect();
        let (low, high) = bounds(rest.iter().flatten());
        let (center, size) = ((low + high) / 2.0, (high - low).max_element() * 1.06);
        let draw = |view: View| self.solid(&rest, &Frame { axes: view.axes(), center, size }, pixels, DARK);
        let (front, side) = rayon::join(|| draw(View::Front), || draw(View::Side));
        Plain {
            pictures: [front, side],
            center: self.model.percent(center),
            size: f64::from(size / self.model.height) * 100.0,
        }
    }

    /// One test pose from the front, from the side and from between them.
    pub fn pose(&self, pose: &TestPose, pixels: u32) -> Vec<RgbImage> {
        let (low, high) = bounds(pose.points.iter().flatten());
        let size = (high - low).max_element() * 1.06;
        [View::Front, View::Side, View::ThreeQuarter]
            .par_iter()
            .map(|v| {
                self.solid(&pose.points, &Frame { axes: v.axes(), center: (low + high) / 2.0, size }, pixels, DARK)
            })
            .collect()
    }

    /// Each test pose from the front, the side and the back.
    pub fn poses(&self, poses: &[TestPose]) -> RgbImage {
        const CELL: u32 = 380;
        let views = [View::Front, View::Side, View::Back, View::ThreeQuarter];
        let label = 18;
        let width = GAP + views.len() as u32 * (CELL + GAP);
        let mut sheet = RgbImage::from_pixel(width, GAP + poses.len() as u32 * (CELL + label), Rgb(PAPER));
        for (row, pose) in poses.iter().enumerate() {
            let (low, high) = bounds(pose.points.iter().flatten());
            let size = (high - low).max_element() * 1.06;
            let cells: Vec<RgbImage> = views
                .par_iter()
                .map(|v| {
                    self.solid(&pose.points, &Frame { axes: v.axes(), center: (low + high) / 2.0, size }, CELL, LIGHT)
                })
                .collect();
            let y = GAP + row as u32 * (CELL + label);
            let worst: Vec<String> = pose.torn.iter().take(4).map(|t| format!("{} x{:.1}", t.bone, t.worst)).collect();
            let state =
                if worst.is_empty() { "no torn skin".into() } else { format!("stretched at {}", worst.join(", ")) };
            text(&mut sheet, GAP, y, 1, if worst.is_empty() { INK } else { DOUBT }, &format!("{}: {state}", pose.name));
            for (column, cell) in cells.iter().enumerate() {
                sheet.copy_from(cell, GAP + column as u32 * (CELL + GAP), y + 12).expect("the cell fits the sheet");
            }
        }
        sheet
    }

    /// Whole tens of percent on one axis of the picture, with their pixel.
    fn ticks(&self, frame: &Frame, axis: usize) -> Vec<(i32, u32)> {
        let step = if frame.size < self.model.height * 0.5 { 2 } else { 10 };
        (-40..=100)
            .map(|i| i * step)
            .filter_map(|value| {
                let p = frame.axes[axis] * (value as f32 / 100.0 * self.model.height);
                // Only this axis matters, so the others may stay at zero.
                let at = frame.at(p)[axis] * f64::from(SIDE);
                (at >= 0.0 && at < f64::from(SIDE)).then_some((value, at as u32))
            })
            .collect()
    }

    fn rulers(&self, picture: &mut RgbImage, frame: &Frame) {
        for axis in 0..2 {
            for (value, at) in self.ticks(frame, axis) {
                let strength = if value == 0 || value == 50 { 90 } else { 45 };
                for i in 0..SIDE {
                    let (x, y) = if axis == 0 { (at, i) } else { (i, at) };
                    let pixel = picture.get_pixel_mut(x, y);
                    pixel.0.iter_mut().for_each(|c| *c = (u32::from(*c) * (255 - strength) / 255) as u8);
                }
            }
        }
    }

    fn solid(&self, points: &[Vec<Vec3>], frame: &Frame, pixels: u32, behind: Color) -> RgbImage {
        let size = pixels as usize * 2;
        let mut color = vec![behind; size * size];
        let mut depth = vec![f64::NEG_INFINITY; size * size];
        let light = (frame.axes[0] * -0.4 + frame.axes[1] * 0.7 + frame.axes[2]).normalize();
        for (part, points) in self.model.parts.iter().zip(points) {
            let texture = part.texture.map(|i| &self.textures[i]);
            for t in &part.triangles {
                let [a, b, c] = t.map(|i| points[i as usize]);
                let mut normal = (b - a).cross(c - a).normalize_or(Vec3::Y);
                if normal.dot(frame.axes[2]) < 0.0 {
                    normal = -normal;
                }
                let shade = 0.45 + 0.6 * normal.dot(light).max(0.0);
                let uv = t.map(|i| part.uv.get(i as usize).copied().unwrap_or_default());
                fill([frame.at(a), frame.at(b), frame.at(c)], size, |i, z, w| {
                    if z <= depth[i] {
                        return;
                    }
                    depth[i] = z;
                    let mut base = part.color.map(|c| c.max(0.0).powf(1.0 / 2.2));
                    if let Some(texture) = texture {
                        let at = |k: usize, length: u32| {
                            let v: f64 = (0..3).map(|j| w[j] * f64::from(uv[j][k])).sum();
                            ((v.rem_euclid(1.0) * f64::from(length)) as u32).min(length - 1)
                        };
                        let pixel = texture.get_pixel(at(0, texture.width()), at(1, texture.height()));
                        base.iter_mut().zip(pixel.0).for_each(|(b, p)| *b *= f32::from(p) / 255.0);
                    }
                    // Black clothes would hide their own folds.
                    color[i] = base.map(|c| (((c * 0.9 + 0.1) * shade).min(1.0) * 255.0) as u8);
                });
            }
        }
        RgbImage::from_fn(pixels, pixels, |x, y| {
            let at = |dx: usize, dy: usize| color[(y as usize * 2 + dy) * size + x as usize * 2 + dx];
            let four = [at(0, 0), at(1, 0), at(0, 1), at(1, 1)];
            Rgb(std::array::from_fn(|k| (four.iter().map(|c| u32::from(c[k])).sum::<u32>() / 4) as u8))
        })
    }
}

/// One line about a joint: its number in the picture, place and doubts.
pub fn describe(model: &Model, index: usize, mark: &Mark) -> String {
    let [left, forward, up] = model.percent(mark.at);
    let mut out = format!("{:>2} {:<13} left {left:>5.1} forward {forward:>5.1} up {up:>5.1}", index + 1, mark.name);
    if !mark.doubts.is_empty() {
        out.push_str(&format!("  ? {}", mark.doubts.join("; ")));
    }
    out
}

//! Pictures of a model without a skeleton: straight from the front and the side,
//! with rulers in the same percent that the rig file uses.

use animwright_view::{Color, LETTER, fill, line, paint::block, text};
use anyhow::{Context, Result};
use glam::Vec3;
use image::{GenericImage, Rgb, RgbImage};
use rayon::prelude::*;

use crate::bind::Cut;
use crate::file::Side;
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
/// A body this many times longer or wider than high is drawn in pictures below each other.
const LONG: f32 = 1.8;

/// Regions in a picture, one after another. The body keeps its own look, but without colour.
const TINTS: [(Color, &str); 12] = [
    ([255, 130, 0], "orange"),
    ([0, 130, 255], "blue"),
    ([0, 190, 80], "green"),
    ([240, 40, 190], "pink"),
    ([250, 220, 0], "yellow"),
    ([140, 60, 240], "purple"),
    ([0, 215, 215], "cyan"),
    ([225, 30, 40], "red"),
    ([150, 230, 60], "lime"),
    ([150, 85, 30], "brown"),
    ([20, 60, 150], "navy"),
    ([255, 170, 200], "rose"),
];

impl Side {
    /// Right, up and towards the viewer, in the picture.
    pub(crate) fn axes(self) -> [Vec3; 3] {
        match self {
            Side::Front => [Vec3::X, Vec3::Y, Vec3::Z],
            Side::Right => [Vec3::Z, Vec3::Y, Vec3::NEG_X],
            Side::Back => [Vec3::NEG_X, Vec3::Y, Vec3::NEG_Z],
            Side::Left => [Vec3::NEG_Z, Vec3::Y, Vec3::X],
            Side::Top => [Vec3::X, Vec3::NEG_Z, Vec3::Y],
            Side::Bottom => [Vec3::X, Vec3::Z, Vec3::NEG_Y],
        }
    }

    /// What the rulers across and along the edge of the picture count.
    fn rulers(self) -> [Vec3; 2] {
        [self.axes()[0].abs(), self.axes()[1].abs()]
    }

    /// A place on the rulers, at no particular depth.
    pub(crate) fn place(self, at: [f64; 2], height: f32) -> Vec3 {
        let [a, b] = self.rulers();
        (a * at[0] as f32 + b * at[1] as f32) * (height / 100.0)
    }

    /// The depth in a picture beyond which `cut` hides everything.
    pub(crate) fn limit(self, cut: Option<f64>, model: &Model, frame: &Frame) -> f64 {
        let Some(cut) = cut else { return f64::INFINITY };
        let toward = self.axes()[2];
        f64::from(toward.dot(toward.abs() * (cut as f32 / 100.0 * model.height) - frame.center))
    }

    fn title(self) -> &'static str {
        match self {
            Side::Front => "FRONT: left of the character is to the right",
            Side::Right => "SIDE: the character looks to the right",
            Side::Back => "BACK: left of the character is to the left",
            Side::Left => "LEFT: the character looks to the left",
            Side::Top => "TOP: left is to the right, forward is down",
            Side::Bottom => "BOTTOM: left is to the right, forward is up",
        }
    }
}

/// Between the front and the left, a little from above.
fn three_quarter() -> [Vec3; 3] {
    let turn = glam::Quat::from_rotation_y(0.65) * glam::Quat::from_rotation_x(-0.25);
    [turn * Vec3::X, turn * Vec3::Y, turn * Vec3::Z]
}

/// What a picture of the joints shows besides them.
#[derive(Default)]
pub struct Shown<'a> {
    /// The surroundings of one place, several times larger.
    pub near: Option<Vec3>,
    /// The front and the right side, or every side if there are regions, when it is empty.
    pub from: &'a [Side],
    /// Hides what is nearer than this, in percent on the axis towards the viewer.
    pub cut: Option<f64>,
    /// Region of each point, with the place of the body among them.
    pub regions: Option<(&'a [u8], u8)>,
    /// Bones of the regions.
    pub chains: &'a [(Vec3, Vec3)],
    /// The strokes that the regions grew from, each for one side.
    pub strokes: &'a [(Side, Vec<Vec3>)],
    /// Lines about the regions, in their order.
    pub legend: &'a [String],
}

#[derive(Clone)]
pub(crate) struct Frame {
    pub axes: [Vec3; 3],
    pub center: Vec3,
    pub size: f32,
}

impl Frame {
    pub fn at(&self, p: Vec3) -> [f64; 3] {
        let p = p - self.center;
        [
            f64::from(0.5 + self.axes[0].dot(p) / self.size),
            f64::from(0.5 - self.axes[1].dot(p) / self.size),
            f64::from(self.axes[2].dot(p)),
        ]
    }
}

/// The whole body from some sides, or what the pose itself wants to show.
fn frames(pose: &TestPose, sides: &[[Vec3; 3]]) -> Vec<Frame> {
    if !pose.views.is_empty() {
        return pose.views.iter().take(sides.len()).cloned().collect();
    }
    let (low, high) = bounds(pose.points.iter().flatten());
    let size = (high - low).max_element() * 1.06;
    sides.iter().map(|axes| Frame { axes: *axes, center: (low + high) / 2.0, size }).collect()
}

/// The triangles that a picture of a pose leaves out.
fn left_out(pose: &TestPose, cut: &Cut) -> Cut {
    if pose.hidden.is_empty() {
        return cut.clone();
    }
    let both = |(p, hidden): (usize, &Vec<bool>)| {
        let cut = |t: usize| cut.get(p).is_some_and(|c| c[t]);
        hidden.iter().enumerate().map(|(t, hidden)| *hidden || cut(t)).collect()
    };
    pose.hidden.iter().enumerate().map(both).collect()
}

/// One picture among several: a square, of which only a band in the middle is kept.
struct Sheet {
    frame: Frame,
    pixels: u32,
    band: u32,
}

impl Sheet {
    fn new(side: Side, [low, high]: [Vec3; 2], near: Option<Vec3>, model: &Model) -> Self {
        let axes = side.axes();
        let whole = |size: f32| Frame { axes, center: (low + high) / 2.0, size };
        if let Some(center) = near {
            return Self { frame: Frame { axes, center, size: model.height * 0.24 }, pixels: SIDE, band: SIDE };
        }
        let span = high - low;
        if span.max_element() < span.y * LONG {
            return Self { frame: whole(span.max_element() * 1.06), pixels: SIDE, band: SIDE };
        }
        let [across, along] = side.rulers().map(|axis| axis.dot(span) * 1.06);
        let pixels = SIDE * 2 + GAP;
        let size = across.max(along * pixels as f32 / SIDE as f32);
        let band = (along / size * pixels as f32).ceil() as u32;
        Self { frame: whole(size), pixels, band: band.clamp(64, SIDE) }
    }

    /// Rows above the band.
    fn skip(&self) -> u32 {
        (self.pixels - self.band) / 2
    }
}

struct Style<'a> {
    regions: Option<(&'a [u8], u8)>,
    /// Nothing nearer to the viewer than this depth is drawn.
    limit: f64,
    /// Triangles that the result does not have.
    cut: &'a [Vec<bool>],
}

impl Default for Style<'_> {
    fn default() -> Self {
        Self { regions: None, limit: f64::INFINITY, cut: &[] }
    }
}

/// Colour of a region in pictures. The body has none.
fn tint(region: u8, body: u8) -> Option<Color> {
    let place = match region {
        r if r == body || r == u8::MAX => return None,
        r if r > body => r - 1,
        r => r,
    };
    Some(TINTS[place as usize % TINTS.len()].0)
}

/// Name of that colour, for the text beside a picture.
pub fn color_name(region: usize, body: usize) -> &'static str {
    match region.cmp(&body) {
        std::cmp::Ordering::Equal => "grey",
        std::cmp::Ordering::Less => TINTS[region % TINTS.len()].1,
        std::cmp::Ordering::Greater => TINTS[(region - 1) % TINTS.len()].1,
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

    /// Colour of every point of the model, from 0 to 255.
    pub fn colors(&self) -> Vec<[f32; 3]> {
        let of = |part: &crate::model::Surface| {
            let texture = part.texture.map(|i| &self.textures[i]);
            (0..part.points.len())
                .map(|i| {
                    let base = part.color.map(|c| c.max(0.0).powf(1.0 / 2.2));
                    let Some((texture, uv)) = texture.zip(part.uv.get(i)) else { return base.map(|c| c * 255.0) };
                    let at = |k: usize, length: u32| ((uv[k].rem_euclid(1.0) * length as f32) as u32).min(length - 1);
                    let pixel = texture.get_pixel(at(0, texture.width()), at(1, texture.height()));
                    std::array::from_fn(|k| base[k] * f32::from(pixel.0[k]))
                })
                .collect::<Vec<[f32; 3]>>()
        };
        self.model.parts.iter().flat_map(of).collect()
    }

    /// The model with rulers and its joints, two pictures in a row.
    pub fn marks(&self, marks: &[Mark], shown: &Shown) -> RgbImage {
        let rest: Vec<Vec<Vec3>> = self.model.parts.iter().map(|p| p.points.clone()).collect();
        let (low, high) = bounds(rest.iter().flatten());
        let sides = match (shown.from, shown.regions) {
            ([], None) if shown.strokes.is_empty() => &[Side::Front, Side::Right][..],
            ([], _) => &[Side::Front, Side::Right, Side::Back, Side::Left][..],
            (some, _) => some,
        };
        let sheets: Vec<Sheet> =
            sides.iter().map(|side| Sheet::new(*side, [low, high], shown.near, self.model)).collect();
        // A long body needs the whole width, or its joints would lie on top of each other.
        let wide = sheets.iter().any(|s| s.pixels > SIDE);
        let columns = if wide { 1 } else { 2 };
        let mut tops = Vec::new();
        let mut pictures_height = 0;
        for row in sheets.chunks(columns) {
            tops.push(pictures_height);
            pictures_height += MARGIN * 2 + row[0].band;
        }
        let rows = marks.len().div_ceil(2) as u32;
        let legend = shown.legend.len().div_ceil(2) as u32;
        let height = pictures_height + 10 + (rows + legend) * 13 + 8;
        let mut sheet = RgbImage::from_pixel(GAP * 3 + SIDE * 2 + MARGIN, height, Rgb(PAPER));
        let pictures: Vec<RgbImage> = sides
            .par_iter()
            .zip(&sheets)
            .map(|(side, paper)| {
                let frame = &paper.frame;
                let limit = side.limit(shown.cut, self.model, frame);
                let mut picture =
                    self.solid(&rest, frame, paper.pixels, LIGHT, &Style { regions: shown.regions, limit, cut: &[] });
                self.rulers(&mut picture, *side, paper);
                for (_, stroke) in shown.strokes.iter().filter(|(from, s)| from == side && !s.is_empty()) {
                    let at = |p: &Vec3| [0, 1].map(|k| frame.at(*p)[k] * f64::from(paper.pixels));
                    line(&mut picture, at(&stroke[0]), at(&stroke[0]), 4, [0, 0, 0]);
                    stroke.windows(2).for_each(|w| line(&mut picture, at(&w[0]), at(&w[1]), 1, [0, 0, 0]));
                }
                self.joints(&mut picture, paper, marks, shown.chains);
                image::imageops::crop_imm(&picture, 0, paper.skip(), paper.pixels, paper.band).to_image()
            })
            .collect();
        for (i, ((side, picture), paper)) in sides.iter().zip(&pictures).zip(&sheets).enumerate() {
            let column = i % columns;
            let x = MARGIN + column as u32 * (SIDE + GAP);
            let top = tops[i / columns];
            let title = match shown.cut {
                Some(cut) => format!("{}, cut at {cut}", side.title()),
                None => side.title().to_owned(),
            };
            text(&mut sheet, x, top + 6, 1, INK, &title);
            sheet.copy_from(picture, x, top + MARGIN).expect("the picture fits the sheet");
            for (value, at) in self.ticks(*side, paper, 0) {
                let label = format!("{value}");
                let left = (x + at).saturating_sub(label.len() as u32 * LETTER / 2);
                text(&mut sheet, left, top + MARGIN - 12, 1, FAINT, &label);
                text(&mut sheet, left, top + MARGIN + paper.band + 4, 1, FAINT, &label);
            }
            // The picture on the right shares the ruler on the left when both count the same.
            let own = column == 0 || sides[i - 1].axes()[1] != side.axes()[1];
            if own {
                let left = if column == 0 { 4 } else { x + 2 };
                let color = if column == 0 { FAINT } else { [90, 20, 20] };
                let seen = paper.skip()..paper.skip() + paper.band;
                for (value, at) in self.ticks(*side, paper, 1).into_iter().filter(|(_, at)| seen.contains(at)) {
                    let y = (top + MARGIN + at - paper.skip()).saturating_sub(4);
                    text(&mut sheet, left, y, 1, color, &format!("{value:>3}"));
                }
            }
        }
        for (i, mark) in marks.iter().enumerate() {
            let column = i as u32 / rows.max(1);
            let y = pictures_height + 10 + (i as u32 % rows.max(1)) * 13;
            let color = if mark.doubts.is_empty() { INK } else { DOUBT };
            let mut label = describe(self.model, i, mark);
            label.truncate((SIDE / LETTER) as usize);
            text(&mut sheet, MARGIN + column * (SIDE + GAP), y, 1, color, &label);
        }
        for (i, label) in shown.legend.iter().enumerate() {
            let x = MARGIN + (i as u32 % 2) * (SIDE + GAP);
            let y = pictures_height + 10 + (rows + i as u32 / 2) * 13;
            let color = shown.regions.and_then(|(_, body)| tint(i as u8, body)).unwrap_or(FAINT);
            block(&mut sheet, x + 2, y - 1, 10, 10, color);
            text(&mut sheet, x + 20, y, 1, INK, label);
        }
        sheet
    }

    fn joints(&self, picture: &mut RgbImage, paper: &Sheet, marks: &[Mark], chains: &[(Vec3, Vec3)]) {
        let (frame, pixels) = (&paper.frame, f64::from(paper.pixels));
        let pixel = |p: Vec3| {
            let [x, y, _] = frame.at(p);
            [x * pixels, y * pixels]
        };
        let shown = |p: [f64; 2]| p.iter().all(|v| (0.0..pixels).contains(v));
        for (a, b) in chains {
            let (a, b) = (pixel(*a), pixel(*b));
            if shown(a) && shown(b) {
                line(picture, a, b, 2, [255, 255, 255]);
                line(picture, a, a, 6, [0, 0, 0]);
                line(picture, b, b, 6, [0, 0, 0]);
            }
        }
        for (a, b) in links(marks) {
            let (a, b) = (pixel(a), pixel(b));
            if shown(a) && shown(b) {
                line(picture, a, b, 2, BONE);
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
            if !shown(at) || numbered.iter().any(|n| (n[0] - at[0]).hypot(n[1] - at[1]) < 7.0) {
                continue;
            }
            numbered.push(at);
            let color = if mark.doubts.is_empty() { SURE } else { DOUBT };
            line(picture, at, at, 9, [0, 0, 0]);
            line(picture, at, at, 7, color);
            let label = format!("{}", i + 1);
            let (x, y) = (at[0] as u32 + 7, (at[1] as u32).saturating_sub(4));
            text(picture, x + 1, y + 1, 1, [0, 0, 0], &label);
            text(picture, x, y, 1, [255, 255, 255], &label);
        }
    }

    pub fn plain(&self, pixels: u32) -> Plain {
        let rest: Vec<Vec<Vec3>> = self.model.parts.iter().map(|p| p.points.clone()).collect();
        let (low, high) = bounds(rest.iter().flatten());
        let (center, size) = ((low + high) / 2.0, (high - low).max_element() * 1.06);
        let draw =
            |side: Side| self.solid(&rest, &Frame { axes: side.axes(), center, size }, pixels, DARK, &Style::default());
        let (front, side) = rayon::join(|| draw(Side::Front), || draw(Side::Right));
        Plain {
            pictures: [front, side],
            center: self.model.percent(center),
            size: f64::from(size / self.model.height) * 100.0,
        }
    }

    /// One test pose from the front, from the side and from between them.
    pub fn pose(&self, pose: &TestPose, cut: &Cut, pixels: u32) -> Vec<RgbImage> {
        let sides = [Side::Front.axes(), Side::Right.axes(), three_quarter()];
        let cut = &left_out(pose, cut);
        let style = Style { cut, ..Style::default() };
        let draw = |frame: &Frame| self.solid(&pose.points, frame, pixels, DARK, &style);
        frames(pose, &sides).par_iter().map(draw).collect()
    }

    /// Each test pose from the front, the side and the back, and hands from close by.
    pub fn poses(&self, poses: &[TestPose], cut: &Cut) -> RgbImage {
        const CELL: u32 = 380;
        let views = [Side::Front.axes(), Side::Right.axes(), Side::Back.axes(), three_quarter()];
        let label = 18;
        let width = GAP + views.len() as u32 * (CELL + GAP);
        let mut sheet = RgbImage::from_pixel(width, GAP + poses.len() as u32 * (CELL + label), Rgb(PAPER));
        for (row, pose) in poses.iter().enumerate() {
            let frames = frames(pose, &views);
            let cut = &left_out(pose, cut);
            let style = Style { cut, ..Style::default() };
            let draw = |frame: &Frame| self.solid(&pose.points, frame, CELL, LIGHT, &style);
            let cells: Vec<RgbImage> = frames.par_iter().map(draw).collect();
            let y = GAP + row as u32 * (CELL + label);
            let worst: Vec<String> = pose.torn.iter().take(4).map(|t| format!("{} x{:.1}", t.bone, t.worst)).collect();
            let mut state: Vec<String> = Vec::new();
            if !worst.is_empty() {
                state.push(format!("stretched at {}", worst.join(", ")));
            }
            state.extend(pose.fingers.iter().cloned());
            state.extend(pose.open.iter().map(|hand| format!("{hand} hardly closes")));
            state.extend(pose.damage.iter().take(3).map(|d| d.label()));
            let ink = if state.is_empty() { INK } else { DOUBT };
            if state.is_empty() {
                state.push("no torn skin".into());
            }
            text(&mut sheet, GAP, y, 1, ink, &format!("{}: {}", pose.name, state.join("; ")));
            for (column, cell) in cells.iter().enumerate() {
                sheet.copy_from(cell, GAP + column as u32 * (CELL + GAP), y + 12).expect("the cell fits the sheet");
            }
        }
        sheet
    }

    /// Round percents on one axis of the picture, far enough apart to be read, with their pixel.
    fn ticks(&self, side: Side, paper: &Sheet, axis: usize) -> Vec<(i32, u32)> {
        let pixels = f64::from(paper.pixels);
        let percent = pixels * f64::from(self.model.height / paper.frame.size) / 100.0;
        let far = |step: &i32| f64::from(*step) * percent >= 40.0;
        let step = [1, 2, 5, 10, 20, 50, 100, 200, 500].into_iter().find(far).unwrap_or(1000);
        (-100..=100)
            .map(|i| i * step)
            .filter_map(|value| {
                let p = side.rulers()[axis] * (value as f32 / 100.0 * self.model.height);
                // Only this axis matters, so the others may stay at zero.
                let at = paper.frame.at(p)[axis] * pixels;
                (at >= 0.0 && at < pixels).then_some((value, at as u32))
            })
            .collect()
    }

    fn rulers(&self, picture: &mut RgbImage, side: Side, paper: &Sheet) {
        for axis in 0..2 {
            for (value, at) in self.ticks(side, paper, axis) {
                let strength = if value == 0 || value == 50 { 90 } else { 45 };
                for i in 0..paper.pixels {
                    let (x, y) = if axis == 0 { (at, i) } else { (i, at) };
                    let pixel = picture.get_pixel_mut(x, y);
                    pixel.0.iter_mut().for_each(|c| *c = (u32::from(*c) * (255 - strength) / 255) as u8);
                }
            }
        }
    }

    fn solid(&self, points: &[Vec<Vec3>], frame: &Frame, pixels: u32, behind: Color, style: &Style) -> RgbImage {
        let size = pixels as usize * 2;
        let mut color = vec![behind; size * size];
        let mut depth = vec![f64::NEG_INFINITY; size * size];
        let light = (frame.axes[0] * -0.4 + frame.axes[1] * 0.7 + frame.axes[2]).normalize();
        let mut base_point = 0;
        for (p, (part, points)) in self.model.parts.iter().zip(points).enumerate() {
            let texture = part.texture.map(|i| &self.textures[i]);
            let own = style.regions.map(|(all, body)| (&all[base_point..base_point + part.points.len()], body));
            base_point += part.points.len();
            let left_out = |t: &usize| style.cut.get(p).is_some_and(|c| c[*t]);
            for (_, t) in part.triangles.iter().enumerate().filter(|(i, _)| !left_out(i)) {
                let [a, b, c] = t.map(|i| points[i as usize]);
                let mut normal = (b - a).cross(c - a).normalize_or(Vec3::Y);
                let inside = normal.dot(frame.axes[2]) < 0.0;
                if inside {
                    normal = -normal;
                }
                let shade = 0.45 + 0.6 * normal.dot(light).max(0.0);
                let uv = t.map(|i| part.uv.get(i as usize).copied().unwrap_or_default());
                fill([frame.at(a), frame.at(b), frame.at(c)], size, |i, z, w| {
                    if z <= depth[i] || z > style.limit {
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
                    if let Some((own, body)) = own {
                        let nearest = (0..3).max_by(|a, b| w[*a].total_cmp(&w[*b])).unwrap_or(0);
                        let light = base[0] * 0.3 + base[1] * 0.6 + base[2] * 0.1;
                        base = match tint(own[t[nearest] as usize], body) {
                            Some(tint) => tint.map(|c| f32::from(c) / 255.0 * (0.55 + 0.45 * light)),
                            None => [light; 3],
                        };
                    }
                    if inside && style.limit.is_finite() {
                        // The inner side of what was cut open.
                        base = [0.42, 0.2, 0.2];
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

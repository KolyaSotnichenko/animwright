//! Work on single pictures.

use std::collections::HashMap;

use glam::{DAffine2, DVec2};
use image::{Rgba, RgbaImage};

/// Fainter pixels do not count as a part of the drawing.
pub const VISIBLE: u8 = 24;

/// Left, top, right and bottom edge of the drawing. The last two are outside it.
pub fn bounds(image: &RgbaImage) -> Option<[u32; 4]> {
    let mut found: Option<[u32; 4]> = None;
    for (x, y, _) in image.enumerate_pixels().filter(|(_, _, p)| p[3] >= VISIBLE) {
        let b = found.get_or_insert([x, y, x + 1, y + 1]);
        *b = [b[0].min(x), b[1].min(y), b[2].max(x + 1), b[3].max(y + 1)];
    }
    found
}

/// A picture that is put together from others, larger than the result for smooth edges.
pub struct Paper {
    width: usize,
    height: usize,
    smooth: usize,
    /// Colour multiplied by alpha, and alpha.
    pixels: Vec<[f32; 4]>,
}

impl Paper {
    /// `scale` is the smallest scale at which pictures will be put here.
    pub fn new(size: [u32; 2], scale: f64) -> Self {
        let smooth = (1.0 / scale.max(1e-3)).ceil().clamp(2.0, 8.0) as usize;
        let (width, height) = (size[0] as usize * smooth, size[1] as usize * smooth);
        Self { width, height, smooth, pixels: vec![[0.0; 4]; width * height] }
    }

    /// `place` takes a point of the picture to the paper, both in pixels.
    pub fn put(&mut self, image: &RgbaImage, place: DAffine2, crisp: bool) {
        let place = DAffine2::from_scale(DVec2::splat(self.smooth as f64)) * place;
        if place.matrix2.determinant().abs() < 1e-12 {
            return;
        }
        let back = place.inverse();
        let (w, h) = (f64::from(image.width()), f64::from(image.height()));
        let corners = [DVec2::ZERO, DVec2::new(w, 0.0), DVec2::new(0.0, h), DVec2::new(w, h)];
        let corners = corners.map(|c| place.transform_point2(c));
        let low = corners.into_iter().reduce(DVec2::min).unwrap_or_default() - 1.0;
        let high = corners.into_iter().reduce(DVec2::max).unwrap_or_default() + 1.0;
        let clamp = |v: f64, end: usize| v.clamp(0.0, end as f64) as usize;
        for y in clamp(low.y, self.height)..clamp(high.y.ceil(), self.height) {
            for x in clamp(low.x, self.width)..clamp(high.x.ceil(), self.width) {
                let at = back.transform_point2(DVec2::new(x as f64 + 0.5, y as f64 + 0.5));
                let color = if crisp { nearest(image, at) } else { blended(image, at) };
                if color[3] > 0.0 {
                    let under = &mut self.pixels[y * self.width + x];
                    *under = std::array::from_fn(|i| color[i] + under[i] * (1.0 - color[3]));
                }
            }
        }
    }

    pub fn finish(&self, crisp: bool) -> RgbaImage {
        let s = self.smooth;
        RgbaImage::from_fn((self.width / s) as u32, (self.height / s) as u32, |x, y| {
            let mut sum = [0f32; 4];
            for i in 0..s * s {
                let p = self.pixels[(y as usize * s + i / s) * self.width + x as usize * s + i % s];
                (0..4).for_each(|c| sum[c] += p[c]);
            }
            let alpha = sum[3] / (s * s) as f32;
            if alpha < 0.002 || (crisp && alpha < 0.5) {
                return Rgba([0; 4]);
            }
            let [r, g, b, _] = sum.map(|c| (c / sum[3] * 255.0).round() as u8);
            Rgba([r, g, b, if crisp { 255 } else { (alpha * 255.0).round() as u8 }])
        })
    }
}

fn pixel(image: &RgbaImage, x: f64, y: f64) -> [f32; 4] {
    if x < 0.0 || y < 0.0 || x >= f64::from(image.width()) || y >= f64::from(image.height()) {
        return [0.0; 4];
    }
    let p = image.get_pixel(x as u32, y as u32).0.map(|c| f32::from(c) / 255.0);
    [p[0] * p[3], p[1] * p[3], p[2] * p[3], p[3]]
}

fn nearest(image: &RgbaImage, at: DVec2) -> [f32; 4] {
    pixel(image, at.x.floor(), at.y.floor())
}

fn blended(image: &RgbaImage, at: DVec2) -> [f32; 4] {
    let (x, y) = (at.x - 0.5, at.y - 0.5);
    let (left, top) = (x.floor(), y.floor());
    let (fx, fy) = ((x - left) as f32, (y - top) as f32);
    let mut sum = [0.0; 4];
    for (dx, dy, share) in [
        (0.0, 0.0, (1.0 - fx) * (1.0 - fy)),
        (1.0, 0.0, fx * (1.0 - fy)),
        (0.0, 1.0, (1.0 - fx) * fy),
        (1.0, 1.0, fx * fy),
    ] {
        let p = pixel(image, left + dx, top + dy);
        (0..4).for_each(|c| sum[c] += p[c] * share);
    }
    sum
}

/// Gives the empty pixels beside the drawing its colour. They stay empty, but an engine that smooths
/// the picture mixes that colour in, and black would show as a dark line.
pub fn bleed(image: &mut RgbaImage) {
    let (w, h) = image.dimensions();
    let mut filled: Vec<bool> = image.pixels().map(|p| p[3] > 0).collect();
    for _ in 0..2 {
        let before = filled.clone();
        for y in 0..h {
            for x in 0..w {
                let at = (y * w + x) as usize;
                if before[at] {
                    continue;
                }
                let mut sum = [0u32; 3];
                let mut count = 0;
                for ny in y.saturating_sub(1)..(y + 2).min(h) {
                    for nx in x.saturating_sub(1)..(x + 2).min(w) {
                        if before[(ny * w + nx) as usize] {
                            let p = image.get_pixel(nx, ny);
                            (0..3).for_each(|c| sum[c] += u32::from(p[c]));
                            count += 1;
                        }
                    }
                }
                if count > 0 {
                    let [r, g, b] = sum.map(|c| (c / count) as u8);
                    image.put_pixel(x, y, Rgba([r, g, b, 0]));
                    filled[at] = true;
                }
            }
        }
    }
}

/// Gives all the pictures one palette, so that colours do not flicker from frame to frame.
pub fn reduce_colors<'a>(images: impl Iterator<Item = &'a mut RgbaImage>, count: usize) {
    let mut images: Vec<_> = images.collect();
    let mut seen: HashMap<[u8; 3], u64> = HashMap::new();
    for p in images.iter().flat_map(|i| i.pixels()).filter(|p| p[3] > 0) {
        *seen.entry([p[0], p[1], p[2]]).or_default() += 1;
    }
    if seen.len() <= count {
        return;
    }
    let mut colors: Vec<_> = seen.into_iter().collect();
    // The order of a map changes from run to run, and the result must not.
    colors.sort_unstable();
    let spread = |group: &[([u8; 3], u64)]| {
        (0..3)
            .map(|c| {
                let values = || group.iter().map(|g| g.0[c]);
                (values().max().unwrap_or(0) - values().min().unwrap_or(0), c)
            })
            .max()
            .unwrap_or_default()
    };
    let mut groups = vec![colors];
    while groups.len() < count {
        // Rare colours far apart, such as a medal, matter as much as large even areas.
        let weight = |g: &Vec<([u8; 3], u64)>| {
            f64::from(spread(g).0).powi(2) * (g.iter().map(|c| c.1).sum::<u64>() as f64).sqrt()
        };
        let Some(widest) = (0..groups.len())
            .filter(|i| groups[*i].len() > 1)
            .max_by(|a, b| weight(&groups[*a]).total_cmp(&weight(&groups[*b])))
        else {
            break;
        };
        let mut group = groups.swap_remove(widest);
        let (_, channel) = spread(&group);
        group.sort_unstable_by_key(|g| (g.0[channel], g.0));
        let half = group.iter().map(|g| g.1).sum::<u64>() / 2;
        let mut sum = 0;
        let cut = group
            .iter()
            .position(|g| {
                sum += g.1;
                sum > half
            })
            .unwrap_or(0)
            .clamp(1, group.len() - 1);
        let rest = group.split_off(cut);
        groups.extend([group, rest]);
    }
    let palette: Vec<[u8; 3]> = groups
        .iter()
        .map(|g| {
            let total: u64 = g.iter().map(|c| c.1).sum();
            std::array::from_fn(|c| {
                ((g.iter().map(|x| u64::from(x.0[c]) * x.1).sum::<u64>() + total / 2) / total) as u8
            })
        })
        .collect();
    let mut nearest: HashMap<[u8; 3], [u8; 3]> = HashMap::new();
    for p in images.iter_mut().flat_map(|i| i.pixels_mut()).filter(|p| p[3] > 0) {
        let color = [p[0], p[1], p[2]];
        let [r, g, b] = *nearest.entry(color).or_insert_with(|| {
            let distance = |q: &[u8; 3]| (0..3).map(|c| (i32::from(q[c]) - i32::from(color[c])).pow(2)).sum::<i32>();
            palette.iter().copied().min_by_key(distance).unwrap_or(color)
        });
        *p = Rgba([r, g, b, p[3]]);
    }
}

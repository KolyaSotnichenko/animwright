use font8x8::UnicodeFonts;
use image::{Rgb, RgbImage};

pub type Color = [u8; 3];

/// Width of one letter at the given scale.
pub const LETTER: u32 = 8;

pub fn text(image: &mut RgbImage, x: u32, y: u32, scale: u32, color: Color, text: &str) {
    for (i, letter) in text.chars().enumerate() {
        let glyph = font8x8::BASIC_FONTS.get(letter).or_else(|| font8x8::BASIC_FONTS.get('?')).unwrap_or_default();
        for (row, bits) in glyph.iter().enumerate() {
            for column in (0..8).filter(|c| bits >> c & 1 == 1) {
                let left = x + (i as u32 * LETTER + column) * scale;
                block(image, left, y + row as u32 * scale, scale, scale, color);
            }
        }
    }
}

pub fn block(image: &mut RgbImage, x: u32, y: u32, width: u32, height: u32, color: Color) {
    for y in y..(y + height).min(image.height()) {
        for x in x..(x + width).min(image.width()) {
            image.put_pixel(x, y, Rgb(color));
        }
    }
}

pub fn line(image: &mut RgbImage, from: [f64; 2], to: [f64; 2], width: u32, color: Color) {
    let steps = (to[0] - from[0]).abs().max((to[1] - from[1]).abs()).ceil().max(1.0);
    for i in 0..=steps as u32 {
        let t = f64::from(i) / steps;
        let at = |k: usize| from[k] + (to[k] - from[k]) * t - f64::from(width) / 2.0;
        if at(0) >= 0.0 && at(1) >= 0.0 {
            block(image, at(0) as u32, at(1) as u32, width, width, color);
        }
    }
}

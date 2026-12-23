//! Single frames without ground or background, for sprites.

use animwright_core::Bone;
use animwright_core::solve::Frame;
use glam::{DMat3, DVec3};
use image::{Rgba, RgbaImage};

use super::{Canvas, Framing, Renderer, axes, light};

/// Finer than in the sheets, because the edge of a sprite is seen against any background.
const SMOOTH: usize = 4;

impl Framing {
    /// A camera that sees the point under the character at `pivot`, in pixels from the top left
    /// corner. It goes round the character by `turn` degrees: 0 is the front, 90 its right side.
    /// The light goes with it, so a character that turns around is lit from the same side.
    pub fn sprite(turn: f64, tilt: f64, pixels_per_unit: f64, cell: u32, pivot: [f64; 2]) -> Self {
        let half = f64::from(cell) / 2.0;
        Self {
            axes: axes(turn, tilt),
            center: [(half - pivot[0]) / pixels_per_unit, (pivot[1] - half) / pixels_per_unit],
            size: f64::from(cell) / pixels_per_unit,
            light: DMat3::from_rotation_z(-turn.to_radians()) * light(),
            only: None,
        }
    }
}

impl Renderer<'_> {
    /// Space that a frame takes, in units of the model to the left, right, up and down of the
    /// point under the character.
    pub fn reach(&self, turn: f64, tilt: f64, frame: &Frame) -> [f64; 4] {
        let [right, up, _] = axes(turn, tilt);
        self.skin(frame).iter().fold([0.0; 4], |r, p: &DVec3| {
            let (x, y) = (right.dot(*p), up.dot(*p));
            [r[0].max(-x), r[1].max(x), r[2].max(y), r[3].max(-y)]
        })
    }

    /// One frame on a transparent background. With `crisp` every pixel is either solid or empty.
    /// `bones` limits the picture to the parts of the model that mostly follow these bones.
    pub fn cutout(
        &self,
        framing: &Framing,
        frame: &Frame,
        cell: u32,
        crisp: bool,
        bones: Option<&[Bone]>,
    ) -> RgbaImage {
        let size = cell as usize * SMOOTH;
        let mut canvas =
            Canvas { size, color: vec![[0.0; 3]; size * size], depth: vec![f64::NEG_INFINITY; size * size] };
        let mut points = self.skin(frame);
        if let Some(bones) = bones {
            for (point, vertex) in points.iter_mut().zip(&self.rig.mesh.vertices) {
                let strongest = vertex.weights.iter().max_by(|a, b| a.1.total_cmp(&b.1));
                if !strongest.is_some_and(|(bone, _)| bones.contains(bone)) {
                    // A triangle with such a corner has no area that could be drawn.
                    *point = DVec3::NAN;
                }
            }
        }
        self.solid(framing, &points, &mut canvas);
        RgbaImage::from_fn(cell, cell, |x, y| {
            let mut sum = [0.0; 3];
            let mut covered = 0;
            for i in 0..SMOOTH * SMOOTH {
                let at = (y as usize * SMOOTH + i / SMOOTH) * size + x as usize * SMOOTH + i % SMOOTH;
                if canvas.depth[at].is_finite() {
                    covered += 1;
                    (0..3).for_each(|c| sum[c] += canvas.color[at][c]);
                }
            }
            let share = f64::from(covered) / (SMOOTH * SMOOTH) as f64;
            let alpha = if crisp { f64::from(u8::from(share >= 0.5)) } else { share };
            if alpha == 0.0 {
                return Rgba([0; 4]);
            }
            let [r, g, b] = sum.map(|s| (s / f64::from(covered) * 255.0).round() as u8);
            Rgba([r, g, b, (alpha * 255.0).round() as u8])
        })
    }
}

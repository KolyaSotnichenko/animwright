mod sprite;

use animwright_core::solve::Frame;
use animwright_core::{Bone, Motion, Rig, Side};
use anyhow::{Context, Result};
use glam::DVec3;
use image::{Rgb, RgbImage};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Front,
    /// From the character's right, where the weapon is.
    Right,
    Left,
    /// From above, with the front at the bottom.
    Top,
    ThreeQuarter,
    Back,
}

/// A part of the character that a picture is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Zoom {
    Face,
    Hand(Side),
    Cloth,
    /// What is around a joint, with everything that is in front of it.
    Around(Bone),
}

impl Zoom {
    pub fn named(name: &str) -> Option<Self> {
        Some(match name {
            "face" => Self::Face,
            "hand_r" => Self::Hand(Side::Right),
            "hand_l" => Self::Hand(Side::Left),
            "cloth" => Self::Cloth,
            _ => Self::Around(Bone::named(name)?),
        })
    }

    /// The row of the timeline with the channels of this part.
    pub fn row(self) -> String {
        match self {
            Self::Face => "face".into(),
            Self::Hand(side) => format!("hand_{}", side.suffix()),
            Self::Cloth => "cloth".into(),
            Self::Around(bone) => bone.name(),
        }
    }
}

impl View {
    pub fn name(self) -> &'static str {
        match self {
            View::Front => "front",
            View::Right => "from right",
            View::Left => "from left",
            View::Top => "from above",
            View::ThreeQuarter => "3/4",
            View::Back => "from behind",
        }
    }

    /// Right, up and towards-the-viewer axes of the picture.
    fn axes(self) -> [DVec3; 3] {
        match self {
            View::Front => axes(0.0, 8.0),
            View::Right => axes(90.0, 8.0),
            View::Left => axes(-90.0, 8.0),
            View::Top => axes(0.0, 89.0),
            View::ThreeQuarter => axes(38.0, 20.0),
            View::Back => axes(160.0, 8.0),
        }
    }
}

/// The camera stands in front of the character, goes round it by `turn` degrees towards its right
/// and looks down by `tilt`.
fn axes(turn: f64, tilt: f64) -> [DVec3; 3] {
    let (s, c) = turn.to_radians().sin_cos();
    let (st, ct) = tilt.to_radians().sin_cos();
    let back = DVec3::new(-s * ct, -c * ct, st);
    let right = DVec3::new(c, -s, 0.0);
    [right, back.cross(right), back]
}

/// The part of the world a picture shows. Shared by all frames of a sheet, so
/// movement between them is real.
#[derive(Debug, Clone, Copy)]
pub struct Framing {
    axes: [DVec3; 3],
    center: [f64; 2],
    size: f64,
    /// What a close picture is about. It is drawn alone: no ground, and nothing that would stand in front.
    only: Option<Zoom>,
    light: DVec3,
}

impl Framing {
    /// Position in the picture, 0 to 1 from the top left corner, and depth.
    pub fn project(&self, p: DVec3) -> [f64; 3] {
        [
            0.5 + (self.axes[0].dot(p) - self.center[0]) / self.size,
            0.5 - (self.axes[1].dot(p) - self.center[1]) / self.size,
            self.axes[2].dot(p),
        ]
    }
}

const BACKGROUND: [f64; 3] = [0.80, 0.83, 0.87];
const GROUND: [f64; 3] = [0.62, 0.65, 0.69];
const GHOST: [f64; 3] = [0.20, 0.40, 0.95];
/// Every picture is drawn this many times larger and then averaged down.
const SMOOTH: usize = 2;

pub struct Renderer<'a> {
    pub(crate) rig: &'a Rig,
    textures: Vec<RgbImage>,
}

struct Canvas {
    size: usize,
    color: Vec<[f64; 3]>,
    depth: Vec<f64>,
}

impl<'a> Renderer<'a> {
    pub fn new(rig: &'a Rig) -> Result<Self> {
        let textures = rig
            .mesh
            .textures
            .iter()
            .map(|bytes| Ok(image::load_from_memory(bytes).context("cannot read a texture of the model")?.to_rgb8()))
            .collect::<Result<_>>()?;
        Ok(Self { rig, textures })
    }

    /// Fits everything that happens in all the motions.
    pub fn framing(&self, view: View, motions: &[&Motion]) -> Framing {
        let axes = view.axes();
        let mut low = [f64::INFINITY; 2];
        let mut high = [f64::NEG_INFINITY; 2];
        let mut include = |p: DVec3| {
            for i in 0..2 {
                low[i] = low[i].min(axes[i].dot(p));
                high[i] = high[i].max(axes[i].dot(p));
            }
        };
        for frame in motions.iter().flat_map(|m| &m.frames) {
            for (bone, points) in &self.rig.surface {
                let placed = &frame.bones[bone];
                points.iter().for_each(|p| include(placed.carry(*p - self.rig.joints[bone])));
            }
            frame.weapon_tip.into_iter().for_each(&mut include);
        }
        let size = (high[0] - low[0]).max(high[1] - low[1]) * 1.08;
        Framing { axes, center: [(low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0], size, light: light(), only: None }
    }

    /// A picture that moves with the face or the hand. A hand is seen on the palm, or from the thumb's side.
    pub fn close(&self, zoom: Zoom, frame: &Frame, second: bool) -> Option<Framing> {
        let rig = self.rig;
        let (bone, center, back, up, size) = match zoom {
            Zoom::Cloth | Zoom::Around(_) => return None,
            Zoom::Face => {
                let skin = rig.surface.get(&Bone::Head)?;
                let (low, high) = skin.iter().fold((f64::INFINITY, 0.0), |(a, b), p| (p.z.min(a), p.z.max(b)));
                let size = high - low;
                let eyes = rig.details.face.as_ref().and_then(|f| f.eyes.first()).map(|e| rig.joints[&e.1].z);
                let center =
                    DVec3::new(0.0, rig.joints[&Bone::Head].y, eyes.map_or(low + size * 0.5, |z| z - size * 0.07));
                let angle: f64 = if second { 50.0 } else { 0.0 };
                let (s, c) = angle.to_radians().sin_cos();
                (Bone::Head, center, DVec3::new(-s, -c, 0.05), DVec3::Z, size * 0.92)
            }
            Zoom::Hand(side) => {
                let hand = rig.details.hands.iter().find(|h| h.side == side)?;
                let wrist = rig.joints[&Bone::Hand(side)];
                let far = hand.fingers.iter().map(|f| f.tip.distance(wrist)).fold(0.0, f64::max);
                let back =
                    if second { hand.thumb_side() + hand.palm * 0.35 } else { hand.palm + hand.thumb_side() * 0.2 };
                (Bone::Hand(side), wrist + hand.ahead * far * 0.5, back, hand.ahead, far * 1.5)
            }
        };
        let placed = &frame.bones[&bone];
        let back = (placed.turn * back).normalize();
        let right = (placed.turn * up).cross(back).normalize();
        let axes = [right, back.cross(right), back];
        let center = placed.position + placed.turn * (center - rig.joints[&bone]);
        // Lit from the viewer's shoulder, so that nothing important is in the dark.
        let light = (back + axes[1] * 0.6 - right * 0.7).normalize();
        Some(Framing { axes, center: [axes[0].dot(center), axes[1].dot(center)], size, light, only: Some(zoom) })
    }

    /// A picture that moves with a joint but does not turn with it.
    pub fn around(&self, bone: Bone, view: View, frame: &Frame) -> Option<Framing> {
        let center = frame.bones.get(&bone)?.position;
        let axes = view.axes();
        let size = self.rig.height * 0.32;
        let only = Some(Zoom::Around(bone));
        Some(Framing { axes, center: [axes[0].dot(center), axes[1].dot(center)], size, light: light(), only })
    }

    /// Draws one frame. `ghost` is another version, shown as a blue shape behind.
    pub fn draw(&self, framing: &Framing, frame: &Frame, ghost: Option<&Frame>, pixels: usize) -> RgbImage {
        let size = pixels * SMOOTH;
        let mut canvas = self.ground(framing, size);
        let points = self.skin(frame);
        if framing.only.is_none() {
            self.shadow(framing, &points, &mut canvas);
        }
        if let Some(ghost) = ghost {
            let mut other =
                Canvas { size, color: vec![GHOST; size * size], depth: vec![f64::NEG_INFINITY; size * size] };
            self.solid(framing, &self.skin(ghost), &mut other);
            for (color, depth) in canvas.color.iter_mut().zip(&other.depth) {
                if depth.is_finite() {
                    *color = std::array::from_fn(|c| color[c] * 0.45 + GHOST[c] * 0.55);
                }
            }
        }
        self.solid(framing, &points, &mut canvas);
        canvas.shrink(pixels)
    }

    fn skin(&self, frame: &Frame) -> Vec<DVec3> {
        let mut rest: Vec<DVec3> = self.rig.mesh.vertices.iter().map(|v| v.position).collect();
        for (shape, weight) in self.rig.mesh.shapes.iter().zip(&frame.shapes).filter(|(_, w)| **w != 0.0) {
            shape.moves.iter().for_each(|(i, by)| rest[*i as usize] += *by * *weight);
        }
        self.rig
            .mesh
            .vertices
            .iter()
            .zip(rest)
            .map(|(v, rest)| {
                v.weights
                    .iter()
                    .map(|(bone, weight)| {
                        let placed = &frame.bones[bone];
                        placed.carry(rest - self.rig.joints[bone]) * *weight
                    })
                    .sum()
            })
            .collect()
    }

    /// The vertices that belong in a close picture: the hand with what it holds, or the head.
    fn shown(&self, zoom: Zoom) -> Vec<bool> {
        let rig = self.rig;
        let top = match zoom {
            Zoom::Face => Bone::Head,
            Zoom::Hand(side) => Bone::Hand(side),
            Zoom::Cloth | Zoom::Around(_) => return vec![true; rig.mesh.vertices.len()],
        };
        let mut bones = vec![top];
        for bone in &rig.bones {
            if bone.parent.is_some_and(|p| bones.contains(&p)) {
                bones.push(bone.bone);
            }
        }
        // The neck and the forearm show how the part is turned.
        bones.extend(rig.bones.iter().find(|b| b.bone == top).and_then(|b| b.parent).filter(|_| top != Bone::Head));
        rig.mesh.vertices.iter().map(|v| v.weights.iter().any(|(b, w)| *w > 0.2 && bones.contains(b))).collect()
    }

    fn ground(&self, framing: &Framing, size: usize) -> Canvas {
        let [right, up, back] = framing.axes;
        let mut color = vec![BACKGROUND; size * size];
        if framing.only.is_some() {
            return Canvas { size, color, depth: vec![f64::NEG_INFINITY; size * size] };
        }
        let grid = self.rig.height / 4.0;
        for y in 0..size {
            for x in 0..size {
                let at = |v: usize| (v as f64 + 0.5) / size as f64 - 0.5;
                let p = right * (framing.center[0] + at(x) * framing.size)
                    + up * (framing.center[1] - at(y) * framing.size);
                let hit = p - back * (p.z / back.z);
                // The ground ends a little behind the character, which leaves a horizon.
                if hit.dot(DVec3::new(back.x, back.y, 0.0)) < -framing.size * 0.6 {
                    continue;
                }
                let odd = ((hit.x / grid).floor() + (hit.y / grid).floor()).rem_euclid(2.0) > 0.5;
                color[y * size + x] = GROUND.map(|c| if odd { c } else { c * 0.93 });
            }
        }
        Canvas { size, color, depth: vec![f64::NEG_INFINITY; size * size] }
    }

    fn shadow(&self, framing: &Framing, points: &[DVec3], canvas: &mut Canvas) {
        let light = framing.light;
        let flat: Vec<[f64; 3]> =
            points.iter().map(|p| framing.project(*p - light * (p.z.max(0.0) / light.z))).collect();
        let mut dark = vec![false; canvas.color.len()];
        for t in &self.rig.mesh.triangles {
            fill(t.vertices.map(|i| flat[i]), canvas.size, |i, _, _| dark[i] = true);
        }
        for (color, _) in canvas.color.iter_mut().zip(dark).filter(|(_, d)| *d) {
            *color = color.map(|c| c * 0.72);
        }
    }

    fn solid(&self, framing: &Framing, points: &[DVec3], canvas: &mut Canvas) {
        let light = framing.light;
        let flat: Vec<[f64; 3]> = points.iter().map(|p| framing.project(*p)).collect();
        let Canvas { size, color, depth } = canvas;
        let shown = framing.only.map(|zoom| self.shown(zoom));
        for t in &self.rig.mesh.triangles {
            if shown.as_ref().is_some_and(|s| !s[t.vertices[0]]) {
                continue;
            }
            let [a, b, c] = t.vertices;
            let mut normal = (points[b] - points[a]).cross(points[c] - points[a]).normalize_or(DVec3::Z);
            if normal.dot(framing.axes[2]) < 0.0 {
                normal = -normal;
            }
            let shade = 0.55 + 0.5 * normal.dot(light).max(0.0) + 0.1 * normal.z.max(0.0);
            let texture = t.texture.map(|i| &self.textures[i]);
            let uv = t.vertices.map(|i| self.rig.mesh.vertices[i].uv);
            fill([flat[a], flat[b], flat[c]], *size, |i, z, w| {
                if z <= depth[i] {
                    return;
                }
                depth[i] = z;
                let mut base = t.color.map(|c| f64::from(c).powf(1.0 / 2.2));
                if let Some(texture) = texture {
                    let at = |k: usize, length: u32| {
                        let v: f64 = (0..3).map(|j| w[j] * f64::from(uv[j][k])).sum();
                        ((v.rem_euclid(1.0) * f64::from(length)) as u32).min(length - 1)
                    };
                    let pixel = texture.get_pixel(at(0, texture.width()), at(1, texture.height()));
                    for (b, p) in base.iter_mut().zip(pixel.0) {
                        *b *= f64::from(p) / 255.0;
                    }
                }
                color[i] = base.map(|c| (c * shade).min(1.0));
            });
        }
    }
}

fn light() -> DVec3 {
    DVec3::new(-0.45, -0.55, 1.0).normalize()
}

impl Canvas {
    fn shrink(&self, pixels: usize) -> RgbImage {
        RgbImage::from_fn(pixels as u32, pixels as u32, |x, y| {
            let mut sum = [0.0; 3];
            for dy in 0..SMOOTH {
                for dx in 0..SMOOTH {
                    let c = self.color[(y as usize * SMOOTH + dy) * self.size + x as usize * SMOOTH + dx];
                    (0..3).for_each(|i| sum[i] += c[i]);
                }
            }
            Rgb(sum.map(|s| (s / (SMOOTH * SMOOTH) as f64 * 255.0).round() as u8))
        })
    }
}

/// Calls `plot(pixel, depth, weights)` for every pixel of a square picture inside the triangle.
/// Corners are 0 to 1 from the top left, with their depth.
pub fn fill(t: [[f64; 3]; 3], size: usize, mut plot: impl FnMut(usize, f64, [f64; 3])) {
    let s = size as f64;
    let [a, b, c] = t.map(|p| [p[0] * s, p[1] * s, p[2]]);
    let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
    if area.abs() < 1e-9 || !area.is_finite() {
        return;
    }
    let span = |i: usize| {
        let low = a[i].min(b[i]).min(c[i]).floor().clamp(0.0, s);
        let high = a[i].max(b[i]).max(c[i]).ceil().clamp(0.0, s);
        low as usize..high as usize
    };
    for y in span(1) {
        for x in span(0) {
            let (px, py) = (x as f64 + 0.5, y as f64 + 0.5);
            let wb = ((px - a[0]) * (c[1] - a[1]) - (py - a[1]) * (c[0] - a[0])) / area;
            let wc = ((b[0] - a[0]) * (py - a[1]) - (b[1] - a[1]) * (px - a[0])) / area;
            let wa = 1.0 - wb - wc;
            if wa >= 0.0 && wb >= 0.0 && wc >= 0.0 {
                plot(y * size + x, wa * a[2] + wb * b[2] + wc * c[2], [wa, wb, wc]);
            }
        }
    }
}

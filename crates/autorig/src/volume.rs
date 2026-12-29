//! The model as a solid made of small cubes. Game models are full of holes and
//! overlapping shells, so nothing here needs a closed surface.

use glam::Vec3;

use crate::model::{Model, Surface, bounds};

/// Cubes along the longest side.
const FINE: f32 = 170.0;
/// A stout body fills more cubes than a slim one, and more than this add only time.
const ENOUGH: usize = 350_000;

pub struct Volume {
    pub origin: Vec3,
    pub cell: f32,
    pub size: [usize; 3],
    pub solid: Vec<bool>,
    /// The cubes whose middle is inside. Without the shell, close neighbours do not melt together,
    /// but a thin or open part may be lost.
    pub core: Vec<bool>,
}

impl Volume {
    pub fn new(model: &Model, skip: impl Fn(&str) -> bool) -> Self {
        Self::of(&model.parts.iter().filter(|p| !skip(&p.name)).collect::<Vec<_>>())
    }

    pub fn of(parts: &[&Surface]) -> Self {
        Self::cut(parts, FINE)
    }

    /// The same with half as many cubes along every side, for what only has to be compared.
    pub fn coarse(parts: &[&Surface]) -> Self {
        Self::cut(parts, FINE / 2.0)
    }

    fn cut(parts: &[&Surface], along: f32) -> Self {
        let (low, high) = bounds(parts.iter().flat_map(|p| &p.points));
        let cell = (high - low).max_element() / along;
        let volume = Self::with(parts, low, high, cell);
        let count = volume.solid.iter().filter(|s| **s).count();
        if count <= ENOUGH {
            return volume;
        }
        Self::with(parts, low, high, cell * (count as f32 / ENOUGH as f32).cbrt())
    }

    fn with(parts: &[&Surface], low: Vec3, high: Vec3, cell: f32) -> Self {
        let origin = low - Vec3::splat(cell * 2.0);
        let size = ((high - low) / cell).to_array().map(|v| v.ceil() as usize + 4);
        let mut volume = Self { origin, cell, size, solid: Vec::new(), core: Vec::new() };
        let count = size[0] * size[1] * size[2];
        let mut shell = vec![false; count];
        let mut crossings = [vec![0i16; count], vec![0i16; count], vec![0i16; count]];
        for part in parts {
            for t in &part.triangles {
                let t = t.map(|i| (part.points[i as usize] - origin) / cell);
                volume.cover(t, &mut shell);
                for (axis, crossings) in crossings.iter_mut().enumerate() {
                    volume.cross(t, axis, crossings);
                }
            }
        }
        let outside = volume.outside(&shell);
        let votes = volume.votes(crossings);
        volume.solid = (0..count).map(|i| shell[i] || !outside[i] || votes[i] >= 2).collect();
        volume.core = votes.iter().map(|v| *v >= 2).collect();
        volume
    }

    pub fn index(&self, c: [usize; 3]) -> usize {
        (c[2] * self.size[1] + c[1]) * self.size[0] + c[0]
    }

    pub fn at(&self, index: usize) -> [usize; 3] {
        let [x, y, _] = self.size;
        [index % x, index / x % y, index / (x * y)]
    }

    pub fn cube(&self, p: Vec3) -> Option<[usize; 3]> {
        let c = ((p - self.origin) / self.cell).floor();
        let inside = (0..3).all(|i| c[i] >= 0.0 && (c[i] as usize) < self.size[i]);
        inside.then_some([c.x as usize, c.y as usize, c.z as usize])
    }

    /// Whether a cube has a neighbour on every side. The ones without are empty, so that a walk from
    /// solid cube to solid cube never has to look where it is.
    pub fn inner(&self, c: [usize; 3]) -> bool {
        (0..3).all(|k| c[k] > 0 && c[k] + 1 < self.size[k])
    }

    pub fn center(&self, c: [usize; 3]) -> Vec3 {
        self.origin + (Vec3::new(c[0] as f32, c[1] as f32, c[2] as f32) + 0.5) * self.cell
    }

    pub fn is_solid(&self, p: Vec3) -> bool {
        self.cube(p).is_some_and(|c| self.solid[self.index(c)])
    }

    /// How much of the body has its mirror image on the other side of its middle, from 0 to 1.
    pub fn mirrors(&self, axis: usize) -> f32 {
        let solid = || (0..self.solid.len()).filter(|i| self.solid[*i]).map(|i| self.at(i));
        let sum: usize = solid().map(|c| c[axis]).sum();
        let count = solid().count().max(1);
        let twice = (2.0 * sum as f32 / count as f32).round() as usize;
        let same = solid().filter(|c| {
            let mut other = *c;
            other[axis] = twice.wrapping_sub(c[axis]);
            other[axis] < self.size[axis] && self.solid[self.index(other)]
        });
        same.count() as f32 / count as f32
    }

    /// From one corner of the space around the model to the opposite one.
    pub fn diagonal(&self) -> f32 {
        Vec3::from(self.size.map(|s| s as f32)).length() * self.cell
    }

    /// Step in the flat array along each axis.
    pub fn strides(&self) -> [usize; 3] {
        [1, self.size[0], self.size[0] * self.size[1]]
    }

    /// Solid stretches on a line through `p` along an axis, as coordinates.
    pub fn runs(&self, p: Vec3, axis: usize) -> Vec<(f32, f32)> {
        let mut runs: Vec<(f32, f32)> = Vec::new();
        let mut at = p;
        at[axis] = self.origin[axis] + self.cell * 0.5;
        let Some(mut c) = self.cube(at) else { return runs };
        let mut open = false;
        for i in 0..self.size[axis] {
            c[axis] = i;
            let solid = self.solid[self.index(c)];
            let from = self.origin[axis] + i as f32 * self.cell;
            match (solid, open) {
                (true, false) => runs.push((from, from + self.cell)),
                (true, true) => runs.last_mut().unwrap().1 = from + self.cell,
                _ => {}
            }
            open = solid;
        }
        runs
    }

    fn cover(&self, [a, b, c]: [Vec3; 3], shell: &mut [bool]) {
        let longest = (b - a).length().max((c - a).length()).max((c - b).length());
        let steps = (longest * 2.0).ceil().max(1.0) as usize;
        for i in 0..=steps {
            for j in 0..=steps - i {
                let p = a + (b - a) * (i as f32 / steps as f32) + (c - a) * (j as f32 / steps as f32);
                let at = [p.x as usize, p.y as usize, p.z as usize];
                shell[self.index(at)] = true;
            }
        }
    }

    /// Notes where lines along `axis` through the cube centres pass the triangle, and in which direction.
    fn cross(&self, t: [Vec3; 3], axis: usize, crossings: &mut [i16]) {
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        // Off the exact centre, so a line does not hit the seam of two triangles.
        let (du, dv) = (0.500_37, 0.499_71);
        let area = (t[1][u] - t[0][u]) * (t[2][v] - t[0][v]) - (t[1][v] - t[0][v]) * (t[2][u] - t[0][u]);
        if area.abs() < 1e-9 {
            return;
        }
        let span = |k: usize| {
            let low = t[0][k].min(t[1][k]).min(t[2][k]).floor().max(0.0) as usize;
            let high = t[0][k].max(t[1][k]).max(t[2][k]).ceil() as usize;
            low..high.min(self.size[k])
        };
        for i in span(u) {
            for j in span(v) {
                let (pu, pv) = (i as f32 + du, j as f32 + dv);
                let b = ((pu - t[0][u]) * (t[2][v] - t[0][v]) - (pv - t[0][v]) * (t[2][u] - t[0][u])) / area;
                let c = ((t[1][u] - t[0][u]) * (pv - t[0][v]) - (t[1][v] - t[0][v]) * (pu - t[0][u])) / area;
                if b < 0.0 || c < 0.0 || b + c > 1.0 {
                    continue;
                }
                let depth = t[0][axis] * (1.0 - b - c) + t[1][axis] * b + t[2][axis] * c;
                let mut at = [0; 3];
                (at[u], at[v]) = (i, j);
                at[axis] = ((depth + 0.5).floor().max(0.0) as usize).min(self.size[axis] - 1);
                crossings[self.index(at)] += if area > 0.0 { 1 } else { -1 };
            }
        }
    }

    /// Along how many axes each cube is inside.
    fn votes(&self, crossings: [Vec<i16>; 3]) -> Vec<u8> {
        let mut votes = vec![0u8; crossings[0].len()];
        for (axis, crossings) in crossings.iter().enumerate() {
            let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
            let stride = self.strides()[axis];
            for i in 0..self.size[u] {
                for j in 0..self.size[v] {
                    let mut at = [0; 3];
                    (at[u], at[v]) = (i, j);
                    let start = self.index(at);
                    let line = || (0..self.size[axis]).map(|k| start + k * stride);
                    // A line that enters and never leaves went through a hole and says nothing.
                    if line().map(|k| i32::from(crossings[k])).sum::<i32>() != 0 {
                        continue;
                    }
                    let mut winding = 0;
                    for k in line() {
                        winding += i32::from(crossings[k]);
                        votes[k] += u8::from(winding != 0);
                    }
                }
            }
        }
        votes
    }

    fn outside(&self, shell: &[bool]) -> Vec<bool> {
        let mut outside = vec![false; shell.len()];
        let mut open = vec![[0usize; 3]];
        outside[0] = true;
        while let Some(c) = open.pop() {
            for axis in 0..3 {
                for step in [-1isize, 1] {
                    let Some(k) = c[axis].checked_add_signed(step).filter(|k| *k < self.size[axis]) else { continue };
                    let mut next = c;
                    next[axis] = k;
                    let i = self.index(next);
                    if !shell[i] && !outside[i] {
                        outside[i] = true;
                        open.push(next);
                    }
                }
            }
        }
        outside
    }
}

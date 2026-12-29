//! The inside of a stiff part, for finding parts that pass through each other.

use glam::DVec3;

/// Triangles in a tree of boxes.
#[derive(Debug, Clone)]
pub struct Solid {
    triangles: Vec<[DVec3; 3]>,
    boxes: Vec<Node>,
}

#[derive(Debug, Clone, Copy)]
struct Node {
    low: DVec3,
    high: DVec3,
    /// The triangles of a leaf, or none.
    from: usize,
    to: usize,
    /// The second half. The first one comes right after this node.
    right: usize,
}

/// Whether a triangle is more than a line or a point.
pub fn has_area(t: &[DVec3; 3]) -> bool {
    (t[1] - t[0]).cross(t[2] - t[0]).length() > 1e-14
}

const LEAF: usize = 4;
/// Points on the surface of one part. Enough to find an edge that cuts into another.
const POINTS: usize = 1200;

impl Solid {
    pub fn new(triangles: &[[DVec3; 3]]) -> Option<Self> {
        let triangles: Vec<_> = triangles.iter().filter(|t| has_area(t)).copied().collect();
        if triangles.is_empty() {
            return None;
        }
        let mut out = Self { triangles, boxes: Vec::new() };
        out.split(0, out.triangles.len());
        Some(out)
    }

    fn split(&mut self, from: usize, to: usize) -> usize {
        let corners = || self.triangles[from..to].iter().flatten().copied();
        let low = corners().fold(DVec3::MAX, DVec3::min);
        let high = corners().fold(DVec3::MIN, DVec3::max);
        let own = self.boxes.len();
        self.boxes.push(Node { low, high, from, to, right: 0 });
        if to - from > LEAF {
            let size = high - low;
            let axis = (0..3).max_by(|a, b| size[*a].total_cmp(&size[*b])).unwrap_or(0);
            let middle = |t: &[DVec3; 3]| t[0][axis] + t[1][axis] + t[2][axis];
            let half = (to - from) / 2;
            self.triangles[from..to].select_nth_unstable_by(half, |a, b| middle(a).total_cmp(&middle(b)));
            self.split(from, from + half);
            let right = self.split(from + half, to);
            self.boxes[own] = Node { low, high, from: 0, to: 0, right };
        }
        own
    }

    pub fn center(&self) -> DVec3 {
        (self.boxes[0].low + self.boxes[0].high) / 2.0
    }

    pub fn radius(&self) -> f64 {
        self.boxes[0].low.distance(self.boxes[0].high) / 2.0
    }

    pub fn distance_to_box(&self, p: DVec3) -> f64 {
        gap(&self.boxes[0], p).sqrt()
    }

    /// To the closest point of the surface.
    pub fn distance(&self, p: DVec3) -> f64 {
        let mut best = f64::INFINITY;
        let mut open = vec![0];
        while let Some(i) = open.pop() {
            let node = &self.boxes[i];
            if gap(node, p) >= best {
                continue;
            }
            if node.right == 0 {
                for t in &self.triangles[node.from..node.to] {
                    best = best.min(closest(t, p).distance_squared(p));
                }
            } else {
                let (a, b) = (i + 1, node.right);
                // The closer half last, so that it is looked at first.
                let swap = gap(&self.boxes[a], p) < gap(&self.boxes[b], p);
                open.extend(if swap { [b, a] } else { [a, b] });
            }
        }
        best.sqrt()
    }

    /// Whether every ray from the point leaves the solid once more than it enters it. In a fridge with an
    /// open door some rays get out freely, so its hollow is not the inside. Pieces that overlap are no trouble.
    pub fn contains(&self, p: DVec3) -> bool {
        const SKEW: DVec3 = DVec3::new(0.0713, 0.0391, 0.0527);
        let ways = [DVec3::X, DVec3::Y, DVec3::Z].into_iter().flat_map(|a| [a + SKEW, SKEW - a]);
        let mut side = 0;
        for ray in ways {
            let out = self.leaves(p, ray).signum();
            if out == 0 || out * side < 0 {
                return false;
            }
            side = out;
        }
        true
    }

    /// How many more times a ray goes out of the surface than into it. Negative when the model is inside out.
    fn leaves(&self, p: DVec3, ray: DVec3) -> i32 {
        let mut count = 0;
        let mut open = vec![0];
        while let Some(i) = open.pop() {
            let node = &self.boxes[i];
            let (a, b) = ((node.low - p) / ray, (node.high - p) / ray);
            if a.min(b).max_element() > a.max(b).min_element() || a.max(b).min_element() < 0.0 {
                continue;
            }
            if node.right == 0 {
                count += self.triangles[node.from..node.to].iter().map(|t| crosses(t, p, ray)).sum::<i32>();
            } else {
                open.extend([i + 1, node.right]);
            }
        }
        count
    }
}

fn gap(node: &Node, p: DVec3) -> f64 {
    p.distance_squared(p.clamp(node.low, node.high))
}

fn crosses([a, b, c]: &[DVec3; 3], p: DVec3, ray: DVec3) -> i32 {
    let (ab, ac) = (*b - *a, *c - *a);
    let h = ray.cross(ac);
    let det = ab.dot(h);
    if det == 0.0 {
        return 0;
    }
    let s = p - *a;
    let u = s.dot(h) / det;
    let q = s.cross(ab);
    let v = ray.dot(q) / det;
    // Closed on one side only, so that a ray through a shared edge counts once.
    let hits = u >= 0.0 && v >= 0.0 && u + v < 1.0 && ac.dot(q) / det > 0.0;
    // The determinant is positive when the ray meets the front of the triangle.
    if hits { -(det.signum() as i32) } else { 0 }
}

fn closest([a, b, c]: &[DVec3; 3], p: DVec3) -> DVec3 {
    let normal = (*b - *a).cross(*c - *a);
    let within = [(a, b), (b, c), (c, a)].iter().all(|(a, b)| normal.dot((**b - **a).cross(p - **a)) >= 0.0);
    if within {
        return p - normal * (p - *a).dot(normal) / normal.length_squared();
    }
    let on = |a: DVec3, b: DVec3| a.lerp(b, ((p - a).dot(b - a) / (b - a).length_squared().max(1e-30)).clamp(0.0, 1.0));
    [on(*a, *b), on(*b, *c), on(*c, *a)]
        .into_iter()
        .min_by(|x, y| x.distance_squared(p).total_cmp(&y.distance_squared(p)))
        .unwrap_or(*a)
}

/// Points spread evenly over the triangles, corners included, and no closer than `least`.
pub fn sample(triangles: &[[DVec3; 3]], least: f64) -> Vec<DVec3> {
    let area = |t: &[DVec3; 3]| (t[1] - t[0]).cross(t[2] - t[0]).length() / 2.0;
    let whole: f64 = triangles.iter().map(area).sum();
    let step = (whole / POINTS as f64 * 2.0).sqrt().max(least).max(1e-9);
    let mut out: Vec<DVec3> = Vec::new();
    for [a, b, c] in triangles {
        let longest = a.distance(*b).max(b.distance(*c)).max(c.distance(*a));
        let n = ((longest / step).ceil() as usize).clamp(1, 60);
        for i in 0..=n {
            for j in 0..=n - i {
                let (u, v) = (i as f64 / n as f64, j as f64 / n as f64);
                out.push(*a + (*b - *a) * u + (*c - *a) * v);
            }
        }
    }
    let key = |p: &DVec3| (*p / (step * 0.5)).round().to_array().map(|n| n as i64);
    let mut seen = std::collections::HashSet::new();
    out.retain(|p| seen.insert(key(p)));
    // Very dense models have more corners than are needed.
    let every = out.len().div_ceil(POINTS * 3).max(1);
    out.into_iter().step_by(every).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A box from -1 to 1.
    fn cube() -> Vec<[DVec3; 3]> {
        let mut out = Vec::new();
        for axis in 0..3 {
            for side in [-1.0, 1.0] {
                let at = |u: f64, v: f64| {
                    let mut p = DVec3::splat(side);
                    p[(axis + 1) % 3] = u;
                    p[(axis + 2) % 3] = v;
                    p
                };
                // Seen from outside, the corners go round the same way on every side.
                out.push([at(-1.0, -side), at(1.0, -side), at(1.0, side)]);
                out.push([at(-1.0, -side), at(1.0, side), at(-1.0, side)]);
            }
        }
        out
    }

    #[test]
    fn a_box_knows_its_inside() {
        let solid = Solid::new(&cube()).unwrap();
        for x in -7..=7 {
            for y in -7..=7 {
                for z in -7..=7 {
                    let p = DVec3::new(f64::from(x), f64::from(y), f64::from(z)) * 0.23;
                    let inside = p.abs().max_element() < 1.0;
                    assert_eq!(solid.contains(p), inside, "{p}");
                    if inside {
                        assert!((solid.distance(p) - (1.0 - p.abs().max_element())).abs() < 1e-9);
                    }
                }
            }
        }
        assert!((solid.distance(DVec3::splat(2.0)) - 3f64.sqrt()).abs() < 1e-9);
    }

    #[test]
    fn an_open_box_has_no_inside_and_overlapping_boxes_do() {
        let mut open = cube();
        open.truncate(10);
        assert!(!Solid::new(&open).unwrap().contains(DVec3::ZERO));
        let moved = cube().into_iter().map(|t| t.map(|p| p + DVec3::X * 0.5));
        let both = Solid::new(&cube().into_iter().chain(moved).collect::<Vec<_>>()).unwrap();
        assert!(both.contains(DVec3::ZERO) && both.contains(DVec3::X * 1.3) && !both.contains(DVec3::X * 1.6));
    }

    #[test]
    fn a_large_flat_side_gets_points_in_its_middle() {
        let points = sample(&cube(), 0.0);
        assert!(points.len() > 500 && points.len() < 5000);
        assert!(points.iter().any(|p| p.x.abs() < 0.1 && p.y.abs() < 0.1));
    }
}

//! A smooth line through points, along which the links of a track travel.

use glam::{DQuat, DVec3};

/// Pieces between two given points.
const FINE: usize = 16;

#[derive(Debug, Clone)]
pub struct Path {
    points: Vec<DVec3>,
    /// A frame that goes along the line without twisting about it.
    turns: Vec<DQuat>,
    /// Way from the start to each point.
    along: Vec<f64>,
    closed: bool,
}

impl Path {
    /// None when there are too few different points.
    pub fn new(given: &[DVec3], closed: bool) -> Option<Self> {
        let mut through: Vec<DVec3> = Vec::new();
        for p in given.iter().filter(|p| p.is_finite()) {
            if through.last().is_none_or(|q| q.distance(*p) > 1e-9) {
                through.push(*p);
            }
        }
        if closed && through.len() > 1 && through[0].distance(through[through.len() - 1]) < 1e-9 {
            through.pop();
        }
        if through.len() < if closed { 3 } else { 2 } {
            return None;
        }
        let n = through.len() as isize;
        let at = |i: isize| match i {
            _ if closed => through[i.rem_euclid(n) as usize],
            _ if i < 0 => through[0] * 2.0 - through[1],
            _ if i >= n => through[n as usize - 1] * 2.0 - through[n as usize - 2],
            _ => through[i as usize],
        };
        let pieces = if closed { n } else { n - 1 };
        let mut points: Vec<DVec3> = (0..pieces)
            .flat_map(|i| (0..FINE).map(move |k| (i, k as f64 / FINE as f64)))
            .map(|(i, t)| bend([at(i - 1), at(i), at(i + 1), at(i + 2)], t))
            .collect();
        points.push(at(pieces));

        let last = points.len() - 1;
        let mut along = vec![0.0];
        along.extend(points.windows(2).scan(0.0, |sum, w| {
            *sum += w[0].distance(w[1]);
            Some(*sum)
        }));
        let way = |i: usize| {
            let (before, after) = match (i, closed) {
                (0, true) => (last - 1, 1),
                (i, true) if i == last => (last - 1, 1),
                _ => (i.saturating_sub(1), (i + 1).min(last)),
            };
            (points[after] - points[before]).normalize_or(DVec3::X)
        };
        let mut turns = vec![DQuat::IDENTITY];
        for i in 1..=last {
            turns.push((DQuat::from_rotation_arc(way(i - 1), way(i)) * turns[i - 1]).normalize());
        }
        if closed {
            // A line that is not flat comes back twisted. Spread the twist, so that the ends meet.
            let left = turns[last];
            let axis = way(0);
            let twist = 2.0 * left.xyz().dot(axis).atan2(left.w);
            let twist = (twist + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI;
            for (i, turn) in turns.iter_mut().enumerate() {
                *turn = DQuat::from_axis_angle(way(i), -twist * along[i] / along[last]) * *turn;
            }
        }
        Some(Self { points, turns, along, closed })
    }

    pub fn length(&self) -> f64 {
        self.along[self.along.len() - 1]
    }

    /// The place and the turn after this much of the way. An open line goes on straight past its ends.
    pub fn at(&self, way: f64) -> (DVec3, DQuat) {
        let on = if self.closed { way.rem_euclid(self.length()) } else { way.clamp(0.0, self.length()) };
        let last = self.points.len() - 1;
        let i = self.along.partition_point(|a| *a <= on).clamp(1, last) - 1;
        let t = (on - self.along[i]) / (self.along[i + 1] - self.along[i]).max(1e-12);
        let mut place = self.points[i].lerp(self.points[i + 1], t);
        let mut end = self.turns[i + 1];
        if end.dot(self.turns[i]) < 0.0 {
            end = -end;
        }
        if on != way && !self.closed {
            let (a, b) = if way < 0.0 { (0, 1) } else { (last - 1, last) };
            place += (self.points[b] - self.points[a]).normalize_or_zero() * (way - on);
        }
        (place, self.turns[i].slerp(end, t))
    }

    /// The way to the point of the line that is closest to this one.
    pub fn nearest(&self, p: DVec3) -> f64 {
        let on = |i: usize| {
            let (a, b) = (self.points[i], self.points[i + 1]);
            let t = ((p - a).dot(b - a) / (b - a).length_squared().max(1e-18)).clamp(0.0, 1.0);
            (a.lerp(b, t).distance_squared(p), self.along[i] + (self.along[i + 1] - self.along[i]) * t)
        };
        (0..self.points.len() - 1).map(on).min_by(|a, b| a.0.total_cmp(&b.0)).map_or(0.0, |(_, way)| way)
    }
}

/// Centripetal Catmull-Rom between the two middle points. It makes no loops where points are uneven.
fn bend(p: [DVec3; 4], t: f64) -> DVec3 {
    let gap = |a: DVec3, b: DVec3| a.distance(b).sqrt().max(1e-9);
    let k1 = gap(p[0], p[1]);
    let k2 = k1 + gap(p[1], p[2]);
    let k3 = k2 + gap(p[2], p[3]);
    let k = k1 + (k2 - k1) * t;
    let mix = |a: DVec3, b: DVec3, from: f64, to: f64| a.lerp(b, (k - from) / (to - from));
    let (a, b, c) = (mix(p[0], p[1], 0.0, k1), mix(p[1], p[2], k1, k2), mix(p[2], p[3], k2, k3));
    mix(mix(a, b, 0.0, k2), mix(b, c, k1, k3), k1, k2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_closed_line_comes_back_as_it_was() {
        let ring: Vec<DVec3> = (0..12)
            .map(|i| f64::from(i) * std::f64::consts::TAU / 12.0)
            .map(|a| DVec3::new(0.3 * (2.0 * a).sin(), 3.0 * a.cos(), a.sin()))
            .collect();
        let path = Path::new(&ring, true).unwrap();
        for i in 0..50 {
            let way = path.length() * f64::from(i) / 50.0;
            let (a, b) = (path.at(way), path.at(way + path.length()));
            assert!(a.0.distance(b.0) < 1e-9 && a.1.dot(b.1).abs() > 1.0 - 1e-9);
            let (next, after) = (path.at(way + 0.01), path.at(way));
            assert!(next.1.angle_between(after.1).min(std::f64::consts::TAU - next.1.angle_between(after.1)) < 0.1);
        }
        // Each given point is on the line.
        assert!(ring.iter().all(|p| path.at(path.nearest(*p)).0.distance(*p) < 1e-9));
    }

    #[test]
    fn an_open_line_goes_on_past_its_end() {
        let path = Path::new(&[DVec3::ZERO, DVec3::X, DVec3::X * 2.0], false).unwrap();
        assert!(path.at(3.0).0.distance(DVec3::X * 3.0) < 1e-9);
        assert!(path.at(-1.0).0.distance(-DVec3::X) < 1e-9);
        assert!(Path::new(&[DVec3::ZERO; 4], false).is_none());
    }
}

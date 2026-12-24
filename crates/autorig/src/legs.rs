//! Follows the two legs of a two-legged body from the feet up.
//!
//! A leg is found again in every layer of the body, next to where it was in the
//! layer below. So a step forward or crossed legs do not mix up the sides, and a
//! sleeve or a coat that hangs beside a leg is not taken for it: cloth is thin
//! and a leg is thick.

use glam::{Vec2, Vec3};

use crate::file::Facing;
use crate::volume::Volume;

/// The soles are below this share of the height.
const SOLE: f32 = 0.05;

pub struct Leg {
    /// The middle of the leg, one point for every layer from the foot up.
    line: Vec<Vec3>,
    /// The sole, seen from above.
    sole: Vec<Vec2>,
}

impl Leg {
    /// The middle of the leg at a height.
    pub fn at(&self, y: f32, reach: f32) -> Option<Vec3> {
        let near: Vec<Vec3> = self.line.iter().copied().filter(|p| (p.y - y).abs() <= reach).collect();
        let sum: Vec3 = near.iter().sum();
        (!near.is_empty()).then(|| (sum / near.len() as f32).with_y(y))
    }

    /// The ball of the foot: most of the way from the heel to the tip.
    pub fn ball(&self, cell: f32) -> Option<Vec2> {
        let back = self.sole.iter().map(|p| p.y).fold(f32::INFINITY, f32::min);
        let front = self.sole.iter().map(|p| p.y).fold(f32::NEG_INFINITY, f32::max);
        let at = back + (front - back) * 0.68;
        let own: Vec<f32> = self.sole.iter().filter(|p| (p.y - at).abs() <= cell * 1.5).map(|p| p.x).collect();
        (!own.is_empty()).then(|| Vec2::new(own.iter().sum::<f32>() / own.len() as f32, at))
    }
}

/// The left and the right leg, up to `top`. None when there are no two feet to start from.
pub fn legs(volume: &Volume, depth: &[f32], height: f32, top: f32) -> Option<[Leg; 2]> {
    let mut feet = feet(volume, height);
    if feet.len() < 2 || feet[1].len() * 3 < feet[0].len() {
        return None;
    }
    feet.truncate(2);
    let mut legs: Vec<Leg> = feet.into_iter().filter_map(|sole| follow(volume, depth, height, top, sole)).collect();
    // The sides are told apart at the thighs: crossed feet do not change whose they are.
    let across = |leg: &Leg| {
        let upper = &leg.line[leg.line.len() * 2 / 3..];
        upper.iter().map(|p| p.x).sum::<f32>() / upper.len() as f32
    };
    let right = legs.pop()?;
    let left = legs.pop()?;
    let (left, right) = if across(&left) >= across(&right) { (left, right) } else { (right, left) };
    // Two lines that ran into one leg say nothing about the other one.
    let low = height * SOLE * 2.0;
    let apart = |y: f32| Some(left.at(y, volume.cell)?.distance(right.at(y, volume.cell)?));
    let together = [low, (low + top) / 2.0].into_iter().filter_map(apart).any(|d| d < height * 0.03);
    (!together).then_some([left, right])
}

/// The way the feet point, when both clearly do: a sole goes farther ahead of its shin than behind it.
pub fn facing(volume: &Volume, depth: &[f32], height: f32) -> Option<Facing> {
    let shin = height * 0.14;
    let legs = legs(volume, depth, height, height * 0.3)?;
    let mut ahead = [Vec2::ZERO; 2];
    for (ahead, leg) in ahead.iter_mut().zip(&legs) {
        let at = leg.at(shin, volume.cell)?;
        let low = leg.sole.iter().copied().fold(Vec2::INFINITY, Vec2::min);
        let high = leg.sole.iter().copied().fold(Vec2::NEG_INFINITY, Vec2::max);
        *ahead = (low + high) / 2.0 - Vec2::new(at.x, at.z);
    }
    let sum = ahead[0] + ahead[1];
    let (facing, way) = match sum.x.abs() > sum.y.abs() {
        true if sum.x > 0.0 => (Facing::PlusX, Vec2::X),
        true => (Facing::MinusX, Vec2::NEG_X),
        false if sum.y > 0.0 => (Facing::PlusZ, Vec2::Y),
        false => (Facing::MinusZ, Vec2::NEG_Y),
    };
    ahead.iter().all(|a| a.dot(way) > height * 0.01).then_some(facing)
}

/// The soles as seen from above, the largest first.
fn feet(volume: &Volume, height: f32) -> Vec<Vec<Vec2>> {
    let [wide, _, long] = volume.size;
    let layers = ((height * SOLE - volume.origin.y) / volume.cell).max(1.0) as usize;
    let mut ground = vec![false; wide * long];
    for z in 0..long {
        for x in 0..wide {
            ground[z * wide + x] = (0..layers.min(volume.size[1])).any(|y| volume.solid[volume.index([x, y, z])]);
        }
    }
    let mut found = Vec::new();
    for start in 0..ground.len() {
        if !std::mem::take(&mut ground[start]) {
            continue;
        }
        let (mut open, mut own) = (vec![start], Vec::new());
        while let Some(i) = open.pop() {
            let (x, z) = (i % wide, i / wide);
            let at = volume.center([x, 0, z]);
            own.push(Vec2::new(at.x, at.z));
            for dz in z.saturating_sub(1)..(z + 2).min(long) {
                for dx in x.saturating_sub(1)..(x + 2).min(wide) {
                    if std::mem::take(&mut ground[dz * wide + dx]) {
                        open.push(dz * wide + dx);
                    }
                }
            }
        }
        let middle = own.iter().map(|p| p.x).sum::<f32>() / own.len() as f32;
        if middle.abs() < height * 0.4 && own.len() as f32 * volume.cell.powi(2) > (height * 0.02).powi(2) {
            found.push(own);
        }
    }
    found.sort_by_key(|f| std::cmp::Reverse(f.len()));
    found
}

/// The middle line of the leg that stands on a sole.
fn follow(volume: &Volume, depth: &[f32], height: f32, top: f32, sole: Vec<Vec2>) -> Option<Leg> {
    let cell = volume.cell;
    let mut at = sole.iter().sum::<Vec2>() / sole.len() as f32;
    let mut way = Vec2::ZERO;
    let mut radius = height * 0.03;
    let mut line = Vec::new();
    let mut y = height * SOLE * 0.5;
    while y <= top {
        let next = at + way;
        let steps = (radius / cell).ceil() as i32;
        let mut best: Option<(f32, f32, Vec2)> = None;
        for dx in -steps..=steps {
            for dz in -steps..=steps {
                let step = Vec2::new(dx as f32, dz as f32);
                let p = next + step * cell;
                let Some(c) = volume.cube(Vec3::new(p.x, y, p.y)) else { continue };
                let size = depth[volume.index(c)];
                // Thick is what a leg is, and near is where this one was.
                let score = size - 0.35 * step.length();
                if size > 0.0 && best.is_none_or(|b| score > b.0) {
                    best = Some((score, size, p));
                }
            }
        }
        let Some((_, size, found)) = best else { break };
        way = (way * 0.7 + (found - at) * 0.3).clamp_length_max(cell);
        at = found;
        radius = (size * cell).clamp(height * 0.02, height * 0.045);
        line.push(Vec3::new(at.x, y, at.y));
        y += cell;
    }
    // A sole with nothing to speak of above it is a stone or the hem of a cloak.
    (line.len() as f32 * cell > height * 0.12).then_some(Leg { line, sole })
}

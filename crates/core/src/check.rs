use std::ops::RangeInclusive;

use glam::DVec3;

use crate::clip::Clip;
use crate::rig::{Bone, Rig, Side};
use crate::solve::{Frame, Motion};

/// One measured requirement, with the place where it is worst.
#[derive(Debug, Clone, PartialEq)]
pub struct Check {
    /// What is wrong when the value is over the limit.
    pub what: String,
    pub frames: RangeInclusive<usize>,
    pub value: f64,
    pub limit: f64,
}

#[derive(Debug, Clone)]
pub struct Report {
    pub checks: Vec<Check>,
    /// Fastest moment of the weapon tip: frame and speed in units per second.
    pub fastest: Option<(usize, f64)>,
    /// Frames in which each foot is on the ground.
    pub contacts: Vec<(Side, Vec<bool>)>,
}

impl Check {
    pub fn passed(&self) -> bool {
        self.value <= self.limit
    }
}

impl Report {
    pub fn issues(&self) -> impl Iterator<Item = &Check> {
        self.checks.iter().filter(|c| !c.passed())
    }

    pub fn passed(&self) -> bool {
        self.issues().next().is_none()
    }

    /// How much of the allowed limits is used up, for ranking variants.
    pub fn strain(&self) -> f64 {
        self.checks.iter().map(|c| c.value / c.limit.max(1e-9)).map(|x| if x > 1.0 { 10.0 * x } else { x }).sum()
    }
}

/// How high the ball of the foot may be and still count as standing.
const CONTACT_HEIGHT: f64 = 0.012;

pub fn check(clip: &Clip, rig: &Rig, motion: &Motion) -> Report {
    let frames = &motion.frames;
    let require = &clip.require;
    let mut checks = Vec::new();

    let mut contacts = Vec::new();
    for side in Side::BOTH {
        let toes = Bone::Toes(side);
        let on: Vec<bool> =
            frames.iter().map(|f| f.bones[&toes].position.z < rig.joints[&toes].z + CONTACT_HEIGHT).collect();
        foot_slide(clip, side, frames, &on, &mut checks);

        let limit = require.max_reach_miss.unwrap_or(0.03);
        let missed: Vec<f64> = frames.iter().map(|f| f.foot_missed_by[&side]).collect();
        worst(&missed, limit, format!("foot_{} target is out of reach", side.suffix()), &mut checks);
        contacts.push((side, on));
    }

    let limit = require.max_below_ground.unwrap_or(0.02);
    for bone in Bone::all() {
        let Some(points) = rig.surface.get(&bone) else { continue };
        let depth: Vec<f64> = frames.iter().map(|f| depth(f, bone, rig.joints[&bone], points)).collect();
        worst(&depth, limit, format!("{} is below the ground", bone.name()), &mut checks);
    }
    if rig.weapon.is_some() {
        let hand = Bone::Hand(Side::Right);
        let depth: Vec<f64> = frames.iter().map(|f| depth(f, hand, rig.joints[&hand], &rig.weapon_surface)).collect();
        worst(&depth, limit, "weapon is below the ground".into(), &mut checks);
    }

    let limit = require.max_limb_turn.unwrap_or(150.0);
    for bone in Bone::all() {
        let turns: Vec<f64> = std::iter::once(0.0)
            .chain(frames.windows(2).map(|w| {
                let step = w[0].bones[&bone].turn.transpose() * w[1].bones[&bone].turn;
                let trace = step.x_axis.x + step.y_axis.y + step.z_axis.z;
                ((trace - 1.0) / 2.0).clamp(-1.0, 1.0).acos().to_degrees()
            }))
            .collect();
        worst(&turns, limit, format!("{} snaps round in one frame", bone.name()), &mut checks);
    }

    let speeds: Vec<f64> =
        frames.windows(2).filter_map(|w| Some(w[0].weapon_tip?.distance(w[1].weapon_tip?) * clip.fps)).collect();
    let fastest = (0..speeds.len()).max_by(|a, b| speeds[*a].total_cmp(&speeds[*b])).map(|i| (i + 1, speeds[i]));
    if let (Some(wanted), Some((frame, _))) = (require.hit_frame, fastest) {
        let off = frame.abs_diff(wanted);
        checks.push(Check {
            what: format!("the strike is at frame {frame}, not {wanted}"),
            frames: frame..=frame,
            value: off as f64,
            limit: 1.0,
        });
    }
    Report { checks, fastest, contacts }
}

fn depth(frame: &Frame, bone: Bone, rest: DVec3, points: &[DVec3]) -> f64 {
    let placed = &frame.bones[&bone];
    // Only the height matters, so turn the vertical axis into the bone's rest space.
    let up = placed.turn.transpose() * DVec3::Z;
    let lowest = points.iter().map(|p| up.dot(*p - rest)).fold(f64::INFINITY, f64::min);
    (-(placed.position.z + lowest)).max(0.0)
}

/// Records the worst frame, or the whole span around it that is over the limit.
fn worst(values: &[f64], limit: f64, what: String, checks: &mut Vec<Check>) {
    let Some(peak) = (0..values.len()).max_by(|a, b| values[*a].total_cmp(&values[*b])) else { return };
    let start = (0..peak).rev().take_while(|i| values[*i] > limit).last().unwrap_or(peak);
    let end = (peak..values.len()).take_while(|i| values[*i] > limit).last().unwrap_or(peak);
    checks.push(Check { what, frames: start..=end, value: values[peak], limit });
}

/// Measures every stretch of contact separately and records the worst. When the character runs in
/// place the ground moves, so only uneven foot speed counts as sliding.
fn foot_slide(clip: &Clip, side: Side, frames: &[Frame], on: &[bool], checks: &mut Vec<Check>) {
    let limit = clip.require.max_foot_slide.unwrap_or(0.03);
    let toes = Bone::Toes(side);
    let mut worst: Option<Check> = None;
    let mut start = 0;
    while start < on.len() {
        if !on[start] {
            start += 1;
            continue;
        }
        let end = (start..on.len()).take_while(|i| on[*i]).last().unwrap_or(start);
        let steps: Vec<DVec3> = frames[start..=end]
            .windows(2)
            .map(|w| (w[1].bones[&toes].position - w[0].bones[&toes].position) * DVec3::new(1.0, 1.0, 0.0))
            .collect();
        let ground = if clip.in_place && !steps.is_empty() {
            steps.iter().sum::<DVec3>() / steps.len() as f64
        } else {
            DVec3::ZERO
        };
        let slide: f64 = steps.iter().map(|s| (*s - ground).length()).sum();
        if worst.as_ref().is_none_or(|w| slide > w.value) {
            worst = Some(Check {
                what: format!("foot_{} slides on the ground", side.suffix()),
                frames: start..=end,
                value: slide,
                limit,
            });
        }
        start = end + 1;
    }
    checks.extend(worst);
}

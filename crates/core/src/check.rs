use std::ops::RangeInclusive;

use glam::DVec3;

use crate::clip::Clip;
use crate::detail;
use crate::object::{self, Fault};
use crate::rig::{Bone, Foot, Rig, RigBone, Side};
use crate::solve::{Frame, Motion};

/// Which requirement a measurement belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Hit,
    Force,
    Slide,
    Reach,
    Ground,
    Turn,
    Fingers,
    Face,
    Cloth,
    Limit,
    Through,
    /// Clothes and other thin things over the body.
    Pieces,
}

impl Kind {
    pub const ALL: [Kind; 12] = [
        Kind::Hit,
        Kind::Force,
        Kind::Slide,
        Kind::Ground,
        Kind::Turn,
        Kind::Reach,
        Kind::Fingers,
        Kind::Face,
        Kind::Cloth,
        Kind::Pieces,
        Kind::Limit,
        Kind::Through,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Hit => "hit",
            Kind::Force => "force",
            Kind::Slide => "slide",
            Kind::Reach => "reach",
            Kind::Ground => "ground",
            Kind::Turn => "turn",
            Kind::Fingers => "fingers",
            Kind::Face => "face",
            Kind::Cloth => "cloth",
            Kind::Limit => "limit",
            Kind::Through => "through",
            Kind::Pieces => "pieces",
        }
    }
}

/// One measured requirement, with the place where it is worst.
#[derive(Debug, Clone, PartialEq)]
pub struct Check {
    pub kind: Kind,
    /// What is wrong when the value is over the limit.
    pub what: String,
    pub frames: RangeInclusive<usize>,
    pub value: f64,
    pub limit: f64,
    /// For a piece over the body: what is wrong with it in the worst frame, and which frame that is.
    pub damage: Option<(usize, crate::shell::Damage)>,
}

#[derive(Debug, Clone)]
pub struct Report {
    pub checks: Vec<Check>,
    /// Fastest moment of the striking part: frame and speed in units per second.
    pub fastest: Option<(usize, f64)>,
    /// Frames in which each foot is on the ground, in the order of `Rig::feet`.
    pub contacts: Vec<Vec<bool>>,
    /// Least and most degrees by which the knee of each foot is bent while it stands. Only for people.
    pub knees: Vec<Option<(f64, f64)>>,
    /// Hair, sleeves and the like: name, how far the tip swings, and how long the part is.
    pub swings: Vec<(String, f64, f64)>,
    /// Those of them that go into the body: name, frame where it is worst, which bone's skin, how deep.
    pub sinks: Vec<(String, usize, String, f64)>,
}

impl Check {
    pub fn passed(&self) -> bool {
        self.value <= self.limit
    }

    /// Whether going over the limit fails the clip. How the skin lies under clothes is only told:
    /// no clip can mend it.
    pub fn counts(&self) -> bool {
        self.kind != Kind::Pieces
    }
}

impl Report {
    /// What fails the clip.
    pub fn issues(&self) -> impl Iterator<Item = &Check> {
        self.checks.iter().filter(|c| !c.passed() && c.counts())
    }

    /// What is wrong and does not fail it.
    pub fn warnings(&self) -> impl Iterator<Item = &Check> {
        self.checks.iter().filter(|c| !c.passed() && !c.counts())
    }

    pub fn passed(&self) -> bool {
        self.issues().next().is_none()
    }

    /// The measurement of this kind that is closest to its limit, or furthest over it.
    pub fn worst(&self, kind: Kind) -> Option<&Check> {
        let share = |c: &Check| c.value / c.limit.max(1e-9);
        self.checks.iter().filter(|c| c.kind == kind).max_by(|a, b| share(a).total_cmp(&share(b)))
    }

    /// How much of the allowed limits is used up, for ranking variants.
    pub fn strain(&self) -> f64 {
        let shares = self.checks.iter().filter(|c| c.counts()).map(|c| c.value / c.limit.max(1e-9));
        shares.map(|x| if x > 1.0 { 10.0 * x } else { x }).sum()
    }
}

/// How high the ball of the knight's foot may be and still count as standing.
const CONTACT_HEIGHT: f64 = 0.012;

pub fn check(clip: &Clip, rig: &Rig, motion: &Motion) -> Report {
    let frames = &motion.frames;
    let require = &clip.require;
    let mut checks = Vec::new();

    let mut contacts = Vec::new();
    for (i, foot) in rig.feet.iter().enumerate() {
        let on: Vec<bool> =
            frames.iter().map(|f| rig.sole(foot, f).z < foot.sole.z + CONTACT_HEIGHT * rig.scale).collect();
        foot_slide(clip, rig, foot, frames, &on, &mut checks);

        let limit = require.max_reach_miss.unwrap_or(0.03 * rig.scale);
        let missed: Vec<f64> = frames.iter().map(|f| f.foot_missed_by[i]).collect();
        worst(Kind::Reach, &missed, limit, format!("{} target is out of reach", foot.name), &mut checks);
        contacts.push(on);
    }

    // An object may hang, be held or go under the ground, so only the clip can say that it must not.
    let on_ground = rig.object.is_none() || require.max_below_ground.is_some();
    let limit = require.max_below_ground.unwrap_or(0.02 * rig.scale);
    for RigBone { bone, name, .. } in rig.bones.iter().filter(|_| on_ground) {
        let Some(points) = rig.surface.get(bone) else { continue };
        let depth: Vec<f64> = frames.iter().map(|f| depth(f, *bone, rig.joints[bone], points)).collect();
        worst(Kind::Ground, &depth, limit, format!("{name} is below the ground"), &mut checks);
    }
    if rig.weapon.is_some() {
        let hand = Bone::Hand(Side::Right);
        let depth: Vec<f64> = frames.iter().map(|f| depth(f, hand, rig.joints[&hand], &rig.weapon_surface)).collect();
        worst(Kind::Ground, &depth, limit, "weapon is below the ground".into(), &mut checks);
    }

    let limit = require.max_limb_turn.unwrap_or(150.0);
    for RigBone { bone, name, .. } in rig.bones.iter().filter(|_| rig.object.is_none()) {
        let turns: Vec<f64> = std::iter::once(0.0)
            .chain(frames.windows(2).map(|w| {
                let step = w[0].bones[bone].turn.transpose() * w[1].bones[bone].turn;
                let trace = step.x_axis.x + step.y_axis.y + step.z_axis.z;
                ((trace - 1.0) / 2.0).clamp(-1.0, 1.0).acos().to_degrees()
            }))
            .collect();
        worst(Kind::Turn, &turns, limit, format!("{name} snaps round in one frame"), &mut checks);
    }

    detail::check(clip, rig, frames, &mut checks);
    crate::shell::check(clip, rig, frames, &mut checks);
    for fault in object::faults(clip, rig, frames) {
        match fault {
            Fault::Limit(what, over) => worst(Kind::Limit, &over, 0.0, what, &mut checks),
            Fault::Turn(what, step) => worst(Kind::Turn, &step, limit, what, &mut checks),
            Fault::Through(what, depth) => {
                worst(Kind::Through, &depth, require.max_overlap.unwrap_or(0.02 * rig.scale), what, &mut checks);
            }
        }
    }

    let speeds = strike_speeds(clip, rig, motion);
    let fastest = (0..speeds.len()).max_by(|a, b| speeds[*a].total_cmp(&speeds[*b])).map(|i| (i + 1, speeds[i]));
    if let (Some(wanted), Some((frame, _))) = (require.hit_frame, fastest) {
        // A piston hits at full reach, where it is no longer at its fastest.
        let last = if rig.object.is_some() { full_reach(&strike_path(clip, rig, motion), frame) } else { frame };
        let off = wanted.abs_diff(wanted.clamp(frame, last));
        checks.push(Check {
            kind: Kind::Hit,
            what: format!("the strike is at frame {frame}, not {wanted}"),
            frames: frame..=frame,
            value: off as f64,
            limit: 1.0,
            damage: None,
        });
        if let Some((other, speed)) = rival(&speeds, frame - 1) {
            checks.push(Check {
                kind: Kind::Force,
                what: format!("the strike is weak: {} moves almost as fast at frame {}", clip.striker(), other + 1),
                frames: other + 1..=other + 1,
                value: speed / speeds[frame - 1].max(1e-9),
                limit: require.max_rival_speed.unwrap_or(0.85),
                damage: None,
            });
        }
    }
    let knees = if rig.plan.is_none() && rig.object.is_none() { knees(frames, &contacts) } else { Vec::new() };
    let swing = |c: &detail::cloth::Cloth| c.swing(rig, frames).map(|(far, long)| (c.name.clone(), far, long));
    let swings = rig.details.cloth.iter().filter_map(swing).collect();
    let sinks = |c: &detail::cloth::Cloth| c.sinks(rig, frames).map(|(f, bone, far)| (c.name.clone(), f, bone, far));
    let sinks = rig.details.cloth.iter().filter_map(sinks).collect();
    Report { checks, fastest, contacts, knees, swings, sinks }
}

/// A stance with bent knees is no fault, but on the small pictures it is easily missed.
fn knees(frames: &[Frame], contacts: &[Vec<bool>]) -> Vec<Option<(f64, f64)>> {
    let bend = |frame: &Frame, side: Side| {
        let at = |bone: Bone| frame.bones[&bone].position;
        let knee = at(Bone::LowerLeg(side));
        (knee - at(Bone::UpperLeg(side))).angle_between(at(Bone::Foot(side)) - knee).to_degrees()
    };
    let of_side = |(side, on): (Side, &Vec<bool>)| {
        let bends = frames.iter().zip(on).filter(|(_, on)| **on).map(|(f, _)| bend(f, side));
        bends.fold(None, |all: Option<(f64, f64)>, b| all.map_or(Some((b, b)), |(l, h)| Some((l.min(b), h.max(b)))))
    };
    Side::BOTH.into_iter().zip(contacts).map(of_side).collect()
}

/// Where the striking part is in every frame. Empty when the clip strikes with a weapon and there is none.
pub fn strike_path(clip: &Clip, rig: &Rig, motion: &Motion) -> Vec<DVec3> {
    if let Some(piece) = rig.object.as_ref().and_then(|o| o.piece(clip.striker())) {
        // The pivot of a hammer stays where it is while its head strikes.
        let bone = piece.bones[0];
        let tip = |f: &Frame| f.bones[&bone].carry(piece.tip - rig.joints[&bone]);
        return motion.frames.iter().map(tip).collect();
    }
    let bone = rig.find(clip.striker());
    motion.frames.iter().filter_map(|f| bone.map_or(f.weapon_tip, |b| Some(f.bones[&b].position))).collect()
}

/// Where the movement that is fastest just before `frame` ends: it turns back or nearly stops.
fn full_reach(path: &[DVec3], frame: usize) -> usize {
    let step = |f: usize| path[f] - path[f - 1];
    let still = 0.1 * step(frame).length();
    if still == 0.0 {
        return frame;
    }
    (frame..path.len() - 1)
        .find(|f| step(f + 1).length() < still || step(f + 1).dot(step(*f)) < 0.0)
        .unwrap_or(path.len() - 1)
}

/// Units per second between each frame and the next.
pub fn strike_speeds(clip: &Clip, rig: &Rig, motion: &Motion) -> Vec<f64> {
    strike_path(clip, rig, motion).windows(2).map(|w| w[0].distance(w[1]) * clip.fps).collect()
}

/// The fastest moment that belongs to another movement than the peak: speed must drop to half in between.
fn rival(speeds: &[f64], peak: usize) -> Option<(usize, f64)> {
    let slow = |i: &usize| speeds[*i] < speeds[peak] / 2.0;
    let before = (0..peak).rev().find(slow).map_or(0..0, |i| 0..i);
    let after = (peak..speeds.len()).find(slow).map_or(0..0, |i| i..speeds.len());
    before.chain(after).max_by(|a, b| speeds[*a].total_cmp(&speeds[*b])).map(|i| (i, speeds[i]))
}

fn depth(frame: &Frame, bone: Bone, rest: DVec3, points: &[DVec3]) -> f64 {
    let placed = &frame.bones[&bone];
    // Only the height matters, so turn the vertical axis into the bone's rest space.
    let up = placed.turn.transpose() * DVec3::Z;
    let lowest = points.iter().map(|p| up.dot(*p - rest) * placed.size).fold(f64::INFINITY, f64::min);
    (-(placed.position.z + lowest)).max(0.0)
}

/// Records the worst frame, or the whole span around it that is over the limit.
pub(crate) fn worst(kind: Kind, values: &[f64], limit: f64, what: String, checks: &mut Vec<Check>) {
    let Some(peak) = (0..values.len()).max_by(|a, b| values[*a].total_cmp(&values[*b])) else { return };
    let start = (0..peak).rev().take_while(|i| values[*i] > limit).last().unwrap_or(peak);
    let end = (peak..values.len()).take_while(|i| values[*i] > limit).last().unwrap_or(peak);
    checks.push(Check { kind, what, frames: start..=end, value: values[peak], limit, damage: None });
}

/// Measures every stretch of contact separately and records the worst. When the character runs in
/// place the ground moves, so only uneven foot speed counts as sliding.
fn foot_slide(clip: &Clip, rig: &Rig, foot: &Foot, frames: &[Frame], on: &[bool], checks: &mut Vec<Check>) {
    let limit = clip.require.max_foot_slide.unwrap_or(0.03 * rig.scale);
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
            .map(|w| (rig.sole(foot, &w[1]) - rig.sole(foot, &w[0])) * DVec3::new(1.0, 1.0, 0.0))
            .collect();
        let ground = if clip.in_place && !steps.is_empty() {
            steps.iter().sum::<DVec3>() / steps.len() as f64
        } else {
            DVec3::ZERO
        };
        // A foot that turns on its heel or on its ball does not slide, so the stiller of the two counts.
        let slide: f64 = steps
            .iter()
            .zip(frames[start..=end].windows(2))
            .map(|(step, w)| {
                let ball = (*step - ground).length();
                let Bone::Toes(side) = foot.bone else { return ball };
                let heel = w[1].bones[&Bone::Foot(side)].position - w[0].bones[&Bone::Foot(side)].position;
                ball.min((heel * DVec3::new(1.0, 1.0, 0.0) - ground).length())
            })
            .sum();
        if worst.as_ref().is_none_or(|w| slide > w.value) {
            worst = Some(Check {
                kind: Kind::Slide,
                what: format!("{} slides on the ground", foot.name),
                frames: start..=end,
                value: slide,
                limit,
                damage: None,
            });
        }
        start = end + 1;
    }
    checks.extend(worst);
}

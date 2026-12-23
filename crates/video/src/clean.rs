//! Turns the raw output of a motion model into a recording that a game can use: no repeated frames,
//! no trembling, a level floor and feet that stay where they stand.
//!
//! Space is that of the recording: +Y is up, +Z is forward, metres.

use std::ops::Range;

use aviato_core::Recording;
use glam::{DMat3, DQuat, DVec3};

#[derive(Debug, Clone, Copy)]
pub struct Options {
    /// How many times slower than real life the video plays.
    pub slowed: f64,
    /// Whether to trust the legs. `None` decides by how often they are in the picture.
    pub whole_body: Option<bool>,
    /// Degrees to turn the person to the left, after they were turned to face forward.
    pub turn: f64,
}

/// Models cut or stretch every video to this rate.
const RATE: f64 = 30.0;
/// Share of the frames in which the legs must be seen to be trusted.
const LEGS: f64 = 0.6;
/// Frames before and after a contact in which the foot moves to and from its fixed place.
const EASE: usize = 4;

/// Returns whether the legs can be used.
pub fn clean(recording: &mut Recording, options: &Options) -> bool {
    unrepeat(recording);
    let whole = options.whole_body.unwrap_or(recording.legs_seen >= LEGS);
    smooth(recording, options.slowed);
    let ends = recording.positions.len().min(5);
    let head = recording.index("head");
    face_forward(recording, head, ends, options.turn);
    if whole {
        let spans = contacts(recording, options.slowed);
        level(recording, &spans);
        stop_drift(recording, &spans);
        plant(recording, &spans);
    }
    let start = if whole {
        (place(recording, 0, "toes_r") + place(recording, 0, "toes_l")
            - rest(recording, "toes_r")
            - rest(recording, "toes_l"))
            / 2.0
    } else {
        place(recording, 0, "hips") - rest(recording, "hips")
    };
    let start = start * DVec3::new(1.0, 0.0, 1.0);
    recording.positions.iter_mut().flatten().for_each(|p| *p = (DVec3::from_array(*p) - start).to_array());
    whole
}

fn place(recording: &Recording, frame: usize, bone: &str) -> DVec3 {
    DVec3::from_array(recording.positions[frame][recording.index(bone)])
}

fn rest(recording: &Recording, bone: &str) -> DVec3 {
    DVec3::from_array(recording.rest[recording.index(bone)])
}

/// A 25 fps video reaches the model as 30 fps with every fifth picture shown twice, so the motion
/// stops for a frame. Each picture is put back at its own time and the gaps are filled.
fn unrepeat(recording: &mut Recording) {
    let Some(fps) = recording.video.as_ref().map(|v| v.fps) else { return };
    if (recording.fps - RATE).abs() > 1e-6 || !(1.0..RATE - 0.5).contains(&fps) {
        return;
    }
    let count = recording.positions.len();
    let mut shown: Vec<(f64, Range<usize>)> = Vec::new();
    let mut picture = 0;
    for frame in 0..count {
        while ((picture + 1) as f64 * RATE / fps).round() as usize <= frame {
            picture += 1;
        }
        let at = picture as f64 * RATE / fps;
        match shown.last_mut() {
            Some((last, frames)) if *last == at => frames.end = frame + 1,
            _ => shown.push((at, frame..frame + 1)),
        }
    }
    let values = |frame: usize| values(recording, frame);
    let middles: Vec<(f64, Values)> = shown.into_iter().map(|(at, f)| (at, mix(f.map(|i| (values(i), 1.0))))).collect();
    let last = middles.len() - 1;
    let filled: Vec<Values> = (0..count)
        .map(|frame| {
            let at = frame as f64;
            let next = middles.partition_point(|m| m.0 <= at).clamp(1, last.max(1)).min(last);
            let before = next.saturating_sub(1);
            let gap = middles[next].0 - middles[before].0;
            let t = if gap > 0.0 { ((at - middles[before].0) / gap).clamp(0.0, 1.0) } else { 0.0 };
            // A curve through the neighbours keeps fast arcs round, where a straight line would cut them.
            let around = [before.saturating_sub(1), before, next, (next + 1).min(last)];
            let (t2, t3) = (t * t, t * t * t);
            let weights = [
                (-t3 + 2.0 * t2 - t) / 2.0,
                (3.0 * t3 - 5.0 * t2 + 2.0) / 2.0,
                (-3.0 * t3 + 4.0 * t2 + t) / 2.0,
                (t3 - t2) / 2.0,
            ];
            mix(around.into_iter().zip(weights).map(|(i, w)| (middles[i].1.clone(), w)))
        })
        .collect();
    for (frame, values) in filled.into_iter().enumerate() {
        recording.positions[frame] = values.positions.iter().map(|p| p.to_array()).collect();
        recording.turns[frame] = values.turns.iter().map(|q| q.normalize().to_array()).collect();
        for (contact, value) in recording.contacts.values_mut().zip(&values.contacts) {
            contact[frame] = value.clamp(0.0, 1.0);
        }
    }
}

#[derive(Clone)]
struct Values {
    positions: Vec<DVec3>,
    turns: Vec<DQuat>,
    contacts: Vec<f64>,
}

fn values(recording: &Recording, frame: usize) -> Values {
    Values {
        positions: recording.positions[frame].iter().map(|p| DVec3::from_array(*p)).collect(),
        turns: recording.turns[frame].iter().map(|q| DQuat::from_array(*q)).collect(),
        contacts: recording.contacts.values().map(|c| c[frame]).collect(),
    }
}

/// Weighted sum. The turns are not brought back to length 1.
fn mix(parts: impl Iterator<Item = (Values, f64)>) -> Values {
    let mut parts = parts.peekable();
    let first = parts.peek().expect("there is always a frame").0.clone();
    let mut sum = Values {
        positions: vec![DVec3::ZERO; first.positions.len()],
        turns: vec![DQuat::from_xyzw(0.0, 0.0, 0.0, 0.0); first.turns.len()],
        contacts: vec![0.0; first.contacts.len()],
    };
    let mut total = 0.0;
    for (values, weight) in parts {
        total += weight;
        sum.positions.iter_mut().zip(values.positions).for_each(|(s, p)| *s += p * weight);
        sum.contacts.iter_mut().zip(values.contacts).for_each(|(s, c)| *s += c * weight);
        for ((s, q), near) in sum.turns.iter_mut().zip(values.turns).zip(&first.turns) {
            *s += same_half(q, *near) * weight;
        }
    }
    sum.positions.iter_mut().for_each(|p| *p /= total);
    sum.contacts.iter_mut().for_each(|c| *c /= total);
    sum
}

/// `q` and `-q` are the same turn, but only one of them can be averaged with `near`.
fn same_half(q: DQuat, near: DQuat) -> DQuat {
    if q.dot(near) < 0.0 { -q } else { q }
}

/// Takes the trembling out of what is slow and leaves what is fast alone, so that a blow keeps its
/// speed and its reach.
fn smooth(recording: &mut Recording, slowed: f64) {
    const REACH: usize = 6;
    let count = recording.positions.len();
    let bell = |sigma: f64| -> Vec<f64> { (0..=REACH).map(|i| (-(i as f64 / sigma).powi(2) / 2.0).exp()).collect() };
    let (little, much) = (bell(1.0), bell(2.2));
    // Near an end the window shrinks evenly, or the ends would be pulled inwards.
    let window = |frame: usize| REACH.min(frame).min(count - 1 - frame);
    // Speeds of real life, whatever the speed of the video.
    let second = recording.fps * slowed;
    let share = |speed: &[f64], frame: usize, slow: f64, fast: f64| {
        let near = &speed[frame.saturating_sub(1)..(frame + 2).min(speed.len())];
        let top = near.iter().copied().fold(0.0, f64::max);
        let t = ((top - slow) / (fast - slow)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    for bone in 0..recording.bones.len() {
        let track: Vec<DVec3> = recording.positions.iter().map(|p| DVec3::from_array(p[bone])).collect();
        let blur = |weights: &[f64], frame: usize| {
            let reach = window(frame);
            let (mut sum, mut total) = (track[frame] * weights[0], weights[0]);
            for i in 1..=reach {
                sum += (track[frame - i] + track[frame + i]) * weights[i];
                total += 2.0 * weights[i];
            }
            sum / total
        };
        let calm: Vec<DVec3> = (0..count).map(|f| blur(&little, f)).collect();
        let speed = speeds(count, |a, b| calm[a].distance(calm[b]) * second);
        for (frame, raw) in track.iter().enumerate() {
            let keep = share(&speed, frame, 0.3, 1.5);
            recording.positions[frame][bone] = blur(&much, frame).lerp(*raw, keep).to_array();
        }

        let track: Vec<DQuat> = recording.turns.iter().map(|q| DQuat::from_array(q[bone]).normalize()).collect();
        let blur = |weights: &[f64], frame: usize| {
            let near = track[frame];
            let mut sum = near * weights[0];
            for i in 1..=window(frame) {
                sum += (same_half(track[frame - i], near) + same_half(track[frame + i], near)) * weights[i];
            }
            sum.normalize()
        };
        let calm: Vec<DQuat> = (0..count).map(|f| blur(&little, f)).collect();
        let speed = speeds(count, |a, b| calm[a].angle_between(same_half(calm[b], calm[a])).to_degrees() * second);
        for (frame, raw) in track.iter().enumerate() {
            let keep = share(&speed, frame, 40.0, 250.0);
            recording.turns[frame][bone] = blur(&much, frame).slerp(*raw, keep).to_array();
        }
    }
}

/// Speed at each frame, from the frames beside it.
fn speeds(count: usize, step: impl Fn(usize, usize) -> f64) -> Vec<f64> {
    (0..count)
        .map(|frame| {
            let (from, to) = (frame.saturating_sub(1), (frame + 1).min(count - 1));
            step(from, to) / (to - from).max(1) as f64
        })
        .collect()
}

/// Turns the whole take about the vertical axis. A fighter stands sideways but looks where they
/// strike, so the head shows what is forward.
fn face_forward(recording: &mut Recording, head: usize, frames: usize, more: f64) {
    let look: DVec3 = recording.turns[..frames].iter().map(|q| DQuat::from_array(q[head]) * DVec3::Z).sum();
    let away = if look.x.hypot(look.z) > 0.1 { look.x.atan2(look.z) } else { 0.0 };
    let turn = DQuat::from_rotation_y(more.to_radians() - away);
    for p in recording.positions.iter_mut().flatten() {
        *p = (turn * DVec3::from_array(*p)).to_array();
    }
    for q in recording.turns.iter_mut().flatten() {
        *q = (turn * DQuat::from_array(*q)).to_array();
    }
}

/// The sole of one foot, as the engine sees it: a ball and a heel on the ground at rest.
struct Sole {
    foot: usize,
    toes: usize,
    ball: DVec3,
    heel: DVec3,
}

impl Sole {
    fn of(recording: &Recording, side: &str) -> Self {
        let (foot, toes) = (recording.index(&format!("foot_{side}")), recording.index(&format!("toes_{side}")));
        let (ankle, tip) = (DVec3::from_array(recording.rest[foot]), DVec3::from_array(recording.rest[toes]));
        let ball = DVec3::new(tip.x - ankle.x, -ankle.y, tip.z - ankle.z);
        Self { foot, toes, ball, heel: DVec3::new(0.0, -ankle.y, -0.3 * ball.z) }
    }

    fn at(&self, recording: &Recording, frame: usize) -> [DVec3; 2] {
        let ankle = DVec3::from_array(recording.positions[frame][self.foot]);
        let turn = DMat3::from_quat(DQuat::from_array(recording.turns[frame][self.foot]).normalize());
        [ankle + turn * self.ball, ankle + turn * self.heel]
    }

    fn lowest(&self, recording: &Recording, frame: usize) -> f64 {
        let [ball, heel] = self.at(recording, frame);
        ball.y.min(heel.y)
    }

    /// Puts the toes back where the foot holds them.
    fn join(&self, recording: &mut Recording, frame: usize) {
        let ankle = DVec3::from_array(recording.positions[frame][self.foot]);
        let turn = DQuat::from_array(recording.turns[frame][self.foot]).normalize();
        let toes = DVec3::from_array(recording.rest[self.toes]) - DVec3::from_array(recording.rest[self.foot]);
        recording.positions[frame][self.toes] = (ankle + turn * toes).to_array();
    }

    fn shift(&self, recording: &mut Recording, frame: usize, by: DVec3) {
        for bone in [self.foot, self.toes] {
            let moved = DVec3::from_array(recording.positions[frame][bone]) + by;
            recording.positions[frame][bone] = moved.to_array();
        }
    }
}

const SIDES: [&str; 2] = ["r", "l"];

/// Stretches of frames in which each foot stands. The model says how sure it is, and a foot that
/// clearly moves is not standing whatever the model says.
fn contacts(recording: &mut Recording, slowed: f64) -> [Vec<Range<usize>>; 2] {
    let count = recording.positions.len();
    let second = recording.fps * slowed;
    SIDES.map(|side| {
        let name = format!("foot_{side}");
        let Some(sure) = recording.contacts.get(&name).cloned() else { return Vec::new() };
        let sole = Sole::of(recording, side);
        let track: Vec<[DVec3; 2]> = (0..count).map(|f| sole.at(recording, f)).collect();
        // A foot that rolls keeps its ball or its heel still.
        let speed =
            speeds(count, |a, b| (0..2).map(|i| track[a][i].distance(track[b][i])).fold(f64::MAX, f64::min) * second);
        let mut on = false;
        let mut stands: Vec<bool> = (0..count)
            .map(|f| {
                on = if on { sure[f] > 0.35 && speed[f] < 0.9 } else { sure[f] > 0.6 && speed[f] < 0.5 };
                on
            })
            .collect();
        for (value, longest) in [(false, 2), (true, 3)] {
            for run in runs(&stands, value) {
                if run.len() <= longest && run.start > 0 && run.end < count {
                    stands[run].fill(!value);
                }
            }
        }
        recording.contacts.insert(name, stands.iter().map(|s| f64::from(u8::from(*s))).collect());
        runs(&stands, true)
    })
}

fn runs(values: &[bool], wanted: bool) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = Vec::new();
    for (i, _) in values.iter().enumerate().filter(|(_, v)| **v == wanted) {
        match out.last_mut() {
            Some(run) if run.end == i => run.end += 1,
            _ => out.push(i..i + 1),
        }
    }
    out
}

/// Moves the whole body up or down so that standing feet are at the height of the ground. Models
/// slowly float away from it. Between contacts, as in a jump, the change is even.
fn level(recording: &mut Recording, spans: &[Vec<Range<usize>>; 2]) {
    let count = recording.positions.len();
    let soles = SIDES.map(|side| Sole::of(recording, side));
    let mut known: Vec<Option<f64>> = vec![None; count];
    for (f, known) in known.iter_mut().enumerate() {
        let on = soles.iter().zip(spans).filter(|(_, s)| s.iter().any(|r| r.contains(&f)));
        *known = on.map(|(sole, _)| sole.lowest(recording, f)).reduce(f64::min);
    }
    if known.iter().all(Option::is_none) {
        let lowest = (0..count).flat_map(|f| soles.iter().map(move |s| (f, s))).map(|(f, s)| s.lowest(recording, f));
        known[0] = lowest.reduce(f64::min);
    }
    let points: Vec<(usize, f64)> = known.iter().enumerate().filter_map(|(f, h)| Some((f, (*h)?))).collect();
    let floor: Vec<f64> = (0..count)
        .map(|f| {
            let next = points.partition_point(|p| p.0 < f);
            match (next.checked_sub(1).map(|i| points[i]), points.get(next)) {
                (Some(a), Some(b)) => a.1 + (b.1 - a.1) * (f - a.0) as f64 / (b.0 - a.0) as f64,
                (Some(a), None) => a.1,
                (None, Some(b)) => b.1,
                (None, None) => 0.0,
            }
        })
        .collect();
    // The floor itself drifts slowly. What is left of a quick change belongs to the feet.
    let reach = (recording.fps * 0.3).round() as usize;
    for f in 0..count {
        let around = f.saturating_sub(reach)..(f + reach + 1).min(count);
        let height = floor[around.clone()].iter().sum::<f64>() / around.len() as f64;
        recording.positions[f].iter_mut().for_each(|p| p[1] -= height);
    }
}

/// Moves the whole body against the common sliding of the feet that stand.
fn stop_drift(recording: &mut Recording, spans: &[Vec<Range<usize>>; 2]) {
    let count = recording.positions.len();
    let soles = SIDES.map(|side| Sole::of(recording, side));
    let mut shift = vec![DVec3::ZERO; count];
    for f in 1..count {
        let steps: Vec<DVec3> = soles
            .iter()
            .zip(spans)
            .filter(|(_, s)| s.iter().any(|r| r.contains(&f) && r.contains(&(f - 1))))
            .map(|(sole, _)| {
                let (before, now) = (sole.at(recording, f - 1), sole.at(recording, f));
                let step = |i: usize| (now[i] - before[i]) * DVec3::new(1.0, 0.0, 1.0);
                if step(0).length() <= step(1).length() { step(0) } else { step(1) }
            })
            .collect();
        let slid = steps.iter().sum::<DVec3>() / steps.len().max(1) as f64;
        shift[f] = shift[f - 1] - slid;
    }
    for (frame, by) in recording.positions.iter_mut().zip(shift) {
        frame.iter_mut().for_each(|p| *p = (DVec3::from_array(*p) + by).to_array());
    }
}

/// Holds each standing foot at one place on the ground, and lifts feet that are under it.
fn plant(recording: &mut Recording, spans: &[Vec<Range<usize>>; 2]) {
    let count = recording.positions.len();
    for (side, spans) in SIDES.into_iter().zip(spans) {
        let sole = Sole::of(recording, side);
        let mut shift: Vec<Option<DVec3>> = vec![None; count];
        for span in spans {
            let balls: Vec<DVec3> = span.clone().map(|f| sole.at(recording, f)[0]).collect();
            let stand = balls.iter().sum::<DVec3>() / balls.len() as f64;
            for (f, ball) in span.clone().zip(&balls) {
                shift[f] = Some(DVec3::new(stand.x - ball.x, -sole.lowest(recording, f), stand.z - ball.z));
            }
        }
        let eased: Vec<DVec3> = (0..count)
            .map(|f| {
                if let Some(by) = shift[f] {
                    return by;
                }
                let before = (1..=EASE).find_map(|i| Some((i, (*shift.get(f.checked_sub(i)?)?)?)));
                let after = (1..=EASE).find_map(|i| Some((i, (*shift.get(f + i)?)?)));
                let part = |(i, by): (usize, DVec3)| {
                    let t = 1.0 - i as f64 / (EASE + 1) as f64;
                    (by * (t * t * (3.0 - 2.0 * t)), 1.0 / i as f64)
                };
                let near: Vec<(DVec3, f64)> = before.into_iter().chain(after).map(part).collect();
                let total: f64 = near.iter().map(|n| n.1).sum();
                near.iter().map(|(by, weight)| *by * (weight / total)).sum()
            })
            .collect();
        for (f, by) in eased.into_iter().enumerate() {
            sole.shift(recording, f, by);
            let under = -sole.lowest(recording, f);
            if under > 0.0 {
                sole.shift(recording, f, DVec3::Y * under);
            }
            sole.join(recording, f);
        }
    }
}

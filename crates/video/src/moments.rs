//! Finds the blows in a recording and writes a clip that names them.

use std::fmt::Write;
use std::path::Path;

use aviato_core::Recording;
use glam::DVec3;

/// A short burst of one hand or foot.
#[derive(Debug, Clone, PartialEq)]
pub struct Strike {
    /// Engine name of what strikes, such as "hand_r".
    pub with: &'static str,
    /// Frames of the recording: where it starts, is fastest, and has stopped.
    pub start: usize,
    pub hit: usize,
    pub end: usize,
    /// Metres per second in real life.
    pub speed: f64,
}

const LIMBS: [&str; 4] = ["hand_r", "hand_l", "foot_r", "foot_l"];
/// A hand that is only being moved somewhere stays under this.
const FAST: f64 = 3.0;

/// The strikes in order of time. A slower burst beside a faster one is the limb coming back, or the
/// other arm helping.
pub fn strikes(recording: &Recording, slowed: f64, legs: bool) -> Vec<Strike> {
    let count = recording.positions.len();
    let hips = recording.index("hips");
    let at = |f: usize, bone: usize| DVec3::from_array(recording.positions[f][bone]);
    let mut found: Vec<Strike> = Vec::new();
    for with in LIMBS.into_iter().filter(|l| legs || l.starts_with("hand")) {
        let bone = recording.index(with);
        // As measured in the clip: the way from the frame before to this one.
        let speeds: Vec<f64> = (0..count)
            .map(|f| f.checked_sub(1).map_or(0.0, |b| at(b, bone).distance(at(f, bone)) * recording.fps * slowed))
            .collect();
        let away: Vec<f64> = (0..count).map(|f| at(f, bone).distance(at(f, hips))).collect();
        for hit in 1..count {
            let speed = speeds[hit];
            let highest = speed >= speeds[hit - 1] && speeds.get(hit + 1).is_none_or(|n| speed > *n);
            let still = |f: &usize| speeds[*f] < speed / 3.0;
            let start = (0..hit).rev().find(still).unwrap_or(0);
            let end = (hit + 1..count).find(still).unwrap_or(count - 1);
            // Outwards, or it is the way back.
            if speed > FAST && highest && away[end] > away[start] {
                found.push(Strike { with, start, hit, end, speed });
            }
        }
    }
    found.sort_by(|a, b| b.speed.total_cmp(&a.speed));
    let gap = (recording.fps * slowed * 0.12).round() as usize;
    let mut kept: Vec<Strike> = Vec::new();
    for strike in found {
        if kept.iter().all(|k| strike.end + gap < k.hit || strike.hit > k.end + gap) {
            kept.push(strike);
        }
    }
    let top = kept.first().map_or(0.0, |s| s.speed);
    kept.retain(|s| s.speed > top * 0.4);
    kept.sort_by_key(|s| s.hit);
    kept
}

/// Text of a clip that plays the whole recording at real speed.
pub fn clip(name: &str, recording_path: &Path, recording: &Recording, slowed: f64, legs: bool) -> String {
    const FPS: f64 = 30.0;
    let step = slowed * recording.fps / FPS;
    let last = ((recording.last() as f64 / step).floor() as usize).max(1);
    let frame = |f: usize| ((f as f64 / step).round() as usize).min(last);
    let strikes = strikes(recording, slowed, legs);

    let mut phases: Vec<(usize, String)> = vec![(0, "start".into())];
    let mut add = |at: usize, phase: String| {
        if at > phases[phases.len() - 1].0 {
            phases.push((at, phase));
        }
    };
    for (i, strike) in strikes.iter().enumerate() {
        let number = if strikes.len() > 1 { format!(" {}", i + 1) } else { String::new() };
        add(frame(strike.start), format!("wind-up{number}"));
        add(frame(strike.hit), format!("hit{number}"));
        add(frame(strike.end), format!("recover{number}"));
    }

    let mut out = String::new();
    // File names are written with "/" on every system.
    let path = recording_path.to_string_lossy().replace('\\', "/");
    let quoted = |text: &str| serde_json::to_string(text).expect("text can always be written");
    let _ = writeln!(out, "name = {}\nframes = {last}\nfps = {FPS}\n", quoted(name));
    if let [only] = strikes.as_slice()
        && phases.iter().any(|(at, phase)| phase == "hit" && *at == frame(only.hit))
    {
        let _ = writeln!(out, "[require]\nhit_frame = {}\nhit_with = \"{}\"\n", frame(only.hit), only.with);
    }
    let _ = writeln!(out, "[base]\nrecording = {}", quoted(&path));
    if slowed != 1.0 {
        let _ = writeln!(out, "speed = {slowed:?}");
    }
    if !legs {
        let _ = writeln!(
            out,
            "# The legs are not in the video, so they stand until keys move them.\n\
             skip = [\"hips\", \"foot_r\", \"foot_l\", \"foot_r_turn\", \"foot_l_turn\", \"knee_r\", \"knee_l\"]"
        );
    }
    for (at, phase) in phases {
        let _ = write!(out, "\n[[key]]\nframe = {at}\nphase = \"{phase}\"\n");
    }
    out
}

use rayon::prelude::*;

use crate::check::{Kind, Report, check};
use crate::clip::{Change, Clip, Value, component};
use crate::rig::{Bone, Rig};
use crate::solve::{Motion, solve};
use crate::{Error, Result};

pub struct Variant {
    /// The value used for each entry of `clip.vary`, in the same order.
    pub values: Vec<f64>,
    pub clip: Clip,
    pub motion: Motion,
    pub report: Report,
}

pub struct Search {
    /// Clearly different variants. The first is the one with the most room left
    /// in its measurements, which does not make it the liveliest.
    pub best: Vec<Variant>,
    pub tried: usize,
    /// How many variants broke each requirement, most common first.
    pub discarded: Vec<(String, usize)>,
    /// How many variants met every requirement.
    pub passed: usize,
}

/// Tries `count` variants and keeps up to `keep` that pass and differ visibly.
/// Measurements only throw out broken motion: which one looks best is for the
/// agent and the person to decide.
pub fn search(clip: &Clip, rig: &Rig, count: usize, keep: usize, seed: u64) -> Result<Search> {
    if clip.vary.is_empty() {
        return Err(Error::Invalid("the clip has no [[vary]] section, so there is nothing to try".into()));
    }
    let samples = spread(count, clip.vary.len(), seed);
    let mut variants: Vec<Variant> = samples
        .into_par_iter()
        .filter_map(|unit| {
            let values: Vec<f64> =
                clip.vary.iter().zip(unit).map(|(v, u)| v.range[0] + (v.range[1] - v.range[0]) * u).collect();
            // Moving keys past each other makes an invalid clip, which is no variant.
            let clip = apply(clip, &values).ok()?;
            let motion = solve(&clip, rig);
            let report = check(&clip, rig, &motion);
            Some(Variant { values, clip, motion, report })
        })
        .collect();
    let tried = variants.len();

    let mut discarded: Vec<(String, usize)> = Vec::new();
    for issue in variants.iter().flat_map(|v| v.report.issues()) {
        // The frames in these two differ per variant.
        let what = match issue.kind {
            Kind::Hit => "the strike is at the wrong frame",
            Kind::Force => "the strike is weak",
            _ => &issue.what,
        };
        match discarded.iter_mut().find(|(w, _)| w == what) {
            Some(entry) => entry.1 += 1,
            None => discarded.push((what.to_owned(), 1)),
        }
    }
    discarded.sort_by_key(|(_, n)| std::cmp::Reverse(*n));

    variants.retain(|v| v.report.passed());
    let passed = variants.len();
    variants.sort_by(|a, b| a.report.strain().total_cmp(&b.report.strain()));
    Ok(Search { best: distinct(variants, keep, rig), tried, discarded, passed })
}

/// Takes the first variant, then again and again the one least like those taken.
fn distinct(mut variants: Vec<Variant>, keep: usize, rig: &Rig) -> Vec<Variant> {
    if variants.is_empty() || keep == 0 {
        return Vec::new();
    }
    let height = rig.joints[&Bone::Head].z;
    let mut nearest = vec![f64::INFINITY; variants.len()];
    let mut taken = vec![0];
    while taken.len() < keep.min(variants.len()) {
        let latest = &variants[taken[taken.len() - 1]].motion;
        nearest.par_iter_mut().zip(&variants).for_each(|(n, v)| *n = n.min(difference(latest, &v.motion)));
        let Some(next) = (0..variants.len()).max_by(|a, b| nearest[*a].total_cmp(&nearest[*b])) else { break };
        if nearest[next] < height * 0.005 {
            break;
        }
        taken.push(next);
    }
    let order = taken;
    let mut out: Vec<Option<Variant>> = variants.drain(..).map(Some).collect();
    order.into_iter().filter_map(|i| out[i].take()).collect()
}

/// Mean distance between the same points of two motions.
pub fn difference(a: &Motion, b: &Motion) -> f64 {
    let mut sum = 0.0;
    let mut count = 0.0;
    for (a, b) in a.frames.iter().zip(&b.frames) {
        for (bone, placed) in &a.bones {
            sum += placed.position.distance(b.bones[bone].position);
            count += 1.0;
        }
        if let (Some(a), Some(b)) = (a.weapon_tip, b.weapon_tip) {
            sum += a.distance(b);
            count += 1.0;
        }
    }
    sum / count
}

pub fn apply(clip: &Clip, values: &[f64]) -> Result<Clip> {
    let mut out = clip.clone();
    for (vary, value) in clip.vary.iter().zip(values) {
        for (index, key) in clip.keys.iter().enumerate().filter(|(_, k)| vary.keys.contains(&k.frame)) {
            if vary.change == Change::Move {
                out.keys[index].frame += value.round();
                continue;
            }
            for path in &vary.channels {
                let (name, part) =
                    component(path).ok_or_else(|| Error::Invalid(format!("unknown channel part \"{path}\"")))?;
                let named = key.pose.as_ref().and_then(|p| clip.pose[p].get(name));
                let Some(mut numbers) = out.keys[index].set.get(name).or(named).map(Value::to_vec) else {
                    return Err(Error::Invalid(format!(
                        "vary \"{}\": the key at frame {} does not set {name}",
                        vary.name, key.frame
                    )));
                };
                let changed = if vary.change == Change::Scale { numbers[part] * value } else { numbers[part] + value };
                numbers[part] = (changed * 1e4).round() / 1e4;
                out.keys[index].set.insert(name.to_owned(), Value::Many(numbers));
            }
        }
    }
    // The values are final now, and the frames in [[vary]] may no longer match.
    out.vary.clear();
    out.validate()?;
    Ok(out)
}

/// Latin hypercube: every range is covered evenly, whatever the count.
fn spread(count: usize, dims: usize, seed: u64) -> Vec<Vec<f64>> {
    let mut state = seed;
    let mut random = move || {
        // SplitMix64.
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        (z ^ (z >> 31)) as f64 / u64::MAX as f64
    };
    let mut out = vec![vec![0.0; dims]; count];
    for d in 0..dims {
        let mut slots: Vec<usize> = (0..count).collect();
        for i in (1..count).rev() {
            slots.swap(i, ((random() * (i + 1) as f64) as usize).min(i));
        }
        for (sample, slot) in out.iter_mut().zip(slots) {
            sample[d] = (slot as f64 + random()) / count as f64;
        }
    }
    out
}

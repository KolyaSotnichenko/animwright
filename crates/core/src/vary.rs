use rayon::prelude::*;

use crate::check::{Kind, Report, check};
use crate::clip::{Change, Clip, Value, Vary};
use crate::rig::Rig;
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
    search_watched(clip, rig, count, keep, seed, &|| ())
}

/// The same, calling `tried` after each of the `count` tries, from any thread.
pub fn search_watched(
    clip: &Clip,
    rig: &Rig,
    count: usize,
    keep: usize,
    seed: u64,
    tried: &(dyn Fn() + Sync),
) -> Result<Search> {
    if clip.vary.is_empty() {
        return Err(Error::Invalid("the clip has no [[vary]] section, so there is nothing to try".into()));
    }
    let mut variants: Vec<Variant> = samples(&clip.vary, count, seed)
        .into_par_iter()
        .filter_map(|values| {
            // Moving keys past each other makes an invalid clip, which is no variant.
            let variant = apply(clip, rig, &values).ok().map(|clip| {
                let motion = solve(&clip, rig);
                let report = check(&clip, rig, &motion);
                Variant { values, clip, motion, report }
            });
            tried();
            variant
        })
        .collect();
    let tried = variants.len();

    // The frames in these two differ per variant.
    let discarded = tally(variants.iter().flat_map(|v| v.report.issues()).map(|issue| match issue.kind {
        Kind::Hit => "the strike is at the wrong frame",
        Kind::Force => "the strike is weak",
        _ => &issue.what,
    }));

    variants.retain(|v| v.report.passed());
    let passed = variants.len();
    variants.sort_by(|a, b| a.report.strain().total_cmp(&b.report.strain()));
    let best = distinct(variants, keep, rig.height * 0.005, |a, b| difference(&a.motion, &b.motion));
    Ok(Search { best, tried, discarded, passed })
}

/// Counts equal texts, the most common first.
pub fn tally<'a>(texts: impl Iterator<Item = &'a str>) -> Vec<(String, usize)> {
    let mut counted: Vec<(String, usize)> = Vec::new();
    for text in texts {
        match counted.iter_mut().find(|(t, _)| t == text) {
            Some(entry) => entry.1 += 1,
            None => counted.push((text.to_owned(), 1)),
        }
    }
    counted.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    counted
}

/// Takes the first variant, then again and again the one least like those taken, until the next
/// one differs by less than `least`.
pub fn distinct<T: Send + Sync>(
    mut variants: Vec<T>,
    keep: usize,
    least: f64,
    difference: impl Fn(&T, &T) -> f64 + Sync,
) -> Vec<T> {
    if variants.is_empty() || keep == 0 {
        return Vec::new();
    }
    let mut nearest = vec![f64::INFINITY; variants.len()];
    let mut taken = vec![0];
    while taken.len() < keep.min(variants.len()) {
        let latest = &variants[taken[taken.len() - 1]];
        nearest.par_iter_mut().zip(&variants).for_each(|(n, v)| *n = n.min(difference(latest, v)));
        let Some(next) = (0..variants.len()).max_by(|a, b| nearest[*a].total_cmp(&nearest[*b])) else { break };
        if nearest[next] < least {
            break;
        }
        taken.push(next);
    }
    let order = taken;
    let mut out: Vec<Option<T>> = variants.drain(..).map(Some).collect();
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

pub fn apply(clip: &Clip, rig: &Rig, values: &[f64]) -> Result<Clip> {
    let mut out = clip.clone();
    for (vary, value) in clip.vary.iter().zip(values) {
        for (index, key) in clip.keys.iter().enumerate().filter(|(_, k)| vary.keys.contains(&k.frame)) {
            if vary.change == Change::Move {
                out.keys[index].frame += value.round();
                continue;
            }
            for path in &vary.channels {
                let (name, part) =
                    rig.component(path).ok_or_else(|| Error::Invalid(format!("unknown channel part \"{path}\"")))?;
                let named = key.pose.as_ref().and_then(|p| clip.pose[p].get(name));
                let Some(mut numbers) = out.keys[index].set.get(name).or(named).map(Value::to_vec) else {
                    return Err(Error::Invalid(format!(
                        "vary \"{}\": the key at frame {} does not set {name}",
                        vary.name, key.frame
                    )));
                };
                numbers[part] = vary.changed(numbers[part], *value);
                out.keys[index].set.insert(name.to_owned(), Value::Many(numbers));
            }
        }
    }
    // The values are final now, and the frames in [[vary]] may no longer match.
    out.vary.clear();
    out.validate()?;
    Ok(out)
}

/// Values to try, one for each entry of `vary`, `count` times.
pub fn samples(vary: &[Vary], count: usize, seed: u64) -> Vec<Vec<f64>> {
    let scale = |(v, u): (&Vary, f64)| v.range[0] + (v.range[1] - v.range[0]) * u;
    spread(count, vary.len(), seed).into_iter().map(|unit| vary.iter().zip(unit).map(scale).collect()).collect()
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

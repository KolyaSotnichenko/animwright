//! Variants of a clip of a character made of parts. The search is the one that 3D clips have.

use animwright_core::clip::Change;
use animwright_core::vary::{distinct, samples, tally};
use anyhow::{Context, Result, bail};
use rayon::prelude::*;

use crate::parts::{Full, Puppet, PuppetClip, PuppetFrame, PuppetReport, Value, numbers};

pub struct PuppetVariant {
    /// The value used for each entry of `clip.vary`, in the same order.
    pub values: Vec<f64>,
    pub clip: PuppetClip,
    pub frames: Vec<PuppetFrame>,
    pub report: PuppetReport,
}

pub struct PuppetSearch {
    /// Clearly different variants, the calmest first.
    pub best: Vec<PuppetVariant>,
    pub tried: usize,
    /// How many variants broke each requirement, most common first.
    pub discarded: Vec<(String, usize)>,
    pub passed: usize,
}

/// Tells that a try is over, however it ended.
struct Done<'a>(&'a (dyn Fn() + Sync));

impl Drop for Done<'_> {
    fn drop(&mut self) {
        (self.0)();
    }
}

impl Puppet {
    /// Tries `count` variants and keeps up to `keep` that pass and differ visibly.
    pub fn search(&self, clip: &PuppetClip, count: usize, keep: usize, seed: u64) -> Result<PuppetSearch> {
        self.search_watched(clip, count, keep, seed, &|| ())
    }

    /// The same, calling `tried` after each of the `count` tries, from any thread.
    pub fn search_watched(
        &self,
        clip: &PuppetClip,
        count: usize,
        keep: usize,
        seed: u64,
        tried: &(dyn Fn() + Sync),
    ) -> Result<PuppetSearch> {
        if clip.vary.is_empty() {
            bail!("the clip has no [[vary]] section, so there is nothing to try");
        }
        let mut variants: Vec<PuppetVariant> = samples(&clip.vary, count, seed)
            .into_par_iter()
            .map(|values| {
                let _done = Done(tried);
                let clip = self.apply(clip, &values)?;
                // Moving keys past each other makes an invalid clip, which is no variant.
                if self.validate(&clip).is_err() {
                    return Ok(None);
                }
                let frames = self.solve(&clip);
                let report = self.check(&clip, &frames);
                Ok(Some(PuppetVariant { values, clip, frames, report }))
            })
            .filter_map(Result::transpose)
            .collect::<Result<_>>()?;
        let tried = variants.len();
        let issues = variants.iter().flat_map(|v| &v.report.checks).filter(|c| !c.passed);
        let discarded =
            tally(issues.map(|c| if c.kind == "hit" { "the strike is at the wrong frame" } else { c.what.as_str() }));
        variants.retain(|v| v.report.passed());
        let passed = variants.len();
        variants.sort_by(|a, b| a.report.strain().total_cmp(&b.report.strain()));
        let best = distinct(variants, keep, self.height * 0.005, |a, b| self.difference(&a.frames, &b.frames));
        Ok(PuppetSearch { best, tried, discarded, passed })
    }

    /// The clip with these values in place of its `[[vary]]`.
    fn apply(&self, clip: &PuppetClip, values: &[f64]) -> Result<PuppetClip> {
        let mut out = clip.clone();
        for (vary, value) in clip.vary.iter().zip(values) {
            for (index, key) in clip.keys.iter().enumerate().filter(|(_, k)| vary.keys.contains(&k.frame)) {
                if vary.change == Change::Move {
                    out.keys[index].frame += value.round();
                    continue;
                }
                for path in &vary.channels {
                    let (name, number) = self.component(path)?;
                    let named = key.pose.as_ref().and_then(|p| clip.pose[p].get(name));
                    let old = out.keys[index].set.get(name).or(named).cloned().with_context(|| {
                        format!("vary \"{}\": the key at frame {} does not set {name}", vary.name, key.frame)
                    })?;
                    let new = with(&old, number, vary.changed(numbers(Some(&old))[number], *value));
                    out.keys[index].set.insert(name.to_owned(), new);
                }
            }
        }
        // The values are final now, and the frames in [[vary]] may no longer match.
        out.vary.clear();
        Ok(out)
    }
}

/// The same value with one of its `numbers` replaced.
fn with(value: &Value, number: usize, new: f64) -> Value {
    let put = |mut pair: [f64; 2], first: usize| {
        pair[number - first] = new;
        pair
    };
    match value {
        Value::Turn(_) if number == 0 => Value::Turn(new),
        Value::Offset(offset) => Value::Offset(put(*offset, 1)),
        Value::Turn(turn) => with(&Value::Full(Full { turn: Some(*turn), ..Full::default() }), number, new),
        Value::Full(full) => {
            let mut full = full.clone();
            match number {
                0 => full.turn = Some(new),
                1 | 2 => full.moved = Some(put(full.moved.unwrap_or_default(), 1)),
                _ => full.scale = Some(put(full.scale.unwrap_or([1.0; 2]), 3)),
            }
            Value::Full(full)
        }
    }
}

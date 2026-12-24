use animwright_core::solve::Frame;
use animwright_core::{Clip, Motion, Rig, check};
use animwright_view::{Framing, Renderer};
use anyhow::Result;
use rayon::prelude::*;

use crate::atlas::{Atlas, Strip, fits};
use crate::settings::{Settings, begins, thin};

/// Draws a 3D clip as sprites.
pub fn bake(rig: &Rig, clip: &Clip, motion: &Motion, settings: &Settings) -> Result<Atlas> {
    settings.validate()?;
    let renderer = Renderer::new(rig)?;
    let phases = clip.keys.iter().filter(|k| k.phase.is_some()).map(|k| k.frame.round() as usize);
    let important: Vec<usize> = clip.require.hit_frame.into_iter().chain(phases).collect();
    let kept = thin(clip.frames, clip.looped, settings.frames, &important);
    let frames: Vec<&Frame> = kept.iter().map(|k| &motion.frames[k.0]).collect();

    let scale = settings.height() / rig.height;
    let jobs: Vec<_> = settings.directions.iter().flat_map(|d| frames.iter().map(move |f| (*d, *f))).collect();
    let reach = jobs
        .par_iter()
        .map(|(direction, frame)| renderer.reach(direction.turn(), settings.tilt, frame))
        .reduce(|| [0.0; 4], |a, b| std::array::from_fn(|i| a[i].max(b[i])));
    let (cell, pivot) = settings.cell(reach.map(|r| r * scale))?;
    fits(settings.directions.len(), frames.len(), cell)?;
    let mut drawn = jobs
        .par_iter()
        .map(|(direction, frame)| {
            let framing = Framing::sprite(direction.turn(), settings.tilt, scale, cell, pivot.map(f64::from));
            renderer.cutout(&framing, frame, cell, settings.pixel, None)
        })
        .collect::<Vec<_>>()
        .into_iter();
    let strips = settings
        .directions
        .iter()
        .map(|d| Strip { direction: Some(*d), frames: drawn.by_ref().take(frames.len()).collect() })
        .collect();
    let contacts = check(clip, rig, motion).contacts;
    let steps = rig.feet.iter().zip(&contacts).map(|(foot, on)| (foot.name.clone(), begins(on, &kept, clip.looped)));
    let atlas = Atlas {
        steps: steps.collect(),
        name: clip.name.clone(),
        strips,
        cell: [cell; 2],
        pivot,
        durations: kept.iter().map(|k| k.1 as f64 * 1000.0 / clip.fps).collect(),
        looped: clip.looped,
        hit: clip.require.hit_frame.and_then(|hit| kept.iter().position(|k| k.0 == hit)),
        pixels_per_unit: Some(scale),
        pixel: settings.pixel,
    };
    Ok(atlas.finish(settings.colors))
}

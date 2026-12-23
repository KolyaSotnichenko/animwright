use aviato_core::vary::Variant;
use aviato_core::{Bone, Clip, Motion, Report, Side};
use image::{GenericImage, Rgb, RgbImage};
use rayon::prelude::*;

use crate::paint::{Color, LETTER, block, line, text};
use crate::render::{Framing, Renderer, View};

const PAPER: Color = [24, 26, 29];
const INK: Color = [226, 229, 233];
const FAINT: Color = [150, 156, 164];
const PATH: Color = [255, 150, 30];
const BAD: Color = [255, 105, 90];
const GOOD: Color = [70, 190, 100];

/// Agents shrink pictures wider than about 1568 pixels, so eight cells stay under it.
const CELL: u32 = 188;
const GAP: u32 = 4;
const ROW_LABEL: u32 = 22;
const COLUMNS: usize = 8;

/// The sheet an agent looks at after a change: the whole motion from two sides,
/// the fastest moment frame by frame, the weapon speed and every problem found.
/// `before` is an earlier version, drawn as a blue shape behind.
pub fn overview(
    renderer: &Renderer,
    clip: &Clip,
    motion: &Motion,
    report: &Report,
    before: Option<&Motion>,
) -> RgbImage {
    let frames = key_moments(clip, report);
    let mut rows = vec![(View::Front, frames.clone()), (View::Side, frames)];
    if let Some((fastest, _)) = report.fastest.filter(|_| has_strike(clip, motion)) {
        let start = fastest.saturating_sub(5).min((clip.frames + 1).saturating_sub(COLUMNS));
        let close: Vec<usize> = (start..=clip.frames).take(COLUMNS).collect();
        rows.push((View::Front, close.clone()));
        rows.push((View::Side, close));
    }
    let issues: Vec<String> = report
        .issues()
        .map(|i| {
            format!("frames {}-{}: {} ({:.3}, limit {})", i.frames.start(), i.frames.end(), i.what, i.value, i.limit)
        })
        .collect();
    let width = 8 + rows.iter().map(|r| r.1.len() as u32).max().unwrap_or(1) * (CELL + GAP);
    let graph = if report.fastest.is_some() { 120 } else { 0 };
    let height = 34 + rows.len() as u32 * (ROW_LABEL + CELL + GAP) + graph + 14 + 22 * issues.len().max(1) as u32;
    let mut sheet = RgbImage::from_pixel(width, height, Rgb(PAPER));
    let mut title = format!("{}  {} frames at {} fps", clip.name, clip.frames, clip.fps);
    if before.is_some() {
        title.push_str("  blue = before");
    }
    text(&mut sheet, 8, 9, 2, INK, &title);

    let mut motions = vec![motion];
    motions.extend(before);
    let mut y = 34;
    for (index, (view, frames)) in rows.iter().enumerate() {
        let framing = renderer.framing(*view, &motions);
        let cells: Vec<RgbImage> =
            frames.par_iter().map(|f| cell(renderer, &framing, motion, report, before, *f, CELL)).collect();
        for (column, (frame, cell)) in frames.iter().zip(cells).enumerate() {
            let x = 8 + column as u32 * (CELL + GAP);
            let mut label = format!("{frame}");
            if let Some(phase) = clip.keys.iter().find(|k| k.frame == *frame as f64).and_then(|k| k.phase.as_ref()) {
                label.push_str(&format!(" {phase}"));
            }
            if column == 0 {
                label.push_str(&format!(" [{}{}]", view.name(), if index > 1 { ", every frame" } else { "" }));
            }
            let fastest = report.fastest.is_some_and(|f| f.0 == *frame);
            text(&mut sheet, x, y + 5, 1, if fastest { PATH } else { INK }, &shorten(&label, CELL / LETTER));
            place(&mut sheet, &cell, x, y + ROW_LABEL);
        }
        y += ROW_LABEL + CELL + GAP;
    }
    if graph > 0 {
        speed_graph(&mut sheet, clip, motion, report, y, graph);
        y += graph;
    }
    y += 6;
    if issues.is_empty() {
        text(&mut sheet, 8, y, 2, GOOD, "all checks passed");
    }
    for issue in issues {
        text(&mut sheet, 8, y, 2, BAD, &shorten(&issue, (width - 16) / (LETTER * 2)));
        y += 22;
    }
    sheet
}

/// One row per variant, so the agent can choose by eye.
pub fn variants(renderer: &Renderer, clip: &Clip, variants: &[Variant]) -> RgbImage {
    let view = View::ThreeQuarter;
    let motions: Vec<&Motion> = variants.iter().map(|v| &v.motion).collect();
    let framing = renderer.framing(view, &motions);
    let size = CELL;
    let columns = COLUMNS as u32;
    let row = ROW_LABEL + size + GAP;
    let mut sheet = RgbImage::from_pixel(8 + columns * (size + GAP), variants.len() as u32 * row, Rgb(PAPER));
    let rows: Vec<Vec<(usize, RgbImage)>> = variants
        .par_iter()
        .map(|v| {
            let frames = key_moments(&v.clip, &v.report);
            frames.par_iter().map(|f| (*f, cell(renderer, &framing, &v.motion, &v.report, None, *f, size))).collect()
        })
        .collect();
    for (i, (variant, cells)) in variants.iter().zip(rows).enumerate() {
        let y = i as u32 * row;
        let values: Vec<String> =
            clip.vary.iter().zip(&variant.values).map(|(v, x)| format!("{} {x:.2}", v.name)).collect();
        text(&mut sheet, 8, y + 7, 1, INK, &format!("#{}  {}", i + 1, values.join("  ")));
        for (column, (frame, mut cell)) in cells.into_iter().enumerate() {
            text(&mut cell, 4, 4, 1, PAPER, &frame.to_string());
            place(&mut sheet, &cell, 8 + column as u32 * (size + GAP), y + ROW_LABEL);
        }
    }
    sheet
}

fn cell(
    renderer: &Renderer,
    framing: &Framing,
    motion: &Motion,
    report: &Report,
    before: Option<&Motion>,
    frame: usize,
    size: u32,
) -> RgbImage {
    let ghost = before.and_then(|m| m.frames.get(frame.min(m.frames.len() - 1)));
    let mut image = renderer.draw(framing, &motion.frames[frame], ghost, size as usize);
    let at = |p| {
        let [x, y, _] = framing.project(p);
        [x * f64::from(size), y * f64::from(size)]
    };
    let tips: Vec<_> = motion.frames[frame.saturating_sub(5)..=frame].iter().filter_map(|f| f.weapon_tip).collect();
    for pair in tips.windows(2) {
        line(&mut image, at(pair[0]), at(pair[1]), 2, PATH);
    }
    // A foot that stands is underlined, which a small picture does not show.
    for (side, on) in &report.contacts {
        if on[frame] {
            let foot = at(motion.frames[frame].bones[&Bone::Toes(*side)].position);
            let color = if *side == Side::Right { GOOD } else { [40, 140, 210] };
            line(&mut image, [foot[0] - 7.0, foot[1] + 7.0], [foot[0] + 7.0, foot[1] + 7.0], 3, color);
        }
    }
    image
}

/// Up to eight frames: the ends, the fastest moment, the named phases, then keys,
/// then whatever leaves the smallest gaps.
fn key_moments(clip: &Clip, report: &Report) -> Vec<usize> {
    let last = clip.frames;
    let mut chosen = vec![0];
    if !clip.looped {
        chosen.push(last);
    }
    let mut wanted: Vec<usize> =
        report.fastest.map(|f| f.0).filter(|_| clip.require.hit_frame.is_some()).into_iter().collect();
    wanted.extend(clip.keys.iter().filter(|k| k.phase.is_some()).map(|k| k.frame.round() as usize));
    if !clip.looped {
        wanted.extend(clip.keys.iter().map(|k| k.frame.round() as usize));
    }
    for frame in wanted {
        if chosen.len() < COLUMNS && !chosen.contains(&frame) {
            chosen.push(frame);
        }
    }
    chosen.sort_unstable();
    while chosen.len() < COLUMNS.min(last + usize::from(!clip.looped)) {
        let end = if clip.looped { last } else { chosen[chosen.len() - 1] };
        let gap = |i: usize| chosen.get(i + 1).copied().unwrap_or(end) - chosen[i];
        let Some(widest) = (0..chosen.len()).rev().max_by_key(|i| gap(*i)).filter(|i| gap(*i) > 1) else { break };
        chosen.insert(widest + 1, chosen[widest] + gap(widest) / 2);
    }
    chosen
}

fn weapon_speeds(clip: &Clip, motion: &Motion) -> Vec<f64> {
    motion.frames.windows(2).filter_map(|w| Some(w[0].weapon_tip?.distance(w[1].weapon_tip?) * clip.fps)).collect()
}

/// A strike is a short burst: the peak is far above the usual speed.
fn has_strike(clip: &Clip, motion: &Motion) -> bool {
    let mut speeds = weapon_speeds(clip, motion);
    if clip.looped || speeds.len() < COLUMNS {
        return false;
    }
    speeds.sort_by(f64::total_cmp);
    speeds[speeds.len() - 1] > 4.0 * speeds[speeds.len() / 2].max(1e-6)
}

fn speed_graph(sheet: &mut RgbImage, clip: &Clip, motion: &Motion, report: &Report, y: u32, height: u32) {
    let speeds = weapon_speeds(clip, motion);
    let top = speeds.iter().copied().fold(1e-9, f64::max);
    let (left, right) = (8.0, f64::from(sheet.width()) - 12.0);
    let base = f64::from(y + height - 18);
    let tall = f64::from(height - 40);
    let x = |frame: usize| left + (right - left) * frame as f64 / clip.frames as f64;
    block(sheet, left as u32, base as u32, (right - left) as u32, 1, FAINT);
    for (i, pair) in speeds.windows(2).enumerate() {
        let from = [x(i + 1), base - pair[0] / top * tall];
        line(sheet, from, [x(i + 2), base - pair[1] / top * tall], 2, PATH);
    }
    let step = clip.frames.div_ceil(16).max(1);
    for frame in (0..=clip.frames).step_by(step) {
        text(sheet, (x(frame) as u32).min(sheet.width() - 20), base as u32 + 5, 1, FAINT, &frame.to_string());
    }
    if let Some((frame, speed)) = report.fastest {
        text(sheet, 8, y + 4, 1, INK, &format!("weapon tip speed, fastest at frame {frame}: {speed:.1} units/s"));
    }
}

fn shorten(text: &str, letters: u32) -> String {
    text.chars().take(letters as usize).collect()
}

fn place(sheet: &mut RgbImage, cell: &RgbImage, x: u32, y: u32) {
    sheet.copy_from(cell, x, y).expect("the sheet has room for every cell");
}

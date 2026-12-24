use animwright_core::check::{strike_path, strike_speeds};
use animwright_core::vary::Variant;
use animwright_core::{Bone, Clip, Motion, Report, Rig};
use image::{GenericImage, Rgb, RgbImage};
use rayon::prelude::*;

use crate::paint::{Color, LETTER, block, line, text};
use crate::render::{Framing, Renderer, View, Zoom};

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
/// the strike frame by frame, its speed and every problem found.
/// `before` is an earlier version, drawn as a blue shape behind.
pub fn overview(
    renderer: &Renderer,
    clip: &Clip,
    motion: &Motion,
    report: &Report,
    before: Option<&Motion>,
    side: View,
) -> RgbImage {
    let frames = key_moments(clip, report);
    let mut rows = vec![(View::Front, frames.clone()), (side, frames)];
    if let Some((fastest, _)) = report.fastest.filter(|_| has_strike(clip, renderer.rig, motion)) {
        let start = fastest.saturating_sub(5).min((clip.frames + 1).saturating_sub(COLUMNS));
        let close: Vec<usize> = (start..=clip.frames).take(COLUMNS).collect();
        rows.push((View::Front, close.clone()));
        rows.push((side, close));
    }
    let issues: Vec<String> = report
        .issues()
        .map(|i| {
            format!("frames {}-{}: {} ({:.3}, limit {:.3})", i.frames.start(), i.frames.end(), i.what, i.value, i.limit)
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
            frames.par_iter().map(|f| cell(renderer, &framing, clip, motion, report, before, *f, CELL)).collect();
        for (column, (frame, cell)) in frames.iter().zip(cells).enumerate() {
            let x = 8 + column as u32 * (CELL + GAP);
            let mut label = format!("{frame}");
            if let Some(phase) = clip.keys.iter().find(|k| k.frame == *frame as f64).and_then(|k| k.phase.as_ref()) {
                label.push_str(&format!(" {phase}"));
            }
            if column == 0 {
                label.push_str(&format!(" [{}{}]", view.name(), if index > 1 { ", all" } else { "" }));
            }
            let fastest = report.fastest.is_some_and(|f| f.0 == *frame);
            text(&mut sheet, x, y + 5, 1, if fastest { PATH } else { INK }, &shorten(&label, CELL / LETTER));
            place(&mut sheet, &cell, x, y + ROW_LABEL);
        }
        y += ROW_LABEL + CELL + GAP;
    }
    if graph > 0 {
        speed_graph(&mut sheet, clip, renderer.rig, motion, report, y, graph);
        y += graph;
    }
    y += 6;
    if issues.is_empty() && !report.checks.is_empty() {
        text(&mut sheet, 8, y, 2, GOOD, "all checks passed");
    }
    for issue in issues {
        text(&mut sheet, 8, y, 2, BAD, &shorten(&issue, (width - 16) / (LETTER * 2)));
        y += 22;
    }
    sheet
}

/// A few frames, twice as large, from the front and from one side.
pub fn closeup(
    renderer: &Renderer,
    clip: &Clip,
    motion: &Motion,
    report: &Report,
    before: Option<&Motion>,
    side: View,
    frames: &[usize],
) -> RgbImage {
    let size = CELL * 2;
    let columns = frames.len().clamp(1, COLUMNS / 2) as u32;
    let mut sheet = RgbImage::from_pixel(8 + columns * (size + GAP), 2 * (ROW_LABEL + size + GAP), Rgb(PAPER));
    let mut motions = vec![motion];
    motions.extend(before);
    for (row, view) in [View::Front, side].into_iter().enumerate() {
        let framing = renderer.framing(view, &motions);
        let y = row as u32 * (ROW_LABEL + size + GAP);
        for (column, frame) in frames.iter().take(columns as usize).enumerate() {
            let frame = (*frame).min(clip.frames);
            let x = 8 + column as u32 * (size + GAP);
            text(&mut sheet, x, y + 5, 1, INK, &format!("{frame} [{}]", view.name()));
            place(&mut sheet, &cell(renderer, &framing, clip, motion, report, before, frame, size), x, y + ROW_LABEL);
        }
    }
    sheet
}

/// Close pictures of a hand or the face, which move with it, or of the cloth from behind and one side.
/// Without `frames` it shows the moments at which that part has keys.
#[allow(clippy::too_many_arguments)]
pub fn zoomed(
    renderer: &Renderer,
    clip: &Clip,
    motion: &Motion,
    report: &Report,
    before: Option<&Motion>,
    side: View,
    zoom: Zoom,
    frames: &[usize],
) -> Result<RgbImage, String> {
    const LARGE: usize = COLUMNS / 2;
    // A hand without fingers has no palm to look at, but it can still be in the wrong place.
    let zoom = match zoom {
        Zoom::Hand(s) if !renderer.rig.details.hands.iter().any(|h| h.side == s) => Zoom::Around(Bone::Hand(s)),
        other => other,
    };
    // The view of a row and the picture that moves with the part, if it does.
    let views = |second: bool| match (zoom, second) {
        (Zoom::Cloth, false) => View::Back,
        (_, false) => View::Front,
        (_, true) => side,
    };
    let close = |frame: usize, second: bool| match zoom {
        Zoom::Around(bone) => renderer.around(bone, views(second), &motion.frames[frame]),
        _ => renderer.close(zoom, &motion.frames[frame], second),
    };
    if zoom != Zoom::Cloth && close(0, false).is_none() {
        return Err(format!("this character has no {} that can be shown", zoom.row()));
    }
    let count = if zoom == Zoom::Face { COLUMNS } else { LARGE };
    let frames: Vec<usize> = match frames {
        [] => part_moments(clip, renderer.rig, &zoom.row(), if zoom == Zoom::Cloth { COLUMNS } else { count }),
        some => some.iter().map(|f| (*f).min(clip.frames)).take(count).collect(),
    };
    // The face is shown from the front, and from one side as well when there is room for it.
    let rows: Vec<(bool, &[usize])> = match zoom {
        Zoom::Face if frames.len() > LARGE => frames.chunks(LARGE).map(|f| (false, f)).collect(),
        Zoom::Cloth => frames.chunks(LARGE).flat_map(|f| [(false, f), (true, f)]).collect(),
        _ => vec![(false, &frames), (true, &frames)],
    };
    let size = if zoom == Zoom::Cloth && rows.len() > 2 { CELL * 3 / 2 } else { CELL * 2 };
    let columns = rows.iter().map(|r| r.1.len()).max().unwrap_or(1) as u32;
    let mut sheet =
        RgbImage::from_pixel(8 + columns * (size + GAP), rows.len() as u32 * (ROW_LABEL + size + GAP), Rgb(PAPER));
    let mut motions = vec![motion];
    motions.extend(before);
    for (row, (second, frames)) in rows.iter().enumerate() {
        let y = row as u32 * (ROW_LABEL + size + GAP);
        let view = views(*second);
        let whole = renderer.framing(view, &motions);
        let name = match (zoom, second) {
            (Zoom::Cloth | Zoom::Around(_), _) => view.name(),
            (Zoom::Face, false) => "face",
            (Zoom::Face, true) => "face from its right",
            (Zoom::Hand(_), false) => "palm",
            (Zoom::Hand(_), true) => "thumb side",
        };
        let cells: Vec<RgbImage> = frames
            .par_iter()
            .map(|f| match close(*f, *second) {
                Some(framing) => {
                    let ghost = before.and_then(|m| m.frames.get(*f));
                    renderer.draw(&framing, &motion.frames[*f], ghost, size as usize)
                }
                None => cell(renderer, &whole, clip, motion, report, before, *f, size),
            })
            .collect();
        for (column, (frame, cell)) in frames.iter().zip(cells).enumerate() {
            let x = 8 + column as u32 * (size + GAP);
            text(&mut sheet, x, y + 5, 1, INK, &format!("{frame} [{name}]"));
            place(&mut sheet, &cell, x, y + ROW_LABEL);
        }
    }
    Ok(sheet)
}

/// Frames in which one part has keys, then whatever leaves the smallest gaps.
fn part_moments(clip: &Clip, rig: &Rig, row: &str, count: usize) -> Vec<usize> {
    let of_part = |name: &String| rig.channel(name).is_some_and(|c| c.row.as_deref() == Some(row));
    let mut chosen: Vec<usize> = clip
        .keys
        .iter()
        .filter(|k| {
            let pose = k.pose.as_ref().and_then(|p| clip.pose.get(p));
            k.set.keys().chain(pose.into_iter().flat_map(|p| p.keys())).any(of_part)
        })
        .map(|k| k.frame.round() as usize)
        .collect();
    if chosen.len() > count {
        chosen = (0..count).map(|i| chosen[i * (chosen.len() - 1) / (count - 1).max(1)]).collect();
    }
    for end in [0, clip.frames] {
        if chosen.len() < count && !chosen.contains(&end) {
            chosen.push(end);
        }
    }
    chosen.sort_unstable();
    while chosen.len() < count {
        let Some(widest) = (1..chosen.len()).max_by_key(|i| chosen[*i] - chosen[i - 1]) else { break };
        let gap = chosen[widest] - chosen[widest - 1];
        if gap < 2 {
            break;
        }
        chosen.insert(widest, chosen[widest - 1] + gap / 2);
    }
    chosen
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
            frames
                .par_iter()
                .map(|f| (*f, cell(renderer, &framing, &v.clip, &v.motion, &v.report, None, *f, size)))
                .collect()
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

#[allow(clippy::too_many_arguments)]
fn cell(
    renderer: &Renderer,
    framing: &Framing,
    clip: &Clip,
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
    let path = strike_path(clip, renderer.rig, motion);
    for pair in path.get(frame.saturating_sub(5)..=frame).unwrap_or_default().windows(2) {
        line(&mut image, at(pair[0]), at(pair[1]), 2, PATH);
    }
    // A foot that stands is underlined, which a small picture does not show.
    for (i, (foot, on)) in renderer.rig.feet.iter().zip(&report.contacts).enumerate() {
        if on[frame] {
            let foot = at(renderer.rig.sole(foot, &motion.frames[frame]));
            let color = if i % 2 == 0 { GOOD } else { [40, 140, 210] };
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
    let phases: Vec<usize> =
        clip.keys.iter().filter(|k| k.phase.is_some()).map(|k| k.frame.round() as usize).filter(|f| *f > 0).collect();
    // A long clip has more phases than there is room for, and its end matters as much as its beginning.
    let room = (COLUMNS - chosen.len() - wanted.len()).min(phases.len());
    wanted.extend((0..room).map(|i| phases[(2 * i + 1) * phases.len() / (2 * room)]));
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

/// A strike is named in the clip, or is a short burst: the peak is far above the usual speed.
fn has_strike(clip: &Clip, rig: &Rig, motion: &Motion) -> bool {
    let mut speeds = strike_speeds(clip, rig, motion);
    if clip.looped || speeds.len() < COLUMNS {
        return false;
    }
    if clip.require.hit_frame.is_some() {
        return true;
    }
    speeds.sort_by(f64::total_cmp);
    speeds[speeds.len() - 1] > 4.0 * speeds[speeds.len() / 2].max(1e-6)
}

fn speed_graph(sheet: &mut RgbImage, clip: &Clip, rig: &Rig, motion: &Motion, report: &Report, y: u32, height: u32) {
    let speeds = strike_speeds(clip, rig, motion);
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
        text(
            sheet,
            8,
            y + 4,
            1,
            INK,
            &format!("{} speed, fastest at frame {frame}: {speed:.1} units/s", clip.striker()),
        );
    }
}

fn shorten(text: &str, letters: u32) -> String {
    text.chars().take(letters as usize).collect()
}

fn place(sheet: &mut RgbImage, cell: &RgbImage, x: u32, y: u32) {
    sheet.copy_from(cell, x, y).expect("the sheet has room for every cell");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_walk_is_shown_to_its_end() {
        let keys: String =
            (0..16).map(|i| format!("[[key]]\nframe = {}\nphase = \"step\"\n[key.set]\n", i * 16)).collect();
        let clip = Clip::parse(&format!("name = \"circle\"\nframes = 256\nloop = true\n{keys}")).unwrap();
        let report =
            Report { checks: vec![], fastest: None, contacts: vec![], knees: vec![], swings: vec![], sinks: vec![] };
        let chosen = key_moments(&clip, &report);
        assert_eq!(chosen.len(), COLUMNS);
        assert!(chosen.windows(2).all(|w| w[1] - w[0] <= 48), "{chosen:?}");
        assert!(256 - chosen[COLUMNS - 1] <= 48, "{chosen:?}");
    }
}

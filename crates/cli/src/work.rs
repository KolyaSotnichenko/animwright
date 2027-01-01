//! What the commands and the MCP tools have in common.

use std::fmt::Write;
use std::path::{Path, PathBuf};

use animwright_core::object::Plan;
use animwright_core::own::Player;
use animwright_core::vary::search_watched;
use animwright_core::{Character, Clip, Motion, Report, Rig, check, own_pose, solve, upright};
use animwright_project::VariantFile;
use animwright_sprites::parts::is_puppet;
use animwright_sprites::{Atlas, Job, Puppet, PuppetClip, PuppetReport, Settings, align, bake, cut};
use animwright_view::{Renderer, View, Zoom, closeup, overview, variants, zoomed};
use anyhow::{Context, Result, bail};
use glam::DVec3;
use image::RgbImage;
use serde_json::{Value, json};

const SKILL: &str = include_str!("../../../skills/animwright/SKILL.md");

pub const NOT_IMPORTED: &str = "the engine has not imported this export yet. Unreal: run the animwright_*.py script of the folder there. Godot and Unity: open the project, they do it by themselves. Godot needs nothing for sprites, and has nothing to report about them";

/// Whether all is well in what an engine made of an export, and what was found.
pub fn imported(folder: &Path) -> Result<Option<(bool, String)>> {
    if animwright_engines::is_ours(folder) {
        animwright_engines::result(folder)
    } else {
        animwright_unreal::result(folder)
    }
}

/// Prepares a folder of sprite sheets for Unreal and says what to do next.
pub fn unreal_sprites(folder: &Path, to: Option<&str>) -> Result<String> {
    let (script, sheets, note) = animwright_unreal::add_sprite_import(folder, to)?;
    let note = note.map(|note| format!("note: {note}\n")).unwrap_or_default();
    let sheets = sheets.join(", ");
    Ok(format!("{note}sheets: {sheets}\nIn Unreal, run {} (Tools > Execute Python Script).", script.display()))
}

/// The files that the skill refers to, for agents that cannot open them.
const TOPICS: [(&str, &str); 12] = [
    ("moves", include_str!("../../../skills/animwright/references/moves.md")),
    ("creatures", include_str!("../../../skills/animwright/references/creatures.md")),
    ("objects", include_str!("../../../skills/animwright/references/objects.md")),
    ("details", include_str!("../../../skills/animwright/references/details.md")),
    ("autorig", include_str!("../../../skills/animwright/references/autorig.md")),
    ("unreal", include_str!("../../../skills/animwright/references/unreal.md")),
    ("godot", include_str!("../../../skills/animwright/references/godot.md")),
    ("unity", include_str!("../../../skills/animwright/references/unity.md")),
    ("glb", include_str!("../../../skills/animwright/references/glb.md")),
    ("sprites", include_str!("../../../skills/animwright/references/sprites.md")),
    ("parts", include_str!("../../../skills/animwright/references/parts.md")),
    ("align", include_str!("../../../skills/animwright/references/align.md")),
];

/// The agent instructions, or one topic of them, without the header that skill files need.
pub fn guide(topic: Option<&str>) -> Result<&'static str> {
    let Some(topic) = topic else { return Ok(SKILL.splitn(3, "---").nth(2).unwrap_or(SKILL).trim_start()) };
    TOPICS.iter().find(|(name, _)| *name == topic).map(|(_, text)| *text).with_context(|| {
        let known: Vec<_> = TOPICS.iter().map(|(name, _)| *name).collect();
        format!("the guide has no topic \"{topic}\", there are: {}", known.join(", "))
    })
}

/// A character of any kind: a 3D model, or a drawing made of parts.
pub enum Figure {
    Solid(Box<Rig>),
    Flat(Box<Puppet>),
}

/// One checked clip, for people and for programs.
pub struct Checked {
    pub passed: bool,
    pub text: String,
    pub json: Value,
}

impl Figure {
    pub fn load(character: &Path) -> Result<Self> {
        if is_puppet(character) {
            return Ok(Self::Flat(Box::new(Puppet::load(character)?)));
        }
        Ok(Self::Solid(Box::new(load_rig(character)?)))
    }

    pub fn describe(&self) -> String {
        match self {
            Self::Solid(rig) => describe_rig(rig),
            Self::Flat(puppet) => puppet.describe(),
        }
    }

    pub fn check(&self, path: &Path) -> Result<Checked> {
        match self {
            Self::Solid(rig) => {
                let (clip, report) = check_clip(rig, path)?;
                let text = describe_report(&clip, rig, &report);
                Ok(Checked { passed: report.passed(), text, json: report_json(&clip, &report) })
            }
            Self::Flat(puppet) => {
                let clip = puppet.clip(path)?;
                let report = puppet.check(&clip, &puppet.solve(&clip));
                let json = json!({ "clip": clip.name, "passed": report.passed(), "fastest": report.fastest, "checks": report.checks });
                Ok(Checked { passed: report.passed(), text: describe_flat(&clip, &report), json })
            }
        }
    }

    pub fn look(
        &self,
        path: &Path,
        before: Option<&Path>,
        side: View,
        zoom: Option<Zoom>,
        frames: &[usize],
    ) -> Result<Look> {
        match self {
            Self::Solid(rig) => look(rig, path, before, side, zoom, frames),
            Self::Flat(_) if zoom.is_some() => bail!("a flat character has no close pictures, name up to four frames"),
            Self::Flat(puppet) => {
                let clip = puppet.clip(path)?;
                let motion = puppet.solve(&clip);
                let report = puppet.check(&clip, &motion);
                let before = before.map(|b| puppet.clip(b)).transpose()?.map(|old| puppet.solve(&old));
                let sheet = puppet.sheet(&clip, &motion, &report, before.as_deref(), frames);
                Ok(Look { sheet, report: describe_flat(&clip, &report) })
            }
        }
    }

    pub fn sprites(&self, path: &Path, settings: &Settings) -> Result<Atlas> {
        match self {
            Self::Solid(rig) => {
                let clip = Clip::load(path, rig)?;
                bake(rig, &clip, &solve(&clip, rig), settings)
            }
            Self::Flat(puppet) => puppet.bake(&puppet.clip(path)?, settings),
        }
    }

    /// Requirements that the clip does not meet.
    pub fn problems(&self, path: &Path) -> Result<Vec<String>> {
        Ok(match self {
            Self::Solid(rig) => {
                let clip = Clip::load(path, rig)?;
                check(&clip, rig, &solve(&clip, rig)).issues().map(|c| c.what.clone()).collect()
            }
            Self::Flat(puppet) => {
                let clip = puppet.clip(path)?;
                let report = puppet.check(&clip, &puppet.solve(&clip));
                report.checks.into_iter().filter(|c| !c.passed).map(|c| c.what).collect()
            }
        })
    }
}

fn describe_flat(clip: &PuppetClip, report: &PuppetReport) -> String {
    let mut out = format!("{} {}", if report.passed() { "ok  " } else { "FAIL" }, clip.name);
    if let (Some(frame), Some(part)) = (report.fastest, &clip.require.hit_with) {
        let _ = write!(out, "\n     {part} is fastest at frame {frame}");
    }
    for c in report.checks.iter().filter(|c| !c.passed) {
        let _ = write!(out, "\n     frames {}-{}: {} ({:.1}, limit {:.1})", c.from, c.to, c.what, c.value, c.limit);
    }
    out
}

/// Draws a clip as sprites and writes the atlas. The settings are in `sprites.toml` beside the character.
pub fn sprites(character: &Path, clip: &Path, out: Option<&Path>) -> Result<Look> {
    let folder = character.parent().unwrap_or(Path::new(""));
    let atlas = Figure::load(character)?.sprites(clip, &Settings::load(folder)?)?;
    let saved = atlas.save(&out.map_or_else(|| folder.join("sprites"), Path::to_owned))?;
    let [width, height] = atlas.size()?;
    let report = format!(
        "{}\n{}\n{} direction(s), {} frames of {}x{} pixels, the atlas is {width}x{height}",
        saved.image.display(),
        saved.data.display(),
        atlas.strips.len(),
        atlas.durations.len(),
        atlas.cell[0],
        atlas.cell[1]
    );
    Ok(Look { sheet: atlas.sheet(), report })
}

/// Puts ready-made sprites in line and writes the atlas, beside the job unless told otherwise.
pub fn align_sprites(job: &Path, out: Option<&Path>) -> Result<Look> {
    let folder = job.parent().unwrap_or(Path::new(""));
    let aligned = align(&Job::load(job)?, folder)?;
    let saved = aligned.atlas.save(&out.map_or_else(|| folder.join("sprites"), Path::to_owned))?;
    let report = format!("{}\n{}\n{}", saved.image.display(), saved.data.display(), aligned.describe());
    Ok(Look { sheet: aligned.sheet(), report })
}

/// Makes a character of parts from a 3D one. Returns what it is made of.
pub fn cut_parts(character: &Path, out: &Path, height: u32) -> Result<String> {
    let made = cut(&load_rig(character)?, out, height)?;
    Ok(format!("{}\n{}", made.display(), Puppet::load(&made)?.describe()))
}

pub fn load_rig(path: &Path) -> Result<Rig> {
    let (_, rig) = Character::load(path).with_context(|| format!("character {}", path.display()))?;
    Ok(rig)
}

pub fn describe_rig(rig: &Rig) -> String {
    let mut out = String::new();
    for bone in &rig.bones {
        let p = rig.joints[&bone.bone];
        let _ = writeln!(
            out,
            "{:<12} {:<14} left {:>6.3}  forward {:>6.3}  up {:>6.3}",
            bone.name,
            bone.node.as_deref().unwrap_or("(imagined)"),
            p.x,
            -p.y,
            p.z
        );
    }
    if let Some(plan) = &rig.object {
        return describe_object(rig, plan);
    }
    if let Some(plan) = &rig.plan {
        let name = |bone| rig.name(bone);
        for part in &plan.parts {
            let bones: Vec<&str> =
                part.bones.iter().chain(part.paw.iter().map(|p| &p.bone)).map(|b| name(*b)).collect();
            let kind = format!("{:?}", part.kind).to_lowercase();
            let _ = writeln!(out, "{kind:<6} {:<14} on {:<12} {}", part.name, name(part.parent), bones.join(" "));
        }
        let channels: Vec<&str> = rig.channels.iter().map(|c| c.name.as_str()).collect();
        let _ = write!(out, "size         {:.3}\nchannels     {}", rig.height, channels.join(" "));
        return out;
    }
    let _ = match &rig.weapon {
        Some(w) => write!(out, "weapon       length {:.3}", w.tip.distance(w.grip)),
        None => write!(out, "weapon       none"),
    };
    let line = |channels: Vec<(String, Vec<f64>)>| {
        let numbers = |v: &[f64]| v.iter().map(|v| format!("{v:.2}").replace("-0.00", "0.00")).collect::<Vec<_>>();
        let one = |(name, v): (String, Vec<f64>)| match v.as_slice() {
            [v] => format!("{name} = {v:.2}"),
            v => format!("{name} = [{}]", numbers(v).join(", ")),
        };
        channels.into_iter().map(one).collect::<Vec<_>>().join("  ")
    };
    let straight = upright(rig);
    let _ = write!(out, "\narms as made {}", line(own_pose(rig)));
    let _ = write!(
        out,
        "\nupright      {}  and then the legs are straight at hips = [0, 0, {:.3}]",
        line(straight.feet),
        straight.highest
    );
    if straight.roll != 0.0 {
        let roll = straight.roll;
        let _ = write!(
            out,
            "\n             The model was made with leaning hips. For this, add {roll:.1} to the roll of hips_turn and \
             {:.1} to that of spine in every key, or one knee stays bent more than the other",
            -roll
        );
    }
    for (row, title) in [("hand_r", "right hand"), ("hand_l", "left hand"), ("face", "face"), ("cloth", "cloth")] {
        let of_row = || rig.channels.iter().filter(|c| c.row.as_deref() == Some(row));
        let known: Vec<String> = of_row()
            .filter(|c| !c.name.starts_with("shape_"))
            .map(|c| if c.parts.is_empty() { c.name.clone() } else { format!("{} [{}]", c.name, c.parts.join(", ")) })
            .collect();
        if !known.is_empty() {
            let _ = write!(out, "\n{title:<12} {}", known.join(", "));
        }
        let shapes: Vec<&str> = of_row().filter(|c| c.name.starts_with("shape_")).map(|c| c.name.as_str()).collect();
        if !shapes.is_empty() {
            let _ = write!(out, "\nshapes       {}", shapes.join(", "));
        }
    }
    out
}

fn describe_object(rig: &Rig, plan: &Plan) -> String {
    let show = |p: DVec3| format!("{:.3} {:.3} {:.3}", p.x, -p.y, p.z).replace("-0.000", "0.000");
    let mut out = format!("size {:.3}. Everything below is [left, forward, up]\n", rig.height);
    for piece in &plan.pieces {
        let _ = write!(out, "{}  pivot {}", piece.name, show(piece.pivot));
        if piece.low != piece.high {
            // The front has the smallest y.
            let (low, high) = (piece.low.with_y(piece.high.y), piece.high.with_y(piece.low.y));
            let _ = write!(out, "  from {} to {}", show(low), show(high));
        }
        if let Some(parent) = piece.parent {
            let _ = write!(out, "  on {}", plan.pieces[parent].name);
        }
        if let Some(aim) = piece.aim {
            let _ = write!(out, "  aims at {}", plan.pieces[aim].name);
        }
        if let Some((path, _)) = &piece.track {
            let _ = write!(out, "  {} links on a way of {:.3}", piece.bones.len(), path.length());
        }
        for (motor, what) in [(&piece.slide, "slides"), (&piece.turn, "turns"), (&piece.size, "grows")] {
            let Some(motor) = motor else { continue };
            let _ = write!(out, "\n    {what} with {}", motor.source(rig));
            if let Some([low, high]) = motor.limits {
                let _ = write!(out, ", {low} to {high}");
            }
        }
        out.push('\n');
    }
    if !plan.others.is_empty() {
        let others: Vec<String> = plan.others.iter().map(|(node, part)| format!("{node} ({part})")).collect();
        let _ = writeln!(out, "nodes that are no part, and what they move with: {}", others.join(", "));
    }
    let channels: Vec<String> = rig
        .channels
        .iter()
        .map(|c| if c.parts.is_empty() { c.name.clone() } else { format!("{} [{}]", c.name, c.parts.join(", ")) })
        .collect();
    let _ = write!(out, "channels: {}", channels.join(", "));
    out
}

pub fn check_clip(rig: &Rig, path: &Path) -> Result<(Clip, Report)> {
    let clip = Clip::load(path, rig)?;
    let report = check(&clip, rig, &solve(&clip, rig));
    Ok((clip, report))
}

pub fn describe_report(clip: &Clip, rig: &Rig, report: &Report) -> String {
    let mut out = format!("{} {}", if report.passed() { "ok  " } else { "FAIL" }, clip.name);
    if let Some((frame, speed)) = report.fastest {
        let _ = write!(out, "\n     {} is fastest at frame {frame}: {speed:.1} units/s", clip.striker());
    }
    for (foot, on) in rig.feet.iter().zip(&report.contacts) {
        let line: String = on.iter().map(|c| if *c { '#' } else { '.' }).collect();
        let _ = write!(out, "\n     {} {line}", foot.name);
    }
    for (foot, knee) in rig.feet.iter().zip(&report.knees) {
        if let Some((least, most)) = knee {
            let _ = write!(out, "\n     {} stands with the knee bent {least:.0} to {most:.0} degrees", foot.name);
        }
    }
    if !report.swings.is_empty() {
        let one = |(name, far, long): &(String, f64, f64)| {
            format!("{name} {:.0}% ({far:.3} of {long:.2})", 100.0 * far / long.max(1e-9))
        };
        let all: Vec<String> = report.swings.iter().map(one).collect();
        let _ = write!(out, "\n     tips swing, in parts of their length: {}", all.join(", "));
    }
    for (name, frame, bone, deep) in &report.sinks {
        let _ = write!(
            out,
            "\n     ? {name} goes {deep:.3} into the {bone} at frame {frame}: look at it there. off_body = true in character.toml keeps it out"
        );
    }
    for i in report.issues() {
        let (from, to) = (i.frames.start(), i.frames.end());
        let _ = write!(out, "\n     frames {from}-{to}: {} ({:.3}, limit {:.3})", i.what, i.value, i.limit);
    }
    for i in report.warnings() {
        let (from, to) = (i.frames.start(), i.frames.end());
        let _ = write!(out, "\n     ! clothes, does not fail the clip: frames {from}-{to}: {}", i.what);
    }
    out
}

pub fn report_json(clip: &Clip, report: &Report) -> Value {
    json!({
        "clip": clip.name,
        "passed": report.passed(),
        "fastest": report.fastest.map(|(frame, speed)| json!({"frame": frame, "speed": speed})),
        "checks": report.checks.iter().map(|i| json!({
            "what": i.what, "passed": i.passed(), "warning": !i.counts() && !i.passed(),
            "from": i.frames.start(), "to": i.frames.end(),
            "value": i.value, "limit": i.limit,
        })).collect::<Vec<_>>(),
    })
}

pub struct Look {
    pub sheet: RgbImage,
    pub report: String,
}

pub fn look(
    rig: &Rig,
    path: &Path,
    before: Option<&Path>,
    side: View,
    zoom: Option<Zoom>,
    frames: &[usize],
) -> Result<Look> {
    let clip = Clip::load(path, rig)?;
    let motion = solve(&clip, rig);
    let report = check(&clip, rig, &motion);
    let before = before.map(|path| Clip::load(path, rig)).transpose()?.map(|old| solve(&old, rig));
    let sheet = drawn(rig, (&clip, &motion, &report), before.as_ref(), side, zoom, frames)?;
    Ok(Look { sheet, report: describe_report(&clip, rig, &report) })
}

fn drawn(
    rig: &Rig,
    (clip, motion, report): (&Clip, &Motion, &Report),
    before: Option<&Motion>,
    side: View,
    zoom: Option<Zoom>,
    frames: &[usize],
) -> Result<RgbImage> {
    let renderer = Renderer::new(rig)?;
    Ok(match (zoom, frames) {
        (Some(zoom), frames) => {
            zoomed(&renderer, clip, motion, report, before, side, zoom, frames).map_err(anyhow::Error::msg)?
        }
        (None, []) => overview(&renderer, clip, motion, report, before, side),
        (None, some) => closeup(&renderer, clip, motion, report, before, side, some),
    })
}

/// How `look` is told to show an animation of the model file itself.
const OWN: &str = "own:";

fn player(path: &Path) -> Result<Player> {
    let (character, _) = Character::load(path).with_context(|| format!("character {}", path.display()))?;
    let model =
        std::fs::read(&character.model).with_context(|| format!("cannot read {}", character.model.display()))?;
    let folder = path.parent().unwrap_or(Path::new(""));
    Ok(Player::with_motions(&model, &character, folder)?)
}

/// Shows a clip, or with `own:<name>` an animation that the model came with.
pub fn look_at(
    character: &Path,
    clip: &Path,
    before: Option<&Path>,
    side: View,
    zoom: Option<Zoom>,
    frames: &[usize],
) -> Result<Look> {
    let figure = Figure::load(character)?;
    let (Figure::Solid(rig), Some(name)) = (&figure, clip.to_str().and_then(|c| c.strip_prefix(OWN))) else {
        return figure.look(clip, before, side, zoom, frames);
    };
    let (clip, motion) = player(character)?.clip(rig, name)?;
    // It was not made to our requirements, so there is nothing to fail.
    let mut report = check(&clip, rig, &motion);
    report.checks.clear();
    let sheet = drawn(rig, (&clip, &motion, &report), None, side, zoom, frames)?;
    let text = format!("{name}: an animation of the model itself, {} frames at {} fps", clip.frames, clip.fps);
    Ok(Look { sheet, report: text })
}

/// What `rig` says: the bones, and the animations that the model came with.
pub fn describe(character: &Path) -> Result<String> {
    let figure = Figure::load(character)?;
    let mut out = figure.describe();
    let own = if matches!(figure, Figure::Solid(_)) { player(character)?.list() } else { Vec::new() };
    if !own.is_empty() {
        let names: Vec<String> = own.iter().map(|o| format!("{} ({:.1} s)", o.name, o.seconds)).collect();
        let _ = write!(
            out,
            "\nThe model came with its own animations. Look at one with clip = \"{OWN}<name>\": {}",
            names.join(", ")
        );
    }
    Ok(out)
}

/// The side from which the second view of a sheet looks.
pub fn side(name: Option<&str>) -> Result<View> {
    match name {
        None | Some("right") => Ok(View::Right),
        Some("left") => Ok(View::Left),
        Some("top") => Ok(View::Top),
        Some("back") => Ok(View::Back),
        Some(other) => bail!("side must be right, left, back or top, not \"{other}\""),
    }
}

/// The part to look at closely.
pub fn zoom(name: Option<&str>) -> Result<Option<Zoom>> {
    let Some(name) = name else { return Ok(None) };
    match Zoom::named(name) {
        Some(zoom) => Ok(Some(zoom)),
        None => bail!(
            "zoom must be face, hand_r, hand_l, cloth or a joint such as chest, hips or upper_arm_r, not \"{name}\""
        ),
    }
}

pub struct Varied {
    pub items: Vec<VariantFile>,
    pub tried: usize,
    pub passed: usize,
    /// Missing when no variant met every requirement.
    pub sheet: Option<RgbImage>,
    pub summary: String,
}

/// How many variants may be tried and shown, for the command and the agent alike.
pub const MOST_TRIES: usize = 5000;
pub const MOST_KEPT: usize = 9;
/// Every variant stays in memory with all its frames until the best are picked.
const MOST_FRAMES_HELD: usize = 500_000;

fn check_vary(count: usize, keep: usize) -> Result<()> {
    if !(1..=MOST_TRIES).contains(&count) {
        bail!("count must be from 1 to {MOST_TRIES}, not {count}");
    }
    if !(1..=MOST_KEPT).contains(&keep) {
        bail!("keep must be from 1 to {MOST_KEPT}, not {keep}");
    }
    Ok(())
}

fn check_memory(count: usize, frames: usize) -> Result<()> {
    if count.saturating_mul(frames + 1) > MOST_FRAMES_HELD {
        let most = MOST_FRAMES_HELD / (frames + 1);
        bail!("this clip is too long for {count} variants: try at most {most}");
    }
    Ok(())
}

/// Writes the kept variants as `1.toml`, `2.toml`... in `out`. `tried` is called after each try.
pub fn vary(
    figure: &Figure,
    path: &Path,
    out: &Path,
    count: usize,
    keep: usize,
    seed: u64,
    tried_one: &(dyn Fn() + Sync),
) -> Result<Varied> {
    check_vary(count, keep)?;
    // The names in [[vary]], and each kept variant as its values and its clip.
    let names: Vec<String>;
    let best: Vec<(Vec<f64>, String)>;
    let (tried, passed, discarded);
    let sheet: Option<RgbImage>;
    match figure {
        Figure::Solid(rig) => {
            let clip = Clip::load(path, rig)?;
            check_memory(count, clip.frames)?;
            let found = search_watched(&clip, rig, count, keep, seed, tried_one)?;
            (tried, passed, discarded) = (found.tried, found.passed, found.discarded);
            names = clip.vary.iter().map(|v| v.name.clone()).collect();
            let draw = || anyhow::Ok(variants(&Renderer::new(rig)?, &clip, &found.best));
            sheet = (!found.best.is_empty()).then(draw).transpose()?;
            best = found.best.into_iter().map(|v| Ok((v.values, v.clip.to_toml()?))).collect::<Result<_>>()?;
        }
        Figure::Flat(puppet) => {
            let clip = puppet.clip(path)?;
            check_memory(count, clip.frames)?;
            let found = puppet.search_watched(&clip, count, keep, seed, tried_one)?;
            (tried, passed, discarded) = (found.tried, found.passed, found.discarded);
            names = clip.vary.iter().map(|v| v.name.clone()).collect();
            sheet = (!found.best.is_empty()).then(|| puppet.variants(&clip, &found.best));
            best = found.best.into_iter().map(|v| Ok((v.values, v.clip.to_toml()?))).collect::<Result<_>>()?;
        }
    }
    let mut summary = format!("tried {tried}, {passed} met every requirement");
    for (what, times) in &discarded {
        let _ = write!(summary, "\n     {times} discarded: {what}");
    }
    if best.is_empty() {
        summary.push_str("\nnothing to choose from: change the ranges in [[vary]] or fix the poses first");
        return Ok(Varied { items: vec![], tried, passed, sheet: None, summary });
    }
    std::fs::create_dir_all(out).with_context(|| format!("cannot create {}", out.display()))?;
    let mut items = Vec::new();
    for (i, (values, text)) in best.into_iter().enumerate() {
        let file: PathBuf = out.join(format!("{}.toml", i + 1));
        std::fs::write(&file, text).with_context(|| format!("cannot write {}", file.display()))?;
        let values: Vec<(String, f64)> = names.iter().cloned().zip(values).collect();
        let listed: Vec<String> = values.iter().map(|(name, x)| format!("{name} {x:.2}")).collect();
        let _ = write!(summary, "\n#{}  {}  {}", i + 1, file.display(), listed.join("  "));
        items.push(VariantFile { file, values, rejected: None });
    }
    Ok(Varied { items, tried, passed, sheet, summary })
}

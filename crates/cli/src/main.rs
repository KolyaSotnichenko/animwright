use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use aviato_cli::work::load_rig;
use aviato_cli::{mcp, work};
use aviato_core::{Clip, Rig, solve};
use aviato_video::{Gemx, Request};
use aviato_view::View;
use serde_json::json;

const HELP: &str = "\
aviato: check game animations written as text

  aviato rig <character.toml>                      show the bones found in a model
  aviato check <character.toml> <clip.toml>...     solve the clips and check them
  aviato look <character.toml> <clip.toml> <out.png> [--before <old-clip.toml>] [--side left] [--frames 7,12]
                                                   draw what the motion looks like
  aviato vary <character.toml> <clip.toml> <out-folder> [--count 300] [--keep 6] [--seed 1]
                                                   try variants of the [[vary]] section
  aviato pose <character.toml> <clip.toml> --frames 12
                                                   print every channel at these frames, to copy into a key
  aviato video <character.toml> <video> <new-clip.toml> [--start 1.5] [--duration 4] [--slowed 2] [--turn 90]
               [--whole-body | --upper-body] [--moving-camera] [--gemx <folder>] [--motion <raw.json>]
                                                   make a clip from a video of a person, needs GEM-X
  aviato video check [--gemx <folder>]             say whether GEM-X is ready
  aviato guide                                     how to write a clip, for agents
  aviato mcp                                       serve the same to an agent over MCP
  aviato solve <character.toml> <clip.toml>        print bone positions as JSON

Add --json to `check` for machine-readable output, with every measured value.
`vary` writes sheet.png with one row per variant, and each variant as a clip.
`check` exits with 1 when any clip has a problem, 2 when a file cannot be used.";

fn main() -> ExitCode {
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::from(2)
        }
    }
}

fn run() -> Result<bool> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let json = args.iter().any(|a| a == "--json");
    args.retain(|a| a != "--json");
    let mut flag = |name: &str| {
        let there = args.iter().any(|a| a == name);
        args.retain(|a| a != name);
        there
    };
    let (whole, upper, moving_camera) = (flag("--whole-body"), flag("--upper-body"), flag("--moving-camera"));
    if whole && upper {
        bail!("choose --whole-body or --upper-body");
    }
    let before = option(&mut args, "--before")?.map(PathBuf::from);
    let side = work::side(option(&mut args, "--side")?.as_deref())?;
    let frames = match option(&mut args, "--frames")? {
        Some(list) => list
            .split(',')
            .map(|f| f.trim().parse().with_context(|| format!("--frames needs numbers, not \"{f}\"")))
            .collect::<Result<Vec<usize>>>()?,
        None => Vec::new(),
    };
    let count = number(&mut args, "--count", 300)?;
    let keep = number(&mut args, "--keep", 6)?;
    let seed = number(&mut args, "--seed", 1)?;
    let mut request = Request {
        start: decimal(&mut args, "--start")?.unwrap_or(0.0),
        duration: decimal(&mut args, "--duration")?,
        slowed: decimal(&mut args, "--slowed")?,
        turn: decimal(&mut args, "--turn")?.unwrap_or(0.0),
        gemx: option(&mut args, "--gemx")?.map(PathBuf::from),
        motion: option(&mut args, "--motion")?.map(PathBuf::from),
        whole_body: (whole || upper).then_some(whole),
        moving_camera,
        ..Request::default()
    };
    if let Some(flag) = args.iter().find(|a| a.starts_with("--") && *a != "--help") {
        bail!("unknown option {flag}\n\n{HELP}");
    }
    let paths: Vec<PathBuf> = args.iter().skip(1).map(PathBuf::from).collect();
    match (args.first().map(String::as_str), paths.as_slice()) {
        (None | Some("help" | "--help" | "-h"), _) => println!("{HELP}"),
        (Some("guide"), []) => println!("{}", work::guide()),
        (Some("mcp"), []) => mcp::serve()?,
        (Some("rig"), [character]) => println!("{}", work::describe_rig(&load_rig(character)?)),
        (Some("check"), [character, clips @ ..]) if !clips.is_empty() => {
            return check_all(&load_rig(character)?, clips, json);
        }
        (Some("look"), [character, clip, out]) => {
            look(&load_rig(character)?, clip, out, before.as_deref(), side, &frames)?
        }
        (Some("vary"), [character, clip, out]) => {
            return vary(&load_rig(character)?, clip, out, count as usize, keep as usize, seed);
        }
        (Some("pose"), [character, clip]) => {
            let frames = if frames.is_empty() { vec![0] } else { frames };
            print!("{}", work::describe_pose(&load_rig(character)?, clip, &frames)?);
        }
        (Some("video"), [check]) if check == Path::new("check") => {
            let gemx = Gemx::find(request.gemx.as_deref())?;
            let device = gemx.check()?;
            gemx.remember()?;
            println!("GEM-X is ready in {}, it runs on: {device}", gemx.root.display());
        }
        (Some("video"), [character, video, clip]) => {
            request.character = character.clone();
            request.video = video.clone();
            request.clip = clip.clone();
            let made = aviato_video::import(&request, &mut |stage| {
                if !stage.is_empty() {
                    eprintln!("{stage}...");
                }
                true
            })?;
            println!("{}", work::describe_import(&request, &made));
        }
        (Some("solve"), [character, clip]) => print_motion(&load_rig(character)?, clip)?,
        _ => bail!("cannot understand the command\n\n{HELP}"),
    }
    Ok(true)
}

fn option(args: &mut Vec<String>, name: &str) -> Result<Option<String>> {
    let Some(at) = args.iter().position(|a| a == name) else { return Ok(None) };
    if at + 1 >= args.len() {
        bail!("{name} needs a value");
    }
    args.remove(at);
    Ok(Some(args.remove(at)))
}

fn decimal(args: &mut Vec<String>, name: &str) -> Result<Option<f64>> {
    let Some(text) = option(args, name)? else { return Ok(None) };
    Ok(Some(text.parse().with_context(|| format!("{name} needs a number, not \"{text}\""))?))
}

fn number(args: &mut Vec<String>, name: &str, default: u64) -> Result<u64> {
    match option(args, name)? {
        Some(text) => text.parse().with_context(|| format!("{name} needs a whole number, not \"{text}\"")),
        None => Ok(default),
    }
}

fn check_all(rig: &Rig, clips: &[PathBuf], as_json: bool) -> Result<bool> {
    let mut passed = true;
    let mut out = Vec::new();
    for path in clips {
        let (clip, report) = work::check_clip(rig, path)?;
        passed &= report.passed();
        if as_json {
            out.push(work::report_json(&clip, &report));
        } else {
            println!("{}", work::describe_report(&clip, rig, &report));
        }
    }
    if as_json {
        println!("{}", serde_json::to_string_pretty(&out)?);
    }
    Ok(passed)
}

fn look(rig: &Rig, clip: &Path, out: &Path, before: Option<&Path>, side: View, frames: &[usize]) -> Result<()> {
    let look = work::look(rig, clip, before, side, frames)?;
    look.sheet.save(out).with_context(|| format!("cannot write {}", out.display()))?;
    println!("{}\n{}", look.report, out.display());
    Ok(())
}

fn vary(rig: &Rig, clip: &Path, out: &Path, count: usize, keep: usize, seed: u64) -> Result<bool> {
    let varied = work::vary(rig, clip, out, count, keep, seed)?;
    println!("{}", varied.summary);
    let Some(sheet) = varied.sheet else { return Ok(false) };
    let path = out.join("sheet.png");
    sheet.save(&path).with_context(|| format!("cannot write {}", path.display()))?;
    println!("{}", path.display());
    Ok(true)
}

fn print_motion(rig: &Rig, path: &Path) -> Result<()> {
    let clip = Clip::load(path, rig)?;
    let motion = solve(&clip, rig);
    let frames: Vec<_> = motion
        .frames
        .iter()
        .map(|f| {
            let bones: serde_json::Map<_, _> =
                rig.bones.iter().map(|b| (b.name.clone(), json!(f.bones[&b.bone].position.to_array()))).collect();
            json!({"bones": bones, "weapon_tip": f.weapon_tip.map(|t| t.to_array())})
        })
        .collect();
    println!("{}", json!({"clip": clip.name, "fps": clip.fps, "frames": frames}));
    Ok(())
}

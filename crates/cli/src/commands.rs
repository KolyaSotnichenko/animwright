//! The `animwright` command. The window's program understands it too, because it may be the only one installed.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use animwright_agents::{Computer, Kind};
use animwright_autorig::Sight;
use animwright_core::{Clip, Rig, solve};
use animwright_engines::Engine;
use animwright_project::{CHARACTER, Project, character_file, shelf};
use animwright_unreal::Options;
use animwright_view::{View, Zoom};
use anyhow::{Context, Result, bail};
use serde_json::json;

use crate::carry::carry_set;
use crate::work::{Figure, load_rig};
use crate::{body, mcp, window, work};

const HELP: &str = "\
animwright: check game animations written as text

  animwright rig <character.toml>                      show the bones found in a model
  animwright check <character.toml> <clip.toml>...     solve the clips and check them
  animwright look <character.toml> <clip.toml> <out.png> [--before <old-clip.toml>] [--side left|back|top] [--frames 7,12]
                                                   [--zoom face|hand_r|hand_l|cloth|chest|hips|...]
                                                   draw what the motion looks like
  animwright show <character.toml> [<clip.toml>]       open it in the Animwright window, for the person to see
  animwright vary <character.toml> <clip.toml> <out-folder> [--count 300] [--keep 6] [--seed 1]
                                                   try variants of the [[vary]] section
  animwright unreal <character.toml> <out-folder> [<clip.toml>...] [--to /Game/Folder] [--skeleton /Game/Path]
                                                   write accepted clips for Unreal Engine, with an import script
  animwright unreal-sprites <folder> [--to /Game/Folder]
                                                   add an Unreal import script to a folder of sprite sheets
  animwright export <godot|unity|glb> <character.toml> <out-folder> [<clip.toml>...]
                                                   the same for Godot or Unity, into a folder of the game's project,
                                                   or as one GLB with a JSON beside it for any other engine
  animwright export-sprites <godot|unity> <folder>     make a folder of sprite sheets, inside the project, ready to use
  animwright imported <out-folder>                     what the engine made of them, after it has imported them
  animwright joints <model.glb | model.rig.toml> <out.png> [--kind creature] [--guess] [--near hand_l]
                                                   [--from back,left] [--cut 40] [--plain]
                                                   mark the joints and regions of a model without a skeleton
  animwright bind <model.rig.toml> <out.png>           give it the skeleton and show test poses
  animwright sprites <character.toml> <clip.toml> [<out-folder>]
                                                   draw the clip as sprites, as sprites.toml beside the character says
  animwright align <job.toml> [<out-folder>]           put ready-made sprites in line
  animwright cut <character.toml> <out-folder> [--height 256]
                                                   make a 2D character of parts from a 3D model
  animwright carry <character.toml> <other/character.toml>
                                                   take all clips to another character and check them there
  animwright guide [<topic>]                           how to write a clip, for agents; it lists its topics
  animwright connect [claude|codex|cursor|gemini|vscode]
                                                   make agents start this program and know the guide; all that are
                                                   found on this computer, or only the one named
  animwright disconnect <agent>                        undo that
  animwright mcp                                       serve the same to an agent over MCP
  animwright solve <character.toml> <clip.toml>        print bone positions as JSON

`sprites` and `align` write a PNG and a JSON. Add --sheet <out.png> to see them with numbers and the ground.
Add --json to `check` for machine-readable output, with every measured value.
`vary` writes sheet.png with one row per variant, and each variant as a clip.
`unreal` and `export` take every accepted clip if none is named. --drafts also takes clips that are not accepted,
--no-root-motion keeps the travel of the body in the hips.
Wherever <character.toml> is asked for, the folder that holds it does as well.
`check` exits with 1 when any clip has a problem, 2 when a file cannot be used.";

/// Every word that starts a command. Anything else that the window's program is given is a folder to open.
const COMMANDS: [&str; 25] = [
    "--help",
    "-h",
    "align",
    "bind",
    "carry",
    "check",
    "connect",
    "cut",
    "disconnect",
    "export",
    "export-sprites",
    "guide",
    "help",
    "imported",
    "joints",
    "look",
    "mcp",
    "rig",
    "show",
    "solve",
    "sprites",
    "unreal",
    "unreal-sprites",
    "vary",
    "version",
];

/// A folder may be called `check` as well: with nothing after the name it is opened.
pub fn is_command(args: &[String]) -> bool {
    let Some(first) = args.first() else { return false };
    COMMANDS.contains(&first.as_str()) && !(args.len() == 1 && Path::new(first).join(CHARACTER).is_file())
}

/// Runs what comes after the program's name.
pub fn main(args: Vec<String>) -> ExitCode {
    quiet_when_cut_off();
    match run(args) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::from(2)
        }
    }
}

/// `animwright solve ... | head` closes the output early, which is no reason to report a crash.
fn quiet_when_cut_off() {
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let text = info.payload().downcast_ref::<String>().map_or("", String::as_str);
        if text.starts_with("failed printing to stdout") {
            std::process::exit(0);
        }
        usual(info);
    }));
}

fn run(mut args: Vec<String>) -> Result<bool> {
    let json = args.iter().any(|a| a == "--json");
    args.retain(|a| a != "--json");
    let mut flag = |name: &str| {
        let count = args.len();
        args.retain(|a| a != name);
        args.len() < count
    };
    let (drafts, still_root) = (flag("--drafts"), flag("--no-root-motion"));
    let (guess, plain) = (flag("--guess"), flag("--plain"));
    let for_unreal = Options {
        to: option(&mut args, "--to")?,
        skeleton: option(&mut args, "--skeleton")?,
        root_motion: !still_root,
        drafts,
    };
    let kind = body::kind(option(&mut args, "--kind")?.as_deref())?;
    let near = option(&mut args, "--near")?;
    let from = body::sides(option(&mut args, "--from")?.as_deref())?;
    let cut = option(&mut args, "--cut")?;
    let cut = cut.map(|c| c.parse().with_context(|| format!("--cut needs a number, not \"{c}\""))).transpose()?;
    let sight = Sight { near, from, cut, plain };
    let before = option(&mut args, "--before")?.map(PathBuf::from);
    let side = work::side(option(&mut args, "--side")?.as_deref())?;
    let zoom = work::zoom(option(&mut args, "--zoom")?.as_deref())?;
    let frames = match option(&mut args, "--frames")? {
        Some(list) => list
            .split(',')
            .map(|f| f.trim().parse().with_context(|| format!("--frames needs numbers, not \"{f}\"")))
            .collect::<Result<Vec<usize>>>()?,
        None => Vec::new(),
    };
    let sheet = option(&mut args, "--sheet")?.map(PathBuf::from);
    let height = number(&mut args, "--height", 256)?.min(u64::from(u32::MAX));
    let count = number(&mut args, "--count", 300)?;
    let keep = number(&mut args, "--keep", 6)?;
    let seed = number(&mut args, "--seed", 1)?;
    if let Some(flag) = args.iter().find(|a| a.starts_with("--") && *a != "--help") {
        bail!("unknown option {flag}. `animwright help` lists them");
    }
    let mut paths: Vec<PathBuf> = args.iter().skip(1).map(PathBuf::from).collect();
    // A folder with a character.toml may be named instead of the file.
    let characters: &[usize] = match args.first().map(String::as_str) {
        Some("rig" | "check" | "look" | "show" | "vary" | "unreal" | "sprites" | "cut" | "solve") => &[0],
        Some("export") => &[1],
        Some("carry") => &[0, 1],
        _ => &[],
    };
    for &at in characters {
        if let Some(path) = paths.get_mut(at) {
            *path = character_file(path);
        }
    }
    match (args.first().map(String::as_str), paths.as_slice()) {
        (None | Some("help" | "--help" | "-h"), _) => println!("{HELP}"),
        (Some("guide"), []) => println!("{}", work::guide(None)?),
        (Some("guide"), [topic]) => println!("{}", work::guide(topic.to_str())?),
        (Some("version"), []) => println!("{}", env!("CARGO_PKG_VERSION")),
        (Some("mcp"), []) => mcp::serve()?,
        (Some("show"), [character]) => println!("{}", window::show(character, None)?),
        (Some("show"), [character, clip]) => println!("{}", window::show(character, Some(clip))?),
        (Some("connect"), []) => connect(None)?,
        (Some("connect"), [_]) => connect(Some(&args[1]))?,
        (Some("disconnect"), [_]) => computer()?.disconnect(Kind::named(&args[1])?)?,
        (Some("rig"), [character]) => println!("{}", work::describe(character)?),
        (Some("check"), [character, clips @ ..]) if !clips.is_empty() => {
            return check_all(&Figure::load(character)?, clips, json);
        }
        (Some("look"), [character, clip, out]) => look(character, clip, out, before.as_deref(), side, zoom, &frames)?,
        (Some("vary"), [character, clip, out]) => {
            return vary(&Figure::load(character)?, clip, out, count as usize, keep as usize, seed);
        }
        (Some("unreal"), [character, out, clips @ ..]) => {
            println!("{}", animwright_unreal::export(character, clips, out, &for_unreal)?.summary());
        }
        (Some("export"), [engine, character, out, clips @ ..]) => {
            let engine = Engine::named(&engine.to_string_lossy())?;
            let options =
                animwright_engines::Options { root_motion: for_unreal.root_motion, drafts: for_unreal.drafts };
            println!("{}", animwright_engines::export(engine, character, clips, out, &options)?.summary());
        }
        (Some("export-sprites"), [engine, folder]) => {
            let engine = Engine::named(&engine.to_string_lossy())?;
            println!("{}", animwright_engines::export_sprites(engine, folder)?.summary());
        }
        (Some("unreal-sprites"), [folder]) => {
            println!("{}", work::unreal_sprites(folder, for_unreal.to.as_deref())?);
        }
        (Some("imported"), [out]) => {
            let Some((passed, found)) = work::imported(out)? else { bail!("{}", work::NOT_IMPORTED) };
            println!("{found}");
            return Ok(passed);
        }
        (Some("joints"), [model, out]) => show_body(body::joints(model, kind, guess, &sight)?, out)?,
        (Some("bind"), [model, out]) => show_body(body::bind(model)?, out)?,
        (Some("sprites"), [character, clip, out @ ..]) if out.len() < 2 => {
            show(&work::sprites(character, clip, out.first().map(PathBuf::as_path))?, &sheet)?;
        }
        (Some("align"), [job, out @ ..]) if out.len() < 2 => {
            show(&work::align_sprites(job, out.first().map(PathBuf::as_path))?, &sheet)?;
        }
        (Some("cut"), [character, out]) => println!("{}", work::cut_parts(character, out, height as u32)?),
        (Some("carry"), [from, to]) => return carry(from, to),
        (Some("solve"), [character, clip]) => print_motion(&load_rig(character)?, clip)?,
        _ => bail!("cannot understand the command\n\n{HELP}"),
    }
    Ok(true)
}

fn computer() -> Result<Computer> {
    Computer::this().context("the home folder is unknown")
}

fn connect(only: Option<&str>) -> Result<()> {
    let computer = computer()?;
    let program = std::env::current_exe()?;
    let agents: Vec<Kind> = match only {
        Some(id) => vec![Kind::named(id)?],
        None => computer.agents().iter().filter(|a| a.found).map(|a| a.id).collect(),
    };
    if agents.is_empty() {
        bail!("no agent was found on this computer");
    }
    for kind in agents {
        computer.connect(kind, &program).with_context(|| kind.name())?;
        println!("{} is connected. Start it again if it is open.", kind.name());
    }
    Ok(())
}

fn option(args: &mut Vec<String>, name: &str) -> Result<Option<String>> {
    let joined = |a: &String| a.strip_prefix(name).and_then(|a| a.strip_prefix('=')).map(str::to_owned);
    if let Some((at, value)) = args.iter().enumerate().find_map(|(i, a)| Some((i, joined(a)?))) {
        args.remove(at);
        return Ok(Some(value));
    }
    let Some(at) = args.iter().position(|a| a == name) else { return Ok(None) };
    if at + 1 >= args.len() {
        bail!("{name} needs a value");
    }
    args.remove(at);
    Ok(Some(args.remove(at)))
}

fn number(args: &mut Vec<String>, name: &str, default: u64) -> Result<u64> {
    match option(args, name)? {
        Some(text) => text.parse().with_context(|| format!("{name} needs a whole number, not \"{text}\"")),
        None => Ok(default),
    }
}

fn check_all(figure: &Figure, clips: &[PathBuf], as_json: bool) -> Result<bool> {
    let mut passed = true;
    let mut out = Vec::new();
    for path in clips {
        let checked = figure.check(path)?;
        passed &= checked.passed;
        if as_json {
            out.push(checked.json);
        } else {
            println!("{}", checked.text);
        }
    }
    if as_json {
        println!("{}", serde_json::to_string_pretty(&out)?);
    }
    Ok(passed)
}

fn look(
    character: &Path,
    clip: &Path,
    out: &Path,
    before: Option<&Path>,
    side: View,
    zoom: Option<Zoom>,
    frames: &[usize],
) -> Result<()> {
    let look = work::look_at(character, clip, before, side, zoom, frames)?;
    look.sheet.save(out).with_context(|| format!("cannot write {}", out.display()))?;
    println!("{}\n{}", look.report, out.display());
    if let Some((project, name)) =
        Project::of_character(character).and_then(|p| p.clip_name(clip).map(|name| (p, name)))
    {
        // Only a convenience for the launch screen.
        let _ = shelf::note(project.root(), "", Some(&name));
        let advice = window::advice(&project);
        if !advice.is_empty() {
            println!("{}", advice.trim_start());
        }
    }
    Ok(())
}

fn show_body(picture: body::Picture, out: &Path) -> Result<()> {
    picture.image.save(out).with_context(|| format!("cannot write {}", out.display()))?;
    println!("{}\n{}", picture.text, out.display());
    Ok(())
}

/// Prints what was made, and writes the picture for looking at it if one was asked for.
fn show(look: &work::Look, sheet: &Option<PathBuf>) -> Result<()> {
    println!("{}", look.report);
    if let Some(path) = sheet {
        look.sheet.save(path).with_context(|| format!("cannot write {}", path.display()))?;
        println!("{}", path.display());
    }
    Ok(())
}

fn vary(figure: &Figure, clip: &Path, out: &Path, count: usize, keep: usize, seed: u64) -> Result<bool> {
    let varied = work::vary(figure, clip, out, count, keep, seed)?;
    println!("{}", varied.summary);
    let Some(sheet) = varied.sheet else { return Ok(false) };
    let path = out.join("sheet.png");
    sheet.save(&path).with_context(|| format!("cannot write {}", path.display()))?;
    println!("{}", path.display());
    Ok(true)
}

fn carry(from: &Path, to: &Path) -> Result<bool> {
    let open =
        |path: &Path| Project::of_character(path).with_context(|| format!("{} is not a {CHARACTER}", path.display()));
    let (rig, set) = carry_set(&open(from)?, &open(to)?)?;
    let mut passed = true;
    for one in set {
        match one.report {
            Ok((clip, report)) => {
                passed &= report.passed();
                println!("{}", work::describe_report(&clip, &rig, &report));
            }
            Err(error) => {
                passed = false;
                println!("SKIP {}: {error:#}", one.clip);
            }
        }
    }
    Ok(passed)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_that_begin_with_a_minus_are_read() {
        for text in ["--near -12,-8,85", "--near=-12,-8,85"] {
            let mut args: Vec<String> = text.split(' ').map(str::to_owned).collect();
            assert_eq!(option(&mut args, "--near").unwrap().as_deref(), Some("-12,-8,85"));
            assert!(args.is_empty());
        }
    }
}

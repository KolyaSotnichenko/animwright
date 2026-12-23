use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use aviato_core::{Bone, Character, Clip, Rig, check, search, solve};
use aviato_view::{Renderer, overview, variants};
use serde_json::json;

const HELP: &str = "\
aviato: check game animations written as text

  aviato rig <character.toml>                      show the bones found in a model
  aviato check <character.toml> <clip.toml>...     solve the clips and check them
  aviato look <character.toml> <clip.toml> <out.png> [--before <old-clip.toml>]
                                                   draw what the motion looks like
  aviato vary <character.toml> <clip.toml> <out-folder> [--count 300] [--keep 6] [--seed 1]
                                                   try variants of the [[vary]] section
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
    let before = option(&mut args, "--before")?.map(PathBuf::from);
    let count = number(&mut args, "--count", 300)?;
    let keep = number(&mut args, "--keep", 6)?;
    let seed = number(&mut args, "--seed", 1)?;
    if let Some(flag) = args.iter().find(|a| a.starts_with("--") && *a != "--help") {
        bail!("unknown option {flag}\n\n{HELP}");
    }
    let paths: Vec<PathBuf> = args.iter().skip(1).map(PathBuf::from).collect();
    match (args.first().map(String::as_str), paths.as_slice()) {
        (None | Some("help" | "--help" | "-h"), _) => println!("{HELP}"),
        (Some("rig"), [character]) => print_rig(&load_rig(character)?),
        (Some("check"), [character, clips @ ..]) if !clips.is_empty() => return check_all(character, clips, json),
        (Some("look"), [character, clip, out]) => look(&load_rig(character)?, clip, out, before.as_deref())?,
        (Some("vary"), [character, clip, out]) => {
            return vary(&load_rig(character)?, clip, out, count as usize, keep as usize, seed);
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

fn number(args: &mut Vec<String>, name: &str, default: u64) -> Result<u64> {
    match option(args, name)? {
        Some(text) => text.parse().with_context(|| format!("{name} needs a whole number, not \"{text}\"")),
        None => Ok(default),
    }
}

fn look(rig: &Rig, path: &Path, out: &Path, before: Option<&Path>) -> Result<()> {
    let clip = Clip::load(path)?;
    let motion = solve(&clip, rig);
    let report = check(&clip, rig, &motion);
    let before = before.map(Clip::load).transpose()?.map(|old| solve(&old, rig));
    overview(&Renderer::new(rig)?, &clip, &motion, &report, before.as_ref())
        .save(out)
        .with_context(|| format!("cannot write {}", out.display()))?;
    println!("{}", out.display());
    Ok(())
}

fn vary(rig: &Rig, path: &Path, out: &Path, count: usize, keep: usize, seed: u64) -> Result<bool> {
    let clip = Clip::load(path)?;
    let found = search(&clip, rig, count, keep, seed)?;
    println!("tried {}, {} met every requirement", found.tried, found.passed);
    for (what, times) in &found.discarded {
        println!("     {times} discarded: {what}");
    }
    if found.best.is_empty() {
        println!("nothing to choose from: widen the ranges in [[vary]] or fix the poses first");
        return Ok(false);
    }
    std::fs::create_dir_all(out).with_context(|| format!("cannot create {}", out.display()))?;
    for (i, variant) in found.best.iter().enumerate() {
        let file = out.join(format!("{}.toml", i + 1));
        std::fs::write(&file, variant.clip.to_toml()?).with_context(|| format!("cannot write {}", file.display()))?;
        let values: Vec<String> =
            clip.vary.iter().zip(&variant.values).map(|(v, x)| format!("{} {x:.2}", v.name)).collect();
        println!("#{}  {}", i + 1, values.join("  "));
    }
    let sheet = out.join("sheet.png");
    variants(&Renderer::new(rig)?, &clip, &found.best)
        .save(&sheet)
        .with_context(|| format!("cannot write {}", sheet.display()))?;
    println!("{}", sheet.display());
    Ok(true)
}

fn load_rig(path: &Path) -> Result<Rig> {
    let (_, rig) = Character::load(path).with_context(|| format!("character {}", path.display()))?;
    Ok(rig)
}

fn print_rig(rig: &Rig) {
    for bone in Bone::all() {
        let p = rig.joints[&bone];
        println!(
            "{:<12} {:<14} left {:>6.3}  forward {:>6.3}  up {:>6.3}",
            bone.name(),
            rig.names[&bone],
            p.x,
            -p.y,
            p.z
        );
    }
    match &rig.weapon {
        Some(w) => println!("weapon       length {:.3}", w.tip.distance(w.grip)),
        None => println!("weapon       none"),
    }
}

fn check_all(character: &Path, clips: &[PathBuf], as_json: bool) -> Result<bool> {
    let rig = load_rig(character)?;
    let mut passed = true;
    let mut out = Vec::new();
    for path in clips {
        let clip = Clip::load(path)?;
        let report = check(&clip, &rig, &solve(&clip, &rig));
        passed &= report.passed();
        if as_json {
            out.push(json!({
                "clip": clip.name,
                "passed": report.passed(),
                "fastest": report.fastest.map(|(frame, speed)| json!({"frame": frame, "speed": speed})),
                "checks": report.checks.iter().map(|i| json!({
                    "what": i.what, "passed": i.passed(), "from": i.frames.start(), "to": i.frames.end(), "value": i.value, "limit": i.limit,
                })).collect::<Vec<_>>(),
            }));
            continue;
        }
        println!("{} {}", if report.passed() { "ok  " } else { "FAIL" }, clip.name);
        if let Some((frame, speed)) = report.fastest {
            println!("     weapon is fastest at frame {frame}: {speed:.1} units/s");
        }
        for (side, on) in &report.contacts {
            let line: String = on.iter().map(|c| if *c { '#' } else { '.' }).collect();
            println!("     foot_{} {line}", side.suffix());
        }
        for i in report.issues() {
            println!(
                "     frames {}-{}: {} ({:.3}, limit {})",
                i.frames.start(),
                i.frames.end(),
                i.what,
                i.value,
                i.limit
            );
        }
    }
    if as_json {
        println!("{}", serde_json::to_string_pretty(&out)?);
    }
    Ok(passed)
}

fn print_motion(rig: &Rig, path: &Path) -> Result<()> {
    let clip = Clip::load(path)?;
    let motion = solve(&clip, rig);
    let frames: Vec<_> = motion
        .frames
        .iter()
        .map(|f| {
            let bones: serde_json::Map<_, _> =
                Bone::all().into_iter().map(|b| (b.name(), json!(f.bones[&b].position.to_array()))).collect();
            json!({"bones": bones, "weapon_tip": f.weapon_tip.map(|t| t.to_array())})
        })
        .collect();
    println!("{}", json!({"clip": clip.name, "fps": clip.fps, "frames": frames}));
    Ok(())
}

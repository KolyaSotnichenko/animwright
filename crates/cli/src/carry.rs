//! Taking a whole set of clips to another character.

use std::path::Path;

use animwright_core::carry::carry;
use animwright_core::own::{MOTIONS, Player};
use animwright_core::{Character, Clip, Report, Rig, check, solve};
use animwright_project::{Author, Project};
use anyhow::{Context, Result, ensure};

use crate::work::load_rig;

/// A clip that was taken along, and how it does on the new body.
pub struct Carried {
    pub clip: String,
    /// The error says why the clip stayed behind.
    pub report: Result<(Clip, Report)>,
}

/// Copies every clip of one project into another and fits it to that character. What the person
/// likes goes along too. Clips that are already there are not touched.
pub fn carry_set(from: &Project, to: &Project) -> Result<(Rig, Vec<Carried>)> {
    let old = load_rig(&from.character())?;
    let new = load_rig(&to.character())?;
    let name = from.root().file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let set = from
        .clips()?
        .into_iter()
        .map(|clip| Carried { report: carry_one(from, to, &clip, &old, &new, &name), clip })
        .collect();
    let taste = from.taste()?;
    to.set_taste(|kept| {
        for one in taste {
            if !kept.contains(&one) {
                kept.push(one);
            }
        }
    })?;
    Ok((new, set))
}

/// Takes the motion files that were added to one character to another one, where the bones suit.
/// Returns the names of the files that stayed behind.
pub fn carry_motions(from: &Project, to: &Project) -> Result<Vec<String>> {
    let Ok(entries) = std::fs::read_dir(from.root().join(MOTIONS)) else { return Ok(Vec::new()) };
    let mut files: Vec<_> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e.eq_ignore_ascii_case("glb")))
        .collect();
    files.sort();
    if files.is_empty() {
        return Ok(Vec::new());
    }
    let character = Character::read(&to.character())?;
    let model = std::fs::read(to.root().join(&character.model))?;
    let mut player = Player::with_motions(&model, &character, to.root())?;
    let folder = to.root().join(MOTIONS);
    let mut left = Vec::new();
    for file in files {
        let target = folder.join(file.file_name().context("a motion file has a name")?);
        let name = file.file_stem().context("a motion file has a name")?.to_string_lossy().into_owned();
        // What is there already is not touched, as with clips.
        let taken = if target.exists() { None } else { std::fs::read(&file).ok() };
        match taken.and_then(|bytes| player.add_kept(&bytes).ok()) {
            Some((_, kept)) => {
                std::fs::create_dir_all(&folder)?;
                std::fs::write(&target, kept).with_context(|| format!("cannot write {}", target.display()))?;
            }
            None => left.push(name),
        }
    }
    Ok(left)
}

fn carry_one(from: &Project, to: &Project, clip: &str, old: &Rig, new: &Rig, name: &str) -> Result<(Clip, Report)> {
    let target = to.clip_path(clip)?;
    ensure!(!target.exists(), "{} is already there", target.display());
    let source = from.clip_path(clip)?;
    let text = std::fs::read_to_string(&source).with_context(|| format!("cannot read {}", source.display()))?;
    let text = carry(&text, old, new)?;
    std::fs::create_dir_all(target.parent().unwrap_or(Path::new("")))?;
    std::fs::write(&target, text).with_context(|| format!("cannot write {}", target.display()))?;
    to.record(clip, Author::Person, &format!("<{name}"))?;
    let clip = Clip::load(&target, new)?;
    let report = check(&clip, new, &solve(&clip, new));
    Ok((clip, report))
}

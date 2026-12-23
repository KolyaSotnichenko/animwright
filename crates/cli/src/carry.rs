//! Taking a whole set of clips to another character.

use std::path::Path;

use animwright_core::carry::carry;
use animwright_core::{Clip, Report, Rig, check, solve};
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

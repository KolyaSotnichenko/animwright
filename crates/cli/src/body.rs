//! Giving a skeleton to a model that has none, for the commands and the agent.

use std::fmt::Write;
use std::path::Path;

use animwright_autorig::{AutoRig, Kind, Side, Sight, Why, describe};
use animwright_core::Character;
use anyhow::{Result, bail};
use image::RgbImage;

pub struct Picture {
    pub image: RgbImage,
    pub text: String,
}

/// What kind of body the agent or the person named.
pub fn kind(name: Option<&str>) -> Result<Option<Kind>> {
    match name {
        None => Ok(None),
        Some("biped") => Ok(Some(Kind::Biped)),
        Some("creature") => Ok(Some(Kind::Creature)),
        Some(other) => bail!("kind must be biped or creature, not \"{other}\""),
    }
}

/// The sides named in a list such as `back,left`.
pub fn sides(list: Option<&str>) -> Result<Vec<Side>> {
    let names = list.unwrap_or_default().split(',').map(str::trim).filter(|n| !n.is_empty());
    let sides = names.map(Side::named).collect::<Result<Vec<_>>>()?;
    if sides.len() > 6 {
        bail!("name up to six sides");
    }
    Ok(sides)
}

/// Opens a model or its rig file and shows where the joints and the regions are.
pub fn joints(path: &Path, kind: Option<Kind>, guess: bool, sight: &Sight) -> Result<Picture> {
    let mut rig = AutoRig::open(path, kind.unwrap_or_default())?;
    if kind.is_some_and(|k| k != rig.file.kind) {
        bail!("{} already says another kind: change `kind` there", rig.path.display());
    }
    if guess {
        rig.guess()?;
    }
    let mut text = format!("{}\n", rig.path.display());
    let marks = rig.marks()?;
    // Someone who looks at the bare model does not ask about its joints.
    for (index, mark) in marks.iter().enumerate().filter(|_| !sight.plain) {
        let _ = writeln!(text, "{}", describe(&rig.model, index, mark));
    }
    for note in rig.notes()? {
        let _ = writeln!(text, "note: {note}");
    }
    let picture = rig.picture(sight)?;
    for line in &picture.regions {
        let _ = writeln!(text, "{line}");
    }
    // Their numbers matter only to someone who looks at a hand.
    let count =
        |side: &str| picture.fingers.iter().filter(|f| f.split(' ').next().unwrap_or("").ends_with(side)).count();
    if sight.near.as_deref().is_some_and(|n| n.starts_with("hand_")) {
        let _ = writeln!(text, "[fingers]\n{}", picture.fingers.join("\n"));
        if !picture.why.is_empty() {
            let _ = writeln!(text, "why, in percent of the height:\n  {}", picture.why.join("\n  "));
        }
    } else if rig.file.kind == Kind::Biped && !sight.plain {
        let _ = writeln!(text, "fingers found: {} left, {} right", count("_l"), count("_r"));
    }
    let missing = rig.missing();
    let _ = if rig.file.kind == Kind::Creature && marks.is_empty() {
        write!(
            text,
            "nothing sticks out of this body, so no joints were guessed: read them off the rulers and write them in the rig file, then look again"
        )
    } else if !missing.is_empty() {
        write!(text, "not marked yet: {}", missing.join(", "))
    } else {
        write!(text, "correct what is off in the rig file and look again, or go on with `bind`")
    };
    Ok(Picture { image: picture.image, text })
}

/// Builds the skeleton, writes the model and shows it in test poses. `progress` is told how far the
/// binding is, from 0 to 1.
pub fn bind(path: &Path, progress: &(dyn Fn(f32) + Sync)) -> Result<Picture> {
    let rig = AutoRig::open(path, Kind::default())?;
    let bound = rig.bind(progress)?;
    let saved = rig.save(&bound)?;
    let mut text = format!("wrote {} with {} bones\n", saved.model.display(), bound.bones.len());
    for line in &bound.regions {
        let _ = writeln!(text, "{line}");
    }
    // The torn ones are told among the lines above, with how far they tore.
    for hand in bound.whole.iter().filter(|h| h.why != Why::Torn) {
        let _ = writeln!(text, "{}", hand.describe());
    }
    for pose in &bound.poses {
        let torn: Vec<String> =
            pose.torn.iter().map(|t| format!("{} ({} edges, up to {:.1}x)", t.bone, t.edges, t.worst)).collect();
        let _ = match torn.as_slice() {
            [] if pose.damage.is_empty() && pose.open.is_empty() && pose.fingers.is_empty() => {
                writeln!(text, "{}: no torn skin", pose.name)
            }
            [] => Ok(()),
            _ => writeln!(text, "{}: skin stretched near {}", pose.name, torn.join(", ")),
        };
        for finger in &pose.fingers {
            let _ = writeln!(text, "{}: {finger}", pose.name);
        }
        for hand in &pose.open {
            let _ = writeln!(text, "{}: {hand} hardly closes, its knuckles may be too far out", pose.name);
        }
        for damage in &pose.damage {
            let _ = writeln!(text, "{}: {}", pose.name, damage.describe());
        }
    }
    if saved.new_character {
        let _ = writeln!(text, "wrote {}", saved.character.display());
    }
    // An older character.toml may belong to another model, and is not ours to change.
    let ours = std::fs::read_to_string(&saved.character)?;
    let model = toml::from_str::<toml::Table>(&ours).ok().and_then(|t| Some(t.get("model")?.as_str()?.to_owned()));
    if model.as_deref().map(Path::new) != Some(rig.file.output.as_path()) {
        let _ = write!(
            text,
            "{} is for another model and stays as it is. For this one it would be:\n{}",
            saved.character.display(),
            rig.character(&bound)?
        );
    } else {
        let ours_cloth = |text: &str| toml::from_str::<toml::Table>(text).ok().and_then(|t| t.get("cloth").cloned());
        let needed = rig.character(&bound)?;
        if !saved.new_character && ours_cloth(&needed) != ours_cloth(&ours) {
            let at = needed.find("[[cloth]]").unwrap_or(needed.len());
            let _ = writeln!(
                text,
                "{} was there before and stays as it is. If its [[cloth]] is not meant to differ, make it:\n{}",
                saved.character.display(),
                &needed[at..]
            );
        }
        let _ = match Character::load(&saved.character) {
            Ok(_) => write!(text, "{} can be animated now", saved.character.display()),
            Err(error) => write!(text, "the skeleton is done, but Animwright cannot animate it yet: {error}"),
        };
    }
    Ok(Picture { image: rig.test_picture(&bound)?, text })
}

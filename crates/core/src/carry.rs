//! Taking a clip to another character.
//!
//! Angles, directions and reach are the same for every body. Distances are not: a step of a tall
//! character is longer. Bodies also differ in proportion, so a step is made shorter when these legs
//! cannot make it. The text is edited in place, so comments and order stay as they were.

use toml_edit::{DocumentMut, Item, Table, TableLike, Value};

use crate::check::{Kind, check};
use crate::clip::{Channel, Clip};
use crate::rig::{Bone, Rig};
use crate::solve::solve;
use crate::{Error, Result};

const LIMITS: [&str; 5] = ["max_foot_slide", "max_below_ground", "max_reach_miss", "max_cloth_overlap", "max_overlap"];

/// The same clip for a character of another size. Fails when that character lacks what the clip moves.
pub fn carry(text: &str, from: &Rig, to: &Rig) -> Result<String> {
    Clip::parse(text)?.fits(to)?;
    let step = leg(to) / leg(from);
    let mut best: Option<(usize, String)> = None;
    // From the full step down to half of it, the longest one that breaks the least.
    for part in (10..=20).rev() {
        let text = resize(text, to, step * f64::from(part) / 20.0, to.scale / from.scale)?;
        let clip = Clip::parse(&text)?;
        clip.fits(to)?;
        let report = check(&clip, to, &solve(&clip, to));
        // A shorter step does nothing for cloth, clothes, fingers or the face.
        let of_body = |kind: Kind| !matches!(kind, Kind::Cloth | Kind::Pieces | Kind::Fingers | Kind::Face);
        let broken = report.checks.iter().filter(|c| !c.passed() && of_body(c.kind)).count();
        if best.as_ref().is_none_or(|(least, _)| broken < *least) {
            best = Some((broken, text));
        }
        if broken == 0 {
            break;
        }
    }
    best.map(|(_, text)| text).ok_or_else(|| Error::Invalid("the clip cannot be resized".into()))
}

fn resize(text: &str, rig: &Rig, step: f64, size: f64) -> Result<String> {
    let mut doc: DocumentMut = text.parse().map_err(|e: toml_edit::TomlError| Error::Invalid(e.to_string()))?;
    if let Some(require) = doc.get_mut("require").and_then(Item::as_table_like_mut) {
        for name in LIMITS {
            if let Some(value) = require.get_mut(name).and_then(Item::as_value_mut) {
                scale(value, size);
            }
        }
    }
    if let Some(poses) = doc.get_mut("pose").and_then(Item::as_table_like_mut) {
        for (_, pose) in poses.iter_mut() {
            pose.as_table_like_mut().into_iter().for_each(|p| scale_pose(p, rig, step));
        }
    }
    if let Some(advance) = doc.get_mut("advance").and_then(Item::as_table_like_mut) {
        scale_pose(advance, rig, step);
    }
    for key in tables(&mut doc, "key") {
        key.get_mut("set").and_then(Item::as_table_like_mut).into_iter().for_each(|p| scale_pose(p, rig, step));
    }
    for vary in tables(&mut doc, "vary") {
        let distance =
            |v: &Value| v.as_str().and_then(|c| rig.component(c)).is_some_and(|(name, _)| is_distance(name, rig));
        let channels = vary.get("channels").and_then(Item::as_array);
        // A range that is added to angles as well cannot be right for both.
        let far = channels.is_some_and(|c| !c.is_empty() && c.iter().all(distance));
        if far
            && vary.get("change").and_then(Item::as_str) == Some("add")
            && let Some(range) = vary.get_mut("range").and_then(Item::as_value_mut)
        {
            scale(range, step);
        }
    }
    Ok(doc.to_string())
}

fn tables<'a>(doc: &'a mut DocumentMut, name: &str) -> impl Iterator<Item = &'a mut Table> {
    doc.get_mut(name).and_then(Item::as_array_of_tables_mut).into_iter().flat_map(|a| a.iter_mut())
}

/// Length of a leg: from a foot up to the bone that carries the other feet too.
fn leg(rig: &Rig) -> f64 {
    let parent = |bone: Bone| rig.bones.iter().find(|b| b.bone == bone).and_then(|b| b.parent);
    let line = |bone: Bone| std::iter::successors(Some(bone), |b| parent(*b)).collect::<Vec<_>>();
    let legs: Vec<f64> = rig
        .feet
        .iter()
        .map(|foot| {
            let shared = |b: &Bone| rig.feet.iter().all(|other| line(other.bone).contains(b));
            let own: Vec<Bone> = line(foot.bone).into_iter().take_while(|b| !shared(b)).collect();
            own.windows(2).map(|pair| rig.joints[&pair[0]].distance(rig.joints[&pair[1]])).sum()
        })
        .collect();
    let mean = legs.iter().sum::<f64>() / legs.len().max(1) as f64;
    // Something without legs has only its size to go by.
    if mean > 0.0 { mean } else { rig.height }
}

fn is_distance(channel: &str, rig: &Rig) -> bool {
    // The parts of an object have names of their own, and only a place is given as left, forward and up.
    let of_object = |c: &Channel| c.name.ends_with("_slide") || c.parts.first() == Some(&"left");
    ["hips", "body"].contains(&channel)
        || rig.feet.iter().any(|f| f.name == channel)
        || rig.object.is_some() && rig.channel(channel).is_some_and(of_object)
}

fn scale_pose(pose: &mut dyn TableLike, rig: &Rig, by: f64) {
    for (name, value) in pose.iter_mut() {
        if is_distance(name.get(), rig)
            && let Some(value) = value.as_value_mut()
        {
            scale(value, by);
        }
    }
}

fn scale(value: &mut Value, by: f64) {
    if let Some(list) = value.as_array_mut() {
        return list.iter_mut().for_each(|v| scale(v, by));
    }
    let Some(number) = value.as_float().or(value.as_integer().map(|i| i as f64)) else { return };
    let decor = value.decor().clone();
    *value = Value::from((number * by * 1e4).round() / 1e4);
    *value.decor_mut() = decor;
}

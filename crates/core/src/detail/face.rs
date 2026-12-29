//! The face. A pose sets a few plain channels, and each is carried out with whatever the model
//! has: blend shapes under one of the usual names, or bones for the jaw and the eyes.

use std::collections::{BTreeMap, HashMap};

use glam::DVec3;

use super::{Add, Found, carried, speech};
use crate::biped::read_name;
use crate::check::{Check, Kind, worst};
use crate::clip::{Channel, Clip};
use crate::math::turn;
use crate::rig::{Bone, Character, Rig, Side, plain};
use crate::skeleton::Joints;
use crate::solve::Frame;
use crate::{Error, Result};

/// A blend shape by Apple's ARKit name, whether it has a left and a right half, and what other
/// makers call it.
const SHAPES: &[(&str, bool, &[&str])] = &[
    ("eyeBlink", true, &["blink", "eyesClosed", "eyeClose", "fcl_eye_close"]),
    ("eyeWide", true, &["wide"]),
    ("eyeSquint", true, &["squint"]),
    ("eyeLookUp", true, &[]),
    ("eyeLookDown", true, &[]),
    ("eyeLookIn", true, &[]),
    ("eyeLookOut", true, &[]),
    ("browInnerUp", false, &["browRaiseInner", "browsU_C"]),
    ("browOuterUp", true, &["browRaiseOuter", "browUp", "browsU"]),
    ("browDown", true, &["browDrop", "browLower", "browsD"]),
    ("jawOpen", false, &["mouthOpen", "aa", "viseme_aa", "a", "fcl_mth_a", "vrc.v_aa"]),
    ("mouthSmile", true, &["smile", "happy", "joy"]),
    ("mouthFrown", true, &["frown", "sad", "sorrow"]),
    ("mouthPucker", false, &["pucker", "kiss", "ou", "viseme_u", "u", "fcl_mth_u"]),
    ("mouthFunnel", false, &["funnel", "oh", "viseme_o", "o", "fcl_mth_o"]),
    ("mouthStretch", true, &["ee", "viseme_e", "ih", "viseme_i"]),
    ("mouthPress", true, &["viseme_pp"]),
    ("mouthClose", false, &["mouthClosed"]),
    ("mouthRollLower", false, &["viseme_ff"]),
    ("mouthUpperUp", true, &["lipUpperUp"]),
    ("mouthLowerDown", true, &["lipLowerDown"]),
    ("noseSneer", true, &["sneer", "noseWrinkle"]),
    ("cheekPuff", false, &["puff"]),
    ("cheekSquint", true, &["cheekRaise"]),
];

/// How far the jaw drops at `jaw = 1`, when it is a bone.
const JAW: f64 = 24.0;
/// Turns of the eyes that their shapes stand for, in degrees.
const EYE_UP: f64 = 20.0;
const EYE_DOWN: f64 = 25.0;
const EYE_ASIDE: f64 = 30.0;

#[derive(Debug, Clone, Default)]
pub struct Face {
    pub jaw: Option<Bone>,
    /// Bones of the eyes and their sides.
    pub eyes: Vec<(Side, Bone)>,
    /// Place in `Mesh::shapes` of each known shape, for the right and the left.
    known: HashMap<&'static str, [Option<usize>; 2]>,
    /// How far each shape moves the skin, in model units.
    reach: Vec<f64>,
}

pub(crate) fn find(
    joints: &Joints,
    taken: &HashMap<Bone, usize>,
    free: &dyn Fn(usize) -> bool,
    found: &mut Found,
    add: &mut Add,
) {
    let head = taken.get(&Bone::Head).copied();
    let below_head = |i: usize| head.is_none_or(|h| joints.line(i).skip(1).any(|p| p == h));
    let mut nodes: Vec<usize> = joints.all.iter().copied().filter(|i| free(*i) && below_head(*i)).collect();
    nodes.sort_by_key(|i| joints.line(*i).count());
    for node in nodes {
        let (base, side) = read_name(joints.names[node]);
        match (base.as_str(), side) {
            ("jaw" | "lowerjaw" | "jawroot" | "mandible", None) if found.jaw.is_none() => {
                found.jaw = Some(add(found, node, "jaw".into()));
            }
            ("eye" | "eyeball" | "faceeye" | "adjeye", Some(side)) if !found.eyes.contains_key(&side) => {
                let bone = add(found, node, format!("eye_{}", side.suffix()));
                found.eyes.insert(side, bone);
            }
            _ => {}
        }
    }
}

pub(crate) fn build(rig: &Rig, found: &Found, character: &Character) -> Result<Option<Face>> {
    let mut places: HashMap<String, usize> = HashMap::new();
    for (i, shape) in rig.mesh.shapes.iter().enumerate() {
        places.entry(plain(&shape.name)).or_insert(i);
        // Exporters put the name of the mesh before the name of the shape.
        if let Some((_, name)) = shape.name.rsplit_once(['.', ':']) {
            places.entry(plain(name)).or_insert(i);
        }
    }
    for (role, name) in &character.face {
        let sided = |(base, sided, _): &(&str, bool, &[&str])| {
            if *sided { *role == format!("{base}Left") || *role == format!("{base}Right") } else { role == base }
        };
        if !SHAPES.iter().any(sided) {
            return Err(Error::Invalid(format!(
                "[face]: \"{role}\" is not an ARKit name such as eyeBlinkLeft or jawOpen that the engine uses"
            )));
        }
        if !name.is_empty() && !places.contains_key(&plain(name)) {
            return Err(Error::Invalid(format!("[face]: the model has no blend shape \"{name}\"")));
        }
    }
    let mut known: HashMap<&'static str, [Option<usize>; 2]> = HashMap::new();
    // An object has no face. Its shapes move only by their own names.
    let shapes = if rig.kind == crate::rig::Kind::Object { &[] } else { SHAPES };
    for (base, sided, others) in shapes {
        let place = |side: Side| {
            let word = if side == Side::Left { "Left" } else { "Right" };
            let arkit = if *sided { format!("{base}{word}") } else { (*base).to_owned() };
            if let Some(name) = character.face.get(&arkit) {
                return places.get(&plain(name)).copied();
            }
            std::iter::once(base).chain(*others).find_map(|name| {
                let name = plain(name);
                let short = side.suffix();
                [format!("{name}{word}"), format!("{name}{short}"), format!("{word}{name}"), name.clone()]
                    .iter()
                    .find_map(|n| places.get(&plain(n)).copied())
            })
        };
        let pair = Side::BOTH.map(place);
        if pair.iter().any(Option::is_some) {
            known.insert(base, pair);
        }
    }
    let eyes: Vec<(Side, Bone)> = found.eyes.iter().map(|(s, b)| (*s, *b)).collect();
    if found.jaw.is_none() && eyes.is_empty() && rig.mesh.shapes.is_empty() {
        return Ok(None);
    }
    let reach = rig.mesh.shapes.iter().map(|s| s.moves.iter().map(|(_, m)| m.length()).fold(0.0, f64::max)).collect();
    Ok(Some(Face { jaw: found.jaw, eyes, known, reach }))
}

/// Name, default, names of the numbers, and the shapes of which at least one must exist.
type Plain = (&'static str, &'static [f64], &'static [&'static str], &'static [&'static str]);

const CHANNELS: &[Plain] = &[
    ("eyes", &[0.0, 0.0], &["pitch", "yaw"], &["eyeLookUp", "eyeLookDown", "eyeLookIn", "eyeLookOut"]),
    ("blink", &[0.0, 0.0], &["left", "right"], &["eyeBlink"]),
    ("squint", &[0.0], &[], &["eyeSquint", "eyeWide"]),
    ("brows", &[0.0, 0.0], &["inner", "outer"], &["browInnerUp", "browOuterUp", "browDown"]),
    ("jaw", &[0.0], &[], &["jawOpen"]),
    ("smile", &[0.0, 0.0], &["left", "right"], &["mouthSmile", "mouthFrown"]),
    ("lips", &[0.0, 0.0], &["round", "press"], &["mouthPucker", "mouthFunnel", "mouthStretch", "mouthPress"]),
    ("teeth", &[0.0], &[], &["mouthUpperUp", "mouthLowerDown"]),
    ("sneer", &[0.0], &[], &["noseSneer"]),
    ("puff", &[0.0], &[], &["cheekPuff"]),
];

/// The channel that sets one shape directly.
fn shape_channel(name: &str) -> String {
    let word: String = name.chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect();
    format!("shape_{word}")
}

pub(crate) fn channels(rig: &Rig) -> Vec<Channel> {
    let Some(face) = &rig.details.face else { return Vec::new() };
    let row = Some(if rig.kind == crate::rig::Kind::Object { "shapes" } else { "face" }.to_owned());
    let mut out: Vec<Channel> = CHANNELS
        .iter()
        .filter(|(name, _, _, needs)| {
            needs.iter().any(|n| face.known.contains_key(n))
                || (*name == "jaw" && face.jaw.is_some())
                || (*name == "eyes" && !face.eyes.is_empty())
        })
        .map(|(name, default, parts, _)| Channel {
            name: (*name).into(),
            default: default.to_vec(),
            parts: parts.to_vec(),
            row: row.clone(),
        })
        .collect();
    out.extend(rig.mesh.shapes.iter().map(|shape| Channel {
        name: shape_channel(&shape.name),
        default: vec![0.0],
        parts: Vec::new(),
        row: row.clone(),
    }));
    out
}

pub(crate) fn solve_frame(pose: &dyn Fn(&str) -> Vec<f64>, at: f64, clip: &Clip, rig: &Rig, frame: &mut Frame) {
    let Some(face) = &rig.details.face else { return };
    let get = |name: &str, count: usize| if rig.channel(name).is_some() { pose(name) } else { vec![0.0; count] };
    let mut values: BTreeMap<&str, f64> = BTreeMap::new();
    let spoken = speech::mouth(clip, at);

    let eyes = get("eyes", 2);
    let blink = get("blink", 2);
    let squint = get("squint", 1)[0];
    let brows = get("brows", 2);
    let smile = get("smile", 2);
    let lips = get("lips", 2);
    let round = lips[0] + spoken.round;
    // Lips that meet close the mouth, however far the jaw was going to drop.
    let jaw = (get("jaw", 1)[0].max(spoken.jaw)).clamp(0.0, 1.0) * (1.0 - spoken.press);
    let press = lips[1] + spoken.press;
    let sneer = get("sneer", 1)[0];
    let teeth = get("teeth", 1)[0];
    values.insert("eyeLookUp", (-eyes[0] / EYE_UP).max(0.0));
    values.insert("eyeLookDown", (eyes[0] / EYE_DOWN).max(0.0));
    values.insert("browInnerUp", brows[0].max(0.0));
    values.insert("browOuterUp", brows[1].max(0.0));
    values.insert("browDown", (-brows[0]).max(-brows[1]).max(0.0));
    values.insert("jawOpen", if face.jaw.is_some() { 0.0 } else { jaw });
    values.insert("mouthPucker", round.max(0.0) * 0.7);
    values.insert("mouthFunnel", round.max(0.0) * 0.5);
    values.insert("mouthStretch", (-round).max(0.0));
    values.insert("mouthPress", press.max(0.0) * 0.8);
    values.insert("mouthRollLower", spoken.bite.max(press.max(0.0) * 0.3));
    values.insert("mouthUpperUp", teeth.max(0.0) + spoken.bite * 0.4 + sneer.max(0.0) * 0.4);
    values.insert("mouthLowerDown", teeth.max(0.0) + (-round).max(0.0) * 0.2);
    values.insert("noseSneer", sneer);
    values.insert("cheekPuff", get("puff", 1)[0]);

    let mut weights = vec![0.0; rig.mesh.shapes.len()];
    for (name, places) in &face.known {
        for (i, side) in Side::BOTH.into_iter().enumerate() {
            let own = if side == Side::Left { 0 } else { 1 };
            // Looking to the left takes the left eye outwards and the right eye inwards.
            let aside = eyes[1] / EYE_ASIDE * side.sign();
            let value = match *name {
                "eyeBlink" => blink[own],
                // A lid that is shut has no further to go.
                "eyeSquint" => squint.max(0.0) * (1.0 - blink[own]),
                "eyeWide" => (-squint).max(0.0) * (1.0 - blink[own]),
                "eyeLookOut" => aside,
                "eyeLookIn" => -aside,
                "mouthSmile" => smile[own],
                "mouthFrown" => -smile[own],
                // A real smile lifts the cheeks.
                "cheekSquint" => smile[own] * 0.5,
                other => values.get(other).copied().unwrap_or(0.0),
            };
            // One shape for both sides counts once.
            if let Some(place) = places[i].filter(|p| i == 0 || places[0] != Some(*p)) {
                let value = if i == 0
                    && places[1] == Some(place)
                    && matches!(*name, "eyeBlink" | "mouthSmile" | "mouthFrown")
                {
                    let pair = if *name == "eyeBlink" { &blink } else { &smile };
                    (pair[0] + pair[1]) / 2.0 * if *name == "mouthFrown" { -1.0 } else { 1.0 }
                } else {
                    value
                };
                weights[place] += value.max(0.0);
            }
        }
    }
    for (weight, shape) in weights.iter_mut().zip(&rig.mesh.shapes) {
        *weight = (*weight + pose(&shape_channel(&shape.name))[0]).clamp(0.0, 1.0);
    }
    frame.shapes = weights;

    if let Some(bone) = face.jaw {
        let mut placed = carried(rig, frame, parent(rig, bone), bone);
        placed.turn *= turn(&[jaw * JAW, 0.0, 0.0]);
        frame.bones.insert(bone, placed);
    }
    for (_, bone) in &face.eyes {
        let mut placed = carried(rig, frame, parent(rig, *bone), *bone);
        placed.turn *= turn(&[eyes[0], eyes[1], 0.0]);
        frame.bones.insert(*bone, placed);
    }
}

fn parent(rig: &Rig, bone: Bone) -> Option<Bone> {
    rig.bones.iter().find(|b| b.bone == bone).and_then(|b| b.parent)
}

pub(crate) fn check(clip: &Clip, rig: &Rig, frames: &[Frame], checks: &mut Vec<Check>) {
    let Some(face) = &rig.details.face else { return };
    if let Some((_, bone)) = face.eyes.first() {
        let above = parent(rig, *bone).unwrap_or(rig.bones[0].bone);
        let turns: Vec<f64> = frames
            .iter()
            .map(|f| {
                let ahead = f.bones[&above].turn.transpose() * f.bones[bone].turn * DVec3::NEG_Y;
                ahead.dot(DVec3::NEG_Y).clamp(-1.0, 1.0).acos().to_degrees()
            })
            .collect();
        let limit = clip.require.max_eye_turn.unwrap_or(38.0);
        worst(Kind::Face, &turns, limit, "the eyes turn too far, turn the head as well".into(), checks);
    }
    if rig.mesh.shapes.is_empty() || rig.kind == crate::rig::Kind::Object {
        return;
    }
    // Shapes are made to be used alone. Several strong ones on the same skin tear it.
    let mut most: HashMap<u32, f64> = HashMap::new();
    for shape in &rig.mesh.shapes {
        for (vertex, by) in &shape.moves {
            let most = most.entry(*vertex).or_default();
            *most = most.max(by.length());
        }
    }
    // Both sides of a face move at once, and their shapes meet in the middle.
    for places in face.known.values().filter_map(|places| Some([places[0]?, places[1]?])).filter(|p| p[0] != p[1]) {
        let [right, left] = places.map(|p| &rig.mesh.shapes[p]);
        let other: HashMap<u32, DVec3> = left.moves.iter().copied().collect();
        for (vertex, by) in right.moves.iter().filter(|(v, _)| other.contains_key(v)) {
            let most = most.entry(*vertex).or_default();
            *most = most.max((*by + other[vertex]).length());
        }
    }
    let largest = face.reach.iter().copied().fold(1e-9, f64::max);
    let pulled: Vec<f64> = frames
        .iter()
        .map(|f| {
            let mut sum: HashMap<u32, DVec3> = HashMap::new();
            for (shape, weight) in rig.mesh.shapes.iter().zip(&f.shapes).filter(|(_, w)| **w > 0.01) {
                for (vertex, by) in &shape.moves {
                    *sum.entry(*vertex).or_default() += *by * *weight;
                }
            }
            sum.iter().map(|(v, by)| by.length() / most[v].max(largest * 0.25)).fold(0.0, f64::max)
        })
        .collect();
    worst(Kind::Face, &pulled, 1.35, "the face is pulled out of shape, use fewer channels at once".into(), checks);
}

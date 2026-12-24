//! Making a character out of a model that the person picked, and changing that choice later.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use animwright_cli::carry::carry_set;
use animwright_core::adopt::inspect;
use animwright_core::anatomy::PartKind;
use animwright_core::object::{Drive, candidates, posed};
use animwright_core::{Bone, Character, Motion, Rig};
use animwright_project::{CHARACTER, Project};
use animwright_view::{Renderer, View};
use anyhow::{Context, Result, bail};
use glam::DVec3;
use serde_json::{Value, json};

use crate::session;

/// What the window shows about a model: its joints, which bones they are, its pieces, and a picture
/// as soon as every needed bone is known. An object shows how its part called `part` moves.
pub fn examine(model: &Path, character: &Character, part: Option<&str>) -> Result<Value> {
    let bytes = std::fs::read(model).with_context(|| format!("cannot read {}", model.display()))?;
    let found = inspect(&bytes, character)?;
    let complete = found.missing().next().is_none();
    let mut out = json!({
        "joints": found.joints,
        "roles": found.roles.iter().map(|r| json!({"name": r.name, "node": r.node, "optional": r.optional})).collect::<Vec<_>>(),
        "kind": found.kind,
        "limbs": found.limbs.iter().map(|l| json!({"name": l.name, "kind": l.kind, "joints": l.joints})).collect::<Vec<_>>(),
        "parts": found.parts.iter().map(|p| json!({"name": p.name, "triangles": p.triangles, "held": p.held.map(|s| s.suffix())})).collect::<Vec<_>>(),
        "height": found.height,
        "scale": found.scale,
        "complete": complete,
    });
    if complete {
        let rig = Rig::from_glb(&bytes, character)?;
        if rig.object.is_some() {
            out["pieces"] = pieces(&bytes, character)?;
            out["channels"] = json!(channels(&rig));
        }
        let moving = part.filter(|_| rig.object.is_some());
        out["picture"] =
            json!(moving.map(|p| moves(&bytes, character, p, rig.height * 0.1)).unwrap_or_else(|| picture(&rig))?);
    }
    Ok(out)
}

/// `[left, forward, up]`, as `character.toml` has it.
fn shown(p: DVec3) -> [f64; 3] {
    [p.x, -p.y, p.z]
}

/// What can become a part of an object, and where it is.
fn pieces(model: &[u8], character: &Character) -> Result<Value> {
    let all = candidates(model, character)?;
    let one = |c: &animwright_core::object::Candidate| {
        // The front has the smallest y.
        let (low, high) = (c.low.with_y(c.high.y), c.high.with_y(c.low.y));
        json!({"node": c.node, "name": c.name, "parent": c.parent, "pivot": shown(c.pivot), "low": shown(low), "high": shown(high)})
    };
    Ok(all.iter().map(one).collect())
}

/// Every single number that a part can follow, such as "body.forward".
fn channels(rig: &Rig) -> Vec<String> {
    let numbers = rig.channels.iter().flat_map(|c| match c.parts.as_slice() {
        [] => vec![c.name.clone()],
        some => some.iter().map(|p| format!("{}.{p}", c.name)).collect(),
    });
    numbers.collect()
}

const HOT: [f32; 3] = [1.0, 0.42, 0.2];

/// The object with one part in colour, at both ends of its way and in the middle.
fn moves(model: &[u8], character: &Character, name: &str, step: f64) -> Result<String> {
    const SIZE: usize = 360;
    let mut character = character.clone();
    let part = character.part.iter_mut().find(|p| p.name == name).context("there is no such part")?;
    let track = part.kind == PartKind::Track;
    // What follows something else is shown moving alone.
    let free = |drive: &mut Option<Drive>, most: f64, end: &str| {
        let drive = drive.as_mut().filter(|d| d.axis.is_some() || track)?;
        let follows = drive.follows.take().is_some();
        drive.ratio = None;
        let limits = drive.limits.take().filter(|_| !follows);
        Some((format!("{name}{end}"), drive.axis, limits.unwrap_or([0.0, most])))
    };
    let way = free(&mut part.turn, 60.0, "_turn").or_else(|| free(&mut part.slide, step, "_slide"));
    let turns = way.as_ref().is_some_and(|w| w.0.ends_with("_turn"));

    let mut rig = Rig::from_glb(model, &character)?;
    paint(&mut rig, name);
    let frames = match &way {
        Some((channel, _, [low, high])) => {
            [*low, (low + high) / 2.0, *high].iter().map(|v| posed(&rig, channel, *v)).collect()
        }
        None => Motion::at_rest(&rig).frames,
    };
    let axis = way.as_ref().and_then(|w| w.1).unwrap_or([1.0, 0.0, 0.0]).map(f64::abs);
    let along = if axis[0] >= axis[1] && axis[0] >= axis[2] { 0 } else { usize::from(axis[2] > axis[1]) + 1 };
    // A turn is seen best along its axis, and a slide across it.
    let best = match (along, turns) {
        (0, true) | (1, false) => View::Right,
        _ if track => View::Right,
        (2, true) => View::Top,
        _ => View::Front,
    };
    let motion = Motion { frames };
    let renderer = Renderer::new(&rig)?;
    let columns = if way.is_some() { 3 } else { 1 };
    let views = [View::ThreeQuarter, best];
    let (across, down) = if way.is_some() { (columns, 2) } else { (2, 1) };
    let mut all = image::RgbaImage::new((SIZE * across) as u32, (SIZE * down) as u32);
    for (row, view) in views.into_iter().enumerate() {
        let framing = renderer.framing(view, &[&motion]);
        for (column, frame) in motion.frames.iter().take(columns).enumerate() {
            let cell = renderer.cutout(&framing, frame, SIZE as u32, false, None);
            let (x, y) = if way.is_some() { (column, row) } else { (row, 0) };
            image::imageops::replace(&mut all, &cell, (x * SIZE) as i64, (y * SIZE) as i64);
        }
    }
    session::picture(&all)
}

/// Gives a part and everything that it carries one colour.
fn paint(rig: &mut Rig, name: &str) {
    let Some(plan) = &rig.object else { return };
    let mut chosen: Vec<bool> = Vec::new();
    // What carries a piece comes before it.
    for piece in &plan.pieces {
        chosen.push(piece.name == name || piece.parent.is_some_and(|p| chosen[p]));
    }
    let bones: HashSet<Bone> =
        plan.pieces.iter().zip(&chosen).filter(|(_, c)| **c).flat_map(|(p, _)| p.bones.clone()).collect();
    let mesh = &mut rig.mesh;
    let of_part = |v: &usize| {
        let strongest = mesh.vertices[*v].weights.iter().max_by(|a, b| a.1.total_cmp(&b.1));
        strongest.is_some_and(|w| bones.contains(&w.0))
    };
    for triangle in &mut mesh.triangles {
        if triangle.vertices.iter().all(of_part) {
            (triangle.color, triangle.texture) = (HOT, None);
        }
    }
}

/// The model from the front and from the side, as the engine understands it.
fn picture(rig: &Rig) -> Result<String> {
    const SIZE: usize = 420;
    let motion = Motion::at_rest(rig);
    let renderer = Renderer::new(rig)?;
    let mut both = image::RgbaImage::new(SIZE as u32 * 2, SIZE as u32);
    for (i, view) in [View::Front, View::Right].into_iter().enumerate() {
        let cell = renderer.cutout(&renderer.framing(view, &[&motion]), &motion.frames[0], SIZE as u32, false, None);
        image::imageops::replace(&mut both, &cell, (i * SIZE) as i64, 0);
    }
    session::picture(&both)
}

/// A folder for a new character that does not exist yet.
pub fn free_folder(inside: &Path, name: &str) -> PathBuf {
    let mut folder = inside.join(name);
    let mut number = 2;
    while folder.exists() {
        folder = inside.join(format!("{name}-{number}"));
        number += 1;
    }
    folder
}

/// Puts the model and its `character.toml` into a folder. Never replaces what is there.
pub fn create(folder: &Path, model: &Path, name: &str, mut character: Character) -> Result<()> {
    if folder.join(CHARACTER).exists() {
        bail!("{} already has a character", folder.display());
    }
    let file = format!("{name}.glb");
    character.model = file.clone().into();
    // The model is read once more with the final choice, so that a folder that cannot be opened is never made.
    let bytes = std::fs::read(model).with_context(|| format!("cannot read {}", model.display()))?;
    Rig::from_glb(&bytes, &character)?;
    std::fs::create_dir_all(folder).with_context(|| format!("cannot create {}", folder.display()))?;
    let target = folder.join(&file);
    if !target.exists() {
        std::fs::write(&target, bytes).with_context(|| format!("cannot write {}", target.display()))?;
    }
    write(folder, &character)
}

/// Takes the clips of another character along. Returns the names of those that had to stay.
pub fn carry(from: &Project, folder: &Path) -> Result<Vec<String>> {
    let (_, set) = carry_set(from, &Project::open(folder)?)?;
    Ok(set.into_iter().filter(|c| c.report.is_err()).map(|c| c.clip).collect())
}

/// Changes the character of an open project.
pub fn change(folder: &Path, character: Character) -> Result<()> {
    let old = Character::read(&folder.join(CHARACTER))?;
    let character = Character { model: old.model, ..character };
    Rig::from_glb(&std::fs::read(folder.join(&character.model))?, &character)?;
    write(folder, &character)
}

/// The model may lie outside the character's folder, and then a copy of that folder has to get its own.
pub fn bring_model(from: &Path, folder: &Path) -> Result<()> {
    // A character of parts has a file of another form, and keeps its pictures beside it.
    let Ok(mut character) = Character::read(&folder.join(CHARACTER)) else { return Ok(()) };
    let model = from.join(&character.model);
    if character.model.is_relative() && folder.join(&character.model).is_file() {
        return Ok(());
    }
    let name = model.file_name().context("the character has no model")?;
    std::fs::copy(&model, folder.join(name)).with_context(|| format!("cannot copy {}", model.display()))?;
    character.model = name.into();
    write(folder, &character)
}

fn write(folder: &Path, character: &Character) -> Result<()> {
    let path = folder.join(CHARACTER);
    // In one step, because the window may be reading it.
    let temporary = path.with_extension(format!("new{}", std::process::id()));
    std::fs::write(&temporary, character.to_toml()?)
        .and_then(|()| std::fs::rename(&temporary, &path))
        .with_context(|| format!("cannot write {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_becomes_a_project() {
        let place = tempfile::tempdir().unwrap();
        let model = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/knight/Knight.glb");
        let character = Character { weapon: Some("1H_Sword".into()), ..Character::default() };
        let seen = examine(&model, &character, None).unwrap();
        assert_eq!(seen["complete"], true);
        assert!(seen["picture"].as_str().unwrap().starts_with("data:image/png"));

        let folder = free_folder(place.path(), "Hero");
        create(&folder, &model, "Hero", character.clone()).unwrap();
        assert!(create(&folder, &model, "Hero", character.clone()).is_err());
        assert_eq!(free_folder(place.path(), "Hero"), place.path().join("Hero-2"));
        let session = crate::session::Session::open(&folder).unwrap();
        assert!(session.project.clips().unwrap().is_empty());

        let knight = Project::open(model.parent().unwrap()).unwrap();
        assert!(carry(&knight, &folder).unwrap().is_empty());
        let clips = session.project.clips().unwrap();
        assert_eq!(clips, knight.clips().unwrap());
        assert_eq!(session.project.history(&clips[0]).unwrap().versions[0].note, "<knight");

        change(&folder, Character { hide: vec!["2H_Sword".into()], ..character }).unwrap();
        let read = Character::read(&folder.join(CHARACTER)).unwrap();
        assert_eq!((read.hide.len(), read.model), (1, "Hero.glb".into()));
    }

    #[test]
    fn a_wolf_is_a_creature() {
        let model = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/wolf/Wolf.glb");
        let seen = examine(&model, &Character::default(), None).unwrap();
        assert_eq!(seen["kind"], "creature");
        let seen =
            examine(&model, &Character { kind: animwright_core::rig::Kind::Creature, ..Character::default() }, None)
                .unwrap();
        assert_eq!(seen["complete"], true);
        assert_eq!(seen["limbs"].as_array().unwrap().iter().filter(|l| l["kind"] == "leg").count(), 4);
    }

    #[test]
    fn an_object_shows_what_can_move_and_how() {
        let example = |name: &str| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples").join(name);
        let turret = Character::read(&example("turret/character.toml")).unwrap();
        let bare = Character { part: vec![], ..turret.clone() };
        let model = example("turret/Turret.glb");
        let seen = examine(&model, &bare, None).unwrap();
        let nodes: Vec<&str> = seen["pieces"].as_array().unwrap().iter().map(|p| p["node"].as_str().unwrap()).collect();
        assert!(["turret", "Group#1", "Group#2"].iter().all(|n| nodes.contains(n)), "{nodes:?}");
        // Every piece can be written into the file as it is called here.
        for node in &nodes {
            let part = animwright_core::anatomy::Part {
                name: "one".into(),
                bones: vec![(*node).into()],
                ..Default::default()
            };
            examine(&model, &Character { part: vec![part], ..bare.clone() }, Some("one")).unwrap();
        }
        let still = examine(&model, &turret, None).unwrap()["picture"].clone();
        let moving = examine(&model, &turret, Some("barrel_l")).unwrap();
        assert_ne!(still, moving["picture"]);
        assert!(moving["channels"].as_array().unwrap().contains(&json!("body.forward")));

        let digger = Character::read(&example("digger/character.toml")).unwrap();
        for part in ["tread_l", "wheel_l_1", "boom_rod", "boom"] {
            examine(&example("digger/Digger.glb"), &digger, Some(part)).unwrap();
        }
    }

    #[test]
    fn a_missing_bone_is_shown_and_not_saved() {
        let place = tempfile::tempdir().unwrap();
        let model = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/knight/Knight.glb");
        let mut character = Character::default();
        character.bones.insert("head".into(), String::new());
        let seen = examine(&model, &character, None).unwrap();
        assert_eq!(seen["complete"], false);
        assert!(seen["picture"].is_null());
        assert!(create(&place.path().join("x"), &model, "x", character).is_err());
        assert!(!place.path().join("x").exists());
    }

    #[test]
    fn a_kept_character_takes_its_model_along() {
        let place = tempfile::tempdir().unwrap();
        let (old, new) = (place.path().join("work/zoo"), place.path().join("kept/zoo"));
        std::fs::create_dir_all(old.join("clips")).unwrap();
        let knight = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/knight");
        std::fs::copy(knight.join("Knight.glb"), place.path().join("work/Knight.glb")).unwrap();
        let text = std::fs::read_to_string(knight.join(CHARACTER)).unwrap();
        std::fs::write(old.join(CHARACTER), text.replace("\"Knight.glb\"", "\"../Knight.glb\"")).unwrap();
        std::fs::copy(knight.join("idle.toml"), old.join("clips/idle.toml")).unwrap();

        let project = Project::open(&old).unwrap();
        project.copy_to(&new).unwrap();
        bring_model(project.root(), &new).unwrap();
        project.report_moved(&new).unwrap();
        assert_eq!(project.moved(), Some(new.clone()));
        assert_eq!(Project::open(&new).unwrap().clips().unwrap(), ["clips/idle.toml"]);
        std::fs::remove_dir_all(place.path().join("work")).unwrap();
        assert!(animwright_cli::work::Figure::load(&new.join(CHARACTER)).is_ok());
        assert!(project.copy_to(&project.root().join("inside")).is_err());
    }
}

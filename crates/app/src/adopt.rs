//! Making a character out of a model that the person picked, and changing that choice later.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use animwright_cli::carry::{carry_motions, carry_set};
use animwright_core::adopt::inspect;
use animwright_core::anatomy::PartKind;
use animwright_core::object::{Drive, candidates, posed};
use animwright_core::rig::Kind;
use animwright_core::textures::{self, Missing};
use animwright_core::{Bone, Character, Motion, Rig};
use animwright_project::{CHARACTER, Project};
use animwright_view::{Renderer, View};
use anyhow::{Context, Result, bail};
use glam::DVec3;
use rayon::prelude::*;
use serde_json::{Value, json};

use crate::session;

/// What the window asked about models before. The person goes back and forth between pieces and
/// settings, and a large model takes seconds to examine.
#[derive(Default)]
pub struct Examined {
    /// The answers, the latest last. Without the pictures of moving parts.
    known: Mutex<Vec<(String, Arc<Value>)>>,
    /// Pictures of moving parts, by the same key and the name of the part.
    moving: Mutex<Vec<(String, String)>>,
    /// The pieces of an object and its picture at rest, which no motion of a part changes.
    objects: Mutex<Vec<(String, Arc<Object>)>>,
    /// The object that was examined last, as it was built, for the picture of its part. Only one: a
    /// large model takes much room.
    built: Mutex<Vec<(String, Arc<Rig>)>>,
    /// How many times a model was really examined, a part drawn, and the object built again for it.
    #[cfg(test)]
    work: [std::sync::atomic::AtomicUsize; 3],
}

struct Object {
    pieces: Value,
    picture: String,
}

/// How many answers of each sort are kept.
const KEPT: usize = 16;

fn recall<T: Clone>(all: &Mutex<Vec<(String, T)>>, key: &str) -> Option<T> {
    let all = all.lock().unwrap_or_else(PoisonError::into_inner);
    all.iter().find(|(k, _)| k == key).map(|(_, value)| value.clone())
}

fn remember<T>(all: &Mutex<Vec<(String, T)>>, key: String, value: T) {
    let mut all = all.lock().unwrap_or_else(PoisonError::into_inner);
    all.retain(|(k, _)| *k != key);
    all.push((key, value));
    let too_many = all.len().saturating_sub(KEPT);
    all.drain(..too_many);
}

impl Examined {
    /// What the window shows about a model: its joints, which bones they are, its pieces, and a
    /// picture as soon as every needed bone is known. For an object it also shows how its part
    /// called `part` moves, under `moving`.
    pub fn examine(&self, model: &Path, character: &Character, part: Option<&str>) -> Result<Value> {
        let stamp = std::fs::metadata(model).map(|m| (m.modified().ok(), m.len()));
        let stamp = stamp.with_context(|| format!("cannot read {}", model.display()))?;
        let file = format!("{} {stamp:?}", model.display());
        let key = format!("{file} {}", serde_json::to_string(character)?);
        let mut out = match recall(&self.known, &key) {
            Some(known) => Value::clone(&known),
            None => {
                let found = self.look(&file, &key, model, character)?;
                // A missing picture may be put in its place any moment.
                if found["missing"].is_null() {
                    remember(&self.known, key.clone(), Arc::new(found.clone()));
                }
                found
            }
        };
        let object = character.kind == Kind::Object && out["complete"] == true;
        if let Some(part) = part.filter(|_| object) {
            let base = key;
            let key = format!("{base} {part}");
            let picture = match recall(&self.moving, &key) {
                Some(picture) => picture,
                None => {
                    #[cfg(test)]
                    self.work[1].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let step = out["height"].as_f64().unwrap_or(1.0) * character.scale.unwrap_or(1.0) * 0.1;
                    let built = recall(&self.built, &base).filter(|_| as_built(character, part));
                    let picture = match built {
                        Some(rig) => moves(Rig::clone(&rig), character, part, step)?,
                        None => {
                            #[cfg(test)]
                            self.work[2].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            let shown = alone(character, part, step)?.0;
                            moves(Rig::from_glb(&read(model)?.0, &shown)?, character, part, step)?
                        }
                    };
                    remember(&self.moving, key, picture.clone());
                    picture
                }
            };
            out["moving"] = json!(picture);
        }
        Ok(out)
    }

    fn look(&self, file: &str, key: &str, model: &Path, character: &Character) -> Result<Value> {
        #[cfg(test)]
        self.work[0].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let (bytes, missing) = read(model)?;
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
            "forward": found.forward,
            "complete": complete,
        });
        if !missing.is_empty() {
            out["missing"] = json!(missing);
        }
        if complete {
            let rig = Rig::from_glb(&bytes, character)?;
            if rig.object.is_none() {
                out["picture"] = json!(picture(&rig)?);
                return Ok(out);
            }
            out["channels"] = json!(channels(&rig));
            let bare = format!("{file} {:?} {:?} {:?}", character.hide, character.scale, character.forward);
            let object = match recall(&self.objects, &bare) {
                Some(object) => object,
                None => {
                    let (pieces, picture) = rayon::join(|| pieces(&bytes, character), || picture(&rig));
                    let object = Arc::new(Object { pieces: pieces?, picture: picture? });
                    if out["missing"].is_null() {
                        remember(&self.objects, bare, object.clone());
                    }
                    object
                }
            };
            out["pieces"] = object.pieces.clone();
            out["picture"] = json!(object.picture);
            if out["missing"].is_null() {
                let mut built = self.built.lock().unwrap_or_else(PoisonError::into_inner);
                *built = vec![(key.to_owned(), Arc::new(rig))];
            }
        }
        Ok(out)
    }
}

/// The model with the pictures that lie beside it, and those that it names and that are not there.
fn read(model: &Path) -> Result<(Vec<u8>, Vec<Missing>)> {
    let bytes = std::fs::read(model).with_context(|| format!("cannot read {}", model.display()))?;
    let (whole, missing) = textures::embed(&bytes, model.parent().unwrap_or(Path::new("")))?;
    Ok((whole.unwrap_or(bytes), missing))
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

/// Whether the part is shown moving by itself as it is, so that the object as built shows it.
fn as_built(character: &Character, name: &str) -> bool {
    let part = character.part.iter().find(|p| p.name == name);
    part.is_some_and(|p| {
        p.kind != PartKind::Track
            && [&p.turn, &p.slide].into_iter().flatten().all(|d| d.follows.is_none() && d.ratio.is_none())
    })
}

/// How a part is shown to move, and between what.
type Way = Option<(String, Option<[f64; 3]>, [f64; 2])>;

/// The character with the part moving alone, and the way it is shown to go.
fn alone(character: &Character, name: &str, step: f64) -> Result<(Character, Way)> {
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
    Ok((character, way))
}

/// The object with one part in colour, at both ends of its way and in the middle. `rig` is the object
/// built as `alone` or, where `as_built` holds, as `character` says.
fn moves(mut rig: Rig, character: &Character, name: &str, step: f64) -> Result<String> {
    const SIZE: usize = 360;
    let way = alone(character, name, step)?.1;
    let track = character.part.iter().any(|p| p.name == name && p.kind == PartKind::Track);
    let turns = way.as_ref().is_some_and(|w| w.0.ends_with("_turn"));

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
    let cells: Vec<_> = views
        .into_iter()
        .enumerate()
        .flat_map(|(row, view)| {
            let framing = renderer.framing(view, &[&motion]);
            let moving = way.is_some();
            motion.frames.iter().take(columns).enumerate().map(move |(column, frame)| {
                let (x, y) = if moving { (column, row) } else { (row, 0) };
                (framing, frame, x, y)
            })
        })
        .collect();
    let drawn: Vec<_> = cells
        .into_par_iter()
        .map(|(framing, frame, x, y)| (renderer.cutout(&framing, frame, SIZE as u32, false, None), x, y))
        .collect();
    for (cell, x, y) in drawn {
        image::imageops::replace(&mut all, &cell, (x * SIZE) as i64, (y * SIZE) as i64);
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
    let [front, side] = [View::Front, View::Right].map(|view| (renderer.framing(view, &[&motion]), &motion.frames[0]));
    let draw = |(framing, frame): (_, &_)| renderer.cutout(&framing, frame, SIZE as u32, false, None);
    let (front, side) = rayon::join(|| draw(front), || draw(side));
    for (i, cell) in [front, side].into_iter().enumerate() {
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
    let bytes = read(model)?.0;
    Rig::from_glb(&bytes, &character)?;
    std::fs::create_dir_all(folder).with_context(|| format!("cannot create {}", folder.display()))?;
    let target = folder.join(&file);
    if !target.exists() {
        std::fs::write(&target, bytes).with_context(|| format!("cannot write {}", target.display()))?;
    }
    write(folder, &character)
}

/// Takes the clips and the added motions of another character along. Returns the names of those
/// that had to stay.
pub fn carry(from: &Project, folder: &Path) -> Result<Vec<String>> {
    let to = Project::open(folder)?;
    let (_, set) = carry_set(from, &to)?;
    let mut left: Vec<String> = set.into_iter().filter(|c| c.report.is_err()).map(|c| c.clip).collect();
    left.extend(carry_motions(from, &to)?);
    Ok(left)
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
    let to = folder.join(name);
    std::fs::write(&to, read(&model)?.0).with_context(|| format!("cannot write {}", to.display()))?;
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

    fn examine(model: &Path, character: &Character, part: Option<&str>) -> Result<Value> {
        Examined::default().examine(model, character, part)
    }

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
    fn added_motions_go_to_another_character_and_can_be_removed() {
        let place = tempfile::tempdir().unwrap();
        let knight = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/knight/Knight.glb");
        let folder = |name: &str, model: &Path| {
            let folder = place.path().join(name);
            create(&folder, model, name, Character::default()).unwrap();
            folder
        };
        let (old, new) = (folder("old", &knight), folder("new", &knight));
        let human = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/human/human.glb");
        let session = crate::session::Session::open(&old).unwrap();
        // A file of the knight's bones: his own, with the animations.
        session.add_motion(&std::fs::read(&knight).unwrap(), "moves").unwrap();
        let from = Project::open(&old).unwrap();

        assert_eq!(carry(&from, &new).unwrap(), Vec::<String>::new());
        assert!(new.join("motions/moves.glb").is_file());
        // Carried again, what is there is left alone and said to be.
        assert_eq!(carry(&from, &new).unwrap(), ["moves"]);
        // Other bones: the file stays behind, and is named.
        let other = place.path().join("other");
        let example = human.parent().unwrap();
        create(&other, &human, "other", Character::read(&example.join(CHARACTER)).unwrap()).unwrap();
        assert_eq!(carry(&from, &other).unwrap(), ["moves"]);
        assert!(!other.join("motions/moves.glb").exists());

        let session = crate::session::Session::open(&new).unwrap();
        let own = |session: &crate::session::Session| session.overview().unwrap()["own"].as_array().unwrap().clone();
        let all = own(&session);
        let added: Vec<_> = all.iter().filter(|o| !o["file"].is_null()).collect();
        assert!(!added.is_empty() && added.iter().all(|o| o["file"] == "moves.glb"));
        let in_model = all.iter().find(|o| o["file"].is_null()).unwrap()["name"].as_str().unwrap();
        assert!(session.remove_motion(in_model).is_err());
        session.remove_motion(added[0]["name"].as_str().unwrap()).unwrap();
        assert!(!new.join("motions/moves.glb").exists());
        let (session, done) = session.reread();
        done.unwrap();
        assert_eq!(own(&session).len(), all.len() - added.len());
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
        assert_eq!(still, moving["picture"]);
        assert_ne!(still, moving["moving"]);
        assert!(moving["channels"].as_array().unwrap().contains(&json!("body.forward")));

        let digger = Character::read(&example("digger/character.toml")).unwrap();
        for part in ["tread_l", "wheel_l_1", "boom_rod", "boom"] {
            examine(&example("digger/Digger.glb"), &digger, Some(part)).unwrap();
        }
    }

    #[test]
    fn what_has_not_changed_is_not_examined_again() {
        let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/turret");
        let turret = Character::read(&example.join("character.toml")).unwrap();
        let model = example.join("Turret.glb");
        let seen = Examined::default();
        let work = || [0, 1].map(|i| seen.work[i].load(std::sync::atomic::Ordering::Relaxed));
        let first = seen.examine(&model, &turret, None).unwrap();
        assert_eq!(work(), [1, 0]);
        // Choosing a piece and going back.
        assert_eq!(seen.examine(&model, &turret, None).unwrap(), first);
        let barrel = seen.examine(&model, &turret, Some("barrel_l")).unwrap();
        assert_eq!(seen.examine(&model, &turret, Some("barrel_l")).unwrap(), barrel);
        seen.examine(&model, &turret, Some("barrel_r")).unwrap();
        assert_eq!(work(), [1, 2]);
        // A real change is looked at, and what was seen before stays.
        let larger = Character { scale: Some(2.0), ..turret.clone() };
        assert_ne!(seen.examine(&model, &larger, None).unwrap()["picture"], Value::Null);
        seen.examine(&model, &turret, None).unwrap();
        assert_eq!(work(), [2, 2]);
        // Both barrels move by themselves, so their pictures came from the object as it was examined.
        assert_eq!(seen.work[2].load(std::sync::atomic::Ordering::Relaxed), 0);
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

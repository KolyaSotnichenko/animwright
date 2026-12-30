//! An opened project and everything the window shows about it.
//!
//! What was read of a character never changes. A change of its files makes a new `Session`, so slow work
//! keeps the one it started with and holds up nothing else.

use std::collections::HashMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use animwright_cli::work::Figure;
use animwright_core::check::{Kind, strike_path};
use animwright_core::own::{Fit, MOTIONS, Player};
use animwright_core::shell::Harm;
use animwright_core::{Bone, Character, Clip, Motion, Report, Rig, check, solve};
use animwright_project::{Author, Project, Version, shelf};
use animwright_sprites::{Atlas, Settings, bake};
use animwright_view::{Renderer, View};
use anyhow::{Context, Result};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use glam::DQuat;
use image::codecs::jpeg::JpegEncoder;
use serde_json::{Value, json};

use crate::flat;

pub struct Session {
    pub project: Project,
    /// Which reading of a character this is, so that the page knows when to load the model again.
    pub read: u64,
    figure: Arc<Figure>,
    /// Plays the animations that the model came with.
    player: Arc<Option<Player>>,
    /// Of `character.toml` and of the model, as they were when they were read.
    sources: [Option<Stamp>; 3],
    // Every change of a file asks for the whole list again, and solving every clip takes seconds.
    /// Name and checks of each clip file.
    measured: Mutex<HashMap<PathBuf, (Stamp, Value)>>,
    /// Which version each clip file holds.
    current: Mutex<HashMap<PathBuf, Found>>,
}

/// A file that cannot be read and has not been written for this long is as it was meant to be.
const SETTLED: Duration = Duration::from_secs(3);

/// Whether a file was written a moment ago, for a list that was begun at `began` and has come to the
/// file at `looked`. It is counted from the beginning of the list: the clips before this one may take
/// long to solve, and that does not make the file any older. A time further ahead than any clock of a
/// file system is off says nothing, and the window would ask again for ever.
fn fresh(written: SystemTime, began: SystemTime, looked: SystemTime) -> bool {
    began.duration_since(written).is_ok_and(|age| age < SETTLED)
        || written.duration_since(began).is_ok() && written.duration_since(looked).map_or(true, |ahead| ahead < SETTLED)
}

/// A new number for every reading.
fn reading() -> u64 {
    static LAST: AtomicU64 = AtomicU64::new(0);
    LAST.fetch_add(1, Ordering::Relaxed) + 1
}

/// What is kept here is only ever added whole, so a panic elsewhere spoils nothing.
fn kept<T>(cache: &Mutex<T>) -> MutexGuard<'_, T> {
    cache.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Time of the last change and length of a file.
type Stamp = (SystemTime, u64);
/// Number and time of the versions of a clip, which say whether the history is the same.
type Known = Vec<(u32, u64)>;
/// The version that was found, and what the file and the history were then.
type Found = (Stamp, Known, Option<u32>);

/// Clips with such names are animations of the model file.
const OWN: &str = "own:";

/// None for a character of parts, whose file has another form.
fn player(project: &Project) -> Option<Player> {
    let character = Character::read(&project.character()).ok()?;
    let model = std::fs::read(project.root().join(&character.model)).ok()?;
    Player::with_motions(&model, &character, project.root()).ok()
}

impl Session {
    pub fn open(root: &Path) -> Result<Self> {
        let project = Project::open(root)?;
        let figure = Figure::load(&project.character())?;
        let sources = sources(&project);
        let player = player(&project);
        Ok(Self::new(project, Arc::new(figure), Arc::new(player), sources))
    }

    fn new(project: Project, figure: Arc<Figure>, player: Arc<Option<Player>>, sources: [Option<Stamp>; 3]) -> Self {
        let (measured, current) = Default::default();
        Self { project, read: reading(), figure, player, sources, measured, current }
    }

    /// Whether the model or `character.toml` changed since they were read.
    pub fn stale(&self) -> bool {
        sources(&self.project) != self.sources
    }

    /// The same character read again. What was measured belongs to the character as it was, and is not
    /// taken along. When the reading fails, the old body stays and the mistake comes with it, once.
    pub fn reread(&self) -> (Self, Result<()>) {
        let sources = sources(&self.project);
        let (figure, player, done) = match Figure::load(&self.project.character()) {
            Ok(figure) => (Arc::new(figure), Arc::new(player(&self.project)), Ok(())),
            Err(error) => (self.figure.clone(), self.player.clone(), Err(error)),
        };
        (Self::new(self.project.clone(), figure, player, sources), done)
    }

    /// Everything but motion: the clip list, checks of the whole set, marks and what the agent is doing.
    pub fn overview(&self) -> Result<Value> {
        let began = SystemTime::now();
        let project = &self.project;
        let marks = project.marks()?;
        let mut clips = Vec::new();
        for id in project.clips()? {
            let history = project.history(&id)?;
            let current = self.current(&id, &history.versions);
            let mut item = json!({
                "id": id,
                "versions": history.versions,
                "accepted": history.accepted,
                "current": current,
                "stamp": format!("{:?}", stamp(&project.clip_path(&id)?).map(|s| s.0)),
                "variants": project.variants(&id)?,
            });
            merge(&mut item, self.measured(&id, &project.clip_path(&id)?, began));
            clips.push(item);
        }
        Ok(json!({
            "root": project.root(),
            "temporary": shelf::temporary(project.root()),
            "name": project.root().file_name().map(|n| n.to_string_lossy()),
            "flat": matches!(*self.figure, Figure::Flat(_)),
            // A character of parts has a file of another form.
            "kind": Character::read(&project.character()).ok().map(|c| c.kind),
            "sprites": Settings::load(project.root()).map_or_else(|e| json!({ "error": format!("{e:#}") }), |s| json!(s)),
            "clips": clips,
            "own": self.own_list(),
            "marks": marks,
            "taste": project.taste()?,
            "activity": project.activity()?,
            "hold": project.on_hold(),
            "now": animwright_project::now(),
        }))
    }

    /// Name of a clip and its checks, or what is wrong with it. Solved again only after a change.
    fn measured(&self, id: &str, path: &Path, began: SystemTime) -> Value {
        let now = stamp(path);
        let looked = SystemTime::now();
        // Not held while the clip is solved.
        if let Some((then, value)) = kept(&self.measured).get(path)
            && now == Some(*then)
        {
            return value.clone();
        }
        let mut value = self
            .measure(path)
            .unwrap_or_else(|error| json!({ "name": id.trim_end_matches(".toml"), "error": format!("{error:#}") }));
        // What was written a moment ago may be only half there. The window looks again, and nothing is kept.
        if value["error"].is_string() && now.is_some_and(|(written, _)| fresh(written, began, looked)) {
            value["unsettled"] = true.into();
        } else if let Some(now) = now {
            kept(&self.measured).insert(path.to_owned(), (now, value.clone()));
        }
        value
    }

    fn measure(&self, path: &Path) -> Result<Value> {
        let (name, checks, passed) = match &*self.figure {
            Figure::Solid(rig) => {
                let clip = Clip::load(path, rig)?;
                let report = check(&clip, rig, &solve(&clip, rig));
                (clip.name.clone(), checks(&clip, &report, rig.height), report.passed())
            }
            Figure::Flat(puppet) => {
                let clip = puppet.clip(path)?;
                let report = puppet.check(&clip, &puppet.solve(&clip));
                (clip.name.clone(), flat::checks(&clip, &report), report.passed())
            }
        };
        Ok(json!({ "name": name, "checks": checks, "passed": passed }))
    }

    /// The animations of the model and of the added motion files. `file` names the file of the latter.
    fn own_list(&self) -> Vec<Value> {
        let Some(player) = self.player.as_ref() else { return Vec::new() };
        let one = |o: animwright_core::own::Own| {
            let file = player.file(&o.name).and_then(|f| f.file_name()).map(|f| f.to_string_lossy().into_owned());
            json!({ "id": format!("{OWN}{}", o.name), "name": o.name, "file": file })
        };
        player.list().into_iter().map(one).collect()
    }

    /// One clip with its motion. Without a version it is the file as it is now.
    pub fn clip(&self, id: &str, version: Option<u32>) -> Result<Value> {
        if let Some((rig, clip, motion)) = self.own(id)? {
            return Ok(json!({
                "name": clip.name, "frames": clip.frames, "fps": clip.fps, "loop": clip.looped, "keys": [], "rows": [],
                "contacts": {}, "checks": [], "fastest": null, "motion": placements(rig, &motion), "shapes": shapes(&motion), "striker": "weapon",
                "tip": motion.frames.iter().filter_map(|f| f.weapon_tip).map(|p| p.as_vec3().to_array()).collect::<Vec<_>>(),
            }));
        }
        self.clip_at(&self.file(id, version)?)
    }

    /// An animation of the model file, if `id` names one.
    fn own(&self, id: &str) -> Result<Option<(&Rig, Clip, Motion)>> {
        let (Some(name), Figure::Solid(rig), Some(player)) = (id.strip_prefix(OWN), &*self.figure, &*self.player)
        else {
            return Ok(None);
        };
        let (clip, motion) = player.clip(rig, name)?;
        Ok(Some((rig, clip, motion)))
    }

    fn atlas(&self, id: &str, version: Option<u32>, settings: &Settings) -> Result<Atlas> {
        match self.own(id)? {
            Some((rig, clip, motion)) => bake(rig, &clip, &motion, settings),
            None => self.figure.sprites(&self.file(id, version)?, settings),
        }
    }

    fn file(&self, id: &str, version: Option<u32>) -> Result<PathBuf> {
        match version {
            Some(number) => self.project.version_path(id, number),
            None => self.project.clip_path(id),
        }
    }

    /// The clip as sprites: the atlas as a picture, and where everything is in it.
    pub fn sprites(&self, id: &str, version: Option<u32>, settings: &Settings) -> Result<Value> {
        let atlas = self.atlas(id, version, settings)?;
        Ok(json!({
            "image": picture(&atlas.image()?)?,
            "data": atlas.data("")?,
            "durations": atlas.durations,
            "size": atlas.size()?,
        }))
    }

    /// Writes the atlas beside the character. Returns the picture's place.
    pub fn save_sprites(&self, id: &str, version: Option<u32>) -> Result<PathBuf> {
        let root = self.project.root();
        let atlas = self.atlas(id, version, &Settings::load(root)?)?;
        Ok(atlas.save(&root.join("sprites"))?.image)
    }

    /// How the animations of a motion file suit the open character.
    pub fn motion_fit(&self, motion: &[u8], name: &str) -> Result<Fit> {
        Ok(self.player()?.fit(motion, name)?)
    }

    /// Keeps a motion file beside the character, where its animations are found from then on.
    /// Returns the names that they got.
    pub fn add_motion(&self, motion: &[u8], name: &str) -> Result<Vec<String>> {
        let character = Character::read(&self.project.character())?;
        let model = std::fs::read(self.project.root().join(&character.model))?;
        // From the disk, so that the names are free also when another file was added a moment ago.
        let mut player = Player::with_motions(&model, &character, self.project.root())?;
        let (fit, file) = player.add(motion, name)?;
        let folder = self.project.root().join(MOTIONS);
        std::fs::create_dir_all(&folder).with_context(|| format!("cannot create {}", folder.display()))?;
        let free = std::iter::once(format!("{name}.glb")).chain((2..).map(|n| format!("{name}-{n}.glb")));
        let path = free.map(|f| folder.join(f)).find(|p| !p.exists()).context("no free name")?;
        // In one step, because the window reads the folder when it changes.
        let temporary = path.with_extension(format!("new{}", std::process::id()));
        std::fs::write(&temporary, file)
            .and_then(|()| std::fs::rename(&temporary, &path))
            .with_context(|| format!("cannot write {}", path.display()))?;
        Ok(fit.animations)
    }

    /// Deletes the motion file that an added animation came from, with all that is in it.
    pub fn remove_motion(&self, name: &str) -> Result<()> {
        let file = self.player()?.file(name).context("this animation is in the model and stays there")?;
        std::fs::remove_file(file).with_context(|| format!("cannot delete {}", file.display()))
    }

    fn player(&self) -> Result<&Player> {
        self.player.as_ref().as_ref().context("this character cannot play animations of a file")
    }

    pub fn variant(&self, id: &str, index: usize) -> Result<Value> {
        self.clip_at(&self.variant_file(id, index)?)
    }

    pub fn rest(&self) -> Value {
        let rig = match &*self.figure {
            Figure::Solid(rig) => rig,
            Figure::Flat(puppet) => return flat::rest(puppet),
        };
        json!({
            "name": "", "frames": 1, "fps": 30, "loop": true, "keys": [], "rows": [], "contacts": {}, "checks": [],
            "fastest": null, "motion": placements(rig, &Motion::at_rest(rig)), "shapes": [], "striker": "weapon", "tip": [],
        })
    }

    fn clip_at(&self, path: &Path) -> Result<Value> {
        let rig = match &*self.figure {
            Figure::Solid(rig) => rig,
            Figure::Flat(puppet) => return Ok(flat::clip(puppet, &puppet.clip(path)?)),
        };
        let clip = Clip::load(path, rig)?;
        let motion = solve(&clip, rig);
        let report = check(&clip, rig, &motion);
        let mut rows: Vec<(&str, Vec<f64>)> = Vec::new();
        for channel in &rig.channels {
            let Some(name) = channel.row.as_deref().filter(|r| *r != "weapon" || rig.weapon.is_some()) else {
                continue;
            };
            let keys = clip.channel_keys(channel).into_iter().map(|(frame, ..)| frame);
            match rows.iter_mut().find(|(row, _)| *row == name) {
                Some((_, frames)) => frames.extend(keys),
                None => rows.push((name, keys.collect())),
            }
        }
        for (_, frames) in &mut rows {
            frames.sort_by(f64::total_cmp);
            frames.dedup();
        }
        let contacts: serde_json::Map<_, _> =
            rig.feet.iter().zip(&report.contacts).map(|(foot, on)| (foot.name.clone(), json!(on))).collect();
        Ok(json!({
            "name": clip.name,
            "frames": clip.frames,
            "fps": clip.fps,
            "loop": clip.looped,
            "keys": clip.keys.iter().map(|k| json!({"frame": k.frame, "phase": k.phase, "pose": k.pose})).collect::<Vec<_>>(),
            "rows": rows.iter().map(|(name, keys)| json!({"name": name, "keys": keys})).collect::<Vec<_>>(),
            "contacts": contacts,
            "checks": checks(&clip, &report, rig.height),
            "fastest": report.fastest.map(|f| f.0),
            "motion": placements(rig, &motion), "shapes": shapes(&motion),
            "striker": clip.striker(),
            "tip": strike_path(&clip, rig, &motion).iter().map(|p| p.as_vec3().to_array()).collect::<Vec<_>>(),
        }))
    }

    /// The model as one block: the length of a JSON header, the header, then 16 numbers per
    /// triangle corner (position, texture place, colour, four bones, four weights), then for each blend
    /// shape the corners that it moves, each with its number and how far it goes.
    pub fn model(&self) -> Result<Vec<u8>> {
        let rig = match &*self.figure {
            Figure::Solid(rig) => rig,
            Figure::Flat(puppet) => return Ok(block(&flat::model(puppet)?, &[])),
        };
        let bones = &rig.bones;
        let places: HashMap<Bone, usize> = bones.iter().enumerate().map(|(i, b)| (b.bone, i)).collect();
        let index = |bone: &Bone| places[bone] as f32;
        let mesh = &rig.mesh;
        let mut order: Vec<_> = mesh.triangles.iter().collect();
        order.sort_by_key(|t| t.texture);
        let mut groups: Vec<(Option<usize>, usize)> = Vec::new();
        let mut numbers: Vec<f32> = Vec::with_capacity(order.len() * 48);
        for triangle in &order {
            match groups.last_mut() {
                Some((texture, count)) if *texture == triangle.texture => *count += 3,
                _ => groups.push((triangle.texture, 3)),
            }
            for corner in triangle.vertices {
                let vertex = &mesh.vertices[corner];
                numbers.extend(vertex.position.as_vec3().to_array());
                numbers.extend(vertex.uv);
                numbers.extend(triangle.color);
                let mut weights = vertex.weights.clone();
                weights.sort_by(|a, b| b.1.total_cmp(&a.1));
                weights.truncate(4);
                let total: f64 = weights.iter().map(|w| w.1).sum();
                let part = |i: usize| weights.get(i);
                numbers.extend((0..4).map(|i| part(i).map_or(0.0, |w| index(&w.0))));
                numbers.extend((0..4).map(|i| part(i).map_or(0.0, |w| (w.1 / total) as f32)));
            }
        }
        let corners = numbers.len() / 16;
        let mut corners_of = vec![Vec::new(); mesh.vertices.len()];
        let soup = order.iter().flat_map(|t| t.vertices);
        soup.enumerate().for_each(|(corner, vertex)| corners_of[vertex].push(corner));
        let mut shapes = Vec::with_capacity(mesh.shapes.len());
        for shape in &mesh.shapes {
            let before = numbers.len();
            for (vertex, by) in &shape.moves {
                for corner in &corners_of[*vertex as usize] {
                    numbers.push(*corner as f32);
                    numbers.extend(by.as_vec3().to_array());
                }
            }
            shapes.push((numbers.len() - before) / 4);
        }
        let textures: Vec<String> = mesh
            .textures
            .iter()
            .map(|bytes| {
                let kind = if bytes.starts_with(&[0xff, 0xd8]) { "jpeg" } else { "png" };
                format!("data:image/{kind};base64,{}", STANDARD.encode(bytes))
            })
            .collect();
        let header = json!({
            "bones": bones.iter().map(|b| b.name.as_str()).collect::<Vec<_>>(),
            "names": belonging(rig),
            "parents": bones.iter().map(|b| b.parent.map(|p| places[&p])).collect::<Vec<_>>(),
            "joints": bones.iter().map(|b| rig.joints[&b.bone].as_vec3().to_array()).collect::<Vec<_>>(),
            "weapon": rig.weapon.as_ref().map(|w| [w.grip.as_vec3().to_array(), w.tip.as_vec3().to_array()]),
            "groups": groups,
            "corners": corners,
            "shapes": shapes,
            "textures": textures,
        });
        Ok(block(&header, &numbers))
    }

    /// Small pictures of some frames, side by side.
    pub fn strip(&self, id: &str, version: Option<u32>, frames: &[usize], size: usize) -> Result<String> {
        let mut strip = image::RgbaImage::new((size * frames.len().max(1)) as u32, size as u32);
        let (rig, mut motion) = match (self.own(id)?, &*self.figure) {
            (Some((rig, _, motion)), _) => (rig, motion),
            (None, Figure::Solid(rig)) => (&**rig, solve(&Clip::load(&self.file(id, version)?, rig)?, rig)),
            (None, Figure::Flat(puppet)) => {
                let clip = puppet.clip(&self.file(id, version)?)?;
                flat::strip(puppet, &clip, frames, size as u32, &mut strip);
                return picture(&strip);
            }
        };
        // Only what is shown decides the size, so that small pictures stay readable.
        motion.frames = frames.iter().map(|i| motion.frames[(*i).min(motion.frames.len() - 1)].clone()).collect();
        let renderer = Renderer::new(rig)?;
        let framing = renderer.framing(View::ThreeQuarter, &[&motion]);
        for (i, frame) in motion.frames.iter().enumerate() {
            let cell = renderer.cutout(&framing, frame, size as u32, false, None);
            image::imageops::replace(&mut strip, &cell, (i * size) as i64, 0);
        }
        picture(&strip)
    }

    /// A small picture for the list of characters.
    pub fn portrait(&self, clip: Option<&str>, size: usize) -> Result<String> {
        let ids = clip.map(str::to_owned).into_iter().chain(self.project.clips()?);
        let first = ids.into_iter().find_map(|id| self.strip(&id, None, &[0], size).ok());
        match (&*self.figure, first) {
            (_, Some(picture)) => Ok(picture),
            (Figure::Solid(rig), None) => {
                let motion = Motion::at_rest(rig);
                let renderer = Renderer::new(rig)?;
                picture(&renderer.cutout(
                    &renderer.framing(View::ThreeQuarter, &[&motion]),
                    &motion.frames[0],
                    size as u32,
                    false,
                    None,
                ))
            }
            (Figure::Flat(_), None) => Ok(String::new()),
        }
    }

    pub fn use_variant(&self, id: &str, index: usize) -> Result<u32> {
        let file = self.variant_file(id, index)?;
        self.project.replace(id, &file, Author::Person, &format!("#{}", index + 1))
    }

    pub fn reject_variant(&self, id: &str, index: usize, why: &str) -> Result<()> {
        let mut variants = self.project.variants(id)?.context("this clip has no variants")?;
        variants.items.get_mut(index).context("there is no such variant")?.rejected = Some(why.to_owned());
        self.project.set_variants(&variants)
    }

    pub fn restore(&self, id: &str, number: u32) -> Result<u32> {
        self.project.replace(id, &self.project.version_path(id, number)?, Author::Person, &format!("v{number}"))
    }

    fn variant_file(&self, id: &str, index: usize) -> Result<PathBuf> {
        let variants = self.project.variants(id)?.context("this clip has no variants")?;
        Ok(variants.items.into_iter().nth(index).context("there is no such variant")?.file)
    }

    /// The version that the file holds now. None while it has changes that nobody has looked at.
    fn current(&self, id: &str, versions: &[Version]) -> Option<u32> {
        let path = self.project.clip_path(id).ok()?;
        let at = stamp(&path)?;
        let known: Known = versions.iter().map(|v| (v.number, v.at)).collect();
        if let Some((then, of, found)) = kept(&self.current).get(&path)
            && *then == at
            && *of == known
        {
            return *found;
        }
        let now = std::fs::read(&path).ok()?;
        let same = |v: &&Version| {
            self.project.version_path(id, v.number).ok().and_then(|p| std::fs::read(p).ok()).is_some_and(|t| t == now)
        };
        let found = versions.iter().rev().find(same).map(|v| v.number);
        kept(&self.current).insert(path, (at, known, found));
        found
    }
}

/// What the bones of cloth, hair, fingers and the face are part of, so that the window can say that
/// instead of their own names: a cloth by its name, anything else by the row of the timeline.
fn belonging(rig: &Rig) -> serde_json::Map<String, Value> {
    let mut names = serde_json::Map::new();
    let mut put = |bone: Bone, value: Value| drop(names.insert(rig.name(bone).to_owned(), value));
    for cloth in &rig.details.cloth {
        for bone in cloth.chains.iter().flatten() {
            put(*bone, json!(["cloth", cloth.name]));
        }
    }
    for hand in &rig.details.hands {
        for joint in hand.fingers.iter().flat_map(|f| &f.joints) {
            put(joint.bone, json!(["row", format!("fingers_{}", hand.side.suffix())]));
        }
    }
    for bone in rig.details.face.iter().flat_map(|f| f.jaw.into_iter().chain(f.eyes.iter().map(|e| e.1))) {
        put(bone, json!(["row", "face"]));
    }
    names
}

/// Length of a JSON header, the header, and numbers after it.
fn block(header: &Value, numbers: &[f32]) -> Vec<u8> {
    let mut header = header.to_string().into_bytes();
    header.resize(header.len().next_multiple_of(4), b' ');
    let mut out = (header.len() as u32).to_le_bytes().to_vec();
    out.extend(header);
    out.extend(numbers.iter().flat_map(|n| n.to_le_bytes()));
    out
}

pub fn jpeg(image: &image::RgbImage) -> Result<String> {
    let mut bytes = Cursor::new(Vec::new());
    JpegEncoder::new_with_quality(&mut bytes, 88).encode_image(image)?;
    Ok(format!("data:image/jpeg;base64,{}", STANDARD.encode(bytes.into_inner())))
}

/// A picture with its transparent places, for the page.
pub fn picture(image: &image::RgbaImage) -> Result<String> {
    let mut bytes = Cursor::new(Vec::new());
    image.write_to(&mut bytes, image::ImageFormat::Png)?;
    Ok(format!("data:image/png;base64,{}", STANDARD.encode(bytes.into_inner())))
}

fn placements(rig: &Rig, motion: &Motion) -> Vec<Vec<f32>> {
    let bones = &rig.bones;
    let mut before = vec![DQuat::IDENTITY; bones.len()];
    motion
        .frames
        .iter()
        .map(|frame| {
            let mut numbers = Vec::with_capacity(bones.len() * 8);
            for (bone, before) in bones.iter().zip(&mut before) {
                let placed = &frame.bones[&bone.bone];
                let mut turn = DQuat::from_mat3(&placed.turn);
                // The same turn has two spellings. Keep to one, so that blending takes the short way.
                if turn.dot(*before) < 0.0 {
                    turn = -turn;
                }
                *before = turn;
                numbers.extend(placed.position.as_vec3().to_array());
                numbers.extend(turn.as_quat().to_array());
                numbers.push(placed.size as f32);
            }
            numbers
        })
        .collect()
}

/// How strong each blend shape is in every frame. Empty when nothing on the face moves.
fn shapes(motion: &Motion) -> Vec<Vec<f32>> {
    if motion.frames.iter().all(|f| f.shapes.iter().all(|w| *w == 0.0)) {
        return Vec::new();
    }
    motion.frames.iter().map(|f| f.shapes.iter().map(|w| *w as f32).collect()).collect()
}

fn checks(clip: &Clip, report: &Report, height: f64) -> Vec<Value> {
    Kind::ALL
        .into_iter()
        .filter_map(|kind| {
            let worst = report.worst(kind)?;
            let hit = kind == Kind::Hit;
            // A piece over the body is told in places and lengths, not in shares of what is allowed.
            let damage = worst.damage.as_ref().map(|(frame, d)| {
                let harm = match d.harm {
                    Harm::Through => "through",
                    Harm::Lifted => "lifted",
                    Harm::Apart => "apart",
                    Harm::Crushed => "crushed",
                };
                // For a crushed piece the percent of its surface that is left, else a length in metres.
                let crushed = d.harm == Harm::Crushed;
                let measure = if crushed { f64::from(d.worst) } else { f64::from(d.worst) / 100.0 * height };
                let allowed = if crushed {
                    100.0 - (100.0 - measure) / worst.value.max(1e-9)
                } else {
                    measure / worst.value.max(1e-9)
                };
                json!({ "harm": harm, "piece": d.piece, "at": d.at, "places": d.places,
                    "measure": measure, "allowed": allowed, "frame": frame })
            });
            Some(json!({
                "damage": damage,
                "kind": kind.name(),
                // A warning fails nothing, so it counts as passed and is marked.
                "passed": worst.passed() || !worst.counts(),
                "warning": !worst.passed() && !worst.counts(),
                "value": if hit { report.fastest?.0 as f64 } else { worst.value },
                "limit": if hit { clip.require.hit_frame? as f64 } else { worst.limit },
                "from": worst.frames.start(),
                "to": worst.frames.end(),
                "what": worst.what,
            }))
        })
        .collect()
}

fn merge(into: &mut Value, extra: Value) {
    if let (Value::Object(into), Value::Object(extra)) = (into, extra) {
        into.extend(extra);
    }
}

fn stamp(path: &Path) -> Option<Stamp> {
    let file = std::fs::metadata(path).ok()?;
    Some((file.modified().ok()?, file.len()))
}

fn sources(project: &Project) -> [Option<Stamp>; 3] {
    let model = Character::read(&project.character()).ok().map(|c| project.root().join(c.model));
    [stamp(&project.character()), model.and_then(|m| stamp(&m)), stamp(&project.root().join(MOTIONS))]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session() -> (tempfile::TempDir, Session) {
        let folder = tempfile::tempdir().unwrap();
        let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/knight");
        for name in ["Knight.glb", "character.toml", "attack.toml"] {
            std::fs::copy(example.join(name), folder.path().join(name)).unwrap();
        }
        let session = Session::open(folder.path()).unwrap();
        (folder, session)
    }

    #[test]
    fn the_model_block_is_complete() {
        let (_folder, session) = session();
        let block = session.model().unwrap();
        let size = u32::from_le_bytes(block[..4].try_into().unwrap()) as usize;
        let header: Value = serde_json::from_slice(&block[4..4 + size]).unwrap();
        let corners: u64 = header["groups"].as_array().unwrap().iter().map(|g| g[1].as_u64().unwrap()).sum();
        assert_eq!(block.len() - 4 - size, corners as usize * 16 * 4);
        assert_eq!(header["parents"].as_array().unwrap().iter().filter(|p| p.is_null()).count(), 1);
    }

    #[test]
    fn a_broken_clip_is_listed_with_its_mistake() {
        let (folder, session) = session();
        let path = folder.path().join("attack.toml");
        let good = std::fs::read_to_string(&path).unwrap();
        session.project.record("attack.toml", Author::Agent, "").unwrap();
        std::fs::write(&path, format!("{good}\npose = [")).unwrap();
        let clip = &session.overview().unwrap()["clips"][0];
        assert!(clip["error"].is_string() && clip["current"].is_null());
        assert_eq!(session.restore("attack.toml", 1).unwrap(), 3);
        let clip = &session.overview().unwrap()["clips"][0];
        assert_eq!(clip["passed"], true);
        assert_eq!(clip["current"], 3);
        assert_eq!(session.clip("attack.toml", None).unwrap()["motion"].as_array().unwrap().len(), 27);
    }

    #[test]
    fn a_file_does_not_grow_old_while_the_clips_before_it_are_solved() {
        let began = SystemTime::now();
        let slow = began + SETTLED * 10;
        let second = Duration::from_secs(1);
        assert!(fresh(began - second, began, slow));
        // Written while the list was being made.
        assert!(fresh(began + SETTLED * 5, began, slow));
        // A clock of a file system that is a little ahead.
        assert!(fresh(slow + second, began, slow));
        assert!(!fresh(began - SETTLED * 2, began, slow));
        assert!(!fresh(slow + SETTLED * 2, began, slow));
    }

    #[test]
    fn a_half_written_clip_is_listed_at_once_and_looked_at_again() {
        let (folder, session) = session();
        let path = folder.path().join("walk.toml");
        let good = std::fs::read_to_string(folder.path().join("attack.toml")).unwrap();
        std::fs::write(&path, "name = \"wal").unwrap();
        let listed = || session.overview().unwrap()["clips"][1].clone();
        let clip = listed();
        assert!(clip["error"].is_string() && clip["unsettled"] == true, "{clip}");
        // The rest arrives.
        std::fs::write(&path, good.replacen("attack", "walk", 1)).unwrap();
        let clip = listed();
        assert!(clip["error"].is_null() && clip["unsettled"].is_null() && clip["name"] == "walk", "{clip}");
        // One that has been broken for a while is not waited for.
        std::fs::write(&path, "name = \"wal").unwrap();
        let old = SystemTime::now() - SETTLED * 2;
        std::fs::File::options().write(true).open(&path).unwrap().set_modified(old).unwrap();
        let clip = listed();
        assert!(clip["error"].is_string() && clip["unsettled"].is_null(), "{clip}");
    }

    /// Writes a file and leaves its time as it was, so that only the cache can hide the change.
    fn change_unseen(path: &Path, text: &str) {
        let time = std::fs::metadata(path).unwrap().modified().unwrap();
        std::fs::write(path, text).unwrap();
        std::fs::File::options().write(true).open(path).unwrap().set_modified(time).unwrap();
    }

    #[test]
    fn a_clip_is_solved_again_only_after_a_change() {
        let (folder, mut session) = session();
        let path = folder.path().join("attack.toml");
        session.project.record("attack.toml", Author::Agent, "").unwrap();
        let first = session.overview().unwrap()["clips"][0].clone();
        assert_eq!((&first["name"], &first["current"]), (&json!("attack"), &json!(1)));

        let renamed = std::fs::read_to_string(&path).unwrap().replacen("\"attack\"", "\"attacK\"", 1);
        change_unseen(&path, &renamed);
        assert_eq!(session.overview().unwrap()["clips"][0], first);

        std::fs::write(&path, format!("{renamed}\n")).unwrap();
        let edited = session.overview().unwrap()["clips"][0].clone();
        assert_eq!((&edited["name"], &edited["current"]), (&json!("attacK"), &Value::Null));
        session.project.record("attack.toml", Author::Agent, "").unwrap();
        assert_eq!(session.overview().unwrap()["clips"][0]["current"], 2);

        // An edit of character.toml throws away what was measured, although the clip looks the same.
        change_unseen(&path, &format!("{}\n", renamed.replacen("attacK", "attaCK", 1)));
        assert_eq!(session.overview().unwrap()["clips"][0]["name"], "attacK");
        let character = folder.path().join("character.toml");
        let text = std::fs::read_to_string(&character).unwrap();
        std::fs::write(&character, format!("{text}\n")).unwrap();
        assert!(session.stale());
        let before = session.read;
        let (again, done) = session.reread();
        done.unwrap();
        session = again;
        assert!(session.read > before && !session.stale());
        assert_eq!(session.overview().unwrap()["clips"][0]["name"], "attaCK");

        // A file that cannot be read keeps the body of before, and is not read over and over.
        std::fs::write(&character, "model = ").unwrap();
        let (again, done) = session.reread();
        assert!(done.is_err() && !again.stale() && again.model().is_ok());
    }

    #[test]
    fn the_window_knows_every_check() {
        let words = include_str!("../ui/words.js");
        for kind in Kind::ALL {
            assert!(words.contains(&format!("\n  {}: [t(", kind.name())), "{} has no words", kind.name());
        }
    }

    #[test]
    fn a_character_of_parts_opens_like_any_other() {
        let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/knight-2d");
        let folder = tempfile::tempdir().unwrap();
        for file in std::fs::read_dir(example).unwrap() {
            let file = file.unwrap();
            std::fs::copy(file.path(), folder.path().join(file.file_name())).unwrap();
        }
        let session = Session::open(folder.path()).unwrap();
        let overview = session.overview().unwrap();
        assert_eq!((&overview["flat"], &overview["clips"][0]["passed"]), (&json!(true), &json!(true)));
        let clip = session.clip("attack.toml", None).unwrap();
        assert_eq!(clip["motion"].as_array().unwrap().len(), clip["frames"].as_u64().unwrap() as usize + 1);
        assert!(session.model().unwrap().len() > 1000);
        assert!(session.strip("attack.toml", None, &[0, 11], 80).unwrap().starts_with("data:image/png"));
        let sprites = session.sprites("attack.toml", None, &Settings::default()).unwrap();
        assert_eq!(sprites["data"]["animations"].as_array().unwrap().len(), 1);
        assert!(session.save_sprites("attack.toml", None).unwrap().is_file());
    }

    #[test]
    fn the_small_bones_are_told_by_what_they_belong_to() {
        let (_folder, session) = session();
        let block = session.model().unwrap();
        let size = u32::from_le_bytes(block[..4].try_into().unwrap()) as usize;
        let header: Value = serde_json::from_slice(&block[4..4 + size]).unwrap();
        let bones = header["bones"].as_array().unwrap();
        let cape: Vec<&Value> = bones.iter().filter(|b| b.as_str().unwrap().starts_with("cape_")).collect();
        assert!(!cape.is_empty());
        for bone in cape {
            assert_eq!(header["names"][bone.as_str().unwrap()], json!(["cloth", "cape"]));
        }
        assert!(header["names"]["head"].is_null());
    }

    #[test]
    fn a_model_turns_into_sprites() {
        let (_folder, session) = session();
        let settings = Settings { size: 64, frames: 6, ..Settings::default() };
        let sprites = session.sprites("attack.toml", None, &settings).unwrap();
        assert_eq!(sprites["data"]["animations"].as_array().unwrap().len(), 8);
        assert_eq!(sprites["durations"].as_array().unwrap().len(), 6);
    }
}

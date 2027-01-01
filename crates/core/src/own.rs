//! The animations that a model file already has, and those of motion files kept beside the character,
//! played on the engine's bones. A motion file is a GLB without a model: its bones are found in the
//! model by their names.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use glam::{DMat3, DMat4, DQuat, DVec3, Quat, Vec3};
use gltf::animation::{Interpolation, util::ReadOutputs};
use serde::Serialize;
use serde_json::{Value, json};

use crate::export::glb;
use crate::rig::{Bone, Character, Kind, Rig, engine, plain, shape_name};
use crate::skeleton::Skeleton;
use crate::solve::{Frame, Motion, Placed};
use crate::{Clip, Error, Result, clean, object};

/// Ten minutes of motion are a mistake in the file rather than a clip.
const LONGEST: f64 = 600.0;
const FPS: f64 = 30.0;

/// An animation in a model file.
#[derive(Debug, Clone, PartialEq)]
pub struct Own {
    pub name: String,
    pub seconds: f64,
}

/// Where the motion files of a character lie, beside its `character.toml`.
pub const MOTIONS: &str = "motions";

/// The nodes that the animations of a file move for longer than an instant.
pub(crate) fn moved(document: &gltf::Document) -> impl Iterator<Item = gltf::Node<'_>> {
    let channels = document.animations().flat_map(|a| a.channels().collect::<Vec<_>>());
    channels.filter_map(|channel| {
        let long = channel.sampler().input().max().and_then(|max| max.get(0)?.as_f64());
        let turns = channel.target().property() != gltf::animation::Property::MorphTargetWeights;
        (turns && long.is_some_and(|seconds| seconds > 0.0)).then(|| channel.target().node())
    })
}

/// The names of the nodes that the motion files of a character move.
pub(crate) fn moved_by_files(folder: &Path) -> BTreeSet<String> {
    let files = std::fs::read_dir(folder.join(MOTIONS)).into_iter().flatten().flatten().map(|entry| entry.path());
    let mut out = BTreeSet::new();
    for file in files.filter(|path| path.extension().is_some_and(|e| e.eq_ignore_ascii_case("glb"))) {
        // A file that cannot be read is passed over, as when it is played.
        if let Some(gltf) = std::fs::read(file).ok().and_then(|bytes| gltf::Gltf::from_slice(&bytes).ok()) {
            out.extend(moved(&gltf.document).filter_map(|node| node.name().map(str::to_owned)));
        }
    }
    out
}

/// Whether the file holds animations and no model that they would move.
pub fn motion_only(model: &[u8]) -> bool {
    gltf::Gltf::from_slice(model).is_ok_and(|g| g.meshes().len() == 0 && g.animations().len() > 0)
}

/// How a motion file suits a character.
#[derive(Debug, Clone, Serialize)]
pub struct Fit {
    /// The names that its animations get.
    pub animations: Vec<String>,
    /// Bones that the file moves and the character has, and all that the file moves.
    pub matched: usize,
    pub moved: usize,
    /// Bones that the file moves and the character does not have. They are left out.
    pub unknown: Vec<String>,
    /// Bones of the character's body that the file does not have. They stay as they are.
    pub absent: Vec<String>,
    /// The bones of the file are set along other axes than the character's. Every turn is taken as a
    /// change from the file's rest pose and made on the character's.
    pub retargeted: bool,
    /// The skeletons are too different for the motion to mean anything.
    pub refused: bool,
}

/// Every animation by its name.
type Animations = Vec<(String, Vec<Track>)>;

/// Reads the model once, and then plays any of its animations.
pub struct Player {
    document: gltf::Document,
    skeleton: Skeleton,
    animations: Animations,
    /// The motion file of every animation that came from the `motions` folder.
    files: HashMap<String, PathBuf>,
}

enum Values {
    Place(Vec<DVec3>),
    Turn(Vec<DQuat>),
    Size(Vec<DVec3>),
    /// How strong each blend shape is, one list for each key.
    Shapes(Vec<Vec<f64>>),
}

struct Track {
    node: usize,
    times: Vec<f64>,
    how: Interpolation,
    values: Values,
}

impl Player {
    pub fn new(model: &[u8], character: &Character) -> Result<Self> {
        let prepared = object::prepare(model, character)?;
        let model = prepared.as_deref().unwrap_or(model);
        // The model and its motion files are compared node by node, so both are cleaned alike. The
        // parts of an object are its nodes, which stay as they are.
        let cleaned = if character.kind == Kind::Object { None } else { clean::clean(model)? };
        let gltf::Gltf { document, blob } = gltf::Gltf::from_slice(cleaned.as_deref().unwrap_or(model))?;
        let blob = crate::binary(&document, blob)?;
        let mut skeleton = Skeleton::read(&document, &blob, character)?;
        // The skin may be bound at another height than the scene stands at, and the animations belong to the scene.
        let lowest = |places: &[DMat4], world: DMat4| {
            skeleton.bones.values().map(|n| (world * places[*n]).w_axis.y).fold(f64::INFINITY, f64::min)
        };
        let scene = in_scene(&nodes(&document), &skeleton.parents);
        let lift = lowest(&skeleton.rest, DMat4::IDENTITY) - lowest(&scene, skeleton.world);
        if lift.is_finite() && lift.abs() > skeleton.height * 0.1 {
            skeleton.world = DMat4::from_translation(DVec3::Y * lift) * skeleton.world;
        }
        let animations = document
            .animations()
            .enumerate()
            .map(|(i, a)| (a.name().map_or_else(|| format!("{}", i + 1), str::to_owned), tracks(&a, &blob)))
            .collect();
        Ok(Self { document, skeleton, animations, files: HashMap::new() })
    }

    /// `new`, with the animations of the motion files in the `motions` folder of the character's own
    /// folder. A file that cannot be read or does not suit the model any more is passed over.
    pub fn with_motions(model: &[u8], character: &Character, folder: &Path) -> Result<Self> {
        let mut player = Self::new(model, character)?;
        let mut files: Vec<_> = std::fs::read_dir(folder.join(MOTIONS))
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|e| e.eq_ignore_ascii_case("glb")))
            .collect();
        files.sort();
        for file in files {
            if let Ok(bytes) = std::fs::read(&file)
                && let Ok((fit, _)) = player.add_kept(&bytes)
            {
                player.files.extend(fit.animations.into_iter().map(|name| (name, file.clone())));
            }
        }
        Ok(player)
    }

    /// The motion file that an animation came from. None for one of the model itself.
    pub fn file(&self, animation: &str) -> Option<&Path> {
        self.files.get(animation).map(PathBuf::as_path)
    }

    /// How a motion file suits this character. Nothing is taken in yet. `stem` is the name of the
    /// file that the person chose, after which its animations are called.
    pub fn fit(&self, motion: &[u8], stem: &str) -> Result<Fit> {
        self.read_motion(motion, Some(stem)).map(|read| read.0)
    }

    /// Takes in the animations of a motion file, unless it is for another skeleton. Returns how it
    /// suits, and the file with its animations under the names that they got here.
    pub fn add(&mut self, motion: &[u8], stem: &str) -> Result<(Fit, Vec<u8>)> {
        self.take(motion, Some(stem))
    }

    /// `add` for a file that was added before, whose animations have their names.
    pub fn add_kept(&mut self, motion: &[u8]) -> Result<(Fit, Vec<u8>)> {
        self.take(motion, None)
    }

    fn take(&mut self, motion: &[u8], stem: Option<&str>) -> Result<(Fit, Vec<u8>)> {
        let (fit, animations) = self.read_motion(motion, stem)?;
        if fit.refused {
            return Err(Error::Invalid(format!(
                "the motion is for another skeleton: the character has {} of the {} bones that it moves",
                fit.matched, fit.moved
            )));
        }
        let file = gltf::Glb::from_slice(motion)?;
        let mut json: Value =
            serde_json::from_slice(&file.json).map_err(|e| Error::Invalid(format!("cannot copy the motion: {e}")))?;
        // Only those that move something got a name.
        let mut names = fit.animations.iter();
        for (i, (_, tracks)) in animations.iter().enumerate() {
            let name = (!tracks.is_empty()).then(|| names.next()).flatten();
            json["animations"][i]["name"] = name.map_or_else(|| json!(format!("unused {}", i + 1)), |n| json!(n));
        }
        let named = glb(&json, &file.bin.unwrap_or_default());
        self.animations.extend(animations.into_iter().filter(|(_, tracks)| !tracks.is_empty()));
        Ok((fit, named))
    }

    /// For each node of a motion file, the node of the model that has its name.
    fn like(&self, motion: &gltf::Document) -> Vec<Option<usize>> {
        let ours: Vec<&str> = self.document.nodes().map(|n| n.name().unwrap_or_default()).collect();
        // Bones first: a mesh or a group may be called like one.
        let order: Vec<usize> = self
            .skeleton
            .joints
            .iter()
            .copied()
            .chain((0..ours.len()).filter(|i| !self.skeleton.joints.contains(i)))
            .collect();
        let loose = |name: &str| {
            let name = plain(name.rsplit(':').next().unwrap_or(name));
            name.strip_prefix("mixamorig").map_or(name.clone(), |rest| rest.trim_start_matches(char::is_numeric).into())
        };
        motion
            .nodes()
            .map(|node| {
                let name = node.name().unwrap_or_default();
                let exact = order.iter().find(|i| ours[**i] == name);
                // Characters that were made before have names without the dots and colons.
                let written = || order.iter().find(|i| !plain(name).is_empty() && plain(ours[**i]) == plain(name));
                let near = || order.iter().find(|i| !loose(name).is_empty() && loose(ours[**i]) == loose(name));
                exact.or_else(written).or_else(near).copied().filter(|_| !name.is_empty())
            })
            .collect()
    }

    /// A motion file without the sizes and turns above its bones, as the model is read.
    fn clean_motion(&self, motion: &[u8]) -> Result<Option<Vec<u8>>> {
        let document = gltf::Gltf::from_slice(motion)?.document;
        let bones = self
            .like(&document)
            .iter()
            .enumerate()
            .filter_map(|(from, to)| self.skeleton.joints.contains(&(*to)?).then_some(from))
            .collect();
        clean::clean_motion(motion, &bones)
    }

    /// The animations of a motion file, with every track on the node of the model that has the name
    /// of its own.
    fn read_motion(&self, motion: &[u8], stem: Option<&str>) -> Result<(Fit, Animations)> {
        let cleaned = self.clean_motion(motion)?;
        let gltf::Gltf { document, blob } = gltf::Gltf::from_slice(cleaned.as_deref().unwrap_or(motion))?;
        let blob = blob.ok_or_else(|| Error::Invalid("the motion has to be a single .glb file".into()))?;
        let parents = |document: &gltf::Document| {
            let mut out = vec![None; document.nodes().len()];
            for node in document.nodes() {
                node.children().for_each(|c| out[c.index()] = Some(node.index()));
            }
            out
        };
        let theirs: Vec<&str> = document.nodes().map(|n| n.name().unwrap_or_default()).collect();
        let ours: Vec<&str> = self.document.nodes().map(|n| n.name().unwrap_or_default()).collect();
        let like = self.like(&document);

        let their_parents = parents(&document);
        let (their_own, our_own) = (nodes(&document), nodes(&self.document));
        let their_scene = in_scene(&their_own, &their_parents);
        let our_scene = in_scene(&our_own, &self.skeleton.parents);
        // How much longer the bones of the character are written than the same bones of the file.
        let mut ratios: Vec<f64> = like
            .iter()
            .enumerate()
            .filter_map(|(from, to)| {
                let to = (*to)?;
                (their_parents[from].and_then(|p| like[p]) == self.skeleton.parents[to]).then_some(())?;
                let (there, here) = (their_own[from].2.length(), our_own[to].2.length());
                (there > 1e-6 && here > 1e-6).then_some(here / there)
            })
            .collect();
        ratios.sort_by(f64::total_cmp);
        let ratio = ratios.get(ratios.len() / 2).copied().filter(|r| (r - 1.0).abs() > 0.02).unwrap_or(1.0);
        // A file whose rest pose is the character's, only turned as a whole, has nothing to be turned
        // bone by bone.
        let whole =
            turned_whole(&self.skeleton, &like, (&their_parents, &their_own, &their_scene), (&our_own, &our_scene));
        let retarget = match whole {
            Some(_) => None,
            None => {
                Retarget::new(&self.skeleton, &like, (&their_parents, &their_own, &their_scene), (&our_own, &our_scene))
            }
        };
        let whole = DMat4::from_quat(whole.unwrap_or(DQuat::IDENTITY));

        let mut moved: BTreeSet<usize> = BTreeSet::new();
        let mut taken: HashSet<String> = self.animations.iter().map(|a| a.0.clone()).collect();
        let mut animations = Vec::new();
        for (i, animation) in document.animations().enumerate() {
            let mut own = Vec::new();
            for mut track in tracks(&animation, &blob) {
                let from = track.node;
                if !track.times.iter().any(|t| *t > 0.0) || matches!(track.values, Values::Shapes(_)) {
                    continue;
                }
                moved.insert(from);
                let Some(to) = like[from] else { continue };
                track.node = to;
                let above = self.skeleton.parents[to];
                if !self.skeleton.carried(to) {
                    track.follow(whole, ratio, their_own[from], our_own[to]);
                    own.push(track);
                    continue;
                }
                let turned = retarget.as_ref().map(|r| r.bone(from, to));
                if let (Some((before, after)), Values::Turn(all)) = (turned, &mut track.values) {
                    all.iter_mut().for_each(|q| *q = before * *q * after);
                } else if their_parents[from].and_then(|p| like[p]) == above
                    && above.is_some_and(|a| self.skeleton.carried(a))
                {
                    if let Values::Place(all) = &mut track.values {
                        let before = turned.map_or(DQuat::IDENTITY, |t| t.0);
                        all.iter_mut().for_each(|p| *p = before * *p * ratio);
                    }
                } else {
                    // What it hangs from is not the same in the two files, so the way through the scene is.
                    let there = their_parents[from].map_or(DMat4::IDENTITY, |p| their_scene[p]);
                    let here = above.map_or(DMat4::IDENTITY, |p| our_scene[p]);
                    track.hang(whole * there, here, ratio);
                }
                own.push(track);
            }
            // Where the two rest poses differ, a bone that the file holds still is turned as well.
            if let Some(retarget) = retarget.as_ref().filter(|_| !own.is_empty()) {
                let turns: HashSet<usize> =
                    own.iter().filter(|t| matches!(t.values, Values::Turn(_))).map(|t| t.node).collect();
                for (from, to) in like.iter().enumerate().filter_map(|(from, to)| Some((from, (*to)?))) {
                    let (before, after) = retarget.bone(from, to);
                    let still = before * their_own[from].1 * after;
                    if !turns.contains(&to) && still.angle_between(our_own[to].1) > 1e-3 {
                        let values = Values::Turn(vec![still]);
                        own.push(Track { node: to, times: vec![0.0], how: Interpolation::Linear, values });
                    }
                }
            }
            let asked = animation.name().map_or_else(|| format!("{}", i + 1), str::to_owned);
            let asked = match stem {
                None => asked,
                Some(stem) if document.animations().len() == 1 => stem.to_owned(),
                Some(stem) if unnamed(&asked) => format!("{stem}: {}", i + 1),
                Some(stem) => format!("{stem}: {asked}"),
            };
            let mut name = asked.clone();
            if !own.is_empty() {
                for n in 2.. {
                    if taken.insert(name.clone()) {
                        break;
                    }
                    name = format!("{asked} {n}");
                }
            }
            animations.push((name, own));
        }
        if moved.is_empty() {
            return Err(Error::Invalid("the file has no animation that moves a bone".into()));
        }

        let body: BTreeSet<usize> =
            self.skeleton.bones.values().copied().filter(|i| self.skeleton.joints.contains(i)).collect();
        let present: HashSet<usize> = like.iter().flatten().copied().collect();
        let absent: Vec<String> = body.iter().filter(|i| !present.contains(i)).map(|i| ours[*i].into()).collect();
        let unknown: Vec<String> =
            moved.iter().filter(|i| like[**i].is_none()).map(|i| theirs[*i].to_owned()).collect();
        let matched = moved.len() - unknown.len();
        let refused = matched * 2 < moved.len() || matched == 0 || absent.len() * 2 > body.len();
        let fit = Fit {
            animations: animations.iter().filter(|a| !a.1.is_empty()).map(|a| a.0.clone()).collect(),
            matched,
            moved: moved.len(),
            unknown,
            absent,
            retargeted: retarget.is_some(),
            refused,
        };
        Ok((fit, animations))
    }

    /// Animations that move the skeleton for longer than an instant.
    pub fn list(&self) -> Vec<Own> {
        let all = self.animations.iter().map(|(name, tracks)| {
            let seconds = tracks.iter().filter_map(|t| t.times.last()).copied().fold(0.0, f64::max);
            Own { name: name.clone(), seconds }
        });
        all.filter(|own| own.seconds > 0.0).collect()
    }

    /// The animation as a clip that has no poses of its own, for everything that shows clips.
    pub fn clip(&self, rig: &Rig, name: &str) -> Result<(Clip, Motion)> {
        let motion = self.play(rig, name, FPS)?;
        let frames = motion.frames.len() - 1;
        let mut clip = Clip::parse(&format!("name = \"own\"\nframes = {frames}\nfps = {FPS}\n[[key]]\nframe = 0\n"))?;
        name.clone_into(&mut clip.name);
        let (first, last) = (&motion.frames[0].bones, &motion.frames[frames].bones);
        clip.looped = first.iter().all(|(b, p)| p.position.distance(last[b].position) < rig.height * 0.02);
        Ok((clip, motion))
    }

    /// The motion in frames of 1/`fps` seconds, starting over the place where the model stands.
    pub fn play(&self, rig: &Rig, name: &str, fps: f64) -> Result<Motion> {
        let own = self.list().into_iter().find(|o| o.name == name);
        let own = own.ok_or_else(|| Error::Invalid(format!("the model has no animation \"{name}\"")))?;
        let tracks = &self.animations.iter().find(|a| a.0 == name).expect("just listed").1;
        let count = (own.seconds.min(LONGEST) * fps).round().max(1.0) as usize;
        let nodes: HashMap<Bone, usize> = self.skeleton.bones.clone();
        let mut frames: Vec<Frame> = Vec::with_capacity(count + 1);
        for i in 0..=count {
            let places = self.pose(tracks, i as f64 / fps);
            let mut bones: HashMap<Bone, Placed> = HashMap::new();
            // Parents come first, so a bone that the model lacks can go with the one above it.
            for bone in &rig.bones {
                let placed = match nodes.get(&bone.bone) {
                    Some(&node) => {
                        let moved = self.skeleton.world * places[node] * self.skeleton.rest[node].inverse();
                        let (scale, turn, _) = moved.to_scale_rotation_translation();
                        let axes = DMat3::from_cols(DVec3::X, DVec3::Z, DVec3::NEG_Y);
                        let rest = self.skeleton.rest[node].w_axis.truncate();
                        Placed {
                            position: engine(moved.transform_point3(rest)),
                            turn: axes * DMat3::from_quat(turn) * axes.transpose(),
                            size: if rig.kind == Kind::Object { scale.element_product().abs().cbrt() } else { 1.0 },
                        }
                    }
                    None => match bone.parent.and_then(|p| Some((p, *bones.get(&p)?))) {
                        Some((parent, above)) => Placed {
                            position: above.carry(rig.joints[&bone.bone] - rig.joints[&parent]),
                            turn: above.turn,
                            size: above.size,
                        },
                        None => Placed { position: rig.joints[&bone.bone], turn: DMat3::IDENTITY, size: 1.0 },
                    },
                };
                bones.insert(bone.bone, placed);
            }
            let hand = Bone::Hand(crate::Side::Right);
            let weapon_tip = rig.weapon.as_ref().and_then(|w| {
                let held = bones.get(&hand)?;
                Some(held.position + held.turn * (w.tip - rig.joints[&hand]))
            });
            frames.push(Frame {
                bones,
                weapon_tip,
                foot_missed_by: vec![0.0; rig.feet.len()],
                shapes: self.shapes(rig, tracks, i as f64 / fps),
            });
        }
        let first = rig.bones[0].bone;
        let off = (rig.joints[&first] - frames[0].bones[&first].position) * DVec3::new(1.0, 1.0, 0.0);
        for frame in &mut frames {
            frame.bones.values_mut().for_each(|p| p.position += off);
            frame.weapon_tip.iter_mut().for_each(|p| *p += off);
        }
        Ok(Motion { frames })
    }

    fn shapes(&self, rig: &Rig, tracks: &[Track], time: f64) -> Vec<f64> {
        let mut all = vec![0.0; rig.mesh.shapes.len()];
        for (track, keys) in tracks.iter().filter_map(|t| match &t.values {
            Values::Shapes(keys) => Some((t, keys)),
            _ => None,
        }) {
            let Some(node) = self.document.nodes().nth(track.node) else { continue };
            for (i, weight) in track.weights(keys, time).into_iter().enumerate() {
                let name = shape_name(&node, i);
                if let Some(at) = rig.mesh.shapes.iter().position(|s| s.name == name) {
                    all[at] = weight;
                }
            }
        }
        all
    }

    /// Where every node is in the scene at one moment.
    fn pose(&self, tracks: &[Track], time: f64) -> Vec<DMat4> {
        let mut own = nodes(&self.document);
        for track in tracks {
            let node = &mut own[track.node];
            match &track.values {
                Values::Place(all) => node.2 = track.vector(all, time),
                Values::Size(all) => node.0 = track.vector(all, time),
                Values::Turn(all) => node.1 = track.turn(all, time),
                Values::Shapes(_) => {}
            }
        }
        in_scene(&own, &self.skeleton.parents)
    }
}

/// Names that programs give an animation which nobody has named. The window has the same list.
fn unnamed(name: &str) -> bool {
    let name = name.rsplit('|').next().unwrap_or(name).trim().to_lowercase();
    let numbered =
        |word: &str| name.strip_prefix(word).is_some_and(|rest| rest.trim_start().chars().all(|c| c.is_ascii_digit()));
    ["", "scene", "default", "default take", "mixamo.com", "unreal take"].contains(&name.as_str())
        || numbered("take")
        || numbered("layer")
        || name.starts_with("animstack")
}

/// How the whole of the file's rest pose is turned against the character's, when that is all that
/// differs: every bone under another stands the same way beside it in both. None otherwise.
fn turned_whole(
    skeleton: &Skeleton,
    like: &[Option<usize>],
    (their_parents, their_own, their_scene): (&[Option<usize>], &[Local], &[DMat4]),
    (our_own, our_scene): (&[Local], &[DMat4]),
) -> Option<DQuat> {
    const SAME: f64 = 0.05;
    let mut under = 0;
    let mut whole: Option<DQuat> = None;
    // An armature that only holds the skeleton says nothing about how the bones stand.
    let bones = like.iter().enumerate().filter_map(|(from, to)| Some((from, (*to)?)));
    for (from, to) in bones.filter(|(_, to)| skeleton.carried(*to)) {
        let above = skeleton.parents[to];
        if their_parents[from].and_then(|p| like[p]) == above && above.is_some_and(|a| skeleton.carried(a)) {
            let (there, here) = (&their_own[from], &our_own[to]);
            let apart = there.2.length() > 1e-6 && here.2.length() > 1e-6 && there.2.angle_between(here.2) > SAME;
            if there.1.angle_between(here.1) > SAME || apart {
                return None;
            }
            under += 1;
        } else {
            // The topmost bones that both have. They all have to be turned alike.
            let turn = turn_of(our_scene[to]) * turn_of(their_scene[from]).inverse();
            if whole.is_some_and(|known| known.angle_between(turn) > SAME) {
                return None;
            }
            whole = Some(turn);
        }
    }
    whole.filter(|_| under > 1)
}

/// Turns of this angle or less are differences of the body, not of how the bones are set.
const AXES: f64 = 0.35;

/// Takes the turns of a file whose bones are set along other axes: what a bone does since the file's
/// rest pose, the character's bone does since its own, after it is turned the way the file's points.
struct Retarget<'a> {
    their_parents: &'a [Option<usize>],
    their_own: &'a [Local],
    their_scene: &'a [DMat4],
    our_own: &'a [Local],
    our_scene: &'a [DMat4],
    parents: &'a [Option<usize>],
    /// From the front and the top of the file to those of the character.
    facing: DQuat,
    /// For every node of the character, the turn in the scene that makes its bone point as the file's.
    swing: Vec<DQuat>,
}

fn turn_of(m: DMat4) -> DQuat {
    m.to_scale_rotation_translation().1
}

impl<'a> Retarget<'a> {
    /// None when the bones of the two skeletons are set alike, so that turns can be taken as they are.
    fn new(
        skeleton: &'a Skeleton,
        like: &[Option<usize>],
        (their_parents, their_own, their_scene): (&'a [Option<usize>], &'a [Local], &'a [DMat4]),
        (our_own, our_scene): (&'a [Local], &'a [DMat4]),
    ) -> Option<Self> {
        let parents = skeleton.parents.as_slice();
        let place = |m: &DMat4| m.w_axis.truncate();
        let from_of: HashMap<usize, usize> =
            like.iter().enumerate().filter_map(|(from, to)| Some(((*to)?, from))).collect();
        // Up and across the body, to tell whether the two files face the same way.
        let frame = |at: &dyn Fn(Bone) -> Option<DVec3>| {
            let up = (at(Bone::Head)? - at(Bone::Hips)?).try_normalize()?;
            let across = at(Bone::UpperArm(crate::Side::Left))? - at(Bone::UpperArm(crate::Side::Right))?;
            let across = across.reject_from(up).try_normalize()?;
            Some(DMat3::from_cols(across, up, across.cross(up)))
        };
        let ours = frame(&|b| skeleton.bones.get(&b).map(|i| place(&our_scene[*i])));
        let theirs = frame(&|b| skeleton.bones.get(&b).and_then(|i| from_of.get(i)).map(|i| place(&their_scene[*i])));
        let facing = ours.zip(theirs).map_or(DQuat::IDENTITY, |(o, t)| DQuat::from_mat3(&(o * t.transpose())));
        let facing = if facing.angle_between(DQuat::IDENTITY) > AXES { facing } else { DQuat::IDENTITY };

        // A bone points to the one bone under it that both have. Where there are more, or none, it
        // goes with the bone above.
        let mut under: HashMap<usize, Vec<(usize, usize)>> = HashMap::new();
        for (from, to) in like.iter().enumerate().filter_map(|(from, to)| Some((from, (*to)?))) {
            if let Some(above) = their_parents[from].filter(|p| like[*p].is_some() && like[*p] == parents[to]) {
                under.entry(above).or_default().push((from, to));
            }
        }
        let aim: HashMap<usize, DQuat> = under
            .iter()
            .filter_map(|(from, below)| {
                let [(child, their_child)] = below.as_slice() else { return None };
                let to = like[*from]?;
                let here = (place(&our_scene[*their_child]) - place(&our_scene[to])).try_normalize()?;
                let there = (facing * (place(&their_scene[*child]) - place(&their_scene[*from]))).try_normalize()?;
                let turn = DQuat::from_rotation_arc(here, there);
                Some((to, if turn.angle_between(DQuat::IDENTITY) > AXES { turn } else { DQuat::IDENTITY }))
            })
            .collect();
        let swing = (0..parents.len())
            .map(|i| {
                let line = std::iter::successors(Some(i), |i| parents[*i]);
                line.filter_map(|i| aim.get(&i)).next().copied().unwrap_or(DQuat::IDENTITY)
            })
            .collect::<Vec<_>>();
        // Bones that point alike and are still turned otherwise have other axes.
        let otherwise = aim
            .keys()
            .filter(|to| {
                let theirs = facing * turn_of(their_scene[from_of[to]]);
                (swing[**to] * turn_of(our_scene[**to])).angle_between(theirs) > AXES
            })
            .count();
        (otherwise * 3 > aim.len()).then_some(Self {
            their_parents,
            their_own,
            their_scene,
            our_own,
            our_scene,
            parents,
            facing,
            swing,
        })
    }

    /// What goes before and after a turn of the file's bone `from` to make it one of the bone `to`.
    fn bone(&self, from: usize, to: usize) -> (DQuat, DQuat) {
        let there = self.their_parents[from].map_or(DQuat::IDENTITY, |p| turn_of(self.their_scene[p]));
        let (here, swung) = self.parents[to]
            .map_or((DQuat::IDENTITY, DQuat::IDENTITY), |p| (turn_of(self.our_scene[p]), self.swing[p]));
        let before = here.inverse() * swung.inverse() * self.facing * there;
        let own = there.inverse() * self.facing.inverse() * self.swing[to] * here * self.our_own[to].1;
        (before.normalize(), (self.their_own[from].1.inverse() * own).normalize())
    }
}

fn tracks(animation: &gltf::Animation, blob: &[u8]) -> Vec<Track> {
    let vector = |v: [f32; 3]| Vec3::from(v).as_dvec3();
    animation
        .channels()
        .filter_map(|channel| {
            let reader = channel.reader(|buffer| (buffer.index() == 0).then_some(blob));
            let times: Vec<f64> = reader.read_inputs()?.map(f64::from).collect();
            let values = match reader.read_outputs()? {
                ReadOutputs::Translations(all) => Values::Place(all.map(vector).collect()),
                ReadOutputs::Scales(all) => Values::Size(all.map(vector).collect()),
                ReadOutputs::Rotations(all) => {
                    Values::Turn(all.into_f32().map(|q| Quat::from_array(q).as_dquat()).collect())
                }
                ReadOutputs::MorphTargetWeights(all) => {
                    let all: Vec<f64> = all.into_f32().map(f64::from).collect();
                    let mesh = channel.target().node().mesh()?;
                    let count = mesh.primitives().map(|p| p.morph_targets().count()).max().filter(|c| *c > 0)?;
                    Values::Shapes(all.chunks_exact(count).map(<[f64]>::to_vec).collect())
                }
            };
            let how = channel.sampler().interpolation();
            let parts = if how == Interpolation::CubicSpline { 3 } else { 1 };
            let count = match &values {
                Values::Place(all) | Values::Size(all) => all.len(),
                Values::Turn(all) => all.len(),
                Values::Shapes(all) => all.len(),
            };
            // A track that is cut off would be read past its end.
            (!times.is_empty() && count >= times.len() * parts).then(|| Track {
                node: channel.target().node().index(),
                times,
                how,
                values,
            })
        })
        .collect()
}

/// Size, turn and place of every node beside its parent.
type Local = (DVec3, DQuat, DVec3);

fn nodes(document: &gltf::Document) -> Vec<Local> {
    let matrix = |n: gltf::Node| glam::Mat4::from_cols_array_2d(&n.transform().matrix()).as_dmat4();
    document.nodes().map(|n| matrix(n).to_scale_rotation_translation()).collect()
}

fn in_scene(own: &[Local], parents: &[Option<usize>]) -> Vec<DMat4> {
    let own: Vec<DMat4> = own.iter().map(|(s, q, t)| DMat4::from_scale_rotation_translation(*s, *q, *t)).collect();
    let line = |i| std::iter::successors(Some(i), |i: &usize| parents[*i]);
    (0..own.len()).map(|i| line(i).fold(DMat4::IDENTITY, |m, i| own[i] * m)).collect()
}

/// Two neighbouring keys, how far between them the moment is, and the seconds from one to the other.
struct Between {
    a: usize,
    b: usize,
    part: f64,
    seconds: f64,
}

impl Track {
    /// Moves the track from under a node that stands `there` in the scene to under one that stands
    /// `here`, of a model that is `ratio` times as large as its bones are written.
    fn hang(&mut self, there: DMat4, here: DMat4, ratio: f64) {
        let (there_size, there_turn, _) = there.to_scale_rotation_translation();
        let (here_size, here_turn, _) = here.to_scale_rotation_translation();
        let size = there_size / here_size;
        let world = ratio * (here_size.x / there_size.x).abs();
        let across = here.inverse() * DMat4::from_scale(DVec3::splat(world)) * there;
        // In a cubic track every second and third value is a slope, which has no place.
        let cubic = self.how == Interpolation::CubicSpline;
        match &mut self.values {
            Values::Place(all) => all.iter_mut().enumerate().for_each(|(i, p)| {
                *p = if cubic && i % 3 != 1 { across.transform_vector3(*p) } else { across.transform_point3(*p) };
            }),
            Values::Turn(all) => all.iter_mut().for_each(|q| *q = here_turn.inverse() * there_turn * *q),
            Values::Size(all) => all.iter_mut().for_each(|s| *s *= size),
            Values::Shapes(_) => {}
        }
    }

    /// For a node that only holds the skeleton: what the file's does since its rest, the model's
    /// does since its own. `whole` turns the file as a whole to the model.
    fn follow(&mut self, whole: DMat4, ratio: f64, theirs: Local, ours: Local) {
        let whole = turn_of(whole);
        let cubic = self.how == Interpolation::CubicSpline;
        match &mut self.values {
            Values::Place(all) => all.iter_mut().enumerate().for_each(|(i, p)| {
                let slope = cubic && i % 3 != 1;
                let by = whole * if slope { *p } else { *p - theirs.2 } * ratio;
                *p = if slope { by } else { ours.2 + by };
            }),
            Values::Turn(all) => {
                all.iter_mut().for_each(|q| *q = whole * *q * theirs.1.inverse() * whole.inverse() * ours.1);
            }
            Values::Size(all) => all.iter_mut().for_each(|s| *s *= ours.0 / theirs.0),
            Values::Shapes(_) => {}
        }
    }

    fn between(&self, time: f64) -> Between {
        let b = self.times.partition_point(|t| *t <= time).min(self.times.len() - 1);
        let a = if self.times[b] <= time { b } else { b.saturating_sub(1) };
        let seconds = self.times[b] - self.times[a];
        let part = if seconds > 0.0 { ((time - self.times[a]) / seconds).clamp(0.0, 1.0) } else { 0.0 };
        Between { a, b, part: if self.how == Interpolation::Step { 0.0 } else { part }, seconds }
    }

    fn vector(&self, all: &[DVec3], time: f64) -> DVec3 {
        let k = self.between(time);
        if self.how == Interpolation::CubicSpline {
            let [a, out, into, b] = weights(&k);
            return all[k.a * 3 + 1] * a + all[k.a * 3 + 2] * out + all[k.b * 3] * into + all[k.b * 3 + 1] * b;
        }
        all[k.a].lerp(all[k.b], k.part)
    }

    fn weights(&self, all: &[Vec<f64>], time: f64) -> Vec<f64> {
        let k = self.between(time);
        let mix = |parts: &[(usize, f64)]| {
            (0..all[0].len()).map(|i| parts.iter().map(|(key, share)| all[*key][i] * share).sum()).collect()
        };
        if self.how == Interpolation::CubicSpline {
            let [a, out, into, b] = weights(&k);
            return mix(&[(k.a * 3 + 1, a), (k.a * 3 + 2, out), (k.b * 3, into), (k.b * 3 + 1, b)]);
        }
        mix(&[(k.a, 1.0 - k.part), (k.b, k.part)])
    }

    fn turn(&self, all: &[DQuat], time: f64) -> DQuat {
        let k = self.between(time);
        if self.how == Interpolation::CubicSpline {
            let [a, out, into, b] = weights(&k);
            let sum = all[k.a * 3 + 1] * a + all[k.a * 3 + 2] * out + all[k.b * 3] * into + all[k.b * 3 + 1] * b;
            return sum.normalize();
        }
        all[k.a].normalize().slerp(all[k.b].normalize(), k.part)
    }
}

/// Shares of the first key, the slope out of it, the slope into the second, and the second key.
fn weights(k: &Between) -> [f64; 4] {
    let (t, d) = (k.part, k.seconds);
    let (t2, t3) = (t * t, t * t * t);
    [2.0 * t3 - 3.0 * t2 + 1.0, d * (t3 - 2.0 * t2 + t), d * (t3 - t2), 3.0 * t2 - 2.0 * t3]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export::Exporter;
    use crate::solve;
    use std::path::Path;

    /// What the exporter writes is read back as the same motion.
    #[test]
    fn a_written_clip_plays_the_same() {
        for name in ["knight/attack", "knight/run", "wolf/gallop"] {
            let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples").join(format!("{name}.toml"));
            let (character, rig) = Character::load(&path.with_file_name("character.toml")).unwrap();
            let clip = Clip::load(&path, &rig).unwrap();
            let motion = solve(&clip, &rig);
            let exporter = Exporter::new(&std::fs::read(&character.model).unwrap(), &character).unwrap();
            let file = exporter.clip(&clip.name, &motion, clip.fps, false);
            // The written file has its size and its front right already.
            let written = Character { scale: None, forward: None, ..character };
            let player = Player::new(&file, &written).unwrap();
            assert_eq!(player.list().len(), 1);
            let again = player.play(&rig, &clip.name, clip.fps).unwrap();
            assert_eq!(again.frames.len(), motion.frames.len());
            let first = rig.bones[0].bone;
            let off = (rig.joints[&first] - motion.frames[0].bones[&first].position) * DVec3::new(1.0, 1.0, 0.0);
            for (i, (a, b)) in again.frames.iter().zip(&motion.frames).enumerate() {
                // Bones that the engine makes for cloth are not in the character's own file.
                for bone in rig.bones.iter().filter(|b| player.skeleton.bones.contains_key(&b.bone)) {
                    let (a, b) = (&a.bones[&bone.bone], &b.bones[&bone.bone]);
                    let far = a.position.distance(b.position + off);
                    assert!(far < 2e-3, "{name}, frame {i}: {} is off by {far}", bone.name);
                    assert!((a.turn - b.turn).abs_diff_eq(DMat3::ZERO, 2e-3), "{name}, frame {i}: {}", bone.name);
                }
            }
        }
    }

    #[test]
    fn an_unknown_animation_is_named_in_the_error() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/knight");
        let (character, rig) = Character::load(&folder.join("character.toml")).unwrap();
        let player = Player::new(&std::fs::read(&character.model).unwrap(), &character).unwrap();
        assert!(player.list().iter().any(|o| o.name == "Idle"));
        let Err(error) = player.play(&rig, "Swim", 30.0) else { panic!("there is no such animation") };
        assert!(error.to_string().contains("Swim"));
    }
}

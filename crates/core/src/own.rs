//! The animations that a model file already has, played on the engine's bones.

use std::collections::HashMap;

use glam::{DMat3, DMat4, DQuat, DVec3, Quat, Vec3};
use gltf::animation::{Interpolation, util::ReadOutputs};

use crate::object;
use crate::rig::{Bone, Character, Kind, Rig, engine, shape_name};
use crate::skeleton::Skeleton;
use crate::solve::{Frame, Motion, Placed};
use crate::{Clip, Error, Result};

/// Ten minutes of motion are a mistake in the file rather than a clip.
const LONGEST: f64 = 600.0;
const FPS: f64 = 30.0;

/// An animation in a model file.
#[derive(Debug, Clone, PartialEq)]
pub struct Own {
    pub name: String,
    pub seconds: f64,
}

/// Reads the model once, and then plays any of its animations.
pub struct Player {
    document: gltf::Document,
    blob: Vec<u8>,
    skeleton: Skeleton,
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
        let gltf::Gltf { document, blob } = gltf::Gltf::from_slice(prepared.as_deref().unwrap_or(model))?;
        let blob = blob.ok_or_else(|| Error::Invalid("the model must be a single .glb file".into()))?;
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
        Ok(Self { document, blob, skeleton })
    }

    /// Animations that move the skeleton for longer than an instant.
    pub fn list(&self) -> Vec<Own> {
        let all = self.document.animations().enumerate();
        all.map(|(i, animation)| {
            let seconds = self.tracks(&animation).iter().filter_map(|t| t.times.last()).copied().fold(0.0, f64::max);
            Own { name: animation.name().map_or_else(|| format!("{}", i + 1), str::to_owned), seconds }
        })
        .filter(|own| own.seconds > 0.0)
        .collect()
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
        let animation = (self.document.animations().enumerate())
            .find(|(i, a)| a.name().map_or_else(|| format!("{}", i + 1) == name, |n| n == name))
            .map(|(_, a)| a)
            .expect("just listed");
        let tracks = self.tracks(&animation);
        let count = (own.seconds.min(LONGEST) * fps).round().max(1.0) as usize;
        let nodes: HashMap<Bone, usize> = self.skeleton.bones.clone();
        let mut frames: Vec<Frame> = Vec::with_capacity(count + 1);
        for i in 0..=count {
            let places = self.pose(&tracks, i as f64 / fps);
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
                shapes: self.shapes(rig, &tracks, i as f64 / fps),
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

    fn tracks(&self, animation: &gltf::Animation) -> Vec<Track> {
        let vector = |v: [f32; 3]| Vec3::from(v).as_dvec3();
        animation
            .channels()
            .filter_map(|channel| {
                let reader = channel.reader(|buffer| (buffer.index() == 0).then_some(self.blob.as_slice()));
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

//! An opened project and everything the window shows about it.

use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use anyhow::{Context, Result};
use aviato_core::check::{Kind, strike_path};
use aviato_core::{Bone, Character, Clip, Motion, Report, Rig, check, solve};
use aviato_project::{Author, Project, Version};
use aviato_view::{Renderer, View};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use glam::DQuat;
use image::codecs::jpeg::JpegEncoder;
use serde_json::{Value, json};

/// Rows of the timeline, with the channels whose keys they show.
const ROWS: [(&str, &[&str]); 5] = [
    ("arm_r", &["arm_r", "reach_r", "elbow_r"]),
    ("weapon", &["weapon"]),
    ("arm_l", &["arm_l", "reach_l", "elbow_l", "hand_l"]),
    ("foot_r", &["foot_r", "foot_r_turn", "knee_r"]),
    ("foot_l", &["foot_l", "foot_l_turn", "knee_l"]),
];

pub struct Session {
    pub project: Project,
    rig: Rig,
    character: SystemTime,
}

impl Session {
    pub fn open(root: &Path) -> Result<Self> {
        let project = Project::open(root)?;
        let (_, rig) = Character::load(&project.character())?;
        let character = changed(&project.character());
        Ok(Self { project, rig, character })
    }

    /// Reads the model again if `character.toml` changed. Returns whether it did.
    pub fn refresh(&mut self) -> Result<bool> {
        let now = changed(&self.project.character());
        if now == self.character {
            return Ok(false);
        }
        self.character = now;
        self.rig = Character::load(&self.project.character())?.1;
        Ok(true)
    }

    /// Everything but motion: the clip list, checks of the whole set, marks and what the agent is doing.
    pub fn overview(&self) -> Result<Value> {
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
                "stamp": format!("{:?}", changed(&project.clip_path(&id)?)),
                "variants": project.variants(&id)?,
            });
            let extra = match Clip::load(&project.clip_path(&id)?) {
                Ok(clip) => {
                    let report = check(&clip, &self.rig, &solve(&clip, &self.rig));
                    json!({ "name": clip.name, "checks": checks(&clip, &report), "passed": report.passed() })
                }
                Err(error) => json!({ "name": id.trim_end_matches(".toml"), "error": error.to_string() }),
            };
            merge(&mut item, extra);
            clips.push(item);
        }
        Ok(json!({
            "root": project.root(),
            "name": project.root().file_name().map(|n| n.to_string_lossy()),
            "clips": clips,
            "marks": marks,
            "taste": project.taste()?,
            "activity": project.activity()?,
            "hold": project.on_hold(),
            "now": aviato_project::now(),
        }))
    }

    /// One clip with its motion. Without a version it is the file as it is now.
    pub fn clip(&self, id: &str, version: Option<u32>) -> Result<Value> {
        let path = match version {
            Some(number) => self.project.version_path(id, number)?,
            None => self.project.clip_path(id)?,
        };
        self.clip_at(&path)
    }

    pub fn variant(&self, id: &str, index: usize) -> Result<Value> {
        self.clip_at(&self.variant_file(id, index)?)
    }

    fn clip_at(&self, path: &Path) -> Result<Value> {
        let clip = Clip::load(path)?;
        let motion = solve(&clip, &self.rig);
        let report = check(&clip, &self.rig, &motion);
        let rows: Vec<Value> = ROWS
            .iter()
            .filter(|(name, _)| *name != "weapon" || self.rig.weapon.is_some())
            .map(|(name, channels)| {
                let mut frames: Vec<f64> =
                    channels.iter().flat_map(|c| clip.channel_keys(c)).map(|(frame, _)| frame).collect();
                frames.sort_by(f64::total_cmp);
                frames.dedup();
                json!({ "name": name, "keys": frames })
            })
            .collect();
        let contacts: serde_json::Map<_, _> =
            report.contacts.iter().map(|(side, on)| (format!("foot_{}", side.suffix()), json!(on))).collect();
        Ok(json!({
            "name": clip.name,
            "frames": clip.frames,
            "fps": clip.fps,
            "loop": clip.looped,
            "keys": clip.keys.iter().map(|k| json!({"frame": k.frame, "phase": k.phase, "pose": k.pose})).collect::<Vec<_>>(),
            "rows": rows,
            "contacts": contacts,
            "checks": checks(&clip, &report),
            "fastest": report.fastest.map(|f| f.0),
            "motion": placements(&motion),
            "striker": clip.striker(),
            "tip": strike_path(&clip, &motion).iter().map(|p| p.as_vec3().to_array()).collect::<Vec<_>>(),
        }))
    }

    /// The model as one block: the length of a JSON header, the header, then 16 numbers per
    /// triangle corner (position, texture place, colour, four bones, four weights).
    pub fn model(&self) -> Result<Vec<u8>> {
        let bones = Bone::all();
        let index = |bone: &Bone| bones.iter().position(|b| b == bone).unwrap_or(0) as f32;
        let mesh = &self.rig.mesh;
        let mut order: Vec<_> = mesh.triangles.iter().collect();
        order.sort_by_key(|t| t.texture);
        let mut groups: Vec<(Option<usize>, usize)> = Vec::new();
        let mut numbers: Vec<f32> = Vec::with_capacity(order.len() * 48);
        for triangle in order {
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
        let textures: Vec<String> = mesh
            .textures
            .iter()
            .map(|bytes| {
                let kind = if bytes.starts_with(&[0xff, 0xd8]) { "jpeg" } else { "png" };
                format!("data:image/{kind};base64,{}", STANDARD.encode(bytes))
            })
            .collect();
        let mut header = serde_json::to_vec(&json!({
            "bones": bones.iter().map(|b| b.name()).collect::<Vec<_>>(),
            "parents": bones.iter().map(|b| parent(*b).map(|p| index(&p) as usize)).collect::<Vec<_>>(),
            "joints": bones.iter().map(|b| self.rig.joints[b].as_vec3().to_array()).collect::<Vec<_>>(),
            "weapon": self.rig.weapon.as_ref().map(|w| [w.grip.as_vec3().to_array(), w.tip.as_vec3().to_array()]),
            "groups": groups,
            "textures": textures,
        }))?;
        header.resize(header.len().next_multiple_of(4), b' ');
        let mut out = (header.len() as u32).to_le_bytes().to_vec();
        out.extend(header);
        out.extend(numbers.iter().flat_map(|n| n.to_le_bytes()));
        Ok(out)
    }

    /// Small pictures of some frames, side by side in one JPEG.
    pub fn strip(&self, id: &str, version: Option<u32>, frames: &[usize], size: usize) -> Result<String> {
        let path = match version {
            Some(number) => self.project.version_path(id, number)?,
            None => self.project.clip_path(id)?,
        };
        let motion = solve(&Clip::load(&path)?, &self.rig);
        let renderer = Renderer::new(&self.rig)?;
        let framing = renderer.framing(View::ThreeQuarter, &[&motion]);
        let mut strip = image::RgbImage::new((size * frames.len().max(1)) as u32, size as u32);
        for (i, frame) in frames.iter().enumerate() {
            let frame = &motion.frames[(*frame).min(motion.frames.len() - 1)];
            let cell = renderer.draw(&framing, frame, None, size);
            image::imageops::replace(&mut strip, &cell, (i * size) as i64, 0);
        }
        let mut bytes = Cursor::new(Vec::new());
        JpegEncoder::new_with_quality(&mut bytes, 88).encode_image(&strip)?;
        Ok(format!("data:image/jpeg;base64,{}", STANDARD.encode(bytes.into_inner())))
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
        let now = std::fs::read(self.project.clip_path(id).ok()?).ok()?;
        let same = |v: &&Version| {
            self.project.version_path(id, v.number).ok().and_then(|p| std::fs::read(p).ok()).is_some_and(|t| t == now)
        };
        versions.iter().rev().find(same).map(|v| v.number)
    }
}

fn parent(bone: Bone) -> Option<Bone> {
    Some(match bone {
        Bone::Hips => return None,
        Bone::Spine | Bone::UpperLeg(_) => Bone::Hips,
        Bone::Chest => Bone::Spine,
        Bone::Head | Bone::UpperArm(_) => Bone::Chest,
        Bone::LowerArm(side) => Bone::UpperArm(side),
        Bone::Hand(side) => Bone::LowerArm(side),
        Bone::LowerLeg(side) => Bone::UpperLeg(side),
        Bone::Foot(side) => Bone::LowerLeg(side),
        Bone::Toes(side) => Bone::Foot(side),
    })
}

fn placements(motion: &Motion) -> Vec<Vec<f32>> {
    let bones = Bone::all();
    let mut before = vec![DQuat::IDENTITY; bones.len()];
    motion
        .frames
        .iter()
        .map(|frame| {
            let mut numbers = Vec::with_capacity(bones.len() * 7);
            for (bone, before) in bones.iter().zip(&mut before) {
                let placed = &frame.bones[bone];
                let mut turn = DQuat::from_mat3(&placed.turn);
                // The same turn has two spellings. Keep to one, so that blending takes the short way.
                if turn.dot(*before) < 0.0 {
                    turn = -turn;
                }
                *before = turn;
                numbers.extend(placed.position.as_vec3().to_array());
                numbers.extend(turn.as_quat().to_array());
            }
            numbers
        })
        .collect()
}

fn checks(clip: &Clip, report: &Report) -> Vec<Value> {
    Kind::ALL
        .into_iter()
        .filter_map(|kind| {
            let worst = report.worst(kind)?;
            let hit = kind == Kind::Hit;
            Some(json!({
                "kind": kind.name(),
                "passed": worst.passed(),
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

fn changed(path: &Path) -> SystemTime {
    std::fs::metadata(path).and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH)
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
}

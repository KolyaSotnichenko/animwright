use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use glam::{DMat4, DVec3};
use serde::Deserialize;

use crate::{Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Side {
    Right,
    Left,
}

impl Side {
    pub const BOTH: [Side; 2] = [Side::Right, Side::Left];

    /// -1 on the right, +1 on the left.
    pub fn sign(self) -> f64 {
        if self == Side::Right { -1.0 } else { 1.0 }
    }

    pub fn suffix(self) -> &'static str {
        if self == Side::Right { "r" } else { "l" }
    }
}

/// Bones the engine animates, independent of how a model names them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Bone {
    Hips,
    Spine,
    Chest,
    Head,
    UpperArm(Side),
    LowerArm(Side),
    Hand(Side),
    UpperLeg(Side),
    LowerLeg(Side),
    Foot(Side),
    Toes(Side),
}

impl Bone {
    pub fn all() -> Vec<Bone> {
        let mut bones = vec![Bone::Hips, Bone::Spine, Bone::Chest, Bone::Head];
        for side in Side::BOTH {
            bones.extend([
                Bone::UpperArm(side),
                Bone::LowerArm(side),
                Bone::Hand(side),
                Bone::UpperLeg(side),
                Bone::LowerLeg(side),
                Bone::Foot(side),
                Bone::Toes(side),
            ]);
        }
        bones
    }

    pub fn named(name: &str) -> Option<Bone> {
        Self::all().into_iter().find(|b| b.name() == name)
    }

    pub fn name(self) -> String {
        let (base, side) = match self {
            Bone::Hips => return "hips".into(),
            Bone::Spine => return "spine".into(),
            Bone::Chest => return "chest".into(),
            Bone::Head => return "head".into(),
            Bone::UpperArm(s) => ("upper_arm", s),
            Bone::LowerArm(s) => ("lower_arm", s),
            Bone::Hand(s) => ("hand", s),
            Bone::UpperLeg(s) => ("upper_leg", s),
            Bone::LowerLeg(s) => ("lower_leg", s),
            Bone::Foot(s) => ("foot", s),
            Bone::Toes(s) => ("toes", s),
        };
        format!("{base}_{}", side.suffix())
    }

    /// Names used by KayKit and by Unreal's mannequin, in that order. Names are
    /// compared without case, dots and underscores.
    fn known_names(self) -> Vec<String> {
        let sided = |names: &[&str], s: Side| names.iter().map(|n| format!("{n}{}", s.suffix())).collect();
        match self {
            Bone::Hips => vec!["hips".into(), "pelvis".into()],
            Bone::Spine => vec!["spine".into(), "spine02".into()],
            Bone::Chest => vec!["chest".into(), "spine05".into(), "spine03".into()],
            Bone::Head => vec!["head".into()],
            Bone::UpperArm(s) => sided(&["upperarm"], s),
            Bone::LowerArm(s) => sided(&["lowerarm"], s),
            // The bone at the wrist joint. KayKit puts a second one, "hand", after it.
            Bone::Hand(s) => sided(&["wrist", "hand"], s),
            Bone::UpperLeg(s) => sided(&["upperleg", "thigh"], s),
            Bone::LowerLeg(s) => sided(&["lowerleg", "calf"], s),
            Bone::Foot(s) => sided(&["foot"], s),
            Bone::Toes(s) => sided(&["toes", "ball"], s),
        }
    }
}

pub(crate) fn plain(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase()
}

/// The `character.toml` beside a model.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Character {
    /// Path to a GLB, relative to this file.
    pub model: PathBuf,
    /// Node that holds the weapon in the right hand.
    pub weapon: Option<String>,
    /// Nodes to ignore, such as spare weapons.
    #[serde(default)]
    pub hide: Vec<String>,
    /// Nodes to draw but not to check, such as a stiff cape that touches the ground.
    #[serde(default)]
    pub loose: Vec<String>,
    /// Bone names for models the engine does not recognise, e.g. `hips = "Bip01"`.
    #[serde(default)]
    pub bones: BTreeMap<String, String>,
}

impl Character {
    pub fn load(path: &Path) -> Result<(Self, Rig)> {
        let mut character: Self =
            toml::from_str(&crate::read_text(path)?).map_err(|e| Error::Invalid(format!("{}: {e}", path.display())))?;
        character.model = path.parent().unwrap_or(Path::new("")).join(&character.model);
        let rig = Rig::from_glb(&crate::read(&character.model)?, &character)?;
        Ok((character, rig))
    }
}

#[derive(Debug, Clone)]
pub struct Weapon {
    pub grip: DVec3,
    pub tip: DVec3,
}

/// The drawable model at rest, in engine space.
#[derive(Debug, Clone, Default)]
pub struct Mesh {
    pub vertices: Vec<Vertex>,
    pub triangles: Vec<Triangle>,
    /// Encoded PNG or JPEG files.
    pub textures: Vec<Vec<u8>>,
}

#[derive(Debug, Clone)]
pub struct Vertex {
    pub position: DVec3,
    pub uv: [f32; 2],
    pub weights: Vec<(Bone, f64)>,
}

#[derive(Debug, Clone)]
pub struct Triangle {
    pub vertices: [usize; 3],
    pub color: [f32; 3],
    pub texture: Option<usize>,
}

/// The model at rest, in engine space.
#[derive(Debug, Clone)]
pub struct Rig {
    pub joints: HashMap<Bone, DVec3>,
    /// The model's own name of each bone.
    pub names: HashMap<Bone, String>,
    /// Surface points that follow each bone, for ground checks.
    pub surface: HashMap<Bone, Vec<DVec3>>,
    pub weapon: Option<Weapon>,
    pub weapon_surface: Vec<DVec3>,
    pub mesh: Mesh,
}

pub(crate) fn engine(v: DVec3) -> DVec3 {
    // glTF is Y-up and faces +Z.
    DVec3::new(v.x, -v.z, v.y)
}

/// The model's own nodes at rest, in glTF's space.
pub(crate) struct Skeleton {
    pub parents: Vec<Option<usize>>,
    /// Where each node is in the scene.
    pub rest: Vec<DMat4>,
    /// Nodes that move the skin.
    pub joints: BTreeSet<usize>,
    pub bones: HashMap<Bone, usize>,
}

impl Skeleton {
    pub fn read(document: &gltf::Document, blob: &[u8], character: &Character) -> Result<Self> {
        let nodes: Vec<_> = document.nodes().collect();
        let mut parents = vec![None; nodes.len()];
        for node in &nodes {
            for child in node.children() {
                parents[child.index()] = Some(node.index());
            }
        }
        // Joints take their place from the bind pose, because the nodes may be
        // saved in the middle of an animation.
        let mut bind: HashMap<usize, DMat4> = HashMap::new();
        for skin in document.skins() {
            let reader = skin.reader(|buffer| (buffer.index() == 0).then_some(blob));
            let Some(inverse) = reader.read_inverse_bind_matrices() else { continue };
            for (joint, m) in skin.joints().zip(inverse) {
                bind.insert(joint.index(), glam::Mat4::from_cols_array_2d(&m).as_dmat4().inverse());
            }
        }
        if bind.is_empty() {
            return Err(Error::Invalid("the model has no skeleton".into()));
        }
        let global = |index: usize| {
            let mut m = DMat4::IDENTITY;
            let mut at = Some(index);
            while let Some(i) = at {
                if let Some(b) = bind.get(&i) {
                    return *b * m;
                }
                m = glam::Mat4::from_cols_array_2d(&nodes[i].transform().matrix()).as_dmat4() * m;
                at = parents[i];
            }
            m
        };

        let by_name: HashMap<String, usize> =
            bind.keys().filter_map(|i| nodes[*i].name().map(|n| (plain(n), *i))).collect();
        for role in character.bones.keys() {
            if !Bone::all().iter().any(|b| b.name() == *role) {
                let known: Vec<_> = Bone::all().iter().map(|b| b.name()).collect();
                return Err(Error::Invalid(format!("unknown bone \"{role}\", there are: {}", known.join(", "))));
            }
        }
        let mut index_of = HashMap::new();
        let mut missing = Vec::new();
        for bone in Bone::all() {
            let found = match character.bones.get(&bone.name()) {
                Some(name) => by_name.get(&plain(name)),
                None => bone.known_names().iter().find_map(|n| by_name.get(n)),
            };
            match found {
                Some(i) => {
                    index_of.insert(bone, *i);
                }
                None => missing.push(bone.name()),
            }
        }
        if !missing.is_empty() {
            return Err(Error::Invalid(format!(
                "cannot find these bones in the model: {}. Name them in [bones] of character.toml",
                missing.join(", ")
            )));
        }
        let rest = (0..nodes.len()).map(global).collect();
        Ok(Self { parents, rest, joints: bind.into_keys().collect(), bones: index_of })
    }

    pub fn role(&self, node: usize) -> Option<Bone> {
        self.bones.iter().find(|(_, i)| **i == node).map(|(b, _)| *b)
    }
}

impl Rig {
    pub fn from_glb(bytes: &[u8], character: &Character) -> Result<Self> {
        let gltf::Gltf { document, blob } = gltf::Gltf::from_slice(bytes)?;
        let blob = blob.ok_or_else(|| Error::Invalid("the model must be a single .glb file".into()))?;
        let data = |buffer: gltf::Buffer| match buffer.source() {
            gltf::buffer::Source::Bin => Some(blob.as_slice()),
            gltf::buffer::Source::Uri(_) => None,
        };
        let nodes: Vec<_> = document.nodes().collect();
        let skeleton = Skeleton::read(&document, &blob, character)?;
        let global = |index: usize| skeleton.rest[index];
        let nearest: Vec<_> = (0..nodes.len())
            .map(|i| std::iter::successors(Some(i), |i| skeleton.parents[*i]).find_map(|i| skeleton.role(i)))
            .collect();
        let joints: HashMap<Bone, DVec3> =
            skeleton.bones.iter().map(|(b, i)| (*b, engine(global(*i).w_axis.truncate()))).collect();

        let mut mesh_out = Mesh::default();
        let mut texture_at: HashMap<usize, usize> = HashMap::new();
        let mut surface: HashMap<Bone, Vec<DVec3>> = HashMap::new();
        let mut weapon = None;
        let mut weapon_surface = Vec::new();
        for node in &nodes {
            let name = node.name().unwrap_or_default();
            let Some(mesh) = node.mesh() else { continue };
            if character.hide.iter().any(|h| h == name) {
                continue;
            }
            let is_loose = character.loose.iter().any(|h| h == name);
            let is_weapon = character.weapon.as_deref() == Some(name);
            // A skinned mesh is placed by its skeleton, not by its node.
            let place = if node.skin().is_some() { DMat4::IDENTITY } else { global(node.index()) };
            let skin_joints: Vec<usize> =
                node.skin().map(|s| s.joints().map(|j| j.index()).collect()).unwrap_or_default();
            for primitive in mesh.primitives() {
                let reader = primitive.reader(data);
                let Some(positions) = reader.read_positions() else { continue };
                let fixed = nearest[node.index()];
                let skinned: Vec<Vec<(Bone, f64)>> = match (reader.read_joints(0), reader.read_weights(0)) {
                    (Some(j), Some(w)) if !skin_joints.is_empty() => j
                        .into_u16()
                        .zip(w.into_f32())
                        .map(|(joints, weights)| {
                            let mut sum: Vec<(Bone, f64)> = Vec::new();
                            for (j, w) in joints.into_iter().zip(weights).filter(|(_, w)| *w > 0.0) {
                                let Some(bone) = skin_joints.get(j as usize).and_then(|i| nearest[*i]) else {
                                    continue;
                                };
                                match sum.iter_mut().find(|(b, _)| *b == bone) {
                                    Some(entry) => entry.1 += f64::from(w),
                                    None => sum.push((bone, f64::from(w))),
                                }
                            }
                            let total: f64 = sum.iter().map(|(_, w)| w).sum();
                            sum.iter_mut().for_each(|(_, w)| *w /= total);
                            sum
                        })
                        .collect(),
                    _ => Vec::new(),
                };
                let base = mesh_out.vertices.len();
                let uvs: Vec<[f32; 2]> = reader.read_tex_coords(0).map(|t| t.into_f32().collect()).unwrap_or_default();
                for (i, p) in positions.enumerate() {
                    let position = engine(place.transform_point3(glam::Vec3::from(p).as_dvec3()));
                    let mut weights = skinned.get(i).cloned().unwrap_or_default();
                    if weights.is_empty() {
                        // A part outside the known skeleton stays with the hips.
                        weights.push((fixed.unwrap_or(Bone::Hips), 1.0));
                    }
                    let strongest = weights.iter().max_by(|a, b| a.1.total_cmp(&b.1)).map(|w| w.0);
                    if is_weapon {
                        weapon_surface.push(position);
                    } else if let (false, Some(bone)) = (is_loose, strongest) {
                        surface.entry(bone).or_default().push(position);
                    }
                    mesh_out.vertices.push(Vertex { position, uv: uvs.get(i).copied().unwrap_or_default(), weights });
                }
                if primitive.mode() != gltf::mesh::Mode::Triangles {
                    continue;
                }
                let material = primitive.material().pbr_metallic_roughness();
                let [r, g, b, _] = material.base_color_factor();
                let texture = material.base_color_texture().and_then(|t| {
                    let image = t.texture().source();
                    if let Some(known) = texture_at.get(&image.index()) {
                        return Some(*known);
                    }
                    let gltf::image::Source::View { view, .. } = image.source() else { return None };
                    let bytes = data(view.buffer())?.get(view.offset()..view.offset() + view.length())?;
                    mesh_out.textures.push(bytes.to_vec());
                    texture_at.insert(image.index(), mesh_out.textures.len() - 1);
                    Some(mesh_out.textures.len() - 1)
                });
                let indices: Vec<usize> = match reader.read_indices() {
                    Some(indices) => indices.into_u32().map(|i| base + i as usize).collect(),
                    None => (base..mesh_out.vertices.len()).collect(),
                };
                let count = mesh_out.vertices.len();
                mesh_out.triangles.extend(
                    indices.chunks_exact(3).filter(|t| t.iter().all(|i| *i < count)).map(|t| Triangle {
                        vertices: [t[0], t[1], t[2]],
                        color: [r, g, b],
                        texture,
                    }),
                );
            }
            if is_weapon {
                let grip = engine(place.w_axis.truncate());
                let far = |a: &&DVec3, b: &&DVec3| a.distance_squared(grip).total_cmp(&b.distance_squared(grip));
                weapon = weapon_surface.iter().max_by(far).map(|tip| Weapon { grip, tip: *tip });
            }
        }
        if let (Some(name), None) = (&character.weapon, &weapon) {
            return Err(Error::Invalid(format!("the model has no mesh node \"{name}\" for the weapon")));
        }
        for points in surface.values_mut() {
            *points = outline(points);
        }
        let names = skeleton.bones.iter().map(|(b, i)| (*b, nodes[*i].name().unwrap_or_default().to_owned())).collect();
        Ok(Self { joints, names, surface, weapon, weapon_surface: outline(&weapon_surface), mesh: mesh_out })
    }

    pub fn length(&self, from: Bone, to: Bone) -> f64 {
        self.joints[&from].distance(self.joints[&to])
    }
}

/// Keeps the outermost points in evenly spread directions. Enough to find the
/// lowest point of a rigid part in any orientation, and far fewer to move.
fn outline(points: &[DVec3]) -> Vec<DVec3> {
    const DIRECTIONS: usize = 96;
    let golden = std::f64::consts::PI * (3.0 - 5f64.sqrt());
    let mut keep: Vec<usize> = (0..DIRECTIONS)
        .filter_map(|i| {
            let z = 1.0 - 2.0 * (i as f64 + 0.5) / DIRECTIONS as f64;
            let (s, c) = (golden * i as f64).sin_cos();
            let r = (1.0 - z * z).sqrt();
            let d = DVec3::new(r * c, r * s, z);
            (0..points.len()).max_by(|a, b| points[*a].dot(d).total_cmp(&points[*b].dot(d)))
        })
        .collect();
    keep.sort_unstable();
    keep.dedup();
    keep.into_iter().map(|i| points[i]).collect()
}

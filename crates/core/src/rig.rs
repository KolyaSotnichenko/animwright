use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;
use std::path::{Path, PathBuf};

use glam::DVec3;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::anatomy::{self, Forward};
use crate::clip::Channel;
use crate::creature::Plan;
use crate::detail::{Details, attach, cloth};
use crate::skeleton::Skeleton;
use crate::solve::Frame;
use crate::{Error, Result, biped, creature, object, own};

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
    /// Any bone of another kind of body: its place in `Rig::bones`.
    Part(u16),
}

impl Bone {
    /// The bones of a body with two legs, every one after its parent.
    pub fn biped() -> Vec<Bone> {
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
        Self::biped().into_iter().find(|b| b.name() == name)
    }

    /// `Rig::name` also knows the bones of other bodies.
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
            Bone::Part(i) => return format!("part_{i}"),
        };
        format!("{base}_{}", side.suffix())
    }
}

pub(crate) fn plain(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase()
}

/// What kind of body it is. Each kind has its own bones, channels and solver.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    Biped,
    /// Any other body: four legs, eight, wings, none.
    Creature,
    /// Not a body: stiff parts that slide and turn, such as a door, a turret or a car.
    Object,
}

/// The `character.toml` beside a model.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Character {
    #[serde(default, skip_serializing_if = "is_default")]
    pub kind: Kind,
    /// Path to a GLB, relative to this file.
    pub model: PathBuf,
    /// Makes the model larger or smaller, e.g. 0.01 when it was made in centimetres.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scale: Option<f64>,
    /// Node that holds the weapon in the right hand.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weapon: Option<String>,
    /// Nodes to ignore, such as spare weapons.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hide: Vec<String>,
    /// Nodes to draw but not to check, such as a stiff cape that touches the ground.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub loose: Vec<String>,
    /// Bone names for models the engine does not recognise, e.g. `hips = "Bip01"`.
    /// An empty name says that the model does not have this bone.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub bones: BTreeMap<String, String>,
    /// Blend shapes with names that the engine does not recognise, e.g. `jawOpen = "Mouth_A"`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub face: BTreeMap<String, String>,
    /// Capes, skirts and hair that move by themselves.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cloth: Vec<cloth::Made>,
    /// Where the front of a creature is in the model's file, if the engine guesses wrong, or that of an
    /// object, if it is not +z.
    pub forward: Option<Forward>,
    /// The bone that carries the body of a creature.
    pub root: Option<String>,
    /// What a creature or an object is made of. Found from the model when left out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub part: Vec<anatomy::Part>,
    /// The nodes that the motion files kept beside the character move, by their names. Not of the file.
    #[serde(skip)]
    pub moved: BTreeSet<String>,
}

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

impl Character {
    /// Reads the file alone, without the model.
    pub fn read(path: &Path) -> Result<Self> {
        let invalid = |what: String| Error::Invalid(format!("{}: {what}", path.display()));
        let mut character: Self = toml::from_str(&crate::read_text(path)?).map_err(|e| {
            let text = e.to_string();
            match text.contains("missing field `model`") {
                true => invalid(format!(
                    "{}\ncharacter.toml needs at least `model = \"file.glb\"`, the path of the model beside it",
                    text.trim_end()
                )),
                false => invalid(text),
            }
        })?;
        character.validate().map_err(|e| invalid(e.to_string()))?;
        character.moved = own::moved_by_files(path.parent().unwrap_or(Path::new("")));
        Ok(character)
    }

    /// Numbers that would give nonsense are refused before any work is done with them.
    pub fn validate(&self) -> Result<()> {
        let invalid = |message: String| Err(Error::Invalid(message));
        if let Some(scale) = self.scale
            && !(0.0001..=10_000.0).contains(&scale)
        {
            return invalid(format!(
                "scale must be a number from 0.0001 to 10000, not {scale}: use 0.01 for a model made in centimetres"
            ));
        }
        for cloth in &self.cloth {
            let place = format!("cloth \"{}\"", cloth.name);
            for (name, value) in [("stiffness", cloth.stiffness), ("air", cloth.air)] {
                if value.is_some_and(|v| !(0.0..=1.0).contains(&v)) {
                    return invalid(format!("{place}: {name} must be a number from 0 to 1"));
                }
            }
            if cloth.columns.is_some_and(|c| !(2..=32).contains(&c)) {
                return invalid(format!("{place}: columns must be from 2 to 32"));
            }
            if cloth.rows.is_some_and(|r| !(1..=12).contains(&r)) {
                return invalid(format!("{place}: rows must be from 1 to 12"));
            }
        }
        for part in &self.part {
            if part.path.iter().flatten().flatten().any(|v| !v.is_finite()) {
                return invalid(format!("part \"{}\": path needs numbers", part.name));
            }
        }
        Ok(())
    }

    pub fn to_toml(&self) -> Result<String> {
        toml::to_string(self).map_err(|e| Error::Invalid(e.to_string()))
    }

    pub fn load(path: &Path) -> Result<(Self, Rig)> {
        let mut character = Self::read(path)?;
        character.model = path.parent().unwrap_or(Path::new("")).join(&character.model);
        let model = crate::read(&character.model)?;
        let folder = character.model.parent().unwrap_or(Path::new(""));
        let whole = crate::textures::embed(&model, folder)?.0;
        let rig = Rig::from_glb(whole.as_deref().unwrap_or(&model), &character)?;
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
    pub shapes: Vec<Shape>,
    /// Which vertices came from which node of the model, in order.
    pub parts: Vec<Part>,
}

/// A blend shape: another form of the mesh, such as a smile.
#[derive(Debug, Clone)]
pub struct Shape {
    pub name: String,
    /// Vertices that it moves, and by how much at rest.
    pub moves: Vec<(u32, DVec3)>,
}

#[derive(Debug, Clone)]
pub struct Part {
    pub node: String,
    pub index: usize,
    pub vertices: Range<usize>,
    pub loose: bool,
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

#[derive(Debug, Clone)]
pub struct RigBone {
    pub bone: Bone,
    /// What clips and checks call it.
    pub name: String,
    /// What the model calls it. None when the model does not have it and the engine only imagines it.
    pub node: Option<String>,
    pub parent: Option<Bone>,
}

#[derive(Debug, Clone)]
pub struct Foot {
    pub name: String,
    /// The bone that touches the ground.
    pub bone: Bone,
    /// The place that touches it, at rest.
    pub sole: DVec3,
}

/// The model at rest, in engine space.
#[derive(Debug, Clone)]
pub struct Rig {
    pub kind: Kind,
    /// Every bone that moves, after its parent.
    pub bones: Vec<RigBone>,
    pub feet: Vec<Foot>,
    /// Everything that a pose of this character can set.
    pub channels: Vec<Channel>,
    /// How a creature is built. None for bodies of a known build.
    pub plan: Option<Plan>,
    /// The parts of an object.
    pub object: Option<object::Plan>,
    pub height: f64,
    /// Size compared with the knight of the examples. The default limits of the checks grow with it.
    pub scale: f64,
    pub joints: HashMap<Bone, DVec3>,
    /// Surface points that follow each bone, for ground checks.
    pub surface: HashMap<Bone, Vec<DVec3>>,
    pub weapon: Option<Weapon>,
    pub weapon_surface: Vec<DVec3>,
    pub weapon_triangles: Vec<[DVec3; 3]>,
    pub mesh: Mesh,
    /// Fingers, face and cloth.
    pub details: Details,
    /// What lies over what, found at the first check. Only for a model whose skeleton Animwright made
    /// and that has thin things over its body.
    pub(crate) layers: Option<std::sync::Arc<std::sync::OnceLock<crate::shell::Layers>>>,
}

/// Height of the example that the default limits were chosen on.
const KNIGHT: f64 = 2.4665520268319554;

pub(crate) fn engine(v: DVec3) -> DVec3 {
    // glTF is Y-up and faces +Z.
    DVec3::new(v.x, -v.z, v.y)
}

impl Rig {
    pub fn from_glb(bytes: &[u8], character: &Character) -> Result<Self> {
        character.validate()?;
        let prepared = object::prepare(bytes, character)?;
        let gltf::Gltf { document, blob } = gltf::Gltf::from_slice(prepared.as_deref().unwrap_or(bytes))?;
        let blob = crate::binary(&document, blob)?;
        let data = |buffer: gltf::Buffer| match buffer.source() {
            gltf::buffer::Source::Bin => Some(blob.as_slice()),
            gltf::buffer::Source::Uri(_) => None,
        };
        if character.kind == Kind::Creature && character.weapon.is_some() {
            return Err(Error::Invalid(
                "a creature cannot hold a weapon yet: remove `weapon` from character.toml".into(),
            ));
        }
        let nodes: Vec<_> = document.nodes().collect();
        let skeleton = Skeleton::read(&document, &blob, character)?;
        if !skeleton.missing.is_empty() {
            let missing: Vec<_> = skeleton.missing.iter().map(|b| b.name()).collect();
            return Err(Error::Invalid(format!(
                "cannot find these bones in the model: {}. Name them in [bones] of character.toml",
                missing.join(", ")
            )));
        }
        let global = |index: usize| skeleton.rest[index];
        let nearest: Vec<_> = (0..nodes.len()).map(|i| skeleton.carrier(i)).collect();
        let mut joints: HashMap<Bone, DVec3> =
            skeleton.bones.iter().map(|(b, i)| (*b, engine(global(*i).w_axis.truncate()))).collect();

        let mut mesh_out = Mesh::default();
        let mut texture_at: HashMap<usize, usize> = HashMap::new();
        let mut surface: HashMap<Bone, Vec<DVec3>> = HashMap::new();
        let mut weapon = None;
        let mut weapon_surface = Vec::new();
        let mut weapon_triangles = Vec::new();
        for node in &nodes {
            let name = node.name().unwrap_or_default();
            let Some(mesh) = node.mesh() else { continue };
            if character.hide.iter().any(|h| h == name) {
                continue;
            }
            let is_cloth = character.cloth.iter().any(|c| c.mesh.as_deref() == Some(name));
            let is_loose = is_cloth || character.loose.iter().any(|h| h == name);
            let shape_names = shape_names(&mesh);
            let start = mesh_out.vertices.len();
            let is_weapon = character.weapon.as_deref() == Some(name);
            // A skinned mesh is placed by its skeleton, not by its node.
            let place = node.skin().map_or_else(|| global(node.index()), |s| skeleton.skins[s.index()]);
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
                for (i, (moved, _, _)) in reader.read_morph_targets().enumerate() {
                    let name = shape_names.get(i).cloned().unwrap_or_else(|| format!("{name}_{i}"));
                    let moves = moved.into_iter().flatten().enumerate().filter_map(|(v, by)| {
                        let by = engine(place.transform_vector3(glam::Vec3::from(by).as_dvec3()));
                        (by.length_squared() > 1e-12).then_some(((base + v) as u32, by))
                    });
                    match mesh_out.shapes.iter_mut().find(|s| s.name == name) {
                        Some(shape) => shape.moves.extend(moves),
                        None => mesh_out.shapes.push(Shape { name, moves: moves.collect() }),
                    }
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
                    indices.as_chunks::<3>().0.iter().filter(|t| t.iter().all(|i| *i < count)).map(|t| Triangle {
                        vertices: [t[0], t[1], t[2]],
                        color: [r, g, b],
                        texture,
                    }),
                );
            }
            let vertices = start..mesh_out.vertices.len();
            if is_weapon {
                let inside = |t: &&Triangle| vertices.contains(&t.vertices[0]);
                let corners = |t: &Triangle| t.vertices.map(|i| mesh_out.vertices[i].position);
                weapon_triangles.extend(mesh_out.triangles.iter().filter(inside).map(corners));
            }
            mesh_out.parts.push(Part { node: name.to_owned(), index: node.index(), vertices, loose: is_loose });
            if is_weapon {
                let grip = engine(place.w_axis.truncate());
                let far = |a: &&DVec3, b: &&DVec3| a.distance_squared(grip).total_cmp(&b.distance_squared(grip));
                weapon = weapon_surface.iter().max_by(far).map(|tip| Weapon { grip, tip: *tip });
            }
        }
        if let (Some(name), None) = (&character.weapon, &weapon) {
            return Err(Error::Invalid(format!("the model has no mesh node \"{name}\" for the weapon")));
        }
        let name = |i: usize| nodes[i].name().unwrap_or_default().to_owned();
        let plan = skeleton.anatomy.as_ref().map(|anatomy| {
            let of = skeleton.bones.iter().map(|(b, i)| (*i, *b)).collect();
            creature::plan(anatomy, &joints, &surface, &of)
        });
        let mut object = None;
        let (bones, feet, channels) = match (&plan, &skeleton.anatomy) {
            _ if skeleton.object.is_some() => {
                let build = skeleton.object.as_ref().expect("just checked");
                let (bones, of) = object::bones(build, &name);
                let others = (0..nodes.len()).filter(|i| !of.contains_key(i) && !name(*i).is_empty()).filter_map(|i| {
                    let carrier = nearest[i].unwrap_or(Bone::Hips);
                    Some((name(i), bones.iter().find(|b| b.bone == carrier)?.name.clone()))
                });
                let (plan, channels) = object::plan(build, &of, &joints, &mesh_out, others.collect())?;
                object = Some(plan);
                (bones, Vec::new(), channels)
            }
            (Some(plan), Some(anatomy)) => {
                let bones = creature::bones(anatomy, &name).0;
                let channels = creature::channels(plan, &bones);
                (bones, creature::feet(plan), channels)
            }
            _ => {
                biped::fill(&mut joints, &surface);
                let names = skeleton.bones.iter().map(|(b, i)| (*b, name(*i))).collect();
                (biped::bones(&names), biped::feet(&joints), biped::channels())
            }
        };
        surface.par_iter_mut().for_each(|(_, points)| *points = outline(points));
        let mut found = skeleton.found.clone();
        for chain in &found.fingers {
            if let Some(tip) = chain.tip {
                found.tips.insert(chain.bones[0], engine(global(tip).w_axis.truncate()));
            }
        }
        let height = match plan.is_some() || object.is_some() {
            // Long, low bodies such as snakes are bigger than they are high.
            true => {
                let points = || surface.values().flatten().copied();
                let size = points().fold(DVec3::MIN, DVec3::max) - points().fold(DVec3::MAX, DVec3::min);
                size.z.max(size.x.max(size.y) / 2.0)
            }
            false => surface.values().flatten().map(|p| p.z).fold(joints[&Bone::Head].z, f64::max),
        };
        let marked = document.as_json().asset.extras.as_ref().is_some_and(|extras| {
            serde_json::from_str::<serde_json::Value>(extras.get()).is_ok_and(|v| v[crate::shell::MARK] == true)
        });
        let mut rig = Self {
            layers: marked.then(Default::default),
            kind: character.kind,
            bones,
            feet,
            channels,
            plan,
            object,
            height,
            scale: height / KNIGHT,
            joints,
            surface,
            weapon,
            weapon_surface: outline(&weapon_surface),
            weapon_triangles,
            mesh: mesh_out,
            details: Details::default(),
        };
        attach(&mut rig, &found, character)?;
        Ok(rig)
    }

    /// The bone that clips call by this name.
    pub fn find(&self, name: &str) -> Option<Bone> {
        self.bones.iter().find(|b| b.name == name).map(|b| b.bone)
    }

    /// What clips call this bone.
    pub fn name(&self, bone: Bone) -> &str {
        self.bones.iter().find(|b| b.bone == bone).map_or("", |b| b.name.as_str())
    }

    pub fn channel(&self, name: &str) -> Option<&Channel> {
        self.channels.iter().find(|c| c.name == name)
    }

    /// Finds `"hips_turn.yaw"`: the channel and the index of its component.
    pub fn component<'a>(&self, path: &'a str) -> Option<(&'a str, usize)> {
        let Some((name, part)) = path.split_once('.') else {
            return self.channel(path)?.parts.is_empty().then_some((path, 0));
        };
        Some((name, self.channel(name)?.parts.iter().position(|p| *p == part)?))
    }

    /// Where the place that touches the ground is in this frame.
    pub fn sole(&self, foot: &Foot, frame: &Frame) -> DVec3 {
        let placed = &frame.bones[&foot.bone];
        placed.position + placed.turn * (foot.sole - self.joints[&foot.bone])
    }

    pub fn length(&self, from: Bone, to: Bone) -> f64 {
        self.joints[&from].distance(self.joints[&to])
    }
}

/// What a blend shape of a node is called in the engine.
pub(crate) fn shape_name(node: &gltf::Node, index: usize) -> String {
    let named = node.mesh().and_then(|m| shape_names(&m).into_iter().nth(index));
    named.unwrap_or_else(|| format!("{}_{index}", node.name().unwrap_or_default()))
}

/// Exporters write the names of blend shapes beside the mesh, because the format has no place for them.
fn shape_names(mesh: &gltf::Mesh) -> Vec<String> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Extras {
        target_names: Vec<String>,
    }
    let extras = mesh.extras().as_ref().and_then(|e| serde_json::from_str::<Extras>(e.get()).ok());
    extras.map(|e| e.target_names).unwrap_or_default()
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

//! Reads the surface of a model, turned to stand on the ground and look along +Z.
//!
//! Everything here is in glTF space: +X is the left of the character, +Y is up.

use anyhow::{Context, Result, bail};
use glam::{Mat3, Mat4, Vec3};
use std::path::Path;

use crate::file::{Facing, RigFile, Up};

#[derive(Clone)]
pub struct Model {
    pub parts: Vec<Surface>,
    /// Encoded PNG or JPEG files.
    pub textures: Vec<Vec<u8>>,
    /// Height of the result, in its own units.
    pub height: f32,
    pub had_skeleton: bool,
    pub notes: Vec<String>,
    pub(crate) bytes: Vec<u8>,
}

/// One primitive of one mesh node, placed in the world.
#[derive(Clone)]
pub struct Surface {
    pub node: usize,
    pub primitive: usize,
    pub name: String,
    pub points: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub tangents: Vec<[f32; 4]>,
    pub uv: Vec<[f32; 2]>,
    pub triangles: Vec<[u32; 3]>,
    pub color: [f32; 3],
    pub texture: Option<usize>,
    /// From the node of the model's file to the result.
    pub place: Mat4,
    pub was_skinned: bool,
}

impl Surface {
    /// Some of the triangles, with no more points than they need and without their looks.
    pub fn piece<'a>(&self, triangles: impl Iterator<Item = &'a [u32; 3]>) -> Self {
        let mut known = std::collections::HashMap::new();
        let mut points = Vec::new();
        let triangles = triangles
            .map(|t| {
                t.map(|i| {
                    *known.entry(i).or_insert_with(|| {
                        points.push(self.points[i as usize]);
                        points.len() as u32 - 1
                    })
                })
            })
            .collect();
        Self { name: self.name.clone(), points, triangles, uv: Vec::new(), texture: None, ..self.clone() }
    }
}

/// Whether the model comes with bones that move it. A file that cannot be read has none: reading it says why.
pub fn has_skeleton(path: &Path) -> bool {
    let Ok(bytes) = std::fs::read(path) else { return false };
    let bytes = animwright_core::material::readable(&bytes).ok().flatten().unwrap_or(bytes);
    gltf::Gltf::from_slice(&bytes).is_ok_and(|gltf| gltf.document.skins().next().is_some())
}

/// What to do about a model that has a skeleton, for whoever wants a new one.
pub fn has_skeleton_already(at: &Path) -> String {
    format!(
        "the model already has a skeleton, use it: name the model in character.toml. \
         To make a new one instead, put the line replace_skeleton = true at the top of {}, \
         by removing the \"# \" before it if it is there, and call `joints` again",
        at.display()
    )
}

impl Model {
    /// `at` is the rig file, which a complaint may name.
    pub fn read(bytes: Vec<u8>, file: &RigFile, at: &Path) -> Result<Self> {
        let bytes = animwright_core::material::readable(&bytes)?.unwrap_or(bytes);
        // A .gltf is text and starts with a brace, anything else that is not a GLB is another kind of file.
        if !bytes.starts_with(b"glTF") && bytes.iter().find(|b| !b.is_ascii_whitespace()) != Some(&b'{') {
            bail!("this is not a GLB file: export the model again as a single .glb file");
        }
        let gltf::Gltf { document, blob } = gltf::Gltf::from_slice(&bytes).context("cannot read the model")?;
        if document.meshes().len() == 0 {
            // The same words as for a model that has a skeleton and no mesh.
            bail!(
                "the model has no mesh, only nodes: export it again with its mesh, not the skeleton or animations alone"
            );
        }
        let outside = document.buffers().any(|b| matches!(b.source(), gltf::buffer::Source::Uri(_)));
        let blob = blob
            .filter(|_| !outside)
            .context("the model must be a single .glb file: this one keeps its data in other files or has none")?;
        let data = |buffer: gltf::Buffer| match buffer.source() {
            gltf::buffer::Source::Bin => Some(blob.as_slice()),
            gltf::buffer::Source::Uri(_) => None,
        };
        let had_skeleton = document.skins().next().is_some();
        if had_skeleton && !file.replace_skeleton {
            bail!("{}", has_skeleton_already(at));
        }
        let world = globals(&document);
        let turn = turn(file);
        let known: Vec<&str> = document.nodes().filter_map(|n| n.name()).collect();
        if let Some(name) = file.hide.iter().chain(file.rigid.keys()).find(|n| !known.contains(&n.as_str())) {
            bail!("the model has no node \"{name}\"");
        }

        let mut parts = Vec::new();
        let mut textures = Vec::new();
        let mut texture_at = std::collections::HashMap::new();
        let mut morphs = false;
        for node in document.nodes() {
            // A node outside the scene is not shown by anything.
            let (Some(mesh), Some(place)) = (node.mesh(), world[node.index()]) else { continue };
            let name = node.name().unwrap_or_default().to_owned();
            if file.hide.contains(&name) {
                continue;
            }
            let bones: Option<Vec<Mat4>> = node.skin().map(|skin| {
                let inverse = skin.reader(data).read_inverse_bind_matrices();
                let inverse: Vec<Mat4> =
                    inverse.map(|m| m.map(|m| Mat4::from_cols_array_2d(&m)).collect()).unwrap_or_default();
                let bone = |(i, j): (usize, gltf::Node)| {
                    world[j.index()].unwrap_or_default() * inverse.get(i).copied().unwrap_or_default()
                };
                skin.joints().enumerate().map(bone).collect()
            });
            for primitive in mesh.primitives() {
                if primitive.mode() != gltf::mesh::Mode::Triangles {
                    continue;
                }
                let reader = primitive.reader(data);
                let positions = reader
                    .read_positions()
                    .with_context(|| format!("cannot read the shape of \"{name}\": is the file compressed?"))?;
                morphs |= primitive.morph_targets().len() > 0;
                let skin: Vec<([u16; 4], [f32; 4])> = match (&bones, reader.read_joints(0), reader.read_weights(0)) {
                    (Some(_), Some(j), Some(w)) => j.into_u16().zip(w.into_f32()).collect(),
                    _ => Vec::new(),
                };
                // Where each point stands now: with its bones, or with its node.
                let placed = |i: usize| match (&bones, skin.get(i)) {
                    (Some(bones), Some((j, w))) => {
                        let sum = (0..4)
                            .map(|k| bones.get(j[k] as usize).copied().unwrap_or_default() * w[k])
                            .fold(Mat4::ZERO, |a, b| a + b);
                        Mat4::from_mat3(turn) * sum * (1.0 / sum.w_axis.w.max(1e-6))
                    }
                    _ => Mat4::from_mat3(turn) * place,
                };
                let points: Vec<Vec3> =
                    positions.enumerate().map(|(i, p)| placed(i).transform_point3(p.into())).collect();
                let across = |i: usize| Mat3::from_mat4(placed(i)).inverse().transpose();
                let normals = reader
                    .read_normals()
                    .map(|n| n.enumerate().map(|(i, n)| (across(i) * Vec3::from(n)).normalize_or(Vec3::Y)).collect());
                let tangents = reader.read_tangents().map(|t| {
                    t.enumerate()
                        .map(|(i, [x, y, z, w])| {
                            let t = placed(i).transform_vector3(Vec3::new(x, y, z)).normalize_or(Vec3::X);
                            [t.x, t.y, t.z, w]
                        })
                        .collect()
                });
                if points.iter().any(|p| !p.is_finite()) {
                    bail!("\"{name}\" has points that are not numbers");
                }
                let count = points.len() as u32;
                let indices: Vec<u32> = match reader.read_indices() {
                    Some(indices) => indices.into_u32().collect(),
                    None => (0..count).collect(),
                };
                let triangles = indices
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .map(|t| [t[0], t[1], t[2]])
                    .filter(|t| t.iter().all(|i| *i < count));
                let material = primitive.material().pbr_metallic_roughness();
                let [r, g, b, _] = material.base_color_factor();
                let texture = material.base_color_texture().and_then(|t| {
                    let image = t.texture().source();
                    if let Some(known) = texture_at.get(&image.index()) {
                        return Some(*known);
                    }
                    let gltf::image::Source::View { view, .. } = image.source() else { return None };
                    let bytes = data(view.buffer())?.get(view.offset()..view.offset() + view.length())?;
                    textures.push(bytes.to_vec());
                    texture_at.insert(image.index(), textures.len() - 1);
                    Some(textures.len() - 1)
                });
                parts.push(Surface {
                    node: node.index(),
                    primitive: primitive.index(),
                    name: name.clone(),
                    triangles: triangles.collect(),
                    uv: reader.read_tex_coords(0).map(|t| t.into_f32().collect()).unwrap_or_default(),
                    points,
                    normals: normals.unwrap_or_default(),
                    tangents: tangents.unwrap_or_default(),
                    color: [r, g, b],
                    texture,
                    place: Mat4::from_mat3(turn) * place,
                    was_skinned: bones.is_some(),
                });
            }
        }
        if parts.iter().all(|p| p.triangles.is_empty()) {
            let drawn = |m: gltf::Mesh| m.primitives().any(|p| p.mode() == gltf::mesh::Mode::Triangles);
            if parts.is_empty() && document.meshes().any(drawn) {
                bail!("no mesh of the model is shown: each one is outside its scene or hidden by `hide`");
            }
            bail!("the mesh of the model has no triangles: export it again with its faces, not points or lines alone");
        }
        let mut model = Self { parts, textures, height: 0.0, had_skeleton, notes: Vec::new(), bytes };
        if morphs {
            model.notes.push("the model's shape keys, such as face expressions, are left out of the result".into());
        }
        model.stand(file)?;
        Ok(model)
    }

    /// Puts the feet on the ground and the middle of the body at zero.
    fn stand(&mut self, file: &RigFile) -> Result<()> {
        // A held weapon or a stand must not decide how tall the body is.
        let body = |p: &&Surface| !file.rigid.contains_key(&p.name);
        let (low, high) = bounds(self.parts.iter().filter(body).flat_map(|p| &p.points));
        let height = high.y - low.y;
        if !(height > 0.0 && height.is_finite()) {
            bail!("the model has no surface to put a skeleton in");
        }
        let target = match file.height {
            Some(h) => h as f32,
            None if (0.2..20.0).contains(&height) => height,
            None => {
                self.notes.push(format!(
                    "the model is {height:.0} units tall, so the result is made 1.8 m tall; set height to change it"
                ));
                1.8
            }
        };
        let middle = middle(self.parts.iter().filter(body), (low.x + high.x) / 2.0, height);
        let scale = target / height;
        let shift = Vec3::new(-middle, -low.y, -(low.z + high.z) / 2.0);
        let place = Mat4::from_scale(Vec3::splat(scale)) * Mat4::from_translation(shift);
        for part in &mut self.parts {
            part.points.iter_mut().for_each(|p| *p = (*p + shift) * scale);
            part.place = place * part.place;
        }
        self.height = target;
        Ok(())
    }

    /// A place in percent of the height, as rig files write it: left, forward, up.
    pub fn percent(&self, p: Vec3) -> [f64; 3] {
        [p.x, p.z, p.y].map(|v| f64::from(v / self.height) * 100.0)
    }

    pub fn place(&self, left: f64, forward: f64, up: f64) -> Vec3 {
        Vec3::new(left as f32, up as f32, forward as f32) * (self.height / 100.0)
    }
}

pub fn bounds<'a>(points: impl Iterator<Item = &'a Vec3>) -> (Vec3, Vec3) {
    points.fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(low, high), p| (low.min(*p), high.max(*p)))
}

/// Where the body mirrors best, seen from the front. The middle of its bounds
/// would move with everything that it holds in one hand.
fn middle<'a>(parts: impl Iterator<Item = &'a Surface>, guess: f32, height: f32) -> f32 {
    const CELLS: i32 = 100;
    let cell = height / CELLS as f32;
    let mut seen = std::collections::HashSet::new();
    for part in parts {
        for t in &part.triangles {
            let [a, b, c] = t.map(|i| part.points[i as usize]);
            let steps = ((b - a).length().max((c - a).length()) / cell).ceil().clamp(1.0, 200.0) as i32;
            for i in 0..=steps {
                for j in 0..=steps - i {
                    let p = a + (b - a) * (i as f32 / steps as f32) + (c - a) * (j as f32 / steps as f32);
                    seen.insert((((p.x - guess) / cell).floor() as i32, (p.y / cell).floor() as i32));
                }
            }
        }
    }
    let score = |sum: i32| seen.iter().filter(|(x, y)| seen.contains(&(sum - x, *y))).count();
    // Close calls go to the smaller shift.
    let best = (-40..=40).max_by_key(|sum: &i32| (score(*sum), -sum.abs())).unwrap_or(-1);
    guess + (best + 1) as f32 / 2.0 * cell
}

fn turn(file: &RigFile) -> Mat3 {
    let stand = match file.up {
        Up::Y => Mat3::IDENTITY,
        Up::Z => Mat3::from_rotation_x(-std::f32::consts::FRAC_PI_2),
    };
    let degrees: f32 = match file.facing {
        Facing::PlusZ => 0.0,
        Facing::MinusZ => 180.0,
        Facing::PlusX => -90.0,
        Facing::MinusX => 90.0,
    };
    Mat3::from_rotation_y(degrees.to_radians()) * stand
}

/// World placement of every node of the shown scene.
fn globals(document: &gltf::Document) -> Vec<Option<Mat4>> {
    let mut out = vec![None; document.nodes().len()];
    let scene = document.default_scene().or_else(|| document.scenes().next());
    let mut open: Vec<(gltf::Node, Mat4)> = match scene {
        Some(scene) => scene.nodes().map(|n| (n, Mat4::IDENTITY)).collect(),
        None => document.nodes().map(|n| (n, Mat4::IDENTITY)).collect(),
    };
    while let Some((node, parent)) = open.pop() {
        let place = parent * Mat4::from_cols_array_2d(&node.transform().matrix());
        out[node.index()] = Some(place);
        open.extend(node.children().map(|c| (c, place)));
    }
    out
}

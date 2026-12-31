//! Thin things that lie close over the body, such as a shirt, a collar or a belt, and what goes
//! wrong with the separate pieces of a model when it bends.
//!
//! Heat gives such a piece weights of its own, which never quite agree with those of the body under
//! it, so the two move through each other. It follows the body under it instead. The check of
//! stretched skin sees only edges, so what becomes of pieces beside each other is measured here.

use std::collections::{BTreeMap, HashMap, HashSet};

use glam::Vec3;
use rayon::prelude::*;

use crate::check::{Check, Kind, worst};
use crate::clip::Clip;
use crate::rig::{Bone, Rig};
use crate::solve::Frame;

/// A piece this far from a larger one does not lie on it, in parts of the height.
const NEAR: f32 = 0.035;
/// So much of a piece lies over larger ones when it is a shell of them.
const OVER: f32 = 0.8;
/// A place so near the surface has no side to it, in parts of the height.
const SIDE: f32 = 0.0015;
/// The body shows when it is this far beyond what lay over it, in parts of the height.
const THROUGH: f32 = 0.004;
/// And the cloth stands off it when it is this much farther than at rest.
const LIFT: f32 = 0.025;
/// Borders of two pieces this near are together.
const TOGETHER: f32 = 0.008;
/// And they have come apart when this much farther from each other.
const APART: f32 = 0.012;
/// A piece that keeps less than this share of its surface is crushed.
const CRUSHED: f32 = 0.55;

/// A piece this far across at most is small, in parts of the height.
const SMALL: f32 = 0.1;
/// Open borders of two meshes this near to each other are one seam, in parts of the height.
const HAIR: f32 = 0.002;
/// A piece without a border is a solid. One thicker than this is a thing of its own and no shell, in
/// parts of the height.
const THICK: f32 = 0.015;
/// In the `extras` of the asset of a model that Animwright gave a skeleton: it has shells to check.
pub const MARK: &str = "animwrightShells";
/// A point that one bone moves this much moves with that bone alone.
pub const ALONE: f32 = 0.999;

/// For every surface and each of its triangles, whether it is left out.
type Cut = Vec<Vec<bool>>;

/// A surface of a model: a node or a part of one.
pub struct Surface<'a> {
    pub name: &'a str,
    pub points: Vec<Vec3>,
    pub triangles: Vec<[u32; 3]>,
    /// A hard thing of its own, such as a weapon.
    pub held: bool,
}

/// For every point the first one in the same place, and a number for every point that is the same
/// for all that are connected. A file lists a point again at every seam.
fn weld(surfaces: &[Surface], points: &[Vec3], height: f32) -> (Vec<usize>, Vec<usize>) {
    let grain = height * 1e-4;
    let mut same = HashMap::new();
    let key = |p: &Vec3| (p / grain).round().to_array().map(|v| v as i32);
    let first: Vec<usize> = points.iter().enumerate().map(|(i, p)| *same.entry(key(p)).or_insert(i)).collect();
    fn find(group: &mut [usize], mut i: usize) -> usize {
        while group[i] != i {
            group[i] = group[group[i]];
            i = group[i];
        }
        i
    }
    let mut group = first.clone();
    let mut base = 0;
    for surface in surfaces {
        for t in &surface.triangles {
            let [a, b, c] = t.map(|i| first[base + i as usize]);
            for (a, b) in [(a, b), (b, c)] {
                let (a, b) = (find(&mut group, a), find(&mut group, b));
                group[a] = b;
            }
        }
        base += surface.points.len();
    }
    // Meshes whose open borders run a hair beside each other are one piece too.
    let mut held = Vec::with_capacity(points.len());
    let mut sides = HashMap::<(usize, usize), usize>::new();
    let mut base = 0;
    for surface in surfaces {
        held.resize(held.len() + surface.points.len(), surface.held);
        for t in &surface.triangles {
            let [a, b, c] = t.map(|i| first[base + i as usize]);
            for (a, b) in [(a, b), (b, c), (c, a)] {
                *sides.entry((a.min(b), a.max(b))).or_default() += 1;
            }
        }
        base += surface.points.len();
    }
    let piece: Vec<usize> = (0..group.len()).map(|i| find(&mut group, i)).collect();
    let mut bounds = HashMap::<usize, (Vec3, Vec3)>::new();
    for (i, p) in points.iter().enumerate() {
        let own = bounds.entry(piece[first[i]]).or_insert((*p, *p));
        *own = (own.0.min(*p), own.1.max(*p));
    }
    let large = |p: usize| bounds.get(&piece[p]).is_some_and(|(l, h)| l.distance(*h) >= height * SMALL);
    let mut border: Vec<usize> = sides
        .into_iter()
        .filter(|s| s.1 == 1)
        .flat_map(|((a, b), _)| [a, b])
        .filter(|p| !held[*p] && large(*p))
        .collect();
    border.sort_unstable();
    border.dedup();
    let near = height * HAIR;
    let cube = |p: Vec3| (p / near).floor().to_array().map(|v| v as i32);
    let mut cubes = HashMap::<[i32; 3], Vec<usize>>::new();
    for &p in &border {
        let [x, y, z] = cube(points[p]);
        for k in 0..27 {
            for &q in cubes.get(&[x + k % 3 - 1, y + k / 3 % 3 - 1, z + k / 9 - 1]).into_iter().flatten() {
                if points[p].distance(points[q]) <= near {
                    let (a, b) = (find(&mut group, p), find(&mut group, q));
                    group[a] = b;
                }
            }
        }
        cubes.entry(cube(points[p])).or_default().push(p);
    }
    let pieces = (0..group.len()).map(|i| find(&mut group, i)).collect();
    (first, pieces)
}

fn line_distance(p: Vec3, (a, b): (Vec3, Vec3)) -> f32 {
    let along = b - a;
    let t = ((p - a).dot(along) / along.length_squared().max(1e-12)).clamp(0.0, 1.0);
    p.distance(a + along * t)
}

/// A place on a triangle: the points of its corners and how much each counts.
type Place = [(usize, f32); 3];

/// A point of a border, the place of another piece's border where it is, and the two pieces.
type Seam = (usize, [(usize, f32); 2], usize, usize);

#[derive(Debug, Clone)]
struct Piece {
    /// The node of the model that most of it is.
    name: String,
    points: Vec<usize>,
    triangles: Vec<usize>,
    area: f32,
    /// For every point of a shell, the nearest place of the body under it, and how far that is.
    under: Vec<(usize, Place, usize, f32)>,
    /// Places of the shell and of the body that lie over each other, with the body's triangle.
    pairs: Vec<(Place, Place, usize)>,
}

impl Piece {
    fn shell(&self) -> bool {
        !self.under.is_empty()
    }
}

#[derive(Debug, Clone)]
pub struct Layers {
    pieces: Vec<Piece>,
    /// Corners of every triangle of the model, as places in the list of all points.
    triangles: Vec<[usize; 3]>,
    points: Vec<Vec3>,
    first: Vec<usize>,
    /// Along the border of a piece: a point and the place of another piece's border beside it.
    seams: Vec<Seam>,
    height: f32,
}

/// What a person sees that goes wrong with a piece.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Harm {
    /// The body comes through it.
    Through,
    /// It stands far off the body.
    Lifted,
    /// It has come apart from the piece beside it.
    Apart,
    /// It is pressed to a fraction of its size.
    Crushed,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Damage {
    pub harm: Harm,
    /// The piece, by the name of its node, and the bone where it is.
    pub piece: String,
    pub at: String,
    /// The piece that it came apart from.
    pub other: Option<(String, String)>,
    pub places: usize,
    /// How far, in percent of the height. For a crushed piece the percent of its surface that is left.
    pub worst: f32,
}

impl Damage {
    fn name((piece, at): (&str, &str)) -> String {
        let name = if piece.is_empty() { "a piece" } else { piece };
        format!("{name} at {at}")
    }

    /// Whether two pieces of one name came apart from each other.
    fn within_itself(&self) -> bool {
        self.other.as_ref().is_some_and(|(piece, at)| (piece, at) == (&self.piece, &self.at))
    }

    /// The pieces, without what happened to them.
    pub fn pieces(&self) -> String {
        let own = Self::name((&self.piece, &self.at));
        match &self.other {
            Some((piece, at)) if !self.within_itself() => format!("{own} and {}", Self::name((piece, at))),
            _ => own,
        }
    }

    pub fn describe(&self) -> String {
        let Self { places, worst, .. } = self;
        let pieces = self.pieces();
        match self.harm {
            Harm::Through => {
                format!("the body comes through {pieces} ({places} places, up to {worst:.1}% of the height)")
            }
            Harm::Lifted => {
                format!("{pieces} stands off the body ({places} places, up to {worst:.1}% of the height)")
            }
            Harm::Apart if self.within_itself() => {
                format!("parts of {pieces} came apart ({places} places, up to {worst:.1}% of the height)")
            }
            Harm::Apart => format!("{pieces} came apart ({places} places, up to {worst:.1}% of the height)"),
            Harm::Crushed => format!("{pieces} is crushed to {worst:.0}% of its size"),
        }
    }

    /// The piece that a line of a clip is about.
    fn subject(&self) -> String {
        Self::name((&self.piece, &self.at))
    }

    /// What is wrong with it, without how much.
    fn what(&self) -> String {
        match self.harm {
            Harm::Through => "the body comes through it".into(),
            Harm::Lifted => "it stands off the body".into(),
            Harm::Apart if self.within_itself() => "its parts come apart".into(),
            Harm::Apart => {
                let other = self.other.as_ref().map(|(piece, at)| Self::name((piece, at))).unwrap_or_default();
                format!("it comes apart from {other}")
            }
            Harm::Crushed => "it is crushed".into(),
        }
    }

    /// Short words for a picture.
    pub fn label(&self) -> String {
        let what = match self.harm {
            Harm::Through => "body through",
            Harm::Lifted => "lifted",
            Harm::Apart => "apart",
            Harm::Crushed => "crushed",
        };
        format!("{what} {}", self.pieces())
    }
}

/// Whether a bone is a hand or one of a finger.
fn of_a_hand(bone: &str) -> bool {
    let first = bone.split('_').next().unwrap_or_default();
    ["hand", "thumb", "index", "middle", "ring", "pinky", "fingers"].contains(&first)
}

/// The surfaces of a character at rest.
fn surfaces(rig: &Rig) -> Vec<Surface<'_>> {
    let mesh = &rig.mesh;
    let weapon: HashSet<[u64; 3]> = rig.weapon_surface.iter().map(|p| p.to_array().map(f64::to_bits)).collect();
    let mut out = Vec::new();
    for part in &mesh.parts {
        let range = part.vertices.clone();
        let inside = |t: &&crate::rig::Triangle| t.vertices.iter().all(|v| range.contains(v));
        let corners = |t: &crate::rig::Triangle| t.vertices.map(|v| (v - range.start) as u32);
        let held = part.loose
            || mesh.vertices[range.clone()]
                .first()
                .is_some_and(|v| weapon.contains(&v.position.to_array().map(f64::to_bits)));
        out.push(Surface {
            name: &part.node,
            points: mesh.vertices[range.clone()].iter().map(|v| v.position.as_vec3()).collect(),
            triangles: mesh.triangles.iter().filter(inside).map(corners).collect(),
            held,
        });
    }
    out
}

/// How far each kind of harm may go: in model units, and for a crushed piece in shares of its surface.
fn limit(harm: Harm, clip: &Clip, rig: &Rig) -> f64 {
    let far = |share: f32| clip.require.max_cloth_overlap.unwrap_or(f64::from(share) * rig.height);
    match harm {
        Harm::Through => far(THROUGH),
        Harm::Lifted => far(LIFT),
        Harm::Apart => far(APART),
        Harm::Crushed => f64::from(1.0 - CRUSHED),
    }
}

/// What goes wrong with a piece, and in every frame how much of what is allowed, and with what damage.
type Line<'a> = (Vec<String>, Vec<f64>, Vec<Option<&'a Damage>>);

/// Looks at the thin things over the body in every frame of a clip.
pub(crate) fn check(clip: &Clip, rig: &Rig, frames: &[Frame], checks: &mut Vec<Check>) {
    let Some(layers) = &rig.layers else { return };
    let layers = layers.get_or_init(|| Layers::new(&surfaces(rig), rig.height as f32));
    if !layers.any() {
        return;
    }
    let chained: HashSet<Bone> = rig.details.cloth.iter().flat_map(|c| c.chains.iter().flatten().copied()).collect();
    let vertices = &rig.mesh.vertices;
    // The bone that moves a point most, and how much of it that is.
    let most: Vec<(Bone, f64)> = vertices
        .iter()
        .map(|v| v.weights.iter().copied().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap_or((Bone::Hips, 0.0)))
        .collect();
    let number: HashMap<Bone, usize> = rig.bones.iter().enumerate().map(|(i, b)| (b.bone, i)).collect();
    let fingers: Vec<Vec3> = rig
        .bones
        .iter()
        .filter(|b| of_a_hand(&b.name) && !b.name.starts_with("hand"))
        .map(|b| rig.joints[&b.bone].as_vec3())
        .collect();
    let bone = |p: usize| rig.bones[number[&most[p].0]].name.clone();
    let alone = |p: usize| (most[p].1 >= f64::from(ALONE)).then(|| number[&most[p].0]);
    let swings = |p: usize| vertices[p].weights.iter().any(|w| chained.contains(&w.0));
    let seen: Vec<Vec<Damage>> = frames
        .par_iter()
        .map(|frame| {
            let posed: Vec<Vec3> = vertices
                .iter()
                .map(|v| {
                    let carried = |(b, w): &(Bone, f64)| frame.bones[b].carry(v.position - rig.joints[b]) * *w;
                    v.weights.iter().map(carried).sum::<glam::DVec3>().as_vec3()
                })
                .collect();
            layers.damage(&posed, &Vec::new(), &bone, &alone, &swings, &fingers)
        })
        .collect();
    // One line for each piece: all that goes wrong with it, and in every frame the worst of that, as
    // a share of what is allowed.
    let mut all: BTreeMap<String, Line> = BTreeMap::new();
    for (frame, damage) in seen.iter().enumerate() {
        for d in damage {
            let value = match d.harm {
                Harm::Crushed => 1.0 - f64::from(d.worst) / 100.0,
                _ => f64::from(d.worst) / 100.0 * rig.height,
            };
            let share = value / limit(d.harm, clip, rig).max(1e-9);
            let line = all
                .entry(d.subject())
                .or_insert_with(|| (Vec::new(), vec![0.0; frames.len()], vec![None; frames.len()]));
            if share > line.1[frame] {
                (line.1[frame], line.2[frame]) = (share, Some(d));
            }
            let what = d.what();
            if !line.0.contains(&what) {
                line.0.push(what);
            }
        }
    }
    if all.is_empty() {
        checks.push(Check {
            kind: Kind::Pieces,
            what: "the pieces over the body stay in place".into(),
            frames: 0..=0,
            value: 0.0,
            limit: 1.0,
            damage: None,
        });
    }
    for (piece, (harms, values, damage)) in all {
        let peak = (0..values.len()).max_by(|a, b| values[*a].total_cmp(&values[*b])).unwrap_or(0);
        let what = format!("{piece}: {} (worst at frame {peak})", harms.join(", "));
        worst(Kind::Pieces, &values, 1.0, what, checks);
        if let Some(check) = checks.last_mut() {
            check.damage = damage[peak].map(|d| (peak, d.clone()));
        }
    }
}

fn at(points: &[Vec3], place: &[(usize, f32)]) -> Vec3 {
    place.iter().map(|(p, w)| points[*p] * *w).sum()
}

fn normal(points: &[Vec3], [a, b, c]: [usize; 3]) -> Vec3 {
    (points[b] - points[a]).cross(points[c] - points[a])
}

/// The shares of the corners of a triangle at its place nearest to `p`.
pub fn nearest(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> [f32; 3] {
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return [1.0, 0.0, 0.0];
    }
    let bp = p - b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0.0 && d4 <= d3 {
        return [0.0, 1.0, 0.0];
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return [1.0 - v, v, 0.0];
    }
    let cp = p - c;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0.0 && d5 <= d6 {
        return [0.0, 0.0, 1.0];
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return [1.0 - w, 0.0, w];
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && d4 - d3 >= 0.0 && d5 - d6 >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return [0.0, 1.0 - w, w];
    }
    let sum = va + vb + vc;
    if sum.abs() < 1e-20 {
        return [1.0, 0.0, 0.0];
    }
    let (v, w) = (vb / sum, vc / sum);
    [1.0 - v - w, v, w]
}

/// A surface that places are asked for, see `Layers::surface`.
pub struct Places<'a> {
    layers: &'a Layers,
    grid: Grid,
    reach: f32,
}

impl Places<'_> {
    /// The nearest place to `p` within reach: the corners with their shares, and how far it is.
    pub fn spot(&self, p: Vec3) -> Option<([(usize, f32); 3], f32)> {
        let (points, triangles) = (&self.layers.points, &self.layers.triangles);
        let (t, share, far) = self.grid.find(p, self.reach, points, triangles, |_, far| Some(far))?;
        Some((std::array::from_fn(|k| (triangles[t][k], share[k])), far))
    }

    /// As `spot`, of the places that `on` takes, which are given by their corners and the shares.
    pub fn spot_where(&self, p: Vec3, on: impl Fn([usize; 3], [f32; 3]) -> bool) -> Option<([(usize, f32); 3], f32)> {
        let (points, triangles) = (&self.layers.points, &self.layers.triangles);
        let score = |t: usize, far: f32| {
            let [a, b, c] = triangles[t].map(|i| points[i]);
            on(triangles[t], nearest(p, a, b, c)).then_some(far)
        };
        let (t, share, far) = self.grid.find(p, self.reach, points, triangles, score)?;
        Some((std::array::from_fn(|k| (triangles[t][k], share[k])), far))
    }
}

/// Triangles by the cubes of space that they pass.
struct Grid {
    cell: f32,
    cubes: HashMap<[i32; 3], Vec<usize>>,
}

impl Grid {
    fn new(cell: f32, points: &[Vec3], triangles: &[[usize; 3]], which: impl Iterator<Item = usize>) -> Self {
        let mut cubes: HashMap<[i32; 3], Vec<usize>> = HashMap::new();
        let key = |p: Vec3| (p / cell).floor().as_ivec3().to_array();
        for t in which {
            let [a, b, c] = triangles[t].map(|i| points[i]);
            let (low, high) = (key(a.min(b).min(c)), key(a.max(b).max(c)));
            for x in low[0]..=high[0] {
                for y in low[1]..=high[1] {
                    for z in low[2]..=high[2] {
                        cubes.entry([x, y, z]).or_default().push(t);
                    }
                }
            }
        }
        Self { cell, cubes }
    }

    /// The triangle within `reach` that scores lowest, with its place and distance. `score` is at
    /// least the distance.
    fn find(
        &self,
        p: Vec3,
        reach: f32,
        points: &[Vec3],
        triangles: &[[usize; 3]],
        score: impl Fn(usize, f32) -> Option<f32>,
    ) -> Option<(usize, [f32; 3], f32)> {
        let middle = (p / self.cell).floor().as_ivec3().to_array();
        let mut best: Option<(f32, usize, [f32; 3], f32)> = None;
        for ring in 0..=(reach / self.cell).ceil() as i32 {
            // Nothing in this ring or beyond it is nearer than this.
            if best.is_some_and(|b| b.0 <= (ring - 1) as f32 * self.cell) {
                break;
            }
            for x in -ring..=ring {
                for y in -ring..=ring {
                    for z in -ring..=ring {
                        if x.abs().max(y.abs()).max(z.abs()) != ring {
                            continue;
                        }
                        let cube = [middle[0] + x, middle[1] + y, middle[2] + z];
                        for t in self.cubes.get(&cube).into_iter().flatten() {
                            let [a, b, c] = triangles[*t].map(|i| points[i]);
                            let share = nearest(p, a, b, c);
                            let far = p.distance(a * share[0] + b * share[1] + c * share[2]);
                            if far > reach || best.is_some_and(|best| far >= best.0) {
                                continue;
                            }
                            let Some(score) = score(*t, far) else { continue };
                            if best.is_none_or(|best| score < best.0) {
                                best = Some((score, *t, share, far));
                            }
                        }
                    }
                }
            }
        }
        best.map(|(_, t, share, far)| (t, share, far))
    }
}

impl Layers {
    pub fn new(surfaces: &[Surface], height: f32) -> Self {
        let points: Vec<Vec3> = surfaces.iter().flat_map(|p| p.points.iter().copied()).collect();
        let (first, piece_of) = weld(surfaces, &points, height);
        let mut triangles = Vec::new();
        let mut pieces: BTreeMap<usize, Piece> = BTreeMap::new();
        let mut base = 0;
        for surface in surfaces {
            for t in &surface.triangles {
                let t = t.map(|i| first[base + i as usize]);
                if !surface.held {
                    let own = pieces.entry(piece_of[t[0]]).or_insert_with(|| Piece {
                        name: surface.name.into(),
                        points: Vec::new(),
                        triangles: Vec::new(),
                        area: 0.0,
                        under: Vec::new(),
                        pairs: Vec::new(),
                    });
                    own.triangles.push(triangles.len());
                    own.points.extend(t);
                    own.area += normal(&points, t).length() / 2.0;
                }
                triangles.push(t);
            }
            base += surface.points.len();
        }
        let mut pieces: Vec<Piece> = pieces.into_values().collect();
        // The largest first: what lies on something is smaller than what it lies on.
        pieces.sort_by(|a, b| b.area.total_cmp(&a.area));
        for piece in &mut pieces {
            piece.points.sort_unstable();
            piece.points.dedup();
        }
        let mut layers = Self { pieces, triangles, points, first, seams: Vec::new(), height };
        layers.lay();
        // Borders matter only where something lies over something.
        if layers.any() {
            layers.sew();
        }
        layers
    }

    /// Which pieces have no border anywhere, counted as `islands` gives them.
    pub fn closed(&self) -> Vec<bool> {
        let closed = |piece: &Piece| {
            let mut sides: HashMap<(usize, usize), usize> = HashMap::new();
            for t in &piece.triangles {
                let [a, b, c] = self.triangles[*t];
                for (a, b) in [(a, b), (b, c), (c, a)].into_iter().filter(|(a, b)| a != b) {
                    *sides.entry((a.min(b), a.max(b))).or_default() += 1;
                }
            }
            sides.values().all(|n| *n > 1)
        };
        self.pieces.iter().map(closed).collect()
    }

    /// Whether the piece has no border anywhere and is thick: a helmet, a stone, a buckle.
    fn thick_solid(&self, piece: &Piece) -> bool {
        let mut sides: HashMap<(usize, usize), usize> = HashMap::new();
        let mut volume = 0.0;
        for t in &piece.triangles {
            let [a, b, c] = self.triangles[*t];
            for (a, b) in [(a, b), (b, c), (c, a)] {
                *sides.entry((a.min(b), a.max(b))).or_default() += 1;
            }
            let [a, b, c] = self.triangles[*t].map(|i| self.points[i]);
            volume += a.dot(b.cross(c)) / 6.0;
        }
        sides.values().all(|n| *n > 1) && 2.0 * volume.abs() / piece.area.max(1e-12) > self.height * THICK
    }

    /// Finds the shells and what lies under them.
    fn lay(&mut self) {
        let (points, triangles) = (&self.points, &self.triangles);
        let (near, cell) = (self.height * NEAR, self.height * NEAR / 2.0);
        let mut across = vec![Vec3::ZERO; points.len()];
        for t in self.pieces.iter().flat_map(|p| &p.triangles) {
            let n = normal(points, triangles[*t]);
            triangles[*t].iter().for_each(|i| across[*i] += n);
        }
        across.iter_mut().for_each(|n| *n = n.normalize_or_zero());
        let mut of_triangle = vec![usize::MAX; triangles.len()];
        for (i, piece) in self.pieces.iter().enumerate() {
            piece.triangles.iter().for_each(|t| of_triangle[*t] = i);
        }
        // What may lie on something: all but the largest and the solid things. Only the triangles
        // that are within reach of one of them are looked through, for a model may have very many.
        let may: Vec<usize> = (1..self.pieces.len()).filter(|i| !self.thick_solid(&self.pieces[*i])).collect();
        let bounds = |of: &[usize]| {
            let all = of.iter().map(|p| points[*p]);
            all.fold((Vec3::MAX, Vec3::MIN), |(l, h), p| (l.min(p), h.max(p)))
        };
        let around: Vec<(Vec3, Vec3)> = may
            .iter()
            .map(|i| bounds(&self.pieces[*i].points))
            .map(|(l, h)| (l - Vec3::splat(near * 2.0), h + Vec3::splat(near * 2.0)))
            .collect();
        let within = |t: &usize| {
            let (low, high) = bounds(&triangles[*t]);
            around.iter().any(|(l, h)| high.cmpge(*l).all() && low.cmple(*h).all())
        };
        let all = self.pieces.iter().flat_map(|p| p.triangles.iter().copied()).filter(within);
        let grid = Grid::new(cell, points, triangles, all);
        let mut shell = vec![false; self.pieces.len()];
        for i in may {
            let facing =
                |p: usize, t: usize| across[p].dot(triangles[t].iter().map(|c| across[*c]).sum::<Vec3>() / 3.0);
            let larger = |t: usize| {
                let of = of_triangle[t];
                of < i && !shell[of]
            };
            let search =
                |reach: f32, score: &(dyn Fn(usize, usize, f32) -> f32 + Sync)| -> Vec<(usize, Place, usize, f32)> {
                    let under = |p: &usize| {
                        let scored = |t: usize, far: f32| larger(t).then(|| score(*p, t, far));
                        let (t, share, far) = grid.find(points[*p], reach, points, triangles, scored)?;
                        Some((*p, std::array::from_fn(|k| (triangles[t][k], share[k])), t, far))
                    };
                    self.pieces[i].points.par_iter().filter_map(under).collect()
                };
            // A few points tell that most pieces lie on nothing.
            let step = self.pieces[i].points.len().div_ceil(200);
            let some: Vec<usize> = self.pieces[i].points.iter().step_by(step.max(1)).copied().collect();
            let found = |p: &&usize| {
                let scored = |t: usize, far: f32| larger(t).then_some(far);
                grid.find(points[**p], near, points, triangles, scored).is_some()
            };
            if (some.par_iter().filter(found).count() as f32) < some.len() as f32 * (OVER - 0.2) {
                continue;
            }
            let plain = search(near, &|_, _, far| far);
            let lying = plain.iter().filter(|u| u.3 <= near).count();
            if (lying as f32) < self.pieces[i].points.len() as f32 * OVER {
                continue;
            }
            // Where an arm hangs beside the body, the side that looks the same way is meant. A file may
            // look its faces in or out, so most of the piece tells which way is the same.
            let outward: f32 = plain.iter().map(|(p, _, t, _)| facing(*p, *t)).sum();
            let outward = if outward < 0.0 { -1.0 } else { 1.0 };
            let under = search(near * 2.0, &|p, t, far| far * (1.0 + (0.7 - facing(p, t) * outward).clamp(0.0, 1.4)));
            shell[i] = true;
            self.pieces[i].under = under;
        }
        for i in (0..self.pieces.len()).filter(|i| shell[*i]) {
            let under = &self.pieces[i].under;
            let mut pairs: Vec<(Place, Place, usize)> = under
                .iter()
                .filter(|u| u.3 <= near)
                .map(|(p, body, t, _)| ([(*p, 1.0), (*p, 0.0), (*p, 0.0)], *body, *t))
                .collect();
            // A coarse shell has few points, so the body under it is asked too.
            let own = Grid::new(cell, points, triangles, self.pieces[i].triangles.iter().copied());
            let mut beneath: Vec<usize> = under.iter().filter(|u| u.3 <= near).flat_map(|u| triangles[u.2]).collect();
            beneath.sort_unstable();
            beneath.dedup();
            let mut of_point = HashMap::new();
            for u in under.iter().filter(|u| u.3 <= near) {
                triangles[u.2].iter().for_each(|p| {
                    of_point.insert(*p, u.2);
                });
            }
            pairs.par_extend(beneath.par_iter().filter_map(|p| {
                let score =
                    |t: usize, far: f32| (across[*p].dot(normal(points, triangles[t])).abs() > 0.0).then_some(far);
                let (t, share, far) = own.find(points[*p], near, points, triangles, score)?;
                let cloth: Place = std::array::from_fn(|k| (triangles[t][k], share[k]));
                let way = (at(points, &cloth) - points[*p]).normalize_or_zero();
                let body = of_point[p];
                let own_corner =
                    std::array::from_fn(|k| (triangles[body][k], f32::from(u8::from(triangles[body][k] == *p))));
                (far < self.height * SIDE || way.dot(across[*p]).abs() > 0.7).then_some((cloth, own_corner, body))
            }));
            self.pieces[i].pairs = pairs;
        }
    }

    /// Finds where the borders of pieces are together.
    fn sew(&mut self) {
        let points = &self.points;
        let mut borders: Vec<(usize, usize, usize)> = Vec::new();
        for (i, piece) in self.pieces.iter().enumerate() {
            let mut edges: HashMap<(usize, usize), usize> = HashMap::new();
            for t in &piece.triangles {
                let [a, b, c] = self.triangles[*t];
                for (a, b) in [(a, b), (b, c), (c, a)] {
                    *edges.entry((a.min(b), a.max(b))).or_default() += 1;
                }
            }
            borders.extend(edges.into_iter().filter(|e| e.1 == 1).map(|((a, b), _)| (i, a, b)));
        }
        borders.sort_unstable();
        let mut ends: Vec<(usize, usize)> = borders.iter().flat_map(|(i, a, b)| [(*i, *a), (*i, *b)]).collect();
        ends.sort_unstable();
        ends.dedup();
        let together = self.height * TOGETHER;
        // By the cubes of space that the borders pass.
        let cell = together * 2.0;
        let key = |p: Vec3| (p / cell).floor().as_ivec3();
        let mut cubes: HashMap<[i32; 3], Vec<usize>> = HashMap::new();
        for (e, (_, a, b)) in borders.iter().enumerate() {
            let (low, high) = (key(points[*a].min(points[*b])), key(points[*a].max(points[*b])));
            for x in low.x..=high.x {
                for y in low.y..=high.y {
                    for z in low.z..=high.z {
                        cubes.entry([x, y, z]).or_default().push(e);
                    }
                }
            }
        }
        self.seams = ends
            .par_iter()
            .filter_map(|(piece, p)| {
                let middle = key(points[*p]);
                let around = (0..27).map(|k| middle + glam::IVec3::new(k % 3 - 1, k / 3 % 3 - 1, k / 9 - 1));
                let near = around.filter_map(|c| cubes.get(&c.to_array())).flatten();
                let far = |e: &usize| line_distance(points[*p], (points[borders[*e].1], points[borders[*e].2]));
                let e = near
                    .filter(|e| borders[**e].0 != *piece)
                    .min_by(|a, b| far(a).total_cmp(&far(b)).then(a.cmp(b)))
                    .filter(|e| far(e) <= together)?;
                let (other, a, b) = borders[*e];
                let along = points[b] - points[a];
                let t = ((points[*p] - points[a]).dot(along) / along.length_squared().max(1e-12)).clamp(0.0, 1.0);
                Some((*p, [(a, 1.0 - t), (b, t)], *piece, other))
            })
            .collect();
    }

    /// The points of every piece that is connected, the largest piece first. What is held is not one.
    pub fn islands(&self) -> impl Iterator<Item = &[usize]> + '_ {
        self.pieces.iter().map(|p| p.points.as_slice())
    }

    /// The surface of the pieces that `on` takes, which are counted as `islands` gives them, to be
    /// asked for places up to `reach` away. Sorting it once takes long, and each question then little.
    pub fn surface(&self, reach: f32, on: &dyn Fn(usize) -> bool) -> Places<'_> {
        let taken = self.pieces.iter().enumerate().filter(|(i, _)| on(*i));
        let all = taken.flat_map(|(_, piece)| piece.triangles.iter().copied());
        let grid = Grid::new(reach / 8.0, &self.points, &self.triangles, all);
        Places { layers: self, grid, reach }
    }

    /// The points of every shell with the body under each: the point, the corners of the triangle
    /// under it and their shares, and how far it is.
    pub fn shells(&self) -> impl Iterator<Item = impl Iterator<Item = (usize, Place, f32)> + '_> + '_ {
        self.pieces
            .iter()
            .filter(|p| p.shell())
            .map(|p| p.under.iter().map(|(point, place, _, far)| (*point, *place, *far)))
    }

    /// Which points of a shell are beside which others.
    pub fn edges(&self) -> impl Iterator<Item = Vec<(usize, usize)>> + '_ {
        self.pieces.iter().filter(|p| p.shell()).map(|p| {
            let sides = |t: &usize| {
                let [a, b, c] = self.triangles[*t];
                [(a, b), (b, c), (c, a)]
            };
            let mut all: Vec<(usize, usize)> =
                p.triangles.iter().flat_map(sides).map(|(a, b)| (a.min(b), a.max(b))).filter(|e| e.0 != e.1).collect();
            all.sort_unstable();
            all.dedup();
            all
        })
    }

    /// Points of two pieces whose borders are together.
    pub fn joins(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        self.seams.iter().map(|(p, [(a, share), (b, _)], ..)| (*p, if *share > 0.5 { *a } else { *b }))
    }

    /// For every triangle, whether it belongs to one of the chosen shells, which are counted as `shells` gives them.
    pub fn triangles_of(&self, chosen: &[bool]) -> Vec<bool> {
        let mut out = vec![false; self.triangles.len()];
        let picked = self.pieces.iter().filter(|p| p.shell()).zip(chosen).filter(|p| *p.1);
        picked.flat_map(|p| &p.0.triangles).for_each(|t| out[*t] = true);
        out
    }

    /// For every point, whether it belongs to a piece that one of the chosen shells lies over.
    pub fn under(&self, chosen: &[bool]) -> Vec<bool> {
        let mut out = vec![false; self.points.len()];
        let picked = self.pieces.iter().filter(|p| p.shell()).zip(chosen).filter(|p| *p.1);
        picked.flat_map(|p| &p.0.under).flat_map(|u| u.1).for_each(|(corner, _)| out[corner] = true);
        for piece in &self.pieces {
            if piece.points.iter().any(|p| out[*p]) {
                piece.points.iter().for_each(|p| out[*p] = true);
            }
        }
        out
    }

    /// Whether anything lies over anything.
    pub fn any(&self) -> bool {
        self.pieces.iter().any(Piece::shell)
    }

    /// How far a shell may be from the body and still follow it.
    pub fn near(&self) -> f32 {
        self.height * NEAR
    }

    /// What is wrong with each shell, which are counted as `shells` gives them: the shell, the harm,
    /// in how many places and how bad it is, as `Damage` says it.
    pub fn by_shell(&self, posed: &[Vec3], cut: &Cut, skip: &dyn Fn(usize) -> bool) -> Vec<(usize, Harm, usize, f32)> {
        let shells: Vec<usize> = (0..self.pieces.len()).filter(|i| self.pieces[*i].shell()).collect();
        // Here a piece on one bone is looked at as well: it may be on the wrong one.
        let found = self.harms(posed, cut, &|_| None, skip, &|_| false).into_iter();
        found
            .filter_map(|(i, harm, _, places, worst)| Some((shells.binary_search(&i).ok()?, harm, places, worst)))
            .collect()
    }

    /// Each harm with the piece it is of, and the piece that one came apart from.
    fn harms(
        &self,
        posed: &[Vec3],
        cut: &Cut,
        alone: &dyn Fn(usize) -> Option<usize>,
        skip: &dyn Fn(usize) -> bool,
        // Points that may do what they like to what they lie on, while that may not to them.
        skin: &dyn Fn(usize) -> bool,
    ) -> Vec<(usize, Harm, Option<usize>, usize, f32)> {
        let posed: Vec<Vec3> = (0..self.first.len()).map(|i| posed[self.first[i]]).collect();
        let left_out: Vec<bool> =
            if cut.is_empty() { vec![false; self.triangles.len()] } else { cut.iter().flatten().copied().collect() };
        let mut torn_off = vec![false; self.points.len()];
        for (t, _) in left_out.iter().enumerate().filter(|(_, out)| **out) {
            self.triangles[t].iter().for_each(|p| torn_off[*p] = true);
        }
        // What one bone moves as a whole is a hard thing, such as a shield or a badge, and no cloth.
        let stiff: Vec<bool> = self
            .pieces
            .iter()
            .map(|piece| {
                let first = piece.points.first().and_then(|p| alone(*p));
                first.is_some() && piece.points.iter().all(|p| alone(*p) == first)
            })
            .collect();
        let soft = |i: usize| self.pieces[i].shell() && !stiff[i];
        let percent = |v: f32| v / self.height * 100.0;
        let mut out = Vec::new();
        let mut note = |harm, piece: usize, other: Option<usize>, places: usize, worst: f32| {
            out.push((piece, harm, other, places, worst));
        };
        for (i, piece) in self.pieces.iter().enumerate().filter(|(i, _)| soft(*i)) {
            let (mut through, mut lifted) = ((0, 0f32), (0, 0f32));
            for (cloth, body, t) in &piece.pairs {
                if cloth.iter().chain(body).any(|(p, w)| *w > 0.0 && (skip(*p) || torn_off[*p]))
                    || cloth.iter().any(|(p, w)| *w > 0.0 && skin(*p))
                {
                    continue;
                }
                let gap = |points: &[Vec3]| {
                    let way = at(points, cloth) - at(points, body);
                    (way.dot(normal(points, self.triangles[*t]).normalize_or_zero()), way.length())
                };
                let ((side, far), (now, far_now)) = (gap(&self.points), gap(&posed));
                // Beside each other rather than over each other, a place has no side either.
                if side.abs() > (self.height * SIDE).max(far * 0.6) {
                    let deep = -now * side.signum();
                    if deep > self.height * THROUGH {
                        through = (through.0 + 1, through.1.max(deep));
                    }
                }
                if far_now - far > self.height * LIFT {
                    lifted = (lifted.0 + 1, lifted.1.max(far_now - far));
                }
            }
            let enough = (piece.pairs.len() / 100).max(3);
            for (harm, (places, worst)) in [(Harm::Through, through), (Harm::Lifted, lifted)] {
                if places >= enough {
                    note(harm, i, None, places, percent(worst));
                }
            }
        }
        let mut apart: BTreeMap<(usize, usize), (usize, f32)> = BTreeMap::new();
        for (p, place, piece, other) in &self.seams {
            let left = place.iter().map(|x| x.0).chain([*p]).any(|p| skip(p) || torn_off[p]);
            if !soft(*piece) || !soft(*other) || left || skin(*p) {
                continue;
            }
            let more = posed[*p].distance(at(&posed, place)) - self.points[*p].distance(at(&self.points, place));
            if more > self.height * APART {
                let entry = apart.entry((*piece.min(other), *piece.max(other))).or_default();
                *entry = (entry.0 + 1, entry.1.max(more));
            }
        }
        for ((a, b), (places, worst)) in apart.into_iter().filter(|a| a.1.0 >= 3) {
            // The smaller one first: it is the one that is looked for.
            note(Harm::Apart, b, Some(a), places, percent(worst));
        }
        for (i, piece) in self.pieces.iter().enumerate().filter(|(i, _)| soft(*i)) {
            if piece.points.iter().any(|p| skip(*p) || skin(*p) || torn_off[*p]) || piece.triangles.len() < 8 {
                continue;
            }
            let now: f32 = piece.triangles.iter().map(|t| normal(&posed, self.triangles[*t]).length() / 2.0).sum();
            let left = now / piece.area.max(1e-12);
            if left < CRUSHED {
                note(Harm::Crushed, i, None, piece.points.len(), left * 100.0);
            }
        }
        out
    }

    /// What has gone wrong in a pose. `bone` names the bone of a point, `skip` tells which points
    /// are meant to move by themselves, and `cut` which triangles are left out.
    pub fn damage(
        &self,
        posed: &[Vec3],
        cut: &Cut,
        bone: &dyn Fn(usize) -> String,
        alone: &dyn Fn(usize) -> Option<usize>,
        skip: &dyn Fn(usize) -> bool,
        // Where the joints of the fingers are.
        fingers: &[Vec3],
    ) -> Vec<Damage> {
        let name = |i: usize| {
            let piece = &self.pieces[i];
            let mut bones: BTreeMap<String, usize> = BTreeMap::new();
            piece.points.iter().for_each(|p| *bones.entry(bone(*p)).or_default() += 1);
            let most = bones.into_iter().max_by_key(|b| b.1).map(|b| b.0).unwrap_or_default();
            (piece.name.clone(), most)
        };
        // The skin of a hand folds into itself in a fist, which is no harm to clothes. It is the body
        // itself and every piece that the bones of the fingers run through. A cuff or a glove's trim that
        // only follows the hand is none of it.
        let mut of_hand = vec![false; self.points.len()];
        for (i, piece) in self.pieces.iter().enumerate() {
            let all = piece.points.iter().map(|p| self.points[*p]);
            let (low, high) = all.fold((Vec3::MAX, Vec3::MIN), |(l, h), p| (l.min(p), h.max(p)));
            if i == 0 || fingers.iter().any(|f| f.cmpge(low).all() && f.cmple(high).all()) {
                piece.points.iter().for_each(|p| of_hand[*p] = true);
            }
        }
        let skin = |p: usize| of_hand[p] && of_a_hand(&bone(p));
        let out = self.harms(posed, cut, alone, skip, &skin).into_iter().map(|(piece, harm, other, places, worst)| {
            let (piece, at) = name(piece);
            Damage { harm, piece, at, other: other.map(name), places, worst }
        });
        // Pieces of one name, such as the straps of a net, are spoken of once.
        let mut out: Vec<Damage> = out.fold(Vec::new(), |mut all: Vec<Damage>, one| {
            let same =
                |d: &&mut Damage| (d.harm, &d.piece, &d.at, &d.other) == (one.harm, &one.piece, &one.at, &one.other);
            match all.iter_mut().find(same) {
                Some(d) => {
                    d.places += one.places;
                    // Of a crushed piece what is left is told, so the least is the worst.
                    let worst = if one.harm == Harm::Crushed { f32::min } else { f32::max };
                    d.worst = worst(d.worst, one.worst);
                }
                None => all.push(one),
            }
            all
        });
        out.sort_by(|a, b| a.harm.cmp(&b.harm).then(b.places.cmp(&a.places)).then_with(|| a.pieces().cmp(&b.pieces())));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An open tube around the up axis, from one height to another.
    fn tube(name: &str, radius: f32, from: f32, to: f32) -> Surface<'static> {
        const AROUND: u32 = 32;
        let rows = ((to - from) / 0.5).ceil() as u32;
        let mut points = Vec::new();
        for row in 0..=rows {
            let up = from + (to - from) * row as f32 / rows as f32;
            for k in 0..AROUND {
                let turn = k as f32 / AROUND as f32 * std::f32::consts::TAU;
                points.push(Vec3::new(turn.cos() * radius, up, -turn.sin() * radius));
            }
        }
        let at = |row: u32, k: u32| row * AROUND + k % AROUND;
        let triangles = (0..rows)
            .flat_map(|row| (0..AROUND).map(move |k| (row, k)))
            .flat_map(|(row, k)| {
                [[at(row, k), at(row, k + 1), at(row + 1, k + 1)], [at(row, k), at(row + 1, k + 1), at(row + 1, k)]]
            })
            .collect();
        Surface { name: name.to_owned().leak(), points, triangles, held: false }
    }

    /// A trunk, a shirt over it, a collar that goes on where the shirt ends, and a belt.
    fn dressed() -> Vec<Surface<'static>> {
        vec![
            tube("Body", 8.0, 0.0, 100.0),
            tube("Shirt", 9.0, 40.0, 70.0),
            tube("Collar", 9.1, 70.2, 74.0),
            tube("Belt", 9.5, 20.0, 24.0),
        ]
    }

    fn seen(change: impl Fn(&str, Vec3) -> Vec3) -> Vec<(Harm, String)> {
        moved(change, &|_| None)
    }

    fn moved(change: impl Fn(&str, Vec3) -> Vec3, alone: &dyn Fn(usize) -> Option<usize>) -> Vec<(Harm, String)> {
        let parts = dressed();
        let layers = Layers::new(&parts, 100.0);
        let posed: Vec<Vec3> = parts.iter().flat_map(|p| p.points.iter().map(|at| change(p.name, *at))).collect();
        let all = layers.damage(&posed, &Vec::new(), &|_| "spine".into(), alone, &|_| false, &[]);
        all.iter().map(|d| (d.harm, d.pieces())).collect()
    }

    fn wider(p: Vec3, by: f32) -> Vec3 {
        Vec3::new(p.x * by, p.y, p.z * by)
    }

    #[test]
    fn what_goes_wrong_with_a_shell_is_named() {
        let harm = |harm, pieces: &str| vec![(harm, pieces.to_owned())];
        assert_eq!(seen(|_, p| p), []);
        // All of them moving as one is no harm.
        assert_eq!(seen(|_, p| p + Vec3::new(3.0, 0.0, 0.0)), []);
        let inside = seen(|name, p| if name == "Belt" { wider(p, 0.8) } else { p });
        assert_eq!(inside, harm(Harm::Through, "Belt at spine"));
        let off = seen(|name, p| if name == "Belt" { wider(p, 1.5) } else { p });
        assert_eq!(off, harm(Harm::Lifted, "Belt at spine"));
        let torn = seen(|name, p| if name == "Collar" { p + Vec3::new(0.0, 2.0, 0.0) } else { p });
        assert_eq!(torn, harm(Harm::Apart, "Collar at spine and Shirt at spine"));
        let flat = seen(|name, p| if name == "Belt" { Vec3::new(p.x, 22.0 + (p.y - 22.0) * 0.2, p.z) } else { p });
        assert_eq!(flat, harm(Harm::Crushed, "Belt at spine"));
        // A thing that one bone moves as a whole is hard, and nothing is asked of it.
        let hard = moved(|name, p| if name == "Belt" { wider(p, 1.5) } else { p }, &|_| Some(0));
        assert_eq!(hard, []);
    }

    #[test]
    fn what_only_follows_a_hand_is_still_looked_at() {
        let parts = dressed();
        let layers = Layers::new(&parts, 100.0);
        let off = |name: &str, p: Vec3| if name == "Belt" { wider(p, 1.5) } else { p };
        let posed: Vec<Vec3> = parts.iter().flat_map(|p| p.points.iter().map(|at| off(p.name, *at))).collect();
        let harms = |fingers: &[Vec3]| {
            layers.damage(&posed, &Vec::new(), &|_| "hand_l".into(), &|_| None, &|_| false, fingers).len()
        };
        // A cuff that moves with a hand.
        assert_eq!(harms(&[]), 1);
        // A piece that a finger runs through is its skin.
        assert_eq!(harms(&[Vec3::new(0.0, 22.0, 0.0)]), 0);
    }
}

//! Cloth: capes, skirts, coats, hair. It is a net of points that hangs from the body, is moved by
//! the body, the air and its own weight, and cannot pass through the body. The result is baked into
//! bones, so a game needs no simulation of its own.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use glam::{DMat3, DQuat, DVec3, IVec3};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use super::{Add, Found};
use crate::check::{Check, Kind, worst};
use crate::clip::Clip;
use crate::math::frame as basis;
use crate::rig::{Bone, Rig, RigBone};
use crate::skeleton::Joints;
use crate::solve::{Frame, Placed};
use crate::{Error, Result};

/// A `[[cloth]]` of character.toml.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Made {
    pub name: String,
    /// A mesh without bones of its own, such as a stiff cape. The engine gives it bones.
    pub mesh: Option<String>,
    /// First bone of each chain, for a model whose cloth already has bones.
    #[serde(default)]
    pub bones: Vec<String>,
    /// 0 is silk, 1 is a board.
    pub stiffness: Option<f64>,
    /// How much the air slows it: 0 is chain mail, 1 is a feather.
    pub air: Option<f64>,
    /// The part is one piece with the body, as hair and sleeves are in a sculpted model: it cannot
    /// lie on what it grows out of, and its shape at rest already hangs under its own weight.
    #[serde(default)]
    pub grown: bool,
    /// Keeps a `grown` part from sinking into the body it hangs beside, such as long hair on a back.
    #[serde(default)]
    pub off_body: bool,
    /// How many chains and how many bones in each, for `mesh`.
    pub columns: Option<usize>,
    pub rows: Option<usize>,
}

#[derive(Debug, Clone)]
pub struct Cloth {
    pub name: String,
    /// Bones from top to bottom, for each chain in order around the body.
    pub chains: Vec<Vec<Bone>>,
    /// Points at rest: one per bone and one more at the end of each chain.
    points: Vec<Vec<DVec3>>,
    /// The last chain is next to the first, as in a skirt.
    closed: bool,
    /// What the top of each chain is fixed to.
    held: Vec<Vec<(Bone, f64)>>,
    stiffness: f64,
    air: f64,
    grown: bool,
    /// Whether it is stopped by the body. What has grown there may be let through it.
    solid: bool,
    /// What each `grown` chain hangs beside, and how far the part reaches from each point towards it.
    walls: Vec<Vec<Wall>>,
    thick: Vec<f64>,
    links: Vec<Link>,
    /// Vertices of the cloth to measure, with what they were from the skin at rest.
    skin: Vec<(usize, f64)>,
    /// Triangles of the cloth, as places in the mesh.
    faces: Vec<[usize; 3]>,
    body: Vec<Part>,
    /// Distance from the skin that each point keeps.
    margin: f64,
}

#[derive(Debug, Clone)]
struct Link {
    a: usize,
    b: usize,
    length: f64,
    /// 1 is a thread that does not stretch, less gives way.
    firm: f64,
    /// Threads can fold but not stretch, so these only pull, once the points are further apart.
    slack: bool,
}

/// The skin of one bone, as points with outward directions.
#[derive(Debug, Clone)]
struct Part {
    bone: Bone,
    joint: DVec3,
    center: DVec3,
    radius: f64,
    skin: Vec<(DVec3, DVec3)>,
}

/// The side of the skin of one bone that a `grown` chain hangs beside, as heights over a plane. It
/// has no inside, so a lock of hair that gets behind it always comes back to its own side.
#[derive(Debug, Clone)]
struct Wall {
    bone: Bone,
    way: DVec3,
    skin: Vec<DVec3>,
}

/// A point of the body that has come out through a triangle of the cloth.
struct Poke {
    /// Which part of the body, and which of its points.
    from: (usize, usize),
    face: [usize; 3],
    way: DVec3,
    far: f64,
}

/// The skin beside a point of the net, or beside the middle between two, as a flat wall.
struct Touch {
    a: usize,
    b: usize,
    way: DVec3,
    /// How far along `way` the point has to be.
    level: f64,
    /// How far the skin there goes in one step.
    moves: DVec3,
}

/// Part of the sliding over the body that friction takes away in one step.
const RUB: f64 = 0.15;

/// Steps in one frame of the clip: more when the body moves fast, so that it never jumps through.
const STEPS: Range<usize> = 8..32;
/// Distance that cloth keeps from the skin, in parts of the scale of the body.
const MARGIN: f64 = 0.02;
/// Chains longer than this swing slower, in parts of the height.
const LONG: f64 = 0.25;
const ROUNDS: usize = 6;
/// Chains with fewer bones than this are too short to get into the body.
const HANGS: usize = 4;
/// A soft place is a single chain with fewer bones than this.
const LIMB: usize = 3;
/// How far flesh moves before it resists twice as much, in parts of the length of its bones.
const GIVES: f64 = 0.07;

pub(crate) fn find(
    joints: &Joints,
    free: &dyn Fn(usize) -> bool,
    made: &Made,
    found: &mut Found,
    add: &mut Add,
) -> Result<Vec<Vec<Bone>>> {
    if made.mesh.is_some() == !made.bones.is_empty() {
        return Err(Error::Invalid(format!("cloth \"{}\" needs either mesh or bones", made.name)));
    }
    let mut chains = Vec::new();
    for (c, name) in made.bones.iter().enumerate() {
        let Some(first) = joints.all.iter().copied().find(|i| joints.names[*i] == name.as_str()) else {
            return Err(Error::Invalid(format!("cloth \"{}\": the model has no bone \"{name}\"", made.name)));
        };
        if !free(first) {
            return Err(Error::Invalid(format!("cloth \"{}\": \"{name}\" already belongs to the body", made.name)));
        }
        let mut line = vec![first];
        while let Some(next) = joints.all.iter().find(|i| joints.parents[**i] == Some(line[line.len() - 1])) {
            line.push(*next);
        }
        let bone = |(r, node): (usize, &usize)| add(found, *node, format!("{}_{}_{}", made.name, c + 1, r + 1));
        chains.push(line.iter().enumerate().map(bone).collect());
    }
    Ok(chains)
}

/// `later` are the bones of cloths that are solved after this one. Where they are is not known yet,
/// so this cloth cannot lie on them.
pub(crate) fn build(rig: &mut Rig, made: &Made, chains: Option<&Vec<Vec<Bone>>>, later: &[Bone]) -> Result<Cloth> {
    let (chains, points, closed, held, range) = match (chains, &made.mesh) {
        (Some(chains), _) => {
            let points: Vec<Vec<DVec3>> = chains.iter().map(|c| with_tip(rig, c)).collect();
            let held = chains.iter().map(|c| vec![(parent(rig, c[0]), 1.0)]).collect();
            let closed = goes_round(points.iter().map(|p| p[0]), center(rig, parent(rig, chains[0][0])));
            (chains.clone(), points, closed, held, None)
        }
        (None, Some(mesh)) => {
            let net = weave(rig, made, mesh)?;
            (net.chains, net.points, net.closed, net.held, Some(net.range))
        }
        (None, None) => return Err(Error::Invalid(format!("cloth \"{}\" needs either mesh or bones", made.name))),
    };
    if made.grown && made.mesh.is_some() {
        return Err(Error::Invalid(format!("cloth \"{}\": grown is for a part that has bones", made.name)));
    }
    if made.off_body && !made.grown {
        return Err(Error::Invalid(format!(
            "cloth \"{}\": off_body is for a part with grown = true, any other cloth always stays off the body",
            made.name
        )));
    }
    let stiffness = made.stiffness.unwrap_or(0.3).clamp(0.0, 1.0);
    let own: Vec<Bone> = chains.iter().flatten().copied().collect();
    // Flesh is part of the body, and a short stub cannot get anywhere.
    let hangs = !made.grown || made.off_body || chains.iter().any(|c| c.len() >= HANGS);
    let body = if hangs { body(rig, &own, later, range.as_ref(), made.grown) } else { Vec::new() };
    let margin = MARGIN * rig.scale;
    let mut cloth = Cloth {
        name: made.name.clone(),
        links: links(&points, closed, stiffness),
        chains,
        points,
        closed,
        held,
        stiffness,
        air: made.air.unwrap_or(0.35).clamp(0.0, 1.0),
        grown: made.grown,
        solid: !made.grown || made.off_body,
        walls: Vec::new(),
        thick: Vec::new(),
        skin: Vec::new(),
        faces: Vec::new(),
        body,
        margin,
    };
    let still = at_rest(rig);
    if made.grown {
        let beside = |line: &Vec<DVec3>| cloth.body.iter().filter_map(|p| wall(p, line, rig.scale)).collect();
        cloth.walls = cloth.points.iter().map(beside).collect();
        cloth.body.clear();
        if made.off_body {
            cloth.thick = cloth.thickness(rig, &still);
        }
        return Ok(cloth);
    }
    let belongs =
        |v: &crate::rig::Vertex| v.weights.iter().filter(|(b, _)| own.contains(b)).map(|(_, w)| w).sum::<f64>() > 0.6;
    let all: Vec<usize> = (0..rig.mesh.vertices.len()).filter(|i| belongs(&rig.mesh.vertices[*i])).collect();
    let every = (all.len() / 160).max(1);
    cloth.skin = all
        .into_iter()
        .step_by(every)
        .map(|i| {
            let at = rig.mesh.vertices[i].position;
            (i, cloth.outside(&still, at).map_or(f64::INFINITY, |(d, _, _)| d))
        })
        .collect();
    let faces = rig.mesh.triangles.iter().map(|t| t.vertices);
    cloth.faces = faces.filter(|t| t.iter().all(|i| belongs(&rig.mesh.vertices[*i]))).collect();
    // What sticks out of the cloth in the model itself is meant to.
    let known: HashSet<(usize, usize)> = cloth.pokes(rig, &still).into_iter().map(|p| p.from).collect();
    for (i, part) in cloth.body.iter_mut().enumerate() {
        let mut at = 0..;
        part.skin.retain(|_| at.next().is_some_and(|k| !known.contains(&(i, k))));
    }
    Ok(cloth)
}

fn at_rest(rig: &Rig) -> HashMap<Bone, Placed> {
    rig.joints.iter().map(|(b, p)| (*b, Placed { position: *p, turn: DMat3::IDENTITY, size: 1.0 })).collect()
}

fn parent(rig: &Rig, bone: Bone) -> Bone {
    rig.bones.iter().find(|b| b.bone == bone).and_then(|b| b.parent).unwrap_or(rig.bones[0].bone)
}

/// The joints of a chain and where its last bone ends.
fn with_tip(rig: &Rig, chain: &[Bone]) -> Vec<DVec3> {
    let mut points: Vec<DVec3> = chain.iter().map(|b| rig.joints[b]).collect();
    let last = points[points.len() - 1];
    let step = match points.len() {
        1 => DVec3::NEG_Z * rig.height * 0.05,
        n => last - points[n - 2],
    };
    points.push(last + step);
    points
}

/// The middle of the body at the height of a bone.
fn center(rig: &Rig, bone: Bone) -> DVec3 {
    rig.joints[&bone]
}

fn angle(p: DVec3, center: DVec3) -> f64 {
    // 0 is straight behind, so that a cape is not cut in two.
    (p.x - center.x).atan2(p.y - center.y)
}

fn goes_round(points: impl Iterator<Item = DVec3>, center: DVec3) -> bool {
    let mut angles: Vec<f64> = points.map(|p| angle(p, center)).collect();
    if angles.len() < 3 {
        return false;
    }
    angles.sort_by(f64::total_cmp);
    let round = angles[0] + std::f64::consts::TAU - angles[angles.len() - 1];
    angles.windows(2).map(|w| w[1] - w[0]).fold(round, f64::max) < 75f64.to_radians()
}

struct Net {
    chains: Vec<Vec<Bone>>,
    points: Vec<Vec<DVec3>>,
    closed: bool,
    held: Vec<Vec<(Bone, f64)>>,
    range: Range<usize>,
}

/// Lays chains of bones over a mesh that hangs around the body, and ties the mesh to them.
fn weave(rig: &mut Rig, made: &Made, mesh: &str) -> Result<Net> {
    let Some(range) = rig.mesh.parts.iter().find(|p| p.node == mesh).map(|p| p.vertices.clone()) else {
        let known: Vec<_> = rig.mesh.parts.iter().map(|p| p.node.as_str()).collect();
        return Err(Error::Invalid(format!(
            "cloth \"{}\": the model has no mesh \"{mesh}\", there are: {}",
            made.name,
            known.join(", ")
        )));
    };
    let vertices = &rig.mesh.vertices[range.clone()];
    let top = vertices.iter().map(|v| v.position.z).fold(f64::NEG_INFINITY, f64::max);
    let low = vertices.iter().map(|v| v.position.z).fold(f64::INFINITY, f64::min);
    // It hangs from what holds its upper edge.
    let edge: Vec<_> = vertices.iter().filter(|v| v.position.z > top - (top - low) * 0.15).collect();
    let mut share: HashMap<Bone, f64> = HashMap::new();
    edge.iter().flat_map(|v| &v.weights).for_each(|(b, w)| *share.entry(*b).or_default() += w);
    let holder = share.into_iter().max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0))).map_or(Bone::Hips, |b| b.0);
    let middle = center(rig, holder);
    let closed = goes_round(vertices.iter().map(|v| v.position), middle);
    let rows = made.rows.unwrap_or(5).clamp(1, 12);

    let angles: Vec<f64> = vertices.iter().map(|v| angle(v.position, middle)).collect();
    let (from, to) = match closed {
        true => (-std::f64::consts::PI, std::f64::consts::PI),
        false => angles.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), x| (a.min(*x), b.max(*x))),
    };
    // A chain for every 25 degrees around the body, so that the net follows a round back.
    let usual = if closed { 12 } else { ((to - from).to_degrees() / 25.0).ceil() as usize + 1 };
    let columns = made.columns.unwrap_or(usual.clamp(3, 12)).clamp(2, 32);
    let step = (to - from) / if closed { columns as f64 } else { (columns - 1) as f64 };
    let apart = |a: f64, b: f64| {
        let d = a - b;
        if closed { (d + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI } else { d }
    };
    // The upper and the lower edge, as heights for every direction.
    let edges = |at: f64| {
        let mut reach = step * 0.5;
        loop {
            let near = || vertices.iter().zip(&angles).filter(|(_, a)| apart(**a, at).abs() <= reach);
            if near().count() >= 6 || reach > 3.0 {
                let high = near().map(|(v, _)| v.position.z).fold(f64::NEG_INFINITY, f64::max);
                let deep = near().map(|(v, _)| v.position.z).fold(f64::INFINITY, f64::min);
                return (high, deep);
            }
            reach *= 1.5;
        }
    };
    let columns_at: Vec<f64> = (0..columns).map(|c| from + step * c as f64).collect();
    let bounds: Vec<(f64, f64)> = columns_at.iter().map(|a| edges(*a)).collect();
    let mut points = Vec::new();
    for (at, (high, deep)) in columns_at.iter().zip(&bounds) {
        let line: Vec<DVec3> = (0..=rows)
            .map(|r| {
                let z = high + (deep - high) * r as f64 / rows as f64;
                let (mut away, mut sum) = (0.0, 0.0);
                for (v, a) in vertices.iter().zip(&angles) {
                    let u = apart(*a, *at) / step;
                    let w = (v.position.z - z) / ((high - deep) / rows as f64).max(1e-9);
                    let weight = (-3.0 * (u * u + w * w)).exp();
                    away += (v.position - middle).truncate().length() * weight;
                    sum += weight;
                }
                let away = away / sum.max(1e-12);
                DVec3::new(middle.x + away * at.sin(), middle.y + away * at.cos(), z)
            })
            .collect();
        points.push(line);
    }

    let first = rig.bones.len();
    let mut chains = Vec::new();
    for (c, line) in points.iter().enumerate() {
        let mut chain: Vec<Bone> = Vec::new();
        for (r, at) in line[..rows].iter().enumerate() {
            let bone = Bone::Part((first + c * rows + r) as u16);
            let parent = Some(chain.last().copied().unwrap_or(holder));
            let name = format!("{}_{}_{}", made.name, c + 1, r + 1);
            // The model gets a node of the same name when it is exported.
            rig.bones.push(RigBone { bone, name: name.clone(), node: Some(name), parent });
            rig.joints.insert(bone, *at);
            chain.push(bone);
        }
        chains.push(chain);
    }
    // The upper points stay with whatever moved the mesh there before.
    let held = points
        .iter()
        .map(|line| {
            let near = vertices
                .iter()
                .min_by(|a, b| a.position.distance_squared(line[0]).total_cmp(&b.position.distance_squared(line[0])));
            near.map_or_else(|| vec![(holder, 1.0)], |v| v.weights.clone())
        })
        .collect();

    let ties: Vec<Vec<(Bone, f64)>> = vertices
        .iter()
        .zip(&angles)
        .map(|(v, a)| {
            let place = apart(*a, from).rem_euclid(if closed { std::f64::consts::TAU } else { f64::INFINITY }) / step;
            let left = (place.floor() as usize).min(columns - 1);
            let right = if closed { (left + 1) % columns } else { (left + 1).min(columns - 1) };
            let mix = (place - left as f64).clamp(0.0, 1.0);
            let mut out: Vec<(Bone, f64)> = Vec::new();
            let mut tie = |bone: Bone, weight: f64| {
                if weight > 1e-4 {
                    match out.iter_mut().find(|(b, _)| *b == bone) {
                        Some(known) => known.1 += weight,
                        None => out.push((bone, weight)),
                    }
                }
            };
            for (c, share) in [(left, 1.0 - mix), (right, mix)] {
                let (high, deep) = bounds[c];
                let along = ((high - v.position.z) / (high - deep).max(1e-9) * rows as f64).clamp(0.0, rows as f64);
                // Each bone rules in its middle and shares the joints with its neighbours.
                let t = along - 0.5;
                if t < 0.0 {
                    tie(holder, share * -t * 2.0);
                    tie(chains[c][0], share * (1.0 + t * 2.0));
                } else {
                    let r = (t.floor() as usize).min(rows - 1);
                    let next = (r + 1).min(rows - 1);
                    tie(chains[c][r], share * (1.0 - (t - r as f64)));
                    tie(chains[c][next], share * (t - r as f64));
                }
            }
            out
        })
        .collect();
    rig.mesh.vertices[range.clone()].iter_mut().zip(ties).for_each(|(v, t)| v.weights = t);
    Ok(Net { chains, points, closed, held, range })
}

/// The skin that the cloth must stay outside of.
fn body(rig: &Rig, own: &[Bone], later: &[Bone], range: Option<&Range<usize>>, grown: bool) -> Vec<Part> {
    const POINTS: usize = 220;
    // Every point is compared with every other, which a sculpted model of a million triangles cannot
    // afford. Such a model has a dozen grown parts and seldom layers of clothes.
    let many = if grown { 1500 } else { 6000 };
    let mesh = &rig.mesh;
    let covers = |i: usize| {
        range.is_some_and(|r| r.contains(&i))
            || mesh.parts.iter().any(|p| p.loose && p.vertices.contains(&i))
            || mesh.vertices[i].weights.iter().any(|(b, w)| own.contains(b) && *w > 0.3)
    };
    let mut normals = vec![DVec3::ZERO; mesh.vertices.len()];
    for t in &mesh.triangles {
        let [a, b, c] = t.vertices.map(|i| mesh.vertices[i].position);
        let normal = (b - a).cross(c - a);
        t.vertices.iter().for_each(|i| normals[*i] += normal);
    }
    let details: Vec<Bone> =
        rig.details.hands.iter().flat_map(|h| &h.fingers).flat_map(|f| &f.joints).map(|j| j.bone).collect();
    let mut skin: HashMap<Bone, Vec<(DVec3, DVec3)>> = HashMap::new();
    for (i, vertex) in mesh.vertices.iter().enumerate() {
        let normal = normals[i].normalize_or_zero();
        let Some((bone, _)) = vertex.weights.iter().max_by(|a, b| a.1.total_cmp(&b.1)) else { continue };
        if normal != DVec3::ZERO
            && !covers(i)
            && !details.contains(bone)
            && !own.contains(bone)
            && !later.contains(bone)
        {
            skin.entry(*bone).or_default().push((vertex.position, normal));
        }
    }
    let mut parts: Vec<Part> = skin
        .into_iter()
        .filter(|(_, all)| all.len() >= 8)
        .map(|(bone, all)| {
            let all: Vec<_> = all.iter().step_by(all.len().div_ceil(many)).copied().collect();
            let center = all.iter().map(|(p, _)| *p).sum::<DVec3>() / all.len() as f64;
            // The outermost layer only: clothes lie over skin that nothing can touch.
            let outer: Vec<_> = all
                .iter()
                .filter(|(p, n)| {
                    !all.iter().any(|(q, m)| {
                        let up = *q - *p;
                        let high = up.dot(*n);
                        high > 1e-4 * rig.scale
                            && high < 0.06 * rig.scale
                            && (up - *n * high).length() < high * 0.7
                            && m.dot(*n) > 0.5
                    })
                })
                .copied()
                .collect();
            let skin = spread(if outer.len() < 8 { all } else { outer }, POINTS);
            let radius = skin.iter().map(|(p, _)| p.distance(center)).fold(0.0, f64::max);
            Part { bone, joint: rig.joints[&bone], center, radius, skin }
        })
        .collect();
    parts.sort_by_key(|p| p.bone);
    parts
}

/// None when the chain does not hang beside this part of the body.
fn wall(part: &Part, line: &[DVec3], scale: f64) -> Option<Wall> {
    let near = 0.2 * scale;
    // The more a point of the chain is straight above the skin, the more that skin counts. There may be
    // none right under it, where the part has grown out of the body.
    let faces = part.skin.iter().filter_map(|(at, normal)| {
        let up = line[1..].iter().map(|p| *p - *at).min_by(|a, b| a.length().total_cmp(&b.length()))?;
        let straight = up.normalize_or_zero().dot(*normal);
        (up.length() < near && straight > 0.3).then_some(*normal * straight)
    });
    let way = faces.sum::<DVec3>().try_normalize()?;
    let skin: Vec<DVec3> = part.skin.iter().filter(|(_, n)| n.dot(way) > 0.3).map(|(p, _)| *p - part.joint).collect();
    if skin.len() < 4 {
        return None;
    }
    let wall = Wall { bone: part.bone, way, skin };
    // Hair hangs along a back, but not along the top of the shoulders. And where it already goes through
    // the skin at rest, the skin cannot say on which side of it the hair belongs.
    let along = (line[line.len() - 1] - line[0]).normalize_or_zero();
    let still = Placed { position: part.joint, turn: DMat3::IDENTITY, size: 1.0 };
    let margin = MARGIN * scale;
    let through = |p: &DVec3| wall.height(&still, *p, margin * 4.0).is_some_and(|h| h < -margin);
    (along.dot(way).abs() < 0.6 && !line[1..].iter().any(through)).then_some(wall)
}

impl Wall {
    /// How far a point is above the skin, or None when there is no skin under it.
    fn height(&self, placed: &Placed, p: DVec3, reach: f64) -> Option<f64> {
        let local = placed.turn.transpose() * (p - placed.position) / placed.size.max(1e-6);
        let (mut high, mut sum, mut nearest) = (0.0, 0.0, f64::INFINITY);
        for at in &self.skin {
            let up = local - *at;
            let above = up.dot(self.way);
            let aside = (up - self.way * above).length_squared();
            nearest = nearest.min(aside);
            let weight = (-aside / (reach * reach * 0.12)).exp();
            high += above * weight;
            sum += weight;
        }
        (nearest < reach * reach).then_some(high / sum * placed.size)
    }
}

/// Keeps points that are far from each other.
fn spread(all: Vec<(DVec3, DVec3)>, count: usize) -> Vec<(DVec3, DVec3)> {
    if all.len() <= count {
        return all;
    }
    let mut away: Vec<f64> = vec![f64::INFINITY; all.len()];
    let mut out = Vec::with_capacity(count);
    let mut next = 0;
    for _ in 0..count {
        out.push(all[next]);
        for (d, p) in away.iter_mut().zip(&all) {
            *d = d.min(p.0.distance_squared(all[next].0));
        }
        next = (0..all.len()).max_by(|a, b| away[*a].total_cmp(&away[*b])).unwrap_or(0);
    }
    out
}

fn links(points: &[Vec<DVec3>], closed: bool, stiffness: f64) -> Vec<Link> {
    let starts: Vec<usize> = points
        .iter()
        .scan(0, |at, p| {
            let start = *at;
            *at += p.len();
            Some(start)
        })
        .collect();
    let flat: Vec<DVec3> = points.iter().flatten().copied().collect();
    let mut out = Vec::new();
    // No point can be further from where its chain is fixed than the chain is long.
    let mut leashes = Vec::new();
    let mut link = |a: usize, b: usize, firm: f64, slack: bool| {
        out.push(Link { a, b, length: flat[a].distance(flat[b]), firm, slack });
    };
    let count = points.len();
    let usual = {
        let mut gaps: Vec<f64> = points.windows(2).map(|w| w[0][0].distance(w[1][0])).collect();
        gaps.sort_by(f64::total_cmp);
        gaps.get(gaps.len() / 2).copied().unwrap_or(0.0)
    };
    for c in 0..count {
        let next = (c + 1) % count;
        let joined =
            count > 1 && (next > c || (closed && count > 2)) && points[c][0].distance(points[next][0]) < usual * 2.5;
        for r in 0..points[c].len() {
            let here = starts[c] + r;
            if joined && r < points[next].len() {
                link(here, starts[next] + r, 0.35 + 0.5 * stiffness, true);
                if r + 1 < points[next].len() && r + 1 < points[c].len() {
                    link(here, starts[next] + r + 1, 0.15 + 0.5 * stiffness, true);
                    link(here + 1, starts[next] + r, 0.15 + 0.5 * stiffness, true);
                }
            }
            if r + 2 < points[c].len() {
                link(here, here + 2, 0.10 + 0.6 * stiffness, false);
            }
        }
        // Last, so that the length of the chains is what holds best.
        for r in 1..points[c].len() {
            link(starts[c] + r - 1, starts[c] + r, 1.0, false);
        }
        let mut whole = 0.0;
        for r in 1..points[c].len() {
            whole += points[c][r].distance(points[c][r - 1]);
            leashes.push(Link { a: starts[c], b: starts[c] + r, length: whole, firm: 1.0, slack: true });
        }
    }
    out.extend(leashes);
    out
}

impl Cloth {
    /// How far a point is outside the body, the way out, and whose skin is closest to it.
    /// The surface between the known points of the skin is rounded from the closest four.
    fn outside(&self, bones: &HashMap<Bone, Placed>, p: DVec3) -> Option<(f64, DVec3, Bone)> {
        let mut best = [(f64::INFINITY, 0.0, DVec3::ZERO); 4];
        let mut whose = None;
        for part in &self.body {
            let placed = &bones[&part.bone];
            let local = placed.turn.transpose() * (p - placed.position) / placed.size.max(1e-6) + part.joint;
            let reach = part.radius + self.margin * 3.0;
            if local.distance_squared(part.center) > reach * reach {
                continue;
            }
            for (at, normal) in &part.skin {
                let far = local.distance_squared(*at);
                if far < best[3].0 {
                    if far < best[0].0 {
                        whose = Some(part.bone);
                    }
                    best[3] = (far, (local - *at).dot(*normal) * placed.size, placed.turn * *normal);
                    let mut i = 3;
                    while i > 0 && best[i].0 < best[i - 1].0 {
                        best.swap(i, i - 1);
                        i -= 1;
                    }
                }
            }
        }
        let whose = whose?;
        let (nearest, _, main) = best[0];
        let (mut high, mut way, mut sum) = (0.0, DVec3::ZERO, 0.0);
        for (far, above, normal) in best {
            if far <= nearest * 6.0 + 1e-9 && normal.dot(main) > 0.3 {
                let weight = 1.0 / (far + nearest * 0.1 + 1e-9);
                high += above * weight;
                way += normal * weight;
                sum += weight;
            }
        }
        Some((high / sum, way.normalize_or(main), whose))
    }

    /// A soft place of the body, not something that hangs from it.
    fn flesh(&self) -> bool {
        self.grown && self.chains.len() == 1 && self.chains[0].len() < LIMB
    }

    /// How far a point of a `grown` chain is above the body beside it, the way out, and whose skin it is.
    fn beside(&self, bones: &HashMap<Bone, Placed>, c: usize, p: DVec3) -> Option<(f64, DVec3, Bone)> {
        let over =
            |w: &Wall| Some((w.height(&bones[&w.bone], p, self.margin * 4.0)?, bones[&w.bone].turn * w.way, w.bone));
        self.walls.get(c)?.iter().filter_map(over).min_by(|a, b| a.0.total_cmp(&b.0))
    }

    /// Of chain `c`, how far a point is outside the body, whichever way that is known.
    fn above(&self, bones: &HashMap<Bone, Placed>, c: usize, p: DVec3) -> Option<(f64, DVec3, Bone)> {
        if self.grown { self.beside(bones, c, p) } else { self.outside(bones, p) }
    }

    fn touch(
        &self,
        c: usize,
        [earlier, bones]: [&HashMap<Bone, Placed>; 2],
        now: &[DVec3],
        a: usize,
        b: usize,
        least: f64,
    ) -> Option<Touch> {
        let at = (now[a] + now[b]) / 2.0;
        let (high, way, whose) = self.above(bones, c, at)?;
        // Far from the skin nothing can touch within one step.
        (high < least + self.margin * 3.0).then(|| {
            let (was, is) = (&earlier[&whose], &bones[&whose]);
            let moves = at - (was.position + was.turn * (is.turn.transpose() * (at - is.position)));
            // Hair that has slipped round the body comes back over a few steps, or it would be thrown.
            let most = if self.grown { self.margin } else { f64::INFINITY };
            Touch { a, b, way, level: at.dot(way) + (least - high).min(most), moves }
        })
    }

    /// Cloth grows with what it hangs from.
    fn size(&self, bones: &HashMap<Bone, Placed>) -> f64 {
        self.held.first().and_then(|h| h.first()).map_or(1.0, |(bone, _)| bones[bone].size)
    }

    fn pinned(&self, rig: &Rig, bones: &HashMap<Bone, Placed>, c: usize, p: DVec3) -> DVec3 {
        self.held[c]
            .iter()
            .map(|(bone, weight)| {
                let placed = &bones[bone];
                placed.carry(p - rig.joints[bone]) * *weight
            })
            .sum()
    }

    pub(crate) fn simulate(&self, clip: &Clip, rig: &Rig, wind: &[DVec3], frames: &mut [Frame]) {
        let count = frames.len();
        let last = count - 1;
        let air = ground_speed(clip, rig, frames);
        // Which frame of the clip each simulated frame is. The cloth first comes to rest, or into the loop.
        let settle = clip.fps.ceil() as usize;
        let order: Vec<usize> = match clip.looped {
            true => {
                let rounds = (settle / last.max(1) + 2).max(3);
                (0..last * rounds).map(|i| i % last).chain(0..=last).collect()
            }
            false => std::iter::repeat_n(0, settle).chain(0..count).collect(),
        };
        let flat: Vec<(usize, usize, DVec3)> = self
            .points
            .iter()
            .enumerate()
            .flat_map(|(c, line)| line.iter().enumerate().map(move |(r, p)| (c, r, *p)))
            .collect();
        let still = at_rest(rig);
        // Cloth that lies on the skin at rest may stay as close as it was.
        let rest_gap = |p: DVec3, i: usize| {
            let least = self.margin + self.thick.get(i).copied().unwrap_or(0.0);
            self.above(&still, flat[i].0, p).map_or(least, |(d, ..)| d.min(least))
        };
        let gap: Vec<f64> = flat.iter().enumerate().map(|(i, (_, _, p))| rest_gap(*p, i)).collect();

        let row = self.points[0].len();
        let even = self.points.iter().all(|p| p.len() == row);
        let beside: Vec<Option<usize>> = (0..flat.len())
            .map(|i| if i + row < flat.len() { Some(i + row) } else { self.closed.then(|| i + row - flat.len()) })
            .map(|next| next.filter(|_| even && self.points.len() > 1))
            .collect();
        // Between two points the net is straight, so it is closer to the skin there from the start.
        let halfway = |i: usize, other: Option<usize>| other.map(|o| (o, rest_gap((flat[i].2 + flat[o].2) / 2.0, i)));
        let middles: Vec<[Option<(usize, f64)>; 2]> = (0..flat.len())
            .map(|i| {
                let below = flat.get(i + 1).filter(|next| next.0 == flat[i].0).map(|_| i + 1);
                [halfway(i, below), halfway(i, beside[i])]
            })
            .collect();

        // Real gravity for a person of ordinary height, whatever the units of the model.
        let gravity = DVec3::NEG_Z * 9.81 * rig.height / 1.75;
        let needed: HashSet<Bone> = self.solids().chain(self.held.iter().flatten().map(|h| h.0)).collect();
        let mut now: Vec<DVec3> =
            flat.iter().map(|(c, _, p)| self.pinned(rig, &frames[order[0]].bones, *c, *p)).collect();
        let mut speed = vec![DVec3::ZERO; now.len()];
        // Like a pendulum, a long lock of hair swings slower and wider than a short one.
        let slower: Vec<f64> = self
            .points
            .iter()
            .map(|line| line.windows(2).map(|w| w[0].distance(w[1])).sum::<f64>())
            .map(|long| if self.grown { (LONG * rig.height / long.max(1e-9)).min(1.0) } else { 1.0 })
            .collect();
        let long = |line: &Vec<DVec3>| line.windows(2).map(|w| w[0].distance(w[1])).sum::<f64>();
        let give: Vec<f64> = self.points.iter().map(|line| GIVES * long(line).max(1e-9)).collect();
        let flesh = self.flesh();
        let mut kept: Vec<Vec<DVec3>> = Vec::with_capacity(count);
        for (step, &index) in order.iter().enumerate() {
            let from = &frames[if step == 0 { index } else { order[step - 1] }].bones;
            let to = &frames[index].bones;
            let parts = if step == 0 { 1 } else { self.steps(from, to) };
            let dt = 1.0 / (clip.fps * parts as f64);
            let drag = 1.0 - (-dt * (0.6 + 9.0 * self.air * self.air)).exp();
            // Stiff cloth springs back to its shape, whatever the length of a step.
            let spring = 3000.0 * self.stiffness.powi(3);
            // Loose hair goes on swinging, while flesh comes to rest at once.
            let rest = if self.grown { (self.stiffness - 0.05).clamp(0.2, 0.7) } else { 0.7 };
            let mut earlier = between(from, to, &needed, 0.0);
            for part in 1..=parts {
                let bones = between(from, to, &needed, part as f64 / parts as f64);
                let size = self.size(&bones);
                let moving = wind[index] + air;
                let before = now.clone();
                for (i, (c, r, at)) in flat.iter().enumerate() {
                    let target = self.pinned(rig, &bones, *c, *at);
                    if *r == 0 {
                        now[i] = target;
                        continue;
                    }
                    // Gusts keep the cloth from standing in the wind like a board.
                    let time = (step as f64 + part as f64 / parts as f64) / clip.fps;
                    let gust = 1.0 + 0.35 * (time * 7.0 + *c as f64 * 1.1).sin() * (time * 3.1 + *r as f64 * 0.7).cos();
                    // What has grown there is held in its shape against its weight, until it is tilted.
                    let borne = if self.grown { bones[&self.held[*c][0].0].turn * gravity } else { DVec3::ZERO };
                    speed[i] += (gravity - borne) * dt;
                    let blows = moving * if clip.looped { 1.0 } else { gust } - speed[i];
                    speed[i] += blows * drag;
                    // A lock of hair or a sleeve gives way more the further it is from where it grows.
                    let spring = if self.grown { spring * slower[*c] / *r as f64 } else { spring };
                    let calm = 1.0 - (-dt * spring.sqrt() * rest).exp();
                    // Flesh gives way easily at first and hardly any further, so that what springs in a
                    // walk does not fly about in a jump.
                    let taut = if flesh {
                        (now[i].distance_squared(target) / (give[*c] * size).powi(2)).min(12.0)
                    } else {
                        0.0
                    };
                    speed[i] += (target - now[i]) * spring * (1.0 + taut) * dt;
                    let carried = (target - self.pinned(rig, &earlier, *c, *at)) / dt;
                    let off = carried - speed[i];
                    speed[i] += off * calm;
                    now[i] += speed[i] * dt;
                }
                // Where the skin is changes little within a step, so it is looked up once.
                let mut touches: Vec<Touch> = Vec::new();
                for i in (0..flat.len()).filter(|i| self.solid && flat[*i].1 > 0) {
                    touches.extend(self.touch(flat[i].0, [&earlier, &bones], &now, i, i, gap[i]));
                    for (other, least) in middles[i].into_iter().flatten() {
                        // Halfway to the neighbours, where a knee could pass between two points.
                        touches.extend(self.touch(flat[i].0, [&earlier, &bones], &now, i, other, least));
                    }
                }
                for _ in 0..ROUNDS {
                    for link in &self.links {
                        self.pull(link, size, &flat, &mut now);
                    }
                    self.push_out(&touches, &flat, &mut now);
                }
                // What lies on the body or on the ground goes with it instead of sliding about.
                for touch in &touches {
                    let deep = touch.level - (now[touch.a] + now[touch.b]).dot(touch.way) / 2.0;
                    if touch.a == touch.b && deep > -1e-6 {
                        let slid = now[touch.a] - before[touch.a] - touch.moves;
                        now[touch.a] -= slid.reject_from_normalized(touch.way) * RUB;
                    }
                }
                for (i, p) in now.iter_mut().enumerate().filter(|(i, p)| flat[*i].1 > 0 && p.z <= self.margin * 1.01) {
                    *p -= (*p - before[i]) * DVec3::new(1.0, 1.0, 0.0) * RUB;
                }
                // The rounds leave a long chain stretched when the body jerks it. Taking it up from the
                // top makes it as long as it is.
                for _ in 0..3 {
                    self.push_out(&touches, &flat, &mut now);
                    for i in 1..flat.len() {
                        if flat[i].1 > 0 {
                            let along = now[i] - now[i - 1];
                            now[i] =
                                now[i - 1] + along.clamp_length_max(flat[i].2.distance(flat[i - 1].2) * size * 1.03);
                        }
                    }
                }
                earlier = bones;
                let fastest = rig.height * 12.0;
                for i in 0..now.len() {
                    speed[i] = ((now[i] - before[i]) / dt).clamp_length_max(fastest);
                }
            }
            if step + count >= order.len() {
                kept.push(now.clone());
            }
        }
        if clip.looped {
            // What is left of the difference between the ends is shared out over the loop.
            let off: Vec<DVec3> = kept[last].iter().zip(&kept[0]).map(|(a, b)| *a - *b).collect();
            for (i, points) in kept.iter_mut().enumerate() {
                let share = i as f64 / last as f64;
                points.iter_mut().zip(&off).for_each(|(p, d)| *p -= *d * share);
            }
        }
        frames.par_iter_mut().zip(&mut kept).for_each(|(frame, points)| {
            self.place(points, frame);
            for _ in 0..4 {
                if !self.fit(rig, points, frame) {
                    break;
                }
                self.place(points, frame);
            }
        });
        self.calm(frames);
    }

    /// Edges of armour and elbows pass between the vertices of the cloth. They are found from the
    /// other side: from a point of the body straight inwards, there must be no cloth.
    fn pokes(&self, rig: &Rig, bones: &HashMap<Bone, Placed>) -> Vec<Poke> {
        let reach = 0.05 * rig.scale;
        let mut at: HashMap<usize, DVec3> = HashMap::new();
        self.faces.iter().flatten().for_each(|i| {
            at.entry(*i).or_insert_with(|| Self::vertex(rig, bones, *i));
        });
        let faces: Vec<([DVec3; 3], DVec3, f64)> = self
            .faces
            .iter()
            .map(|face| {
                let corners = face.map(|i| at[&i]);
                let center = (corners[0] + corners[1] + corners[2]) / 3.0;
                (corners, center, corners.iter().map(|p| p.distance(center)).fold(0.0, f64::max) + reach)
            })
            .collect();
        // Faces by the cube that their middle is in. A point looks at its own cube and those around it,
        // and at the few faces that are too large for that.
        let side = reach * 2.0;
        let cube = |p: DVec3| (p / side).floor().as_ivec3();
        let mut cubes: HashMap<IVec3, Vec<usize>> = HashMap::new();
        let mut large = Vec::new();
        for (f, (_, center, round)) in faces.iter().enumerate() {
            if *round > side { large.push(f) } else { cubes.entry(cube(*center)).or_default().push(f) }
        }
        let mut out = Vec::new();
        for (i, part) in self.body.iter().enumerate() {
            let placed = &bones[&part.bone];
            let along = (part.center - part.joint).normalize_or(DVec3::Z);
            for (k, (point, normal)) in part.skin.iter().enumerate() {
                // The lining of a sleeve or a skirt of armour looks inwards, and cloth cannot be there.
                if normal.dot((*point - part.center).reject_from_normalized(along).normalize_or_zero()) < 0.2 {
                    continue;
                }
                let from = placed.carry(*point - part.joint);
                let way = placed.turn * *normal;
                let home = cube(from);
                let around =
                    (0..27).filter_map(|k| cubes.get(&(home + IVec3::new(k % 3 - 1, k / 3 % 3 - 1, k / 9 - 1))));
                for f in around.flatten().chain(&large) {
                    let (corners, center, round) = &faces[*f];
                    if from.distance_squared(*center) > round * round {
                        continue;
                    }
                    if let Some(far) = hit(from, -way, corners).filter(|far| *far < reach) {
                        out.push(Poke { from: (i, k), face: self.faces[*f], way, far });
                    }
                }
            }
        }
        out
    }

    /// Where a vertex of the model is in a frame.
    fn vertex(rig: &Rig, bones: &HashMap<Bone, Placed>, i: usize) -> DVec3 {
        let vertex = &rig.mesh.vertices[i];
        // Where one cloth grows out of another, a vertex also hangs on bones that are not solved yet.
        let known = vertex.weights.iter().filter_map(|(bone, weight)| Some((bone, bones.get(bone)?, *weight)));
        let (at, sum) = known.fold((DVec3::ZERO, 0.0), |(at, sum), (bone, placed, weight)| {
            (at + placed.carry(vertex.position - rig.joints[bone]) * weight, sum + weight)
        });
        if sum > 0.0 { at / sum } else { vertex.position }
    }

    /// The net keeps out of the body, but the mesh around it is wider. Moves the points where a
    /// vertex is still inside. Returns whether there were any.
    fn fit(&self, rig: &Rig, points: &mut [DVec3], frame: &Frame) -> bool {
        let mut place = HashMap::new();
        let mut fixed = HashSet::new();
        let mut at = 0;
        for (chain, line) in self.chains.iter().zip(&self.points) {
            fixed.insert(at);
            place.extend(chain.iter().enumerate().map(|(r, bone)| (*bone, at + r)));
            at += line.len();
        }
        let mut moves: HashMap<usize, DVec3> = HashMap::new();
        let mut push = |vertex: usize, by: DVec3| {
            for (bone, weight) in &rig.mesh.vertices[vertex].weights {
                let Some(first) = place.get(bone).filter(|_| *weight > 0.15) else { continue };
                for end in [*first, first + 1].into_iter().filter(|p| !fixed.contains(p)) {
                    let known = moves.entry(end).or_default();
                    if by.length() > known.length() {
                        *known = by;
                    }
                }
            }
        };
        for (i, usual) in &self.skin {
            let Some((high, way, _)) = self.outside(&frame.bones, Self::vertex(rig, &frame.bones, *i)) else {
                continue;
            };
            let deep = usual.min(0.0) - high;
            if deep > self.margin * 0.25 {
                push(*i, way * deep);
            }
        }
        for poke in self.pokes(rig, &frame.bones) {
            poke.face.iter().for_each(|i| push(*i, poke.way * (poke.far + self.margin * 0.2)));
        }
        moves.iter().for_each(|(i, by)| points[*i] += *by);
        // Not at the price of a stretched cloth.
        let size = self.size(&frame.bones);
        let mut at = 0;
        for line in &self.points {
            for r in 1..line.len() {
                let along = points[at + r] - points[at + r - 1];
                points[at + r] =
                    points[at + r - 1] + along.clamp_length_max(line[r].distance(line[r - 1]) * size * 1.12);
            }
            at += line.len();
        }
        !moves.is_empty()
    }

    /// Cloth that is crushed under a body can turn over in one frame. Between two frames a game would
    /// spin the bone the wrong way, so it takes two or three.
    fn calm(&self, frames: &mut [Frame]) {
        const MOST: f64 = 1.9;
        for bone in self.chains.iter().flatten() {
            for i in 1..frames.len() {
                let before = DQuat::from_mat3(&frames[i - 1].bones[bone].turn);
                let now = DQuat::from_mat3(&frames[i].bones[bone].turn);
                let angle = before.angle_between(now);
                if angle > MOST {
                    let placed = frames[i].bones.get_mut(bone).expect("a bone of this cloth");
                    placed.turn = DMat3::from_quat(before.slerp(now, MOST / angle));
                }
            }
        }
    }

    /// Bones that this cloth has to know the place of, to stay off them.
    fn solids(&self) -> impl Iterator<Item = Bone> {
        let walls = self.walls.iter().flatten().filter(|_| self.solid);
        self.body.iter().map(|p| p.bone).chain(walls.map(|w| w.bone))
    }

    fn steps(&self, from: &HashMap<Bone, Placed>, to: &HashMap<Bone, Placed>) -> usize {
        let body = self.body.iter().map(|part| (part.bone, part.center - part.joint));
        let walls = self.walls.iter().flatten().filter(|_| self.solid).map(|w| (w.bone, w.skin[0]));
        let fastest = body.chain(walls).map(|(bone, at)| from[&bone].carry(at).distance(to[&bone].carry(at)));
        let steps = fastest.fold(0.0, f64::max) / self.margin.max(1e-6);
        (steps.ceil() as usize).clamp(STEPS.start, STEPS.end)
    }

    fn push_out(&self, touches: &[Touch], flat: &[(usize, usize, DVec3)], now: &mut [DVec3]) {
        for touch in touches {
            let deep = touch.level - (now[touch.a] + now[touch.b]).dot(touch.way) / 2.0;
            if deep > 0.0 {
                now[touch.a] += touch.way * deep;
                if touch.b != touch.a {
                    now[touch.b] += touch.way * deep;
                }
            }
        }
        now.iter_mut().zip(flat).filter(|(_, f)| f.1 > 0).for_each(|(p, _)| p.z = p.z.max(self.margin));
    }

    fn pull(&self, link: &Link, size: f64, flat: &[(usize, usize, DVec3)], now: &mut [DVec3]) {
        let along = now[link.b] - now[link.a];
        let length = along.length();
        let wanted = link.length * size;
        if length < 1e-9 || (link.slack && length < wanted) {
            return;
        }
        let (a, b) = (f64::from(flat[link.a].1 > 0), f64::from(flat[link.b].1 > 0));
        if a + b > 0.0 {
            let by = along * ((length - wanted) / length * link.firm / (a + b));
            now[link.a] += by * a;
            now[link.b] -= by * b;
        }
    }

    /// Turns the bones so that they follow the points.
    fn place(&self, points: &[DVec3], frame: &mut Frame) {
        let mut starts = Vec::new();
        let mut at = 0;
        for line in &self.points {
            starts.push(at);
            at += line.len();
        }
        let count = self.chains.len();
        let size = self.size(&frame.bones);
        for (c, chain) in self.chains.iter().enumerate() {
            let left = if c > 0 {
                c - 1
            } else if self.closed {
                count - 1
            } else {
                c
            };
            let right = if c + 1 < count {
                c + 1
            } else if self.closed {
                0
            } else {
                c
            };
            for (r, bone) in chain.iter().enumerate() {
                let rest = &self.points;
                let row = |c: usize| (r + 1).min(rest[c].len() - 1);
                let here = starts[c] + r;
                let aside = points[starts[right] + row(right)] - points[starts[left] + row(left)];
                let aside_rest = rest[right][row(right)] - rest[left][row(left)];
                let along = points[here + 1] - points[here];
                let along_rest = rest[c][r + 1] - rest[c][r];
                let above = frame.bones[&if r == 0 { self.held[c][0].0 } else { chain[r - 1] }].turn;
                let turn = if left == right {
                    let swung = DQuat::from_rotation_arc(
                        (above * along_rest).normalize_or(DVec3::NEG_Z),
                        along.normalize_or(DVec3::NEG_Z),
                    );
                    DMat3::from_quat(swung) * above
                } else {
                    // In a fold the neighbours say nothing about where the cloth faces. The bone above does.
                    let aside = aside.normalize_or_zero();
                    let clear = 1.0 - aside.dot(along.normalize_or_zero()).powi(2);
                    let steady = above * aside_rest.normalize_or_zero();
                    // The more they disagree, the more it counts, or the bone would flip over.
                    let trust = 0.35 + 0.45 * (1.0 - aside.dot(steady));
                    basis(along, aside * clear + steady * trust) * basis(along_rest, aside_rest).transpose()
                };
                frame.bones.insert(*bone, Placed { position: points[here], turn, size });
            }
        }
    }

    /// How far the skin of a part reaches from each point of its chains towards the body.
    fn thickness(&self, rig: &Rig, still: &HashMap<Bone, Placed>) -> Vec<f64> {
        let mut skin: HashMap<Bone, Vec<DVec3>> = HashMap::new();
        for vertex in &rig.mesh.vertices {
            if let Some((bone, _)) = vertex.weights.iter().max_by(|a, b| a.1.total_cmp(&b.1)) {
                skin.entry(*bone).or_default().push(vertex.position);
            }
        }
        let of_point = |c: usize, r: usize, p: DVec3| {
            let chain = &self.chains[c];
            let own = skin.get(&chain[r.min(chain.len() - 1)])?;
            let (_, way, _) = self.beside(still, c, p)?;
            let mut deep: Vec<f64> = own.iter().map(|v| (p - *v).dot(way)).collect();
            deep.sort_by(f64::total_cmp);
            // A few stray hairs say nothing about the lock.
            Some(deep[deep.len() * 8 / 10].max(0.0))
        };
        let lines = self.points.iter().enumerate();
        lines
            .flat_map(|(c, line)| line.iter().enumerate().map(move |(r, p)| (c, r, *p)))
            .map(|(c, r, p)| of_point(c, r, p).unwrap_or(0.0))
            .collect()
    }

    /// Where a `grown` part is deepest in the body: the frame, the bone, how deep.
    pub(crate) fn sinks(&self, rig: &Rig, frames: &[Frame]) -> Option<(usize, String, f64)> {
        if self.walls.is_empty() {
            return None;
        }
        let still = at_rest(rig);
        let mut deepest: Option<(usize, Bone, f64)> = None;
        for (c, (chain, line)) in self.chains.iter().zip(&self.points).enumerate() {
            let last = chain[chain.len() - 1];
            for (r, rest) in line.iter().enumerate().skip(1) {
                let usual = self.beside(&still, c, *rest).map_or(0.0, |(d, ..)| d.min(0.0));
                let bone = chain.get(r).copied().unwrap_or(last);
                for (f, frame) in frames.iter().enumerate() {
                    let at = frame.bones[&bone].carry(*rest - rig.joints[&bone]);
                    let Some((high, _, whose)) = self.beside(&frame.bones, c, at) else { continue };
                    let deep = usual - high;
                    if deep > self.margin * 2.5 && deepest.is_none_or(|(_, _, most)| deep > most) {
                        deepest = Some((f, whose, deep));
                    }
                }
            }
        }
        let (frame, whose, deep) = deepest?;
        let name = rig.bones.iter().find(|b| b.bone == whose).map_or("body", |b| &b.name);
        Some((frame, name.to_owned(), deep))
    }

    /// How far the tip of the liveliest chain swings against what holds it, and how long that chain is.
    /// None for cloth that hangs over the body, whose folds say more than its tip.
    pub(crate) fn swing(&self, rig: &Rig, frames: &[Frame]) -> Option<(f64, f64)> {
        let of_chain = |(c, chain): (usize, &Vec<Bone>)| {
            let (last, holder) = (*chain.last()?, self.held[c].first()?.0);
            let tip = *self.points[c].last()? - rig.joints[&last];
            let seen =
                |f: &Frame| f.bones[&holder].turn.transpose() * (f.bones[&last].carry(tip) - f.bones[&holder].position);
            let seen: Vec<DVec3> = frames.iter().map(seen).collect();
            let far = seen.iter().flat_map(|a| seen.iter().map(|b| a.distance(*b))).fold(0.0, f64::max);
            Some((far, self.points[c].windows(2).map(|w| w[0].distance(w[1])).sum()))
        };
        let all = self.chains.iter().enumerate().filter(|_| self.grown).filter_map(of_chain);
        all.max_by(|a, b| a.0.total_cmp(&b.0))
    }

    pub(crate) fn check(&self, clip: &Clip, rig: &Rig, frames: &[Frame], checks: &mut Vec<Check>) {
        let limit = clip.require.max_cloth_overlap.unwrap_or(0.03 * rig.scale);
        let mut worst_bone = None;
        let mut deepest = 0.0;
        let depth: Vec<f64> = frames
            .iter()
            .map(|f| {
                let mut most: f64 = 0.0;
                for (i, usual) in &self.skin {
                    let at = Self::vertex(rig, &f.bones, *i);
                    if at.z < self.margin * 2.0 {
                        // Pressed between the body and the ground, where nobody sees it.
                        continue;
                    }
                    if let Some((high, _, bone)) = self.outside(&f.bones, at) {
                        let deep = usual.min(0.0) - high;
                        most = most.max(deep);
                        if deep > deepest {
                            (deepest, worst_bone) = (deep, Some(bone));
                        }
                    }
                }
                for poke in self.pokes(rig, &f.bones) {
                    most = most.max(poke.far);
                    if poke.far > deepest {
                        (deepest, worst_bone) = (poke.far, Some(self.body[poke.from.0].bone));
                    }
                }
                most
            })
            .collect();
        let through = worst_bone.and_then(|b| rig.bones.iter().find(|r| r.bone == b)).map_or("the body", |b| &b.name);
        worst(Kind::Cloth, &depth, limit, format!("{through} comes through the {}", self.name), checks);

        let stretch: Vec<f64> = frames
            .iter()
            .map(|f| {
                let each = self.chains.iter().zip(&self.points).flat_map(|(chain, rest)| {
                    chain.windows(2).zip(rest.windows(2)).map(|(b, p)| {
                        let long = p[0].distance(p[1]) * f.bones[&b[0]].size;
                        f.bones[&b[0]].position.distance(f.bones[&b[1]].position) / long.max(1e-9) - 1.0
                    })
                });
                each.fold(0.0, f64::max)
            })
            .collect();
        worst(
            Kind::Cloth,
            &stretch,
            0.3,
            format!("the {} stretches like rubber, the body moves too fast", self.name),
            checks,
        );
    }
}

fn between(
    from: &HashMap<Bone, Placed>,
    to: &HashMap<Bone, Placed>,
    needed: &HashSet<Bone>,
    share: f64,
) -> HashMap<Bone, Placed> {
    needed
        .iter()
        .map(|bone| {
            let (a, b) = (from[bone], to[bone]);
            let turn = DQuat::from_mat3(&a.turn).slerp(DQuat::from_mat3(&b.turn), share);
            (
                *bone,
                Placed {
                    position: a.position.lerp(b.position, share),
                    turn: DMat3::from_quat(turn),
                    size: a.size + (b.size - a.size) * share,
                },
            )
        })
        .collect()
}

/// How far along `way` a line from `from` meets the triangle.
fn hit(from: DVec3, way: DVec3, corners: &[DVec3; 3]) -> Option<f64> {
    let (a, b) = (corners[1] - corners[0], corners[2] - corners[0]);
    let across = way.cross(b);
    let area = a.dot(across);
    if area.abs() < 1e-15 {
        return None;
    }
    let to = from - corners[0];
    let u = to.dot(across) / area;
    let side = to.cross(a);
    let v = way.dot(side) / area;
    let far = b.dot(side) / area;
    (u >= 0.0 && v >= 0.0 && u + v <= 1.0 && far > 0.0).then_some(far)
}

/// A character that runs in place meets the air that it would meet on the road.
fn ground_speed(clip: &Clip, rig: &Rig, frames: &[Frame]) -> DVec3 {
    if !clip.in_place {
        return DVec3::ZERO;
    }
    let mut steps = Vec::new();
    for foot in &rig.feet {
        let rest = rig.joints[&foot.bone].z + 0.012 * rig.scale;
        for pair in frames.windows(2) {
            let (a, b) = (pair[0].bones[&foot.bone].position, pair[1].bones[&foot.bone].position);
            if a.z < rest && b.z < rest {
                steps.push((b - a) * DVec3::new(1.0, 1.0, 0.0) * clip.fps);
            }
        }
    }
    if steps.is_empty() { DVec3::ZERO } else { steps.iter().sum::<DVec3>() / steps.len() as f64 }
}

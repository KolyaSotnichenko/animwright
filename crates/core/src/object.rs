//! Things that are not bodies: doors, turrets, vehicles, weapons, pickups. The engine knows only stiff
//! parts, what carries them, and how each may slide, turn and grow. What a part is for is up to
//! `character.toml` and the clip, so nothing here is about any one kind of object.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::OnceLock;

use glam::{DMat3, DMat4, DQuat, DVec3};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::anatomy::{Part, PartKind};
use crate::clip::{Channel, Clip};
use crate::export::{glb, list};
use crate::math::{authored, turn};
use crate::path::Path;
use crate::rig::{Bone, Character, Kind, Mesh, Rig, RigBone};
use crate::skeleton::{Joints, Skeleton};
use crate::solid::{Solid, sample};
use crate::solve::{Curves, Frame, Placed};
use crate::{Error, Result, material, own};

/// How a part may move in one way: `slide`, `turn` or `size` of a `[[part]]`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Drive {
    /// `[left, forward, up]`. With an axis one number sets the movement, without it three do.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub axis: Option<[f64; 3]>,
    /// Smallest and largest value. A clip that goes past them fails its check.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limits: Option<[f64; 2]>,
    /// A channel, or one number of it such as "body.forward", that moves this part too.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub follows: Option<String>,
    /// How much this moves when the followed number grows by one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ratio: Option<f64>,
}

/// The parts of an object at rest, in engine space.
#[derive(Debug, Clone)]
pub struct Plan {
    /// The first piece is the body, which carries everything else.
    pub pieces: Vec<Piece>,
    /// Nodes of the model that move with a part without being one, and the part they move with.
    pub others: Vec<(String, String)>,
    /// Pieces that share skin, the smaller place first.
    joined: HashSet<(usize, usize)>,
}

#[derive(Debug, Clone)]
pub struct Piece {
    pub name: String,
    pub bones: Vec<Bone>,
    /// Place in `Plan::pieces`. The body has none.
    pub parent: Option<usize>,
    pub pivot: DVec3,
    pub slide: Option<Motor>,
    pub turn: Option<Motor>,
    pub size: Option<Motor>,
    /// The piece that this one keeps pointing at.
    pub aim: Option<usize>,
    /// The way that the links of a track travel, and where on it each of them is at rest.
    pub track: Option<(Path, Vec<f64>)>,
    /// Pieces that this one may pass through.
    pub through: Vec<usize>,
    /// The point farthest from the pivot, whose speed is the speed of a strike.
    pub tip: DVec3,
    pub low: DVec3,
    pub high: DVec3,
    /// What the checks of parts that pass through each other need, one for each bone.
    solids: Vec<Solids>,
}

/// The triangles that a bone moves, and the simple shape around them once a check has asked for it.
/// Building it takes seconds for a large model, and a picture of the model does without it.
#[derive(Debug, Clone)]
struct Solids {
    triangles: Vec<[DVec3; 3]>,
    /// Small parts of a large object need no more detail than the whole.
    least: f64,
    built: OnceLock<Option<Hull>>,
}

impl Solids {
    fn hull(&self) -> Option<&Hull> {
        let build = || {
            let solid = Solid::new(&self.triangles)?;
            Some(Hull { solid, points: sample(&self.triangles, self.least) })
        };
        self.built.get_or_init(build).as_ref()
    }
}

#[derive(Debug, Clone)]
struct Hull {
    solid: Solid,
    points: Vec<DVec3>,
}

#[derive(Debug, Clone)]
pub struct Motor {
    pub axis: Option<DVec3>,
    pub limits: Option<[f64; 2]>,
    /// The channel to read.
    pub channel: String,
    /// The number to take from it. All of them when there is no axis.
    component: usize,
    /// Whether that is one number.
    single: bool,
    ratio: f64,
}

/// A turn, a size and a shift that take any point of a part from rest to where it is.
#[derive(Debug, Clone, Copy)]
struct Move {
    turn: DMat3,
    size: f64,
    shift: DVec3,
}

impl Move {
    const NONE: Move = Move { turn: DMat3::IDENTITY, size: 1.0, shift: DVec3::ZERO };

    fn about(pivot: DVec3, turn: DMat3, size: f64, to: DVec3) -> Self {
        Self { turn, size, shift: to - turn * pivot * size }
    }

    fn point(&self, p: DVec3) -> DVec3 {
        self.turn * p * self.size + self.shift
    }

    fn after(&self, first: &Move) -> Self {
        Self { turn: self.turn * first.turn, size: self.size * first.size, shift: self.point(first.shift) }
    }

    fn inverse(&self) -> Self {
        let turn = self.turn.transpose();
        Self { turn, size: 1.0 / self.size, shift: turn * -self.shift / self.size }
    }
}

/// Which nodes of the model are which part.
pub(crate) struct Build {
    pub root: usize,
    pub parts: Vec<PartNodes>,
    /// Nodes that go with the first node of their part.
    pub follows: HashMap<usize, usize>,
}

pub(crate) struct PartNodes {
    pub given: Part,
    /// One node, or every link of a track.
    pub nodes: Vec<usize>,
    /// Place in `Build::parts`, or None when the body carries it.
    pub parent: Option<usize>,
}

const BODY: &str = "body";
const PLACE: [&str; 3] = ["left", "forward", "up"];
const TURN: [&str; 3] = ["pitch", "yaw", "roll"];
/// Nothing shrinks further, because a part without any size has no direction either.
const SMALLEST: f64 = 1e-3;

fn invalid<T>(message: String) -> Result<T> {
    Err(Error::Invalid(message))
}

/// Gives every part of an object a joint, so that a model made of separate pieces works the same as
/// one with a skeleton. Every other model only gets materials that the engine can read. None when
/// the model can be used as it is.
pub(crate) fn prepare(model: &[u8], character: &Character) -> Result<Option<Vec<u8>>> {
    let readable = material::readable(model)?;
    if character.kind != Kind::Object {
        return Ok(readable);
    }
    let model = readable.as_deref().unwrap_or(model);
    for (wrong, field) in [
        (character.weapon.is_some(), "weapon"),
        (character.root.is_some(), "root"),
        (!character.bones.is_empty(), "bones"),
    ] {
        if wrong {
            return invalid(format!("an object has no `{field}`: remove it from character.toml and list a [[part]]"));
        }
    }
    let gltf::Gltf { document, blob } = gltf::Gltf::from_slice(model)?;
    let mut blob = crate::binary(&document, blob)?;
    let mut json: Value = serde_json::from_slice(&gltf::Glb::from_slice(model)?.json)
        .map_err(|e| Error::Invalid(format!("cannot copy the model: {e}")))?;

    let nodes: Vec<gltf::Node> = document.nodes().collect();
    let mut parents = vec![None; nodes.len()];
    for node in &nodes {
        node.children().for_each(|c| parents[c.index()] = Some(node.index()));
    }
    let names: Vec<&str> = nodes.iter().map(|n| n.name().unwrap_or_default()).collect();
    let line = |i: usize| std::iter::successors(Some(i), |i: &usize| parents[*i]);
    let mut joints: BTreeSet<usize> = document.skins().flat_map(|s| s.joints().map(|j| j.index())).collect();
    let skinned = !joints.is_empty();

    let mut wanted: BTreeSet<usize> = BTreeSet::new();
    if character.part.is_empty() && !skinned {
        // Every node that shows something, and every node that carries one.
        let shown =
            |n: &&gltf::Node| n.mesh().is_some() && !character.hide.iter().any(|h| Some(h.as_str()) == n.name());
        wanted.extend(nodes.iter().filter(shown).flat_map(|n| line(n.index())));
    }
    for part in &character.part {
        wanted.extend(named(part, &names)?);
    }
    // What a motion of a file moves has to be able to move, whether or not it was called a part.
    if !character.part.is_empty() {
        wanted.extend(animated(&document, &character.moved));
    }

    let scene = document.default_scene().or_else(|| document.scenes().next());
    let Some(scene) = scene else { return invalid("the model has no scene".into()) };
    let tops: Vec<usize> = scene.nodes().map(|n| n.index()).collect();
    let listed = |i: usize| !character.part.is_empty() && wanted.contains(&i);
    let top = if skinned {
        let mut above = joints.iter().filter(|j| !line(**j).skip(1).any(|p| joints.contains(&p)));
        let first = above.next().copied().filter(|_| above.next().is_none());
        first.filter(|top| wanted.iter().all(|w| line(*w).any(|p| p == *top)))
    } else {
        (tops.len() == 1).then(|| tops[0])
    };
    let root = match top.filter(|i| !listed(*i)) {
        Some(root) => root,
        // Several pieces side by side need something that carries them all.
        None => {
            let name = if names.contains(&BODY) { "animwright_body" } else { BODY };
            let all = list(&mut json, "nodes");
            all.push(json!({"name": name, "children": tops}));
            let root = all.len() - 1;
            json["scenes"][scene.index()]["nodes"] = json!([root]);
            root
        }
    };

    // Some programs leave nodes in the file that the scene does not show.
    let shown = |i: usize| line(i).any(|p| if root < nodes.len() { p == root } else { tops.contains(&p) });
    if let Some(lost) = wanted.iter().find(|i| listed(**i) && !shown(**i)) {
        return invalid(format!("the node \"{}\" is not in the scene of the model", names[*lost]));
    }
    wanted.retain(|i| shown(*i));
    wanted.insert(root);
    wanted.retain(|i| !joints.contains(i));
    if !wanted.is_empty() {
        let own: Vec<DMat4> = nodes.iter().map(|n| matrix(n.transform().matrix())).collect();
        let in_scene = |i: usize| line(i).fold(DMat4::IDENTITY, |m, i| own[i] * m);
        // The body first: `Skeleton` measures a skin by its topmost joint.
        let order: Vec<usize> = std::iter::once(root)
            .filter(|r| wanted.contains(r))
            .chain(wanted.iter().copied().filter(|i| *i != root))
            .collect();
        blob.resize(blob.len().next_multiple_of(4), 0);
        let start = blob.len();
        for i in &order {
            let m = if *i < nodes.len() { in_scene(*i) } else { DMat4::IDENTITY };
            if !m.inverse().is_finite() {
                return invalid(format!("the node \"{}\" of the model has no size", names[*i]));
            }
            blob.extend(m.inverse().as_mat4().to_cols_array().iter().flat_map(|n| n.to_le_bytes()));
        }
        let views = list(&mut json, "bufferViews");
        views.push(json!({"buffer": 0, "byteOffset": start, "byteLength": blob.len() - start}));
        let view = views.len() - 1;
        let accessors = list(&mut json, "accessors");
        accessors.push(json!({"bufferView": view, "componentType": 5126, "count": order.len(), "type": "MAT4"}));
        let matrices = accessors.len() - 1;
        list(&mut json, "skins").push(json!({"joints": order, "inverseBindMatrices": matrices}));
        joints.extend(order);
    }
    Ok(Some(glb(&json, &blob)))
}

fn matrix(m: [[f32; 4]; 4]) -> DMat4 {
    glam::Mat4::from_cols_array_2d(&m).as_dmat4()
}

/// The nodes that the model's own animations move, or the motion files beside the character.
pub(crate) fn animated(document: &gltf::Document, by_files: &BTreeSet<String>) -> BTreeSet<usize> {
    let own = own::moved(document).map(|node| node.index());
    let named = document.nodes().filter(|n| n.name().is_some_and(|name| by_files.contains(name)));
    own.chain(named.map(|n| n.index())).collect()
}

/// The nodes that a part names. A name that ends in `*` stands for every node that starts so, in the
/// order of their numbers.
fn named(part: &Part, names: &[&str]) -> Result<Vec<usize>> {
    let own = [part.name.clone()];
    let wanted: &[String] = if part.bones.is_empty() { &own } else { &part.bones };
    let mut out = Vec::new();
    for name in wanted {
        let (base, number) = match name.rsplit_once('#') {
            Some((base, number)) if number.parse::<usize>().is_ok() => (base, number.parse::<usize>().ok()),
            _ => (name.as_str(), None),
        };
        let mut found: Vec<usize> = match name.strip_suffix('*') {
            Some(start) => (0..names.len()).filter(|i| names[*i].starts_with(start)).collect(),
            None => (0..names.len()).filter(|i| names[*i] == base).collect(),
        };
        if let Some(number) = number {
            found = number.checked_sub(1).and_then(|n| found.get(n)).copied().into_iter().collect();
        }
        if found.is_empty() {
            let known: Vec<&str> = names.iter().copied().filter(|n| !n.is_empty()).take(60).collect();
            let known = known.join(", ");
            return invalid(format!("part \"{}\": the model has no node \"{name}\", there are: {known}", part.name));
        }
        if found.len() > 1 && !name.ends_with('*') {
            return invalid(format!(
                "part \"{}\": the model has {} nodes called \"{name}\". Write \"{name}#1\", \"{name}#2\" and so on",
                part.name,
                found.len()
            ));
        }
        found.sort_by_key(|i| numbered(names[*i]));
        out.extend(found);
    }
    let mut seen = HashSet::new();
    out.retain(|i| seen.insert(*i));
    Ok(out)
}

/// Sorts `link_2` before `link_10`.
fn numbered(name: &str) -> (String, u64, String) {
    let digits = name.len() - name.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    let (start, number) = name.split_at(name.len() - digits);
    (start.to_owned(), number.parse().unwrap_or(0), name.to_owned())
}

/// A name for clips, made from what the model calls the node.
fn plain(name: &str) -> String {
    let mut out = String::new();
    let mut small = false;
    for c in name.chars() {
        // "doorLeft" is two words.
        if c.is_uppercase() && small {
            out.push('_');
        }
        small = c.is_lowercase();
        match c {
            c if c.is_alphanumeric() => out.extend(c.to_lowercase()),
            _ if !out.is_empty() && !out.ends_with('_') => out.push('_'),
            _ => {}
        }
    }
    out.trim_end_matches('_').to_owned()
}

/// A piece of a model that can become a `[[part]]`.
pub struct Candidate {
    /// What to write in `bones`. The second of several nodes with one name is `Wheel#2`.
    pub node: String,
    /// A name for the part.
    pub name: String,
    /// Place in the list of what carries it. None when the body does.
    pub parent: Option<usize>,
    pub pivot: DVec3,
    /// The box around it and all that it carries.
    pub low: DVec3,
    pub high: DVec3,
}

/// Everything in a model that could move, whatever parts `character` lists already.
pub fn candidates(model: &[u8], character: &Character) -> Result<Vec<Candidate>> {
    let bare = Character {
        kind: Kind::Object,
        hide: character.hide.clone(),
        scale: character.scale,
        forward: character.forward,
        ..Character::default()
    };
    let prepared = prepare(model, &bare)?;
    let gltf::Gltf { document, blob } = gltf::Gltf::from_slice(prepared.as_deref().unwrap_or(model))?;
    let blob = crate::binary(&document, blob)?;
    let Some(build) = Skeleton::read(&document, &blob, &bare)?.object else { return Ok(vec![]) };
    let rig = Rig::from_glb(model, &bare)?;
    let Some(plan) = &rig.object else { return Ok(vec![]) };

    let names: Vec<&str> = document.nodes().map(|n| n.name().unwrap_or_default()).collect();
    let reference = |node: usize| {
        let same: Vec<usize> = (0..names.len()).filter(|i| names[*i] == names[node]).collect();
        let place = same.iter().position(|i| *i == node).unwrap_or(0) + 1;
        // A name that looks like a pattern needs its number too.
        let plain = same.len() == 1 && !names[node].is_empty() && !names[node].contains(['*', '#']);
        if plain { names[node].to_owned() } else { format!("{}#{place}", names[node]) }
    };
    let mut out: Vec<Candidate> = build
        .parts
        .iter()
        .zip(&plan.pieces[1..])
        .map(|(part, piece)| Candidate {
            node: reference(part.nodes[0]),
            name: piece.name.clone(),
            parent: part.parent,
            pivot: piece.pivot,
            low: piece.low,
            high: piece.high,
        })
        .collect();
    // What carries a piece comes before it, so the boxes grow from the end.
    for i in (0..out.len()).rev() {
        if let Some(parent) = out[i].parent {
            let (low, high) = (out[i].low, out[i].high);
            // A node without a shape of its own has only the box of what it carries.
            let empty = out[parent].low == out[parent].high;
            out[parent].low = if empty { low } else { out[parent].low.min(low) };
            out[parent].high = if empty { high } else { out[parent].high.max(high) };
        }
    }
    Ok(out)
}

/// The object with one channel set and all others at rest.
pub fn posed(rig: &Rig, channel: &str, value: f64) -> Frame {
    let pose = |name: &str| match rig.channel(name) {
        Some(c) if name == channel => vec![value; c.default.len()],
        Some(c) => c.default.clone(),
        None => vec![0.0; 3],
    };
    let mut frame = solve_frame(&pose, rig);
    crate::detail::hold(rig, &mut frame);
    frame
}

/// Reads a model that `prepare` has seen: every part is a joint, and one joint carries all others.
pub(crate) fn find(joints: &Joints, character: &Character, moved: &BTreeSet<usize>) -> Result<Build> {
    let is_top = |i: &&usize| !joints.line(**i).skip(1).any(|p| joints.all.contains(&p));
    let Some(root) = joints.all.iter().find(is_top).copied() else {
        return invalid("the model has nothing that can move".into());
    };
    let depth = |i: usize| joints.line(i).count();
    let mut parts: Vec<PartNodes> = Vec::new();
    if character.part.is_empty() {
        let mut order: Vec<usize> = joints.all.iter().copied().filter(|i| *i != root).collect();
        order.sort_by_key(|i| (depth(*i), *i));
        let mut taken = HashSet::from([BODY.to_owned()]);
        for node in order {
            let base =
                Some(plain(joints.names[node])).filter(|n| !n.is_empty()).unwrap_or_else(|| format!("node_{node}"));
            let free =
                |n: &String| ["", "_turn", "_size", "_slide"].iter().all(|end| !taken.contains(&format!("{n}{end}")));
            let name =
                std::iter::once(base.clone()).chain((2..).map(|i| format!("{base}_{i}"))).find(free).unwrap_or(base);
            taken.extend(["", "_turn", "_size", "_slide"].map(|end| format!("{name}{end}")));
            parts.push(PartNodes { given: Part { name, ..Part::default() }, nodes: vec![node], parent: None });
        }
    }
    let mut follows = HashMap::new();
    for given in &character.part {
        let place = format!("part \"{}\"", given.name);
        if given.name == BODY || given.name == "weapon" || plain(&given.name) != given.name {
            return invalid(format!(
                "{place}: a name has small letters, digits and _, and is not \"body\" or \"weapon\""
            ));
        }
        if !matches!(given.kind, PartKind::Rigid | PartKind::Track) {
            return invalid(format!(
                "{place}: a part of an object is \"rigid\" or \"track\". The other kinds are for creatures"
            ));
        }
        if given.foot.is_some() || given.toes.is_some() {
            return invalid(format!("{place}: foot and toes are for legs"));
        }
        let mut nodes = named(given, &joints.names)?;
        if given.kind == PartKind::Rigid {
            nodes[1..].iter().for_each(|n| _ = follows.insert(*n, nodes[0]));
            nodes.truncate(1);
        }
        parts.push(PartNodes { given: given.clone(), nodes, parent: None });
    }
    // What is no part but moves in a motion of a file is one that no pose can set.
    if !character.part.is_empty() {
        let given: HashSet<usize> = parts.iter().flat_map(|p| &p.nodes).chain(follows.keys()).copied().collect();
        let mut order: Vec<usize> =
            moved.iter().copied().filter(|i| *i != root && joints.all.contains(i) && !given.contains(i)).collect();
        order.sort_by_key(|i| (depth(*i), *i));
        for node in order {
            let base = Some(plain(joints.names[node])).filter(|n| !n.is_empty() && n != BODY && n != "weapon");
            let base = base.unwrap_or_else(|| format!("node_{node}"));
            let free = |n: &String| parts.iter().all(|p| p.given.name != *n);
            let name =
                std::iter::once(base.clone()).chain((2..).map(|i| format!("{base}_{i}"))).find(free).unwrap_or(base);
            let given = Part { name, still: true, ..Part::default() };
            parts.push(PartNodes { given, nodes: vec![node], parent: None });
        }
    }
    let mut owner: HashMap<usize, usize> = HashMap::new();
    for (i, part) in parts.iter().enumerate() {
        let also = follows.iter().filter(|(_, to)| part.nodes.contains(to)).map(|(n, _)| n);
        for node in part.nodes.iter().chain(also) {
            if let Some(other) = owner.insert(*node, i) {
                return invalid(format!(
                    "the node \"{}\" is in two parts, \"{}\" and \"{}\"",
                    joints.names[*node], parts[other].given.name, part.given.name
                ));
            }
        }
    }
    for i in 0..parts.len() {
        parts[i].parent = match parts[i].given.parent.as_deref() {
            Some(BODY) => None,
            Some(name) => Some(index_of(&parts, name, &parts[i].given.name, "parent")?),
            None => joints.line(parts[i].nodes[0]).skip(1).find_map(|n| owner.get(&n).copied()).filter(|p| *p != i),
        };
    }
    // What carries a part comes before it.
    let mut order: Vec<usize> = Vec::new();
    while order.len() < parts.len() {
        let next = (0..parts.len()).find(|i| !order.contains(i) && parts[*i].parent.is_none_or(|p| order.contains(&p)));
        let Some(next) = next else {
            let stuck: Vec<&str> =
                (0..parts.len()).filter(|i| !order.contains(i)).map(|i| parts[i].given.name.as_str()).collect();
            return invalid(format!("these parts carry each other in a circle: {}", stuck.join(", ")));
        };
        order.push(next);
    }
    let place: HashMap<usize, usize> = order.iter().enumerate().map(|(new, old)| (*old, new)).collect();
    let mut old: Vec<Option<PartNodes>> = parts.into_iter().map(Some).collect();
    let parts = order
        .iter()
        .filter_map(|i| old[*i].take())
        .map(|p| PartNodes { parent: p.parent.map(|p| place[&p]), ..p })
        .collect();
    Ok(Build { root, parts, follows })
}

fn index_of(parts: &[PartNodes], name: &str, of: &str, field: &str) -> Result<usize> {
    parts.iter().position(|p| p.given.name == name).ok_or_else(|| {
        let known: Vec<&str> = parts.iter().map(|p| p.given.name.as_str()).collect();
        Error::Invalid(format!("part \"{of}\": {field} \"{name}\" is not body or one of: {}", known.join(", ")))
    })
}

/// The bones in the order of `Rig::bones`, and which node each of them is.
pub(crate) fn bones(build: &Build, name: &dyn Fn(usize) -> String) -> (Vec<RigBone>, HashMap<usize, Bone>) {
    let mut out = vec![RigBone { bone: Bone::Hips, name: BODY.into(), node: Some(name(build.root)), parent: None }];
    let mut of = HashMap::from([(build.root, Bone::Hips)]);
    for part in &build.parts {
        let parent = part.parent.map_or(Bone::Hips, |p| of[&build.parts[p].nodes[0]]);
        for (i, node) in part.nodes.iter().enumerate() {
            let bone = Bone::Part(out.len() as u16);
            let own = if part.given.kind == PartKind::Track {
                format!("{}_{}", part.given.name, i + 1)
            } else {
                part.given.name.clone()
            };
            out.push(RigBone { bone, name: own, node: Some(name(*node)), parent: Some(parent) });
            of.insert(*node, bone);
        }
    }
    (out, of)
}

/// Everything that a pose can set, and how the parts obey it.
pub(crate) fn plan(
    build: &Build,
    of: &HashMap<usize, Bone>,
    joints: &HashMap<Bone, DVec3>,
    mesh: &Mesh,
    others: Vec<(String, String)>,
) -> Result<(Plan, Vec<Channel>)> {
    let mut channels: Vec<Channel> = Vec::new();
    let body = Part { name: BODY.into(), ..Part::default() };
    let given: Vec<&Part> = std::iter::once(&body).chain(build.parts.iter().map(|p| &p.given)).collect();
    let mut drives: Vec<[Option<Drive>; 3]> = Vec::new();
    for part in &given {
        let free =
            !part.still && part.slide.is_none() && part.turn.is_none() && part.size.is_none() && part.aim.is_none();
        let track = part.kind == PartKind::Track;
        let fill = |own: &Option<Drive>, wanted: bool| own.clone().or_else(|| (free && wanted).then(Drive::default));
        let own = [fill(&part.slide, true), fill(&part.turn, !track), fill(&part.size, !track)];
        let place = format!("part \"{}\"", part.name);
        if track && (own[1].is_some() || own[2].is_some() || part.aim.is_some()) {
            return invalid(format!("{place}: the links of a track only slide along it"));
        }
        if !track && (part.path.is_some() || part.closed.is_some()) {
            return invalid(format!("{place}: path and closed are for kind = \"track\""));
        }
        for (i, what) in ["slide", "turn", "size"].into_iter().enumerate() {
            let Some(drive) = &own[i] else { continue };
            // A size and the way along a track are one number without an axis.
            let single = i == 2 || track;
            if single && drive.axis.is_some() {
                return invalid(format!("{place}: {what} needs no axis here"));
            }
            if let Some(axis) = drive.axis
                && (!DVec3::from_array(axis).is_finite() || DVec3::from_array(axis).length() < 1e-9)
            {
                return invalid(format!("{place}: the axis of {what} needs a direction"));
            }
            if drive.axis.is_none() && !single && (drive.limits.is_some() || drive.follows.is_some()) {
                return invalid(format!("{place}: {what} needs an axis to have limits or to follow a channel"));
            }
            if drive.limits.is_some_and(|[a, b]| a > b || a.is_nan() || b.is_nan()) {
                return invalid(format!("{place}: limits of {what} must be [smallest, largest]"));
            }
            if drive.ratio.is_some_and(|r| !r.is_finite()) || (drive.ratio.is_some() && drive.follows.is_none()) {
                return invalid(format!("{place}: ratio of {what} must be a number beside `follows`"));
            }
            if drive.follows.is_some() {
                continue;
            }
            let one = single || drive.axis.is_some();
            let name = match i {
                0 if !one => part.name.clone(),
                0 => format!("{}_slide", part.name),
                1 => format!("{}_turn", part.name),
                _ => format!("{}_size", part.name),
            };
            if channels.iter().any(|c| c.name == name) {
                return invalid(format!(
                    "{place}: another part already has the channel \"{name}\", rename one of them"
                ));
            }
            channels.push(Channel {
                name,
                default: if i == 2 { vec![1.0] } else { vec![0.0; if one { 1 } else { 3 }] },
                parts: if one { vec![] } else { [PLACE, TURN][i].to_vec() },
                row: Some(part.name.clone()),
            });
        }
        drives.push(own);
    }

    let motor = |part: &str, what: &str, end: &str, drive: &Option<Drive>| -> Result<Option<Motor>> {
        let Some(drive) = drive else { return Ok(None) };
        let axis = drive.axis.map(|a| authored(&a).normalize());
        let own = || format!("{part}{end}");
        let (channel, component) = match &drive.follows {
            None if channels.iter().any(|c| c.name == own()) => (own(), 0),
            None => (part.to_owned(), 0),
            Some(path) => {
                let (name, number) = path.split_once('.').map_or((path.as_str(), None), |(n, p)| (n, Some(p)));
                let found = channels.iter().find(|c| c.name == name).and_then(|c| match number {
                    None => c.parts.is_empty().then_some(0),
                    Some(number) => c.parts.iter().position(|p| *p == number),
                });
                let Some(component) = found else {
                    let known: Vec<String> = channels
                        .iter()
                        .flat_map(|c| match c.parts.as_slice() {
                            [] => vec![c.name.clone()],
                            some => some.iter().map(|p| format!("{}.{p}", c.name)).collect(),
                        })
                        .collect();
                    return invalid(format!(
                        "part \"{part}\": {what} cannot follow \"{path}\". It must be one of: {}",
                        known.join(", ")
                    ));
                };
                (name.to_owned(), component)
            }
        };
        Ok(Some(Motor {
            axis,
            limits: drive.limits,
            channel,
            component,
            single: drive.follows.is_some() || axis.is_some(),
            ratio: drive.ratio.unwrap_or(1.0),
        }))
    };

    let places = || mesh.vertices.iter().map(|v| v.position);
    let whole = places().fold(DVec3::MIN, DVec3::max) - places().fold(DVec3::MAX, DVec3::min);
    let least = whole.length() / 150.0;
    // Sorted by bone in one pass, and then each bone by itself: a large model has many of both.
    let mut moved = triangles_of(mesh);
    let mut pieces: Vec<Piece> = Vec::new();
    for (i, (part, own)) in given.iter().zip(&drives).enumerate() {
        let nodes = i.checked_sub(1).map_or(vec![build.root], |p| build.parts[p].nodes.clone());
        let bones: Vec<Bone> = nodes.iter().map(|n| of[n]).collect();
        let pivot = match part.pivot {
            Some(p) if !DVec3::from_array(p).is_finite() => {
                return invalid(format!("part \"{}\": pivot needs numbers", part.name));
            }
            Some(p) => authored(&p),
            None => joints[&bones[0]],
        };
        let find = |name: &String, field: &str| match name.as_str() {
            BODY => Ok(0),
            _ => index_of(&build.parts, name, &part.name, field).map(|p| p + 1),
        };
        let aim = part.aim.as_ref().map(|a| find(a, "aim")).transpose()?;
        let through = part.through.iter().flatten().map(|t| find(t, "through")).collect::<Result<_>>()?;
        let track = if part.kind == PartKind::Track {
            let links: Vec<DVec3> = bones.iter().map(|b| joints[b]).collect();
            let (points, closed) = match &part.path {
                Some(points) => (points.iter().map(|p| authored(p)).collect(), part.closed.unwrap_or(false)),
                None => (links.clone(), part.closed.unwrap_or(true)),
            };
            let path = Path::new(&points, closed).ok_or_else(|| {
                Error::Invalid(format!(
                    "part \"{}\": a track needs at least {} different points: its links, or a path",
                    part.name,
                    if closed { 3 } else { 2 }
                ))
            })?;
            let starts = links.iter().map(|p| path.nearest(*p)).collect();
            Some((path, starts))
        } else {
            None
        };
        let solids: Vec<Solids> = bones
            .iter()
            .map(|b| Solids { triangles: moved.remove(b).unwrap_or_default(), least, built: OnceLock::new() })
            .collect();
        // What has no surface at all has no size.
        let filled = solids.iter().filter(|s| s.triangles.iter().any(crate::solid::has_area));
        let corners = || filled.clone().flat_map(|s| s.triangles.iter().flatten().copied());
        let tip =
            corners().max_by(|a, b| a.distance_squared(pivot).total_cmp(&b.distance_squared(pivot))).unwrap_or(pivot);
        let low = corners().reduce(DVec3::min).unwrap_or(pivot);
        let high = corners().reduce(DVec3::max).unwrap_or(pivot);
        pieces.push(Piece {
            slide: motor(&part.name, "slide", "_slide", &own[0])?,
            turn: motor(&part.name, "turn", "_turn", &own[1])?,
            size: motor(&part.name, "size", "_size", &own[2])?,
            name: part.name.clone(),
            parent: i.checked_sub(1).map(|p| build.parts[p].parent.map_or(0, |p| p + 1)),
            solids,
            bones,
            pivot,
            aim,
            track,
            through,
            tip,
            low,
            high,
        });
    }
    let joined = joined(&pieces, mesh);
    let plan = Plan { pieces, others, joined };
    for (i, piece) in plan.pieces.iter().enumerate() {
        let Some(target) = piece.aim else { continue };
        if plan.pieces[target].pivot.distance(piece.pivot) < 1e-9 {
            return invalid(format!("part \"{}\": its pivot is the pivot of what it aims at", piece.name));
        }
        if plan.needs(target, i, &mut HashSet::new()) {
            return invalid(format!("part \"{}\": what it aims at is carried by the part itself", piece.name));
        }
    }
    Ok((plan, channels))
}

/// Pairs of parts with common skin, such as a hose and the piston it is fixed to. They touch by design.
fn joined(pieces: &[Piece], mesh: &Mesh) -> HashSet<(usize, usize)> {
    // Less than this is a leftover of painting the weights.
    const LEAST: f64 = 0.05;
    let of: HashMap<Bone, usize> =
        pieces.iter().enumerate().flat_map(|(i, p)| p.bones.iter().map(move |b| (*b, i))).collect();
    let mut pairs = HashSet::new();
    for triangle in &mesh.triangles {
        let weights = triangle.vertices.iter().flat_map(|v| &mesh.vertices[*v].weights);
        let mut on: Vec<usize> = weights.filter(|w| w.1 >= LEAST).filter_map(|w| of.get(&w.0).copied()).collect();
        on.sort_unstable();
        on.dedup();
        for (k, a) in on.iter().enumerate() {
            pairs.extend(on[k + 1..].iter().map(|b| (*a, *b)));
        }
    }
    pairs
}

/// The triangles that each bone moves as a whole.
fn triangles_of(mesh: &Mesh) -> HashMap<Bone, Vec<[DVec3; 3]>> {
    let strongest: Vec<Option<Bone>> =
        mesh.vertices.iter().map(|v| v.weights.iter().max_by(|a, b| a.1.total_cmp(&b.1)).map(|w| w.0)).collect();
    let mut out: HashMap<Bone, Vec<[DVec3; 3]>> = HashMap::new();
    for triangle in &mesh.triangles {
        let [a, b, c] = triangle.vertices.map(|i| strongest[i]);
        if let Some(bone) = a.filter(|_| a == b && a == c) {
            out.entry(bone).or_default().push(triangle.vertices.map(|i| mesh.vertices[i].position));
        }
    }
    out
}

impl Plan {
    /// Whether the place of the pivot of `piece` depends on how `on` is turned.
    fn needs(&self, piece: usize, on: usize, seen: &mut HashSet<usize>) -> bool {
        let Some(parent) = self.pieces[piece].parent else { return false };
        parent == on
            || (seen.insert(piece)
                && (self.needs(parent, on, seen)
                    || self.pieces[parent].aim.is_some_and(|aim| self.needs(aim, on, seen))))
    }

    pub fn piece(&self, name: &str) -> Option<&Piece> {
        self.pieces.iter().find(|p| p.name == name)
    }
}

impl Motor {
    /// What moves it, as `character.toml` says it, such as "body.forward x 57.3".
    pub fn source(&self, rig: &Rig) -> String {
        let part = rig.channel(&self.channel).and_then(|c| c.parts.get(self.component)).filter(|_| self.single);
        let name = part.map_or(self.channel.clone(), |p| format!("{}.{p}", self.channel));
        if self.ratio == 1.0 { name } else { format!("{name} x {}", self.ratio) }
    }

    fn number(&self, pose: &dyn Fn(&str) -> Vec<f64>) -> f64 {
        pose(&self.channel)[self.component] * self.ratio
    }
}

struct Solver<'a> {
    plan: &'a Plan,
    pose: &'a dyn Fn(&str) -> Vec<f64>,
    moves: Vec<Option<Move>>,
}

impl Solver<'_> {
    /// Where the pivot of a piece is. It does not depend on where the piece points.
    fn pivot(&mut self, i: usize) -> DVec3 {
        let plan = self.plan;
        let piece = &plan.pieces[i];
        let carrier = piece.parent.map_or(Move::NONE, |p| self.carrier(p));
        let slid = match piece.slide.as_ref().filter(|_| piece.track.is_none()) {
            None => DVec3::ZERO,
            Some(motor) => match motor.axis {
                Some(axis) => axis * motor.number(self.pose),
                None => authored(&(self.pose)(&motor.channel)),
            },
        };
        carrier.point(piece.pivot + slid)
    }

    fn carrier(&mut self, i: usize) -> Move {
        if let Some(done) = self.moves[i] {
            return done;
        }
        let plan = self.plan;
        let piece = &plan.pieces[i];
        let carrier = piece.parent.map_or(Move::NONE, |p| self.carrier(p));
        let at = self.pivot(i);
        let own = match &piece.turn {
            None => DMat3::IDENTITY,
            Some(motor) => match motor.axis {
                Some(axis) => DMat3::from_axis_angle(axis, motor.number(self.pose).to_radians()),
                None => turn(&(self.pose)(&motor.channel)),
            },
        };
        let size = piece.size.as_ref().map_or(1.0, |m| m.number(self.pose).max(SMALLEST));
        let mut turned = carrier.turn * own;
        if let Some(aim) = piece.aim {
            let from = (carrier.turn * (plan.pieces[aim].pivot - piece.pivot)).normalize_or(DVec3::Z);
            let to = (self.pivot(aim) - at).normalize_or(from);
            turned = DMat3::from_quat(DQuat::from_rotation_arc(from, to)) * turned;
        }
        let done = Move::about(piece.pivot, turned, carrier.size * size, at);
        self.moves[i] = Some(done);
        done
    }
}

pub(crate) fn solve_frame(pose: &dyn Fn(&str) -> Vec<f64>, rig: &Rig) -> Frame {
    let mut bones = HashMap::new();
    if let Some(plan) = &rig.object {
        let mut solver = Solver { plan, pose, moves: vec![None; plan.pieces.len()] };
        for (i, piece) in plan.pieces.iter().enumerate() {
            let whole = solver.carrier(i);
            let along = piece.slide.as_ref().map_or(0.0, |m| if piece.track.is_some() { m.number(pose) } else { 0.0 });
            for (k, bone) in piece.bones.iter().enumerate() {
                let own = match &piece.track {
                    None => whole,
                    Some((path, starts)) => {
                        let (from, to) = (path.at(starts[k]), path.at(starts[k] + along));
                        let turned = DMat3::from_quat(to.1 * from.1.inverse());
                        whole.after(&Move::about(from.0, turned, 1.0, to.0))
                    }
                };
                bones.insert(*bone, Placed { position: own.point(rig.joints[bone]), turn: own.turn, size: own.size });
            }
        }
    }
    Frame { bones, weapon_tip: None, foot_missed_by: vec![], shapes: Vec::new() }
}

/// Something wrong with a part: what, and how much of it in each frame.
pub(crate) enum Fault {
    /// Past a limit, by this much.
    Limit(String, Vec<f64>),
    /// Degrees since the frame before.
    Turn(String, Vec<f64>),
    /// How deep one part is inside another.
    Through(String, Vec<f64>),
}

pub(crate) fn faults(clip: &Clip, rig: &Rig, frames: &[Frame]) -> Vec<Fault> {
    let Some(plan) = &rig.object else { return vec![] };
    let mut out = Vec::new();
    let curves = Curves::new(clip, rig);
    for piece in &plan.pieces {
        for (motor, what) in [(&piece.slide, "slides"), (&piece.turn, "turns"), (&piece.size, "grows")] {
            let Some(motor) = motor else { continue };
            let values = || (0..frames.len()).map(|f| motor.number(&|name| curves.at(name, f as f64)));
            if let Some([low, high]) = motor.limits {
                // What is left of rounding is no fault.
                let over = values().map(|v| (low - v).max(v - high)).map(|v| if v > 1e-6 { v } else { 0.0 }).collect();
                out.push(Fault::Limit(format!("{} {what} past its limits, {low} to {high}", piece.name), over));
            }
            if what == "turns" {
                let step: Vec<f64> = if motor.axis.is_some() {
                    let all: Vec<f64> = values().collect();
                    all.windows(2).map(|w| (w[1] - w[0]).abs()).collect()
                } else {
                    let turns: Vec<DMat3> =
                        (0..frames.len()).map(|f| turn(&curves.at(&motor.channel, f as f64))).collect();
                    let angle =
                        |w: &[DMat3]| DQuat::from_mat3(&w[0]).angle_between(DQuat::from_mat3(&w[1])).to_degrees();
                    turns.windows(2).map(angle).collect()
                };
                let what = format!("{} turns so far in one frame that a game may turn it the other way", piece.name);
                out.push(Fault::Turn(what, std::iter::once(0.0).chain(step).collect()));
            }
        }
    }
    out.extend(overlaps(plan, rig, frames));
    out
}

fn overlaps(plan: &Plan, rig: &Rig, frames: &[Frame]) -> Vec<Fault> {
    let moves = |bone: Bone| -> Vec<Move> {
        let one = |f: &Frame| {
            let placed = &f.bones[&bone];
            Move::about(rig.joints[&bone], placed.turn, placed.size, placed.position)
        };
        frames.iter().map(one).collect()
    };
    let all: Vec<Vec<Vec<Move>>> = plan.pieces.iter().map(|p| p.bones.iter().map(|b| moves(*b)).collect()).collect();
    let count = plan.pieces.len();
    let pairs: Vec<(usize, usize)> = (0..count).flat_map(|i| (i + 1..count).map(move |j| (i, j))).collect();
    let test = |(i, j): (usize, usize)| {
        let (a, b) = (&plan.pieces[i], &plan.pieces[j]);
        if a.through.contains(&j) || b.through.contains(&i) || plan.joined.contains(&(i, j)) {
            return None;
        }
        let mut depth = vec![0.0f64; frames.len()];
        let mut nested = 0.0f64;
        let mut tested = false;
        for (hx, mx) in a.solids.iter().zip(&all[i]) {
            for (hy, my) in b.solids.iter().zip(&all[j]) {
                let (Some(hx), Some(hy)) = (hx.hull(), hy.hull()) else { continue };
                tested = true;
                inside(hx, mx, hy, my, &mut depth);
                inside(hy, my, hx, mx, &mut depth);
                if depth.iter().any(|d| *d > 0.0) {
                    nested = nested.max(rest_depth(hx, hy)).max(rest_depth(hy, hx));
                }
            }
        }
        // Parts built into each other, such as a head on its neck, go as deep when they move.
        depth.iter_mut().for_each(|d| *d = (*d - nested).max(0.0));
        tested.then(|| Fault::Through(format!("{} passes through {}", b.name, a.name), depth))
    };
    pairs.into_par_iter().filter_map(test).collect()
}

/// How deep one part sits in another as the model was made.
fn rest_depth(points: &Hull, solid: &Hull) -> f64 {
    let solid = &solid.solid;
    points.points.iter().fold(0.0, |deepest, p| {
        if solid.distance_to_box(*p) > 0.0 {
            return deepest;
        }
        let deep = solid.distance(*p);
        if deep > deepest && solid.contains(*p) { deep } else { deepest }
    })
}

/// How deep the points of one part get into another. Points that are inside at rest are meant to be there.
fn inside(points: &Hull, of: &[Move], solid: &Hull, at: &[Move], depth: &mut [f64]) {
    let (solid, center, radius) = (&solid.solid, points.solid.center(), points.solid.radius());
    let mut at_rest: HashMap<usize, bool> = HashMap::new();
    for (f, (a, b)) in of.iter().zip(at).enumerate() {
        // From the place at rest to the same place as the solid sees it.
        let seen = b.inverse().after(a);
        // Moving together: nothing new can be found.
        let apart = seen.point(center).distance(center)
            + radius * (seen.turn - DMat3::IDENTITY).to_cols_array().iter().map(|n| n.abs()).sum::<f64>();
        if apart < 1e-9 && seen.size == 1.0 || solid.distance_to_box(seen.point(center)) > radius * seen.size {
            continue;
        }
        for (k, p) in points.points.iter().enumerate() {
            let local = seen.point(*p);
            if solid.distance_to_box(local) > 0.0 {
                continue;
            }
            // Asking how deep is cheaper than asking whether, when it would change nothing.
            let deep = solid.distance(local) * b.size;
            if deep <= depth[f] || !solid.contains(local) {
                continue;
            }
            if !*at_rest.entry(k).or_insert_with(|| solid.contains(*p)) {
                depth[f] = deep;
            }
        }
    }
}

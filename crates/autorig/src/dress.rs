//! What lies over the body goes with it. A small ornament, such as a badge or a buckle, goes as one
//! thing with one place of the body. A garment takes at every point the weights of the body under
//! it, evened out along its own surface. Either stays as heat made it where that bends better.

use std::collections::HashSet;

use animwright_core::shell::{self, Layers};
use glam::Vec3;
use rayon::prelude::*;

use crate::bind::{self, Cut, Gate, HARD, Weights, strongest};
use crate::file::RigFile;
use crate::fingers;
use crate::joints::Bone;
use crate::model::{Model, Surface};
use crate::pieces;
use crate::pose;
use crate::region::Regions;
use crate::volume::Volume;

/// A piece this far across at most is an ornament, in parts of the height.
const SMALL: f32 = 0.1;
/// And one at least this far across can join in the voxels what is apart on the body.
const BRIDGES: f32 = 0.2;
/// How much a point of a garment listens to its neighbours, beside the body under it.
const AGREE: f32 = 0.5;
/// Rounds of that. Each takes a say about one edge farther.
const ROUNDS: usize = 30;

/// A group of loose things that the plain weights deform by this much of its own size is bent out of
/// shape to the eye.
const BENT: f32 = 0.05;
/// What a group that would otherwise be bent may do to the body as one thing: more places than
/// before by this share of its points at most, and nowhere deeper than this share of how far across
/// it is, unless it was so deep before.
const FEW: f32 = 0.25;
const SHALLOW: f32 = 0.4;

/// How many points a group that would be bent has, and how far across it is, in percent of the
/// height.
type Bent = Option<(usize, f32)>;

/// How a shell may be dressed.
/// Makes the weights of the points of what each bone moves, and of which points follow something else.
type Finish<'a> = dyn Fn(&[Vec<f32>], &[bool]) -> Vec<Weights> + 'a;

#[derive(Clone, Copy, PartialEq)]
enum Worn {
    /// As it is.
    No,
    /// As one thing with one place of the body.
    Ornament,
    /// With the body under every point.
    Garment { wide: bool },
}

pub struct Dress<'a> {
    pub file: &'a RigFile,
    pub model: &'a Model,
    pub bones: &'a [Bone],
    pub regions: Option<&'a Regions>,
    pub layers: &'a Layers,
    pub points: &'a [Vec3],
    /// The first point in the same place as each.
    pub first: &'a [usize],
    pub cut: &'a Cut,
    /// Of a stout trunk, where it is one.
    pub trunk: Option<&'a bind::Trunk>,
}

/// What goes wrong in the poses with one thing: in which pose, what, how much, and how deep at worst.
type Harm = Vec<((usize, usize), f32, f32)>;

impl Dress<'_> {
    /// The weights of every point: `plain` ones, or those of a dressed body where they are no worse.
    pub fn choose(
        &self,
        mut heat: Vec<Vec<f32>>,
        plain: Vec<Weights>,
        finish: &Finish,
        split: &dyn Fn(&[Weights]) -> Vec<Vec<Weights>>,
    ) -> Vec<Weights> {
        let worn = self.sort(&heat);
        if worn.iter().all(|w| *w == Worn::No) {
            return plain;
        }
        let shells: Vec<HashSet<usize>> = self.layers.shells().map(|s| s.map(|p| p.0).collect()).collect();
        let edges: Vec<Vec<(usize, usize)>> = self.layers.edges().collect();
        // The points of every shell, and last those of all the rest.
        let mut units: Vec<HashSet<usize>> = shells.clone();
        let worn_points: HashSet<usize> = shells.iter().flatten().copied().collect();
        units.push(self.first.iter().copied().filter(|i| !worn_points.contains(i)).collect());
        let joined = joined(&units, self.layers.joins());
        let measure = |weights: &[Weights]| self.harm(&split(weights), &shells.len(), &edges);
        let of_plain = measure(&plain);
        let unbridged = self.unbridge(&heat, &worn);
        let mut best: Option<(f32, Vec<Weights>)> = None;
        // With the body unbridged under its clothes, and if that does the body harm, with the body as
        // it was. Each keeps of every piece the weights that harm it less, and the better one is taken.
        for body in unbridged.iter().chain([&heat.clone()]) {
            heat.clone_from(body);
            let follows = self.follow(&worn, &mut heat);
            let dressed = finish(&heat, &follows);
            let (dressed, left, body_back) = pick(dressed, &plain, self.first, &units, &joined, &of_plain, &measure);
            if best.as_ref().is_none_or(|b| left < b.0) {
                best = Some((left, dressed));
            }
            if !body_back {
                break;
            }
        }
        best.map_or(plain, |b| b.1)
    }

    /// The weights of every point with those of loose small things set right. A cluster that does
    /// more harm in the poses when it moves as one thing stays as it was.
    pub fn finish(&self, weights: Vec<Weights>, split: &dyn Fn(&[Weights]) -> Vec<Vec<Weights>>) -> Vec<Weights> {
        let mut pinned = weights.clone();
        let clusters = pieces::pin(self, &mut pinned);
        if clusters.is_empty() || !self.layers.any() {
            return pinned;
        }
        let shells: Vec<HashSet<usize>> = self.layers.shells().map(|s| s.map(|p| p.0).collect()).collect();
        let edges: Vec<Vec<(usize, usize)>> = self.layers.edges().collect();
        let measure = |weights: &[Weights]| self.harm(&split(weights), &shells.len(), &edges);
        let (before, after) = (measure(&weights), measure(&pinned));
        // Pinned, a group keeps its shape. Whether plain weights bend it, in the poses and in a stride.
        let mut moved = pose::postures(self.file, self.model, self.bones, &split(&weights));
        moved.extend(pose::stride(self.file, self.model, self.bones, &split(&weights)));
        let moved: Vec<Vec<Vec3>> = moved.into_iter().map(|p| p.into_iter().flatten().collect()).collect();
        for cluster in clusters {
            let bent = (self.bent(&cluster, &moved) > BENT).then(|| {
                let all = cluster.iter().map(|p| self.points[*p]);
                let (low, high) = all.fold((Vec3::MAX, Vec3::MIN), |(l, h), p| (l.min(p), h.max(p)));
                (cluster.len(), low.distance(high) / self.model.height * 100.0)
            });
            let cluster: HashSet<usize> = cluster.into_iter().collect();
            // Its own pieces, and those whose borders are together with them.
            let mut near = cluster.clone();
            near.extend(self.layers.joins().filter(|(a, _)| cluster.contains(a)).map(|(_, b)| b));
            near.extend(self.layers.joins().filter(|(_, b)| cluster.contains(b)).map(|(a, _)| a));
            let of = |harm: &[Harm]| -> Harm {
                let its = shells.iter().zip(harm).filter(|(shell, _)| !shell.is_disjoint(&near));
                its.flat_map(|(_, harm)| harm.iter().copied()).collect()
            };
            if !keeps(&of(&before), &of(&after), bent) {
                for (i, one) in pinned.iter_mut().enumerate() {
                    if cluster.contains(&self.first[i]) {
                        *one = weights[i];
                    }
                }
            }
        }
        pinned
    }

    /// The most that two points of a group come nearer or go apart in any of the poses, in parts of
    /// how far across the group is.
    fn bent(&self, cluster: &[usize], posed: &[Vec<Vec3>]) -> f32 {
        let few: Vec<usize> = cluster.iter().copied().step_by(cluster.len().div_ceil(80).max(1)).collect();
        let mut pairs = Vec::new();
        for (k, a) in few.iter().enumerate() {
            pairs.extend(few[k + 1..].iter().map(|b| (*a, *b, self.points[*a].distance(self.points[*b]))));
        }
        let across = pairs.iter().map(|p| p.2).fold(0.0, f32::max);
        let worst = posed
            .iter()
            .flat_map(|posed| pairs.iter().map(|(a, b, rest)| (posed[*a].distance(posed[*b]) - rest).abs()))
            .fold(0.0, f32::max);
        worst / across.max(self.model.height * 1e-3)
    }

    /// The name of the mesh that a point belongs to.
    fn mesh(&self, mut point: usize) -> &str {
        for part in &self.model.parts {
            if point < part.points.len() {
                return &part.name;
            }
            point -= part.points.len();
        }
        ""
    }

    /// What each shell is. One that is a marked region of its own, or has fingers of its own, stays as
    /// it is, and so does a large one that heat gives nearly to one bone, such as a shield. Whether it is
    /// a mesh of its own or an island of one makes no difference to a garment.
    fn sort(&self, heat: &[Vec<f32>]) -> Vec<Worn> {
        let digit = |b: &Bone| ["l", "r"].iter().any(|s| fingers::is_finger(&b.name, s));
        let digits: Vec<bool> = self.bones.iter().map(digit).collect();
        let marked = |p: usize| self.regions.is_some_and(|r| r.is_woven(p) || r.only(p).is_some());
        let points: Vec<Vec<usize>> = self.layers.shells().map(|s| s.map(|p| p.0).collect()).collect();
        let tucked = pieces::tucked(self, &points);
        self.layers
            .shells()
            .enumerate()
            .map(|(k, shell)| {
                let under: Vec<_> = shell.collect();
                let fingered: f32 = under
                    .iter()
                    .map(|(p, ..)| heat.iter().zip(&digits).filter(|d| *d.1).map(|d| d.0[*p]).sum::<f32>())
                    .sum();
                if under.iter().any(|(p, ..)| marked(*p)) || fingered > under.len() as f32 * 0.3 {
                    return Worn::No;
                }
                let first = under.first().map(|u| self.points[u.0]).unwrap_or_default();
                let (low, high) =
                    under.iter().fold((first, first), |(l, h), u| (l.min(self.points[u.0]), h.max(self.points[u.0])));
                let across = low.distance(high) / self.model.height;
                // What is tucked under something is a garment, however small: it bends with what covers it.
                if across < SMALL && !tucked[k] {
                    // A small one that lies on its own mesh may be a part of the body, such as an eye or a
                    // brow. Loose small things are seen to afterwards.
                    let own = under.first().map(|u| self.mesh(u.0)).unwrap_or_default();
                    let on_itself = under.iter().filter(|u| self.mesh(u.1[0].0) == own).count() * 2 > under.len();
                    return if on_itself { Worn::No } else { Worn::Ornament };
                }
                let mut sums = vec![0f32; self.bones.len()];
                for (p, ..) in &under {
                    let own = strongest(heat.iter().enumerate().map(|(b, w)| (b as u16, w[*p])));
                    own.iter().for_each(|(b, w)| sums[*b as usize] += w);
                }
                if sums.into_iter().fold(0.0, f32::max) > HARD * under.len() as f32 {
                    return Worn::No;
                }
                Worn::Garment { wide: across >= BRIDGES }
            })
            .collect()
    }

    /// Gives the worn shells their weights, and returns which points have them.
    fn follow(&self, worn: &[Worn], weights: &mut [Vec<f32>]) -> Vec<bool> {
        let mut follows = vec![false; self.points.len()];
        let near = self.layers.near();
        // How much each point of a garment is held by the body under it.
        let mut held = vec![0.0; self.points.len()];
        let mut beside = Vec::new();
        for ((shell, edges), worn) in self.layers.shells().zip(self.layers.edges()).zip(worn) {
            let shell: Vec<_> = shell.collect();
            let body = |bone: &[f32], place: &[(usize, f32); 3]| place.iter().map(|(c, w)| bone[*c] * w).sum::<f32>();
            match worn {
                Worn::No => {}
                Worn::Ornament => {
                    let sum: Vec3 = shell.iter().map(|s| self.points[s.0]).sum();
                    let middle = sum / shell.len().max(1) as f32;
                    let far = |s: &(usize, [(usize, f32); 3], f32)| self.points[s.0].distance_squared(middle);
                    let on = shell.iter().filter(|s| s.2 <= near);
                    let Some(anchor) = on.min_by(|a, b| far(a).total_cmp(&far(b))) else { continue };
                    for bone in weights.iter_mut() {
                        let one = body(bone, &anchor.1);
                        shell.iter().for_each(|s| bone[s.0] = one);
                    }
                    shell.iter().for_each(|s| follows[s.0] = true);
                }
                Worn::Garment { .. } => {
                    for (p, place, far) in &shell {
                        // What hangs free of the body goes with the nearest of the garment that does not.
                        held[*p] = (2.0 - far / near).clamp(0.0, 1.0);
                        follows[*p] = true;
                        if held[*p] > 0.0 {
                            weights.iter_mut().for_each(|bone| bone[*p] = body(bone, place));
                        }
                    }
                    beside.extend(edges);
                }
            }
        }
        // Garments whose borders are together, such as a sleeve and a shirt, have to agree as well.
        beside.extend(self.layers.joins().filter(|(a, b)| a != b && follows[*a] && follows[*b]));
        agree(&beside, &held, weights);
        follows
    }

    /// Clothes join up in the voxels what is apart on the body, an arm and the side for one, and heat
    /// then crosses over. Two quick solves in large cubes, with the clothes and without, show how
    /// much of each bone a point under them has only thanks to them, and it loses that. A body that
    /// is open under its clothes leaks without them, and that is not taken up. None when nothing
    /// worn is wide enough to join anything.
    fn unbridge(&self, heat: &[Vec<f32>], worn: &[Worn]) -> Option<Vec<Vec<f32>>> {
        if !worn.contains(&Worn::Garment { wide: true }) {
            return None;
        }
        let worn: Vec<bool> = worn.iter().map(|w| *w != Worn::No).collect();
        let under = self.layers.under(&worn);
        let under: Vec<usize> = (0..under.len()).filter(|p| under[*p]).collect();
        let points: Vec<Vec3> = under.iter().map(|p| self.points[*p]).collect();
        let rigid = |name: &str| self.file.rigid.contains_key(name);
        let dressed: Vec<&Surface> = self.model.parts.iter().filter(|p| !rigid(&p.name)).collect();
        let naked = self.without(&self.layers.triangles_of(&worn));
        let solve = |parts: &[&Surface]| {
            let volume = Volume::coarse(parts);
            let gate = Gate {
                passes: &|a, b| self.regions.is_none_or(|r| r.passes(&volume, self.model.height, a, b)),
                feels: &|point, cube| self.regions.is_none_or(|r| r.feels(under[point], cube.0, cube.1)),
            };
            let (names, mut heat) =
                bind::warm(&volume, self.bones, self.model.height * bind::BLUR, &points, &gate, &|| ());
            let sums: Vec<f32> = (0..points.len()).map(|i| heat.iter().map(|h| h[i]).sum()).collect();
            heat.iter_mut().for_each(|h| h.iter_mut().zip(&sums).for_each(|(h, s)| *h /= s.max(1e-6)));
            (names, heat)
        };
        let naked: Vec<&Surface> = naked.iter().collect();
        let ((names, dressed), (_, naked)) = rayon::join(|| solve(&dressed), || solve(&naked));
        let mut out = heat.to_vec();
        for (k, p) in under.iter().enumerate() {
            let before: f32 = out.iter().map(|w| w[*p]).sum();
            let kept: Vec<(usize, f32)> = names
                .iter()
                .enumerate()
                .map(|(n, b)| {
                    let (with, without) = (dressed[n][k], naked[n][k]);
                    (usize::from(*b), if with > without { without / with } else { 1.0 })
                })
                .collect();
            let after: f32 = kept.iter().map(|(b, f)| out[*b][*p] * f).sum::<f32>();
            let others: f32 = before - kept.iter().map(|(b, _)| out[*b][*p]).sum::<f32>();
            // What would lose nearly all says nothing.
            if after + others > before * 0.2 {
                let scale = before / (after + others);
                kept.iter().for_each(|(b, f)| out[*b][*p] *= f);
                out.iter_mut().for_each(|w| w[*p] *= scale);
            }
        }
        Some(out)
    }

    /// The surfaces of the model without the worn triangles, which are counted through all of them.
    fn without(&self, worn: &[bool]) -> Vec<Surface> {
        let mut at = 0;
        self.model
            .parts
            .iter()
            .map(|part| {
                let mut bare = part.clone();
                let kept = part.triangles.iter().zip(&worn[at..]).filter(|t| !*t.1);
                bare.triangles = kept.map(|t| *t.0).collect();
                at += part.triangles.len();
                bare
            })
            .filter(|p| !self.file.rigid.contains_key(&p.name) && !p.triangles.is_empty())
            .collect()
    }

    /// What goes wrong in the poses: with each shell, and last with all the rest of the skin.
    fn harm(&self, weights: &[Vec<Weights>], shells: &usize, edges: &[Vec<(usize, usize)>]) -> Vec<Harm> {
        let mut shell_of = std::collections::HashMap::new();
        for (k, edges) in edges.iter().enumerate() {
            edges.iter().for_each(|(a, b)| {
                shell_of.insert(*a, k);
                shell_of.insert(*b, k);
            });
        }
        let swings = |p: usize| self.regions.is_some_and(|r| p < r.of_point.len() && r.is_woven(p));
        let mut out: Vec<Harm> = vec![Vec::new(); shells + 1];
        for (pose, posed) in pose::postures(self.file, self.model, self.bones, weights).iter().enumerate() {
            let posed: Vec<Vec3> = posed.iter().flatten().copied().collect();
            let mut torn = vec![0.0; shells + 1];
            let mut base = 0;
            for (part, mesh) in self.model.parts.iter().enumerate() {
                for (t, corners) in mesh.triangles.iter().enumerate() {
                    if self.cut.get(part).is_some_and(|c| c[t]) {
                        continue;
                    }
                    let [a, b, c] = corners.map(|i| base + i as usize);
                    for (a, b) in [(a, b), (b, c), (c, a)] {
                        let long = self.points[a].distance(self.points[b]);
                        if pose::is_torn(long, posed[a].distance(posed[b]), self.model.height) {
                            torn[shell_of.get(&self.first[a]).copied().unwrap_or(*shells)] += 1.0;
                        }
                    }
                }
                base += mesh.points.len();
            }
            for (k, edges) in torn.iter().enumerate().filter(|t| *t.1 >= 3.0) {
                out[k].push(((pose, 0), *edges, 0.0));
            }
            for (k, harm, places, worst) in self.layers.by_shell(&posed, self.cut, &swings) {
                let (amount, worst) = match harm {
                    shell::Harm::Crushed => (100.0 - worst, 100.0 - worst),
                    _ => (places as f32, worst),
                };
                out[k].push(((pose, harm as usize + 1), amount, worst));
            }
        }
        out
    }
}

/// Whether a cluster may move as one thing. One that keeps its shape either way does if in no pose
/// any kind of harm gets more places or goes deeper, and where there is harm, some of it gets better.
/// One that plain weights would bend does unless it then lifts off where it did not, comes apart, or
/// lets the body deep through it.
fn keeps(before: &[((usize, usize), f32, f32)], after: &[((usize, usize), f32, f32)], bent: Bent) -> bool {
    // Of each pose and kind, the places of all pieces together and the worst of them.
    let sum = |harm: &[((usize, usize), f32, f32)]| {
        let mut out = std::collections::BTreeMap::<(usize, usize), (f32, f32)>::new();
        for (what, places, worst) in harm {
            let one = out.entry(*what).or_default();
            *one = (one.0 + places, one.1.max(*worst));
        }
        out
    };
    let (before, after) = (sum(before), sum(after));
    let worse = after.iter().any(|(what, now)| {
        let was = before.get(what).copied().unwrap_or_default();
        let more = now.0 > was.0;
        let deeper = now.1 > was.1 * 1.001;
        let Some((points, across)) = bent else { return more || deeper };
        let deep = deeper && now.1 > across * SHALLOW;
        match what.1 {
            // Torn edges.
            0 => more,
            THROUGH => now.0 > was.0 + points as f32 * FEW || deep,
            CRUSHED => deeper && now.1 > 50.0,
            // Lifted off the body, or apart from what is beside it.
            _ => was.0 == 0.0 || deep,
        }
    });
    !worse && (bent.is_some() || before != after || before.is_empty())
}

/// The kinds of harm as `Dress::harm` numbers them: torn edges are none, then as the shells say.
const THROUGH: usize = shell::Harm::Through as usize + 1;
const CRUSHED: usize = shell::Harm::Crushed as usize + 1;

/// Which units have points whose borders are together with each.
fn joined(units: &[HashSet<usize>], joins: impl Iterator<Item = (usize, usize)>) -> Vec<Vec<usize>> {
    let unit: std::collections::HashMap<usize, usize> =
        units.iter().enumerate().flat_map(|(k, u)| u.iter().map(move |p| (*p, k))).collect();
    let mut out = vec![Vec::new(); units.len()];
    for (a, b) in joins {
        if let (Some(a), Some(b)) = (unit.get(&a), unit.get(&b))
            && a != b
        {
            out[*a].push(*b);
            out[*b].push(*a);
        }
    }
    out
}

/// The dressed weights, with the plain ones for every unit that dressing does more harm than it does
/// plain. The last unit is the body. Harm in one unit takes nothing from the others. Returns the
/// weights, the harm that is left in all, and whether the body went back.
fn pick(
    mut dressed: Vec<Weights>,
    plain: &[Weights],
    first: &[usize],
    units: &[HashSet<usize>],
    joined: &[Vec<usize>],
    of_plain: &[Harm],
    measure: &dyn Fn(&[Weights]) -> Vec<Harm>,
) -> (Vec<Weights>, f32, bool) {
    let mut back = vec![false; units.len()];
    loop {
        let harm = measure(&dressed);
        let bad: Vec<usize> = (0..units.len()).filter(|k| worse(&harm[*k], &of_plain[*k])).collect();
        let mut next: Vec<usize> = bad.iter().copied().filter(|k| !back[*k]).collect();
        // What is worse though it is plain already is so because of a neighbour.
        if next.is_empty() {
            next = bad.iter().flat_map(|k| &joined[*k]).copied().filter(|k| !back[*k]).collect();
        }
        if next.is_empty() && !bad.is_empty() {
            next = (0..units.len()).filter(|k| !back[*k]).collect();
        }
        if next.is_empty() {
            return (dressed, total(&harm), back[units.len() - 1]);
        }
        for k in next {
            back[k] = true;
            for (i, weights) in dressed.iter_mut().enumerate() {
                if units[k].contains(&first[i]) {
                    *weights = plain[i];
                }
            }
        }
    }
}

fn total(harm: &[Harm]) -> f32 {
    harm.iter().flatten().map(|h| h.1).sum()
}

/// Whether something new goes wrong, or more in all.
fn worse(now: &Harm, before: &Harm) -> bool {
    let new = now.iter().any(|(what, ..)| !before.iter().any(|b| b.0 == *what));
    let sum = |h: &Harm| h.iter().map(|h| h.1).sum::<f32>();
    !now.is_empty() && (new || sum(now) > sum(before))
}

/// Evens out the weights along the surface of garments. A point gives its neighbours the more say,
/// the less the body under it holds it.
fn agree(edges: &[(usize, usize)], held: &[f32], weights: &mut [Vec<f32>]) {
    let mut beside: std::collections::BTreeMap<usize, Vec<usize>> = Default::default();
    for (a, b) in edges {
        beside.entry(*a).or_default().push(*b);
        beside.entry(*b).or_default().push(*a);
    }
    weights.par_iter_mut().for_each(|w| {
        if beside.keys().all(|p| w[*p] == 0.0) {
            return;
        }
        let under: Vec<f32> = beside.keys().map(|p| w[*p]).collect();
        for _ in 0..ROUNDS {
            let even = |((p, all), own): ((&usize, &Vec<usize>), &f32)| {
                let around = all.iter().map(|n| w[*n]).sum::<f32>() / all.len() as f32;
                (held[*p] * own + AGREE * around) / (held[*p] + AGREE)
            };
            let next: Vec<f32> = beside.iter().zip(&under).map(even).collect();
            beside.keys().zip(next).for_each(|(p, v)| w[*p] = v);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn harm_in_one_piece_takes_nothing_from_the_others() {
        // Three shells and the body, a point each. The second one is torn when dressed, the third one
        // gains by it, and the body has one harm either way.
        let w = |bone: u16| [(bone, 1.0), (0, 0.0), (0, 0.0), (0, 0.0)];
        let (plain, dressed) = (vec![w(0); 4], vec![w(1); 4]);
        let first = [0, 1, 2, 3];
        let units: Vec<HashSet<usize>> = first.iter().map(|p| HashSet::from([*p])).collect();
        let joined = vec![Vec::new(); 4];
        let measure = |weights: &[Weights]| -> Vec<Harm> {
            let harm = |yes: bool| if yes { vec![((0, 1), 5.0, 1.0)] } else { Vec::new() };
            vec![harm(false), harm(weights[1][0].0 == 1), harm(weights[2][0].0 == 0), harm(true)]
        };
        let of_plain = measure(&plain);
        let (picked, left, body_back) = pick(dressed, &plain, &first, &units, &joined, &of_plain, &measure);
        assert_eq!(picked, [w(1), w(0), w(1), w(1)]);
        assert_eq!((left, body_back), (5.0, false));
    }

    #[test]
    fn a_cluster_stays_as_it_was_unless_it_does_no_more_harm() {
        let (squat, turn, lifted, through) = (0, 2, 2, 1);
        let before = [((squat, through), 13.0, 2.4)];
        let strict = |before: &[_], after: &[_]| keeps(before, after, None);
        // Fewer places but deeper, and fewer of one kind with another one new.
        assert!(!strict(&before, &[((squat, through), 12.0, 3.3)]));
        assert!(!strict(&before, &[((squat, through), 2.0, 1.0), ((squat, lifted), 4.0, 3.3)]));
        // More places though shallower, harm in another pose, and a tie.
        assert!(!strict(&[((squat, through), 4.0, 1.1)], &[((squat, through), 9.0, 1.0)]));
        assert!(!strict(&before, &[((turn, through), 1.0, 0.5)]));
        assert!(!strict(&before, &before));
        // Better, and nothing wrong either way, as with what is far from the body.
        assert!(strict(&before, &[((squat, through), 12.0, 2.4)]));
        assert!(strict(&before, &[]) && strict(&[], &[]));
    }

    #[test]
    fn a_thing_that_would_be_bent_is_pinned_at_a_small_cost() {
        let (squat, turn, torn, through, lifted, crushed) = (0, 2, 0, THROUGH, 2, CRUSHED);
        // A net at a hip, of 104 points and 12 percent of the height across: nothing wrong plain,
        // the belly a little through it as one thing.
        let net = [((squat, through), 11.0, 3.4), ((squat, through), 4.0, 2.8)];
        let (strict, its) = (None, Some((104, 11.8)));
        assert!(!keeps(&[], &net, strict) && keeps(&[], &net, its));
        // The same harm to a group of half the points or half the size is too much.
        assert!(!keeps(&[], &net, Some((52, 11.8))) && !keeps(&[], &net, Some((104, 6.0))));
        // A priestess: thirteen crushed places for five shallow ones through.
        let (before, after) = ([((turn, crushed), 13.0, 13.0)], [((turn, through), 5.0, 1.0)]);
        assert!(!keeps(&before, &after, strict) && keeps(&before, &after, Some((40, 6.0))));
        assert!(keeps(&[((squat, through), 4.0, 1.1)], &[((squat, through), 9.0, 1.0)], Some((40, 6.0))));
        // A soldier: a pouch that lifts off the hips stays where it was, bent or not.
        let before = [((squat, through), 13.0, 2.4)];
        let after = [((squat, through), 2.0, 1.0), ((squat, lifted), 4.0, 3.3)];
        assert!(!keeps(&before, &after, its));
        // So does what sinks deep, or is torn.
        assert!(!keeps(&before, &[((squat, through), 8.0, 6.0)], its));
        assert!(!keeps(&before, &[((squat, torn), 3.0, 0.0)], its));
    }
}

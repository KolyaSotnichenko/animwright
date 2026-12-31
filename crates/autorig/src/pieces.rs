//! Pieces that are not joined to the rest, whether each is a mesh of its own or an island of one.
//!
//! Small things that are stacked or hang together, such as a badge with what is pinned on it or a
//! net, are far from every bone and each gets other weights of the body under it, so they sink in,
//! are pressed flat and come apart. Each such cluster moves as one thing with one place.

use animwright_core::shell;
use glam::Vec3;
use rayon::prelude::*;

use crate::bind::{Weights, strongest};
use crate::dress::Dress;
use crate::fingers;

/// A piece this far across at most is small, in parts of the height.
const SMALL: f32 = 0.12;
/// Surfaces this near touch.
const TOUCH: f32 = 0.004;
/// One small piece lies on another when this share of the surface of the smaller one touches it.
const LYING: f32 = 0.15;
/// A strand has less surface than this share of the square of how far across it is. Strands hang
/// together by touching alone, as those of a net do.
const STRAND: f32 = 0.8;
/// What lies on something adds little to it: together they are this much across at most, in shares
/// of the larger one.
const COMPACT: f32 = 1.5;
/// A piece is tucked under others when they cover this share of it, this far out at most.
const COVERED: f32 = 0.6;
const OVER: f32 = 0.03;
/// But what grows to more than this is no one thing.
const LARGE: f32 = 0.25;
/// And a cluster farther than this from everything else stays as it is.
const FREE: f32 = 0.07;
/// A thing lies on a solid when this share of its surface is inside it or within its own thickness
/// of it. A block that only rests on one has less than half there.
const MOSTLY: f32 = 0.6;
/// However thin a thing is, this near in parts of the height counts.
const ALONG: f32 = 0.015;
/// What is thicker than this lies on nothing: it is one hard thing.
const DEEPEST: f32 = 0.05;
/// What hangs by a stalk is this many times as thick as the stalk, or more: a fruit and not the next
/// link of a chain.
const PLUMP: f32 = 2.0;
/// A small thing with this share of it on a lying piece sits on that piece: a snap on a flap.
const SITS: f32 = 0.3;
/// Such a thing is this much as far across as the piece at most, or the two only lie side by side.
const DOT: f32 = 0.5;
/// What is this much as far across as what it lies on at the waist, or less, is a small thing on it,
/// however large it is beside the whole body: a buckle and not a pocket.
const ON_IT: f32 = 0.35;
/// Two parts of what hangs are fixed to each other when this share of one touches the other, or the
/// end of a strand touches another strand. Less is one brushing the other.
const JOIN: f32 = 0.1;
/// How near counts as touching there.
const CONTACT: f32 = 0.006;
/// A bone runs through a piece lengthwise when the piece goes round it along this share of it.
const LENGTHWISE: f32 = 0.5;
/// A net or a tassel has at least this many strands.
const STRANDS: usize = 3;
/// A snap on a flap on a pocket is three steps from the garment.
const STEPS: usize = 3;
/// A thing that this many smaller ones sit on is a thing of its own.
const CARRIED: usize = 3;
/// Weights that differ from those under the cluster by no more than this share move nearly alike.
const NEARLY: f32 = 0.25;

type Box3 = (Vec3, Vec3);

/// Pieces that move as one thing, each with places on its surface.
type Group = Vec<(usize, Vec<Vec3>)>;

fn bounds(points: &[Vec3], of: &[usize]) -> Box3 {
    let all = of.iter().map(|p| points[*p]);
    all.fold((Vec3::MAX, Vec3::MIN), |(l, h), p| (l.min(p), h.max(p)))
}

/// The surface of a piece: its triangles, the places on it that stand for equal shares of them, and
/// how large it is.
struct Skin {
    triangles: Vec<[Vec3; 3]>,
    places: Vec<(Vec3, Vec3, f32)>,
    area: f32,
}

impl Skin {
    fn new(triangles: Vec<[Vec3; 3]>) -> Self {
        let mut places = Vec::new();
        for [a, b, c] in &triangles {
            let normal = (*b - *a).cross(*c - *a);
            let (middle, area) = ((*a + *b + *c) / 3.0, normal.length() / 2.0);
            let spread = [middle, middle.lerp(*a, 0.6), middle.lerp(*b, 0.6), middle.lerp(*c, 0.6)];
            places.extend(spread.map(|p| (p, normal.normalize_or_zero(), area / 4.0)));
        }
        let area = places.iter().map(|p| p.2).sum();
        Self { triangles, places, area }
    }

    fn touches(&self, p: Vec3, near: f32) -> bool {
        self.triangles.iter().any(|[a, b, c]| {
            let share = shell::nearest(p, *a, *b, *c);
            p.distance_squared(*a * share[0] + *b * share[1] + *c * share[2]) <= near * near
        })
    }

    /// The share of this surface that touches the other.
    fn on(&self, other: &Self, near: f32) -> f32 {
        let touching: f32 = self.places.iter().filter(|p| other.touches(p.0, near)).map(|p| p.2).sum();
        touching / self.area.max(1e-12)
    }

    /// The share of this surface that has another in front of it, seen from the bones.
    fn covered(&self, by: &[Vec<[Vec3; 3]>], lines: &[(Vec3, Vec3)], far: f32) -> f32 {
        let outward = |p: Vec3| {
            let on = |(a, b): &(Vec3, Vec3)| {
                let along = *b - *a;
                *a + along * ((p - *a).dot(along) / along.length_squared().max(1e-12)).clamp(0.0, 1.0)
            };
            let nearest = lines.iter().map(on).min_by(|a, b| p.distance_squared(*a).total_cmp(&p.distance_squared(*b)));
            nearest.map_or(Vec3::ZERO, |n| (p - n).normalize_or_zero())
        };
        // Only the side that looks away from the bones says whether something lies over it.
        let outer: Vec<_> =
            self.places.iter().map(|p| (p, outward(p.0))).filter(|(p, way)| p.1.dot(*way).abs() > 0.5).collect();
        // Only what comes within reach is looked through, for a model may have very many triangles.
        let span = |of: &mut dyn Iterator<Item = Vec3>| {
            of.fold((Vec3::MAX, Vec3::MIN), |(low, high), p| (low.min(p), high.max(p)))
        };
        let (low, high) = span(&mut self.places.iter().map(|p| p.0));
        let (low, high) = (low - Vec3::splat(far * 1.1), high + Vec3::splat(far * 1.1));
        let within = |t: &&[Vec3; 3]| {
            let (from, to) = span(&mut t.iter().copied());
            to.cmpge(low).all() && from.cmple(high).all()
        };
        let by: Vec<&[Vec3; 3]> = by.iter().flatten().filter(within).collect();
        let under = |p: Vec3, way: Vec3| by.iter().any(|t| ray(p + way * far * 0.02, way, t).is_some_and(|d| d < far));
        let all: f32 = outer.iter().map(|o| o.0.2).sum();
        let covered: f32 = outer.iter().filter(|(p, way)| under(p.0, *way)).map(|o| o.0.2).sum();
        covered / all.max(1e-12)
    }
}

/// Whether a point is inside what these triangles close off: most of three rays from it leave through
/// them an odd number of times, so that a hole for an arm or a head does not mislead.
fn inside(p: Vec3, (low, high): (Vec3, Vec3), triangles: &[[Vec3; 3]]) -> bool {
    let ways = [Vec3::new(0.91, 0.33, 0.25), Vec3::new(-0.29, 0.21, 0.93), Vec3::new(-0.37, -0.89, -0.27)];
    let odd = |way: &&Vec3| triangles.iter().filter(|t| ray(p, **way, t).is_some()).count() % 2 == 1;
    p.cmpge(low).all() && p.cmple(high).all() && ways.iter().filter(odd).count() >= 2
}

/// How far along a ray a triangle is.
fn ray(from: Vec3, way: Vec3, [a, b, c]: &[Vec3; 3]) -> Option<f32> {
    let (one, two) = (*b - *a, *c - *a);
    let across = way.cross(two);
    let det = one.dot(across);
    if det.abs() < 1e-12 {
        return None;
    }
    let to = from - *a;
    let u = to.dot(across) / det;
    let again = to.cross(one);
    let v = way.dot(again) / det;
    let far = two.dot(again) / det;
    (u >= 0.0 && v >= 0.0 && u + v <= 1.0 && far > 0.0).then_some(far)
}

/// The triangles of every group of points.
fn surfaces(dress: &Dress, group: &[usize], count: usize) -> Vec<Vec<[Vec3; 3]>> {
    let mut out = vec![Vec::new(); count];
    let mut base = 0;
    for part in &dress.model.parts {
        for t in &part.triangles {
            let t = t.map(|i| dress.first[base + i as usize]);
            if group[t[0]] < count {
                out[group[t[0]]].push(t.map(|i| dress.points[i]));
            }
        }
        base += part.points.len();
    }
    out
}

fn lines(dress: &Dress) -> Vec<(Vec3, Vec3)> {
    dress.bones.iter().flat_map(|b| b.lines.iter().copied()).collect()
}

fn find(cluster: &mut [usize], mut i: usize) -> usize {
    while cluster[i] != i {
        cluster[i] = cluster[cluster[i]];
        i = cluster[i];
    }
    i
}

/// Whether a piece goes round a bone and along much of it.
fn lengthwise(points: &[Vec3], piece: &[usize], lines: &[(Vec3, Vec3)]) -> bool {
    lines.iter().any(|(a, b)| {
        let long = a.distance(*b);
        let way = (*b - *a) / long.max(1e-12);
        let side = way.any_orthonormal_vector();
        let other = way.cross(side);
        let (mut quarters, mut from, mut to) = (0u8, f32::MAX, f32::MIN);
        for p in piece {
            let at = points[*p] - *a;
            let along = at.dot(way);
            let aside = at - way * along;
            if along >= 0.0 && along <= long && aside.length() < long {
                quarters |= 1 << (usize::from(aside.dot(side) > 0.0) + 2 * usize::from(aside.dot(other) > 0.0));
                (from, to) = (from.min(along), to.max(along));
            }
        }
        quarters == 15 && to - from >= long * LENGTHWISE
    })
}

/// How much a closed piece holds. An open sheet holds nothing.
fn volume(triangles: &[[Vec3; 3]], open: bool) -> f32 {
    if open || triangles.is_empty() {
        return 0.0;
    }
    let middle = triangles.iter().map(|t| t[0]).sum::<Vec3>() / triangles.len() as f32;
    let sixth = |[a, b, c]: &[Vec3; 3]| (*a - middle).dot((*b - middle).cross(*c - middle)) / 6.0;
    f32::abs(triangles.iter().map(sixth).sum())
}

/// How thick a piece is: how far it is through it, inward from a place of its surface, at the middle
/// one of its surface. An open sheet has no thickness.
fn thickness(triangles: &[[Vec3; 3]], open: bool) -> f32 {
    if open {
        return 0.0;
    }
    let places = Skin::new(triangles.to_vec()).places;
    let step = places.len().div_ceil(200).max(1);
    let through = |(p, normal, area): &(Vec3, Vec3, f32)| {
        let far = |way: Vec3| {
            let hits = triangles.iter().filter_map(|t| ray(*p + way * 1e-5, way, t));
            hits.min_by(f32::total_cmp)
        };
        // A mirrored piece may be wound the other way round.
        far(-*normal).or_else(|| far(*normal)).map(|d| (d, *area))
    };
    let mut found: Vec<(f32, f32)> = places.iter().step_by(step).filter_map(through).collect();
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    // The middle one by area, so that the rim of a disc counts for as little as there is of it.
    let half = found.iter().map(|f| f.1).sum::<f32>() / 2.0;
    let mut under = 0.0;
    let middle = found.iter().find(|f| {
        under += f.1;
        under >= half
    });
    middle.map_or(0.0, |f| f.0)
}

/// Which of these pieces, each given by its points, are small and mostly tucked under larger ones.
pub fn tucked(dress: &Dress, pieces: &[Vec<usize>]) -> Vec<bool> {
    let height = dress.model.height;
    let small = |of: &[usize]| {
        let (low, high) = bounds(dress.points, of);
        low.distance(high) < height * SMALL
    };
    let groups = |all: &mut dyn Iterator<Item = (usize, &[usize])>, count: usize| {
        let mut group = vec![usize::MAX; dress.points.len()];
        all.for_each(|(k, of)| of.iter().for_each(|p| group[*p] = k));
        surfaces(dress, &group, count)
    };
    let mut own = pieces.iter().enumerate().filter(|(_, of)| small(of)).map(|(k, of)| (k, of.as_slice()));
    let own = groups(&mut own, pieces.len());
    let mut large = dress.layers.islands().filter(|of| !small(of)).map(|of| (0, of));
    let large = groups(&mut large, 1);
    let lines = lines(dress);
    let one = |triangles: Vec<[Vec3; 3]>| {
        !triangles.is_empty() && Skin::new(triangles).covered(&large, &lines, height * OVER) >= COVERED
    };
    own.into_par_iter().map(one).collect()
}

/// Gives every cluster of small loose pieces the weights of one place of what is under it, and
/// returns the points of each cluster that it moved so.
pub fn pin(dress: &Dress, weights: &mut [Weights]) -> Vec<Vec<usize>> {
    let (model, points, layers) = (dress.model, dress.points, dress.layers);
    let height = model.height;
    let lines = lines(dress);
    let through = |(low, high): Box3| {
        lines.iter().any(|(a, b)| {
            (0..=50).any(|i| {
                let p = a.lerp(*b, i as f32 / 50.0);
                p.cmpge(low).all() && p.cmple(high).all()
            })
        })
    };
    let hand = |b: u16| {
        let name = dress.bones[usize::from(b)].name.as_str();
        name.starts_with("hand_") || ["l", "r"].iter().any(|side| fingers::is_finger(name, side))
    };
    let marked = |p: usize| dress.regions.is_some_and(|r| r.is_woven(p) || r.only(p).is_some());
    let islands: Vec<&[usize]> = layers.islands().collect();
    let boxes: Vec<Box3> = islands.iter().map(|i| bounds(points, i)).collect();
    let mut island = vec![usize::MAX; points.len()];
    islands.iter().enumerate().for_each(|(i, all)| all.iter().for_each(|p| island[*p] = i));
    let triangles = surfaces(dress, &island, islands.len());
    let across = |i: usize| boxes[i].0.distance(boxes[i].1);
    let area = |i: usize| triangles[i].iter().map(|[a, b, c]| (*b - *a).cross(*c - *a).length() / 2.0).sum::<f32>();
    // What can lie over something, or under something.
    let large: Vec<Vec<[Vec3; 3]>> =
        (0..islands.len()).filter(|i| across(*i) >= height * SMALL).map(|i| triangles[i].clone()).collect();
    let open = |i: usize| {
        let mut edges = std::collections::HashMap::<[[u32; 3]; 2], usize>::new();
        for [a, b, c] in &triangles[i] {
            for (a, b) in [(a, b), (b, c), (c, a)] {
                let (a, b) = (a.to_array().map(f32::to_bits), b.to_array().map(f32::to_bits));
                if a != b {
                    *edges.entry([a.min(b), a.max(b)]).or_default() += 1;
                }
            }
        }
        edges.values().any(|n| *n == 1)
    };
    let plain = |i: usize| {
        let of_a_hand: f32 = islands[i].iter().flat_map(|p| weights[*p]).filter(|w| hand(w.0)).map(|w| w.1).sum();
        of_a_hand < islands[i].len() as f32 * 0.3 && !islands[i].iter().any(|p| marked(*p))
    };
    let stout = dress.trunk.filter(|t| t.stout);
    let goes_round = |i: usize| stout.is_some_and(|t| islands[i].iter().any(|p| t.round[*p]));
    // What the piece is, whatever it is modelled like. A garment or a limb goes round the trunk or has
    // a bone running through it, as a shirt, a sleeve and a leg of shorts do.
    let garment: Vec<bool> = (0..islands.len())
        .into_par_iter()
        .map(|i| {
            stout.is_some_and(|t| {
                goes_round(i) || islands[i].iter().any(|p| t.sleeved[*p]) || lengthwise(points, islands[i], &lines)
            })
        })
        .collect();
    let strand = |i: usize| area(i) < across(i).powi(2) * STRAND;
    // Whether a piece moves mostly with these bones.
    let moves_with = |i: usize, names: &[&str]| {
        let of = |p: &usize| {
            let named = |w: &&(u16, f32)| names.iter().any(|n| dress.bones[usize::from(w.0)].name.starts_with(n));
            weights[*p].iter().filter(named).map(|w| w.1).sum::<f32>()
        };
        islands[i].iter().map(of).sum::<f32>() > islands[i].len() as f32 * 0.5
    };
    // Which things lie on a garment, or on what lies on one, such as a flap on a pocket and a snap on
    // the flap: how far from the garment each is in such steps. Straps, collars and pockets are half
    // sunk into what carries them, so inside counts like near.
    // What moves with an arm and yet lies on what goes round the trunk, as a strap on top of a shoulder
    // does: the sleeve under it takes it along, and it is not held.
    let mut shouldered = vec![false; islands.len()];
    if stout.is_some() {
        let cloth = layers.surface(height * DEEPEST, &|i| garment[i] && goes_round(i));
        for i in (0..islands.len()).filter(|i| !garment[*i] && plain(*i)) {
            if !moves_with(i, &["upperarm", "lowerarm", "hand"]) {
                continue;
            }
            let thick = thickness(&triangles[i], open(i)).max(height * ALONG);
            let lies = islands[i].iter().filter(|p| cloth.spot(points[**p]).is_some_and(|s| s.1 <= thick)).count();
            shouldered[i] = lies as f32 >= islands[i].len() as f32 * MOSTLY;
        }
    }
    // What several things sit on is a thing of its own, as the case of a radio is.
    let mut bears = vec![false; islands.len()];
    let step_of: Vec<Option<usize>> = {
        let mut step_of: Vec<Option<usize>> = vec![None; islands.len()];
        if stout.is_some() {
            let size: Vec<f32> = (0..islands.len()).into_par_iter().map(|i| volume(&triangles[i], open(i))).collect();
            // How thick each is that could lie on something. What is thick is one hard thing, such as a
            // neck or a shoe that only pushes into cloth.
            let near: Vec<Option<f32>> = (0..islands.len())
                .into_par_iter()
                .map(|i| {
                    // What an arm carries lies on nothing: it is held.
                    let held = !shouldered[i] && moves_with(i, &["upperarm", "lowerarm", "hand"]);
                    if garment[i] || !plain(i) || held {
                        return None;
                    }
                    let thick = thickness(&triangles[i], open(i));
                    (thick <= height * DEEPEST).then_some(thick.max(height * ALONG))
                })
                .collect();
            // A case with a screen, a grill and a knob is a thing of its own, however deep it sits. What
            // only brushes a thing does not sit on it.
            let carrier: Vec<bool> = (0..islands.len())
                .into_par_iter()
                .map(|i| {
                    if garment[i] || size[i] <= 0.0 || across(i) >= height * LARGE * 0.8 {
                        return false;
                    }
                    let own = Skin::new(triangles[i].clone());
                    let margin = Vec3::splat(height * CONTACT);
                    let ((low, high), mine) = (boxes[i], size[i]);
                    let carried = (1..islands.len()).filter(|k| {
                        let (other_low, other_high) = boxes[*k];
                        *k != i
                            && size[*k] < mine
                            && (high + margin).cmpge(other_low).all()
                            && (low - margin).cmple(other_high).all()
                            && Skin::new(triangles[*k].clone()).on(&own, height * CONTACT) >= MOSTLY
                    });
                    carried.take(CARRIED).count() == CARRIED
                })
                .collect();
            bears.clone_from(&carrier);
            // And what sits on it is its own, though it comes near a garment too.
            let carried: Vec<bool> = (0..islands.len())
                .into_par_iter()
                .map(|k| {
                    let on = |i: usize| {
                        size[k] < size[i]
                            && Skin::new(triangles[k].clone()).on(&Skin::new(triangles[i].clone()), height * CONTACT)
                                >= JOIN
                    };
                    let margin = Vec3::splat(height * CONTACT);
                    let (low, high) = boxes[k];
                    (1..islands.len()).filter(|i| *i != k && carrier[*i]).any(|i| {
                        (high + margin).cmpge(boxes[i].0).all() && (low - margin).cmple(boxes[i].1).all() && on(i)
                    })
                })
                .collect();
            for step in 1..=STEPS {
                let found: Vec<usize> = (1..islands.len())
                    .into_par_iter()
                    .filter(|i| step_of[*i].is_none() && near[*i].is_some() && !carrier[*i] && !carried[*i])
                    .filter(|i| {
                        // Only what is larger carries it.
                        // What is of the head, by its weights, is on the trunk only if the trunk is under
                        // it, as under the collar of a shirt, and not a limb.
                        let of_head = moves_with(*i, &["head"]);
                        let carries = |k: usize| {
                            k != *i
                                && (!of_head || goes_round(k))
                                && (garment[k] || step_of[k].is_some() && size[k] > size[*i])
                        };
                        let on = layers.surface(height * DEEPEST, &carries);
                        let places = Skin::new(triangles[*i].clone()).places;
                        let skip = places.len().div_ceil(200).max(1);
                        let (all, lies) = places.iter().step_by(skip).fold((0, 0), |(all, lies), p| {
                            (all + 1, lies + usize::from(on.spot(p.0).is_some_and(|s| Some(s.1) <= near[*i])))
                        });
                        lies as f32 >= all as f32 * MOSTLY
                    })
                    .collect();
                if found.is_empty() {
                    break;
                }
                found.into_iter().for_each(|i| step_of[i] = Some(step));
            }
            // What is fixed to a larger thing that stands out in the open is of that thing, as the grip
            // of a sword is of its blade, though a hand or an arm is round it.
            let cloth = layers.surface(height * DEEPEST, &|i| garment[i]);
            let open_air = |k: usize| {
                let places = Skin::new(triangles[k].clone()).places;
                let near = places.iter().filter(|p| cloth.spot(p.0).is_some_and(|s| s.1 <= height * ALONG)).count();
                near * 5 < places.len()
            };
            let free: Vec<bool> = (0..islands.len())
                .into_par_iter()
                .map(|k| k > 0 && !garment[k] && step_of[k].is_none() && open_air(k))
                .collect();
            let held: Vec<usize> = (1..islands.len())
                .into_par_iter()
                .filter(|i| step_of[*i].is_some())
                .filter(|i| {
                    let margin = Vec3::splat(height * CONTACT);
                    let (low, high) = boxes[*i];
                    let own = Skin::new(triangles[*i].clone());
                    // It stays with what carries it when it touches that at least as much as it does
                    // the free thing: a flap against a fruit beside it is still the flap of its pocket.
                    let carriers = (0..islands.len()).filter(|k| {
                        let (other_low, other_high) = boxes[*k];
                        *k != *i
                            && (garment[*k] || step_of[*k].is_some() && size[*k] > size[*i])
                            && (high + margin).cmpge(other_low).all()
                            && (low - margin).cmple(other_high).all()
                    });
                    let carriers = Skin::new(carriers.flat_map(|k| triangles[k].iter().copied()).collect());
                    let carried_by = own.on(&carriers, height * CONTACT);
                    (1..islands.len()).any(|k| {
                        if garment[k]
                            || step_of[k].is_some()
                            || !(high + margin).cmpge(boxes[k].0).all()
                            || !(low - margin).cmple(boxes[k].1).all()
                        {
                            return false;
                        }
                        // Or it hangs by a stalk, a thin piece stuck in it that goes on upward, as a fruit
                        // does.
                        let other = Skin::new(triangles[k].clone());
                        let mine = own.on(&other, height * CONTACT);
                        let stalk = || {
                            let theirs = other.on(&own, height * CONTACT);
                            strand(k)
                                && boxes[k].1.y > high.y + height * CONTACT
                                && boxes[k].0.y > (low.y + high.y) / 2.0
                                && theirs >= JOIN
                                && thickness(&triangles[*i], open(*i)) >= thickness(&triangles[k], open(k)) * PLUMP
                        };
                        free[k] && size[k] > size[*i] && mine >= JOIN && mine > carried_by || stalk()
                    })
                })
                .collect();
            held.into_iter().for_each(|i| step_of[i] = None);
        }
        step_of
    };
    // A net and what it hangs by are one hard thing, whatever its size and the bones that run past it,
    // when most of it lies on nothing. It is the chain of what is fixed to what: what the net only
    // brushes, such as a pocket or another thing hanging beside it, is no part of it.
    let mut hanging: Vec<Vec<usize>> = Vec::new();
    if stout.is_some() {
        let near = height * CONTACT;
        let mut parts: Vec<(usize, Skin)> = (1..islands.len())
            .filter(|i| !garment[*i] && plain(*i) && !moves_with(*i, &["head", "neck"]))
            .map(|i| (i, Skin::new(triangles[i].clone())))
            .collect();
        let strands = parts.iter().filter(|p| strand(p.0)).count();
        // The two ends of a strand.
        let ends = |skin: &Skin| {
            let places = &skin.places;
            let middle = places.iter().map(|p| p.0).sum::<Vec3>() / places.len().max(1) as f32;
            let farthest = |from: Vec3| {
                let far = places.iter().map(|p| p.0);
                far.max_by(|a, b| a.distance_squared(from).total_cmp(&b.distance_squared(from))).unwrap_or(from)
            };
            let one = farthest(middle);
            [one, farthest(one)]
        };
        // What lies on a garment is of the garment, as a strap or the flap of a pocket is. Not a small
        // ring that several strands run into, such as the bottom of a net: it is short beside them.
        let tips: Vec<(f32, [Vec3; 2])> =
            parts.iter().filter(|p| strand(p.0)).map(|p| (across(p.0), ends(&p.1))).collect();
        let knot = |i: usize, skin: &Skin| {
            let into = |t: &&(f32, [Vec3; 2])| across(i) < t.0 / 2.0 && t.1.iter().any(|e| skin.touches(*e, near));
            tips.iter().filter(into).take(STRANDS).count() == STRANDS
        };
        let knots: Vec<usize> =
            parts.iter().filter(|p| !strand(p.0) && step_of[p.0].is_some() && knot(p.0, &p.1)).map(|p| p.0).collect();
        parts.retain(|p| step_of[p.0].is_none() || strand(p.0) || knots.contains(&p.0));
        // A fruit and the stalk it hangs by, which would be taken into a net they only brush, are a thing
        // of their own and hang from where the stalk or the fruit is fixed.
        let thick: Vec<f32> = parts.iter().map(|p| thickness(&triangles[p.0], open(p.0))).collect();
        let mut own_of: Vec<Option<usize>> = vec![None; parts.len()];
        for fruit in 0..parts.len() {
            let (low, high) = boxes[parts[fruit].0];
            for stalk in 0..parts.len() {
                let k = parts[stalk].0;
                if stalk != fruit
                    && !bears[parts[fruit].0]
                    && own_of[stalk].is_none()
                    && strand(k)
                    && thick[fruit] >= thick[stalk] * PLUMP
                    && boxes[k].1.y > high.y + near
                    && boxes[k].0.y > (low.y + high.y) / 2.0
                    && parts[stalk].1.on(&parts[fruit].1, near) >= JOIN
                {
                    own_of[fruit] = Some(fruit);
                    own_of[stalk] = Some(fruit);
                }
            }
        }
        // Without strands there is nothing of the kind, and much need not be looked through.
        let mut joins: Vec<(usize, usize)> = Vec::new();
        for a in 0..parts.len() * usize::from(strands >= STRANDS) {
            for b in a + 1..parts.len() {
                let ((low, high), (other_low, other_high)) = (boxes[parts[a].0], boxes[parts[b].0]);
                let margin = Vec3::splat(near);
                if !((high + margin).cmpge(other_low).all() && (low - margin).cmple(other_high).all()) {
                    continue;
                }
                let runs_into = |from: &(usize, Skin), to: &(usize, Skin)| {
                    strand(from.0)
                        && (strand(to.0) || knots.contains(&to.0))
                        && ends(&from.1).iter().any(|e| to.1.touches(*e, near))
                };
                let strung = runs_into(&parts[a], &parts[b]) || runs_into(&parts[b], &parts[a]);
                if strung || parts[a].1.on(&parts[b].1, near) >= JOIN || parts[b].1.on(&parts[a].1, near) >= JOIN {
                    joins.push((a, b));
                }
            }
        }
        let joined = |own_of: &[Option<usize>]| {
            let mut group: Vec<usize> = (0..parts.len()).collect();
            let kept = joins.iter().copied().filter(|(a, b)| own_of[*a] == own_of[*b]);
            let stalks = own_of.iter().enumerate().filter_map(|(i, fruit)| Some((i, (*fruit)?)));
            for (a, b) in kept.chain(stalks) {
                let (a, b) = (find(&mut group, a), find(&mut group, b));
                group[a] = b;
            }
            let mut groups = std::collections::BTreeMap::<usize, Vec<usize>>::new();
            for i in 0..parts.len() {
                groups.entry(find(&mut group, i)).or_default().push(i);
            }
            groups
        };
        // Mounted somewhere, and most of it lying on nothing. What an arm carries, as a sword or a
        // shield, is held and does not hang.
        let loose_enough = |members: &[usize]| {
            let mut within = vec![false; islands.len()];
            members.iter().for_each(|k| within[parts[*k].0] = true);
            let others = layers.surface(height * FREE, &|i| !within[i]);
            let places: Vec<Vec3> = members.iter().flat_map(|k| parts[*k].1.places.iter().map(|p| p.0)).collect();
            let touching = places.iter().filter(|p| others.spot(**p).is_some_and(|s| s.1 <= near)).count();
            let held = members.iter().filter(|k| moves_with(parts[**k].0, &["upperarm", "lowerarm", "hand"])).count();
            touching > 0 && touching * 2 < places.len() && held * 2 < members.len()
        };
        let chain = |members: &[usize]| members.iter().filter(|k| strand(parts[**k].0)).count() >= STRANDS;
        // Only out of a net that hangs is a fruit taken: an aerial stuck in the top of a radio stays.
        let netted: Vec<usize> = joined(&vec![None; parts.len()])
            .into_values()
            .filter(|members| chain(members) && loose_enough(members))
            .flatten()
            .collect();
        let own_of: Vec<Option<usize>> = own_of.iter().map(|f| f.filter(|f| netted.contains(f))).collect();
        for members in joined(&own_of).values() {
            let stalked = members.iter().any(|k| own_of[*k].is_some());
            if (stalked || chain(members)) && loose_enough(members) {
                hanging.push(members.iter().map(|k| parts[*k].0).collect());
            }
        }
    }
    let hung_one = |i: usize| hanging.iter().any(|g| g.contains(&i));
    // Straps, collars, flaps, pockets and hems go with what is under each of their points.
    let band: Vec<bool> = (0..islands.len()).map(|i| step_of[i].is_some() && !hung_one(i)).collect();
    let mut hung = vec![false; islands.len()];
    hanging.iter().flatten().for_each(|i| hung[*i] = true);
    // What is loose and small, and no part of the body that a bone runs through. What is tucked under
    // a garment is no thing that lies on it.
    let mut loose: Vec<usize> = (1..islands.len())
        .filter(|i| across(*i) < height * SMALL && plain(*i) && !band[*i] && !hung[*i] && !through(boxes[*i]))
        .collect();
    // On a stout body, a hard thing a little larger that carries small ones, as the case of a
    // radio its screen and grill, is one thing with them.
    if stout.is_some() {
        let carriers: Vec<usize> = (1..islands.len())
            .filter(|i| {
                let size = across(*i);
                size >= height * SMALL && size < height * LARGE * 0.8
            })
            .filter(|i| plain(*i) && !band[*i] && !hung[*i] && !garment[*i] && !through(boxes[*i]))
            .filter(|i| {
                let own = Skin::new(triangles[*i].clone());
                let margin = Vec3::splat(height * TOUCH);
                loose.iter().any(|k| {
                    let ((low, high), (other_low, other_high)) = (boxes[*i], boxes[*k]);
                    (high + margin).cmpge(other_low).all()
                        && (low - margin).cmple(other_high).all()
                        && Skin::new(triangles[*k].clone()).on(&own, height * TOUCH) >= LYING
                })
            })
            .collect();
        loose.extend(carriers);
    }
    let small: Vec<(usize, Skin)> = loose
        .into_par_iter()
        .map(|i| (i, Skin::new(triangles[i].clone())))
        .filter(|(_, skin)| skin.covered(&large, &lines, height * OVER) < COVERED)
        .collect();
    let near = height * TOUCH;
    let stringy = |k: usize| small[k].1.area < across(small[k].0).powi(2) * STRAND;
    let mut pairs: Vec<(bool, f32, usize, usize)> = Vec::new();
    for a in 0..small.len() {
        for b in a + 1..small.len() {
            let ((low, high), (other_low, other_high)) = (boxes[small[a].0], boxes[small[b].0]);
            let margin = Vec3::splat(near);
            if !((high + margin).cmpge(other_low).all() && (low - margin).cmple(other_high).all()) {
                continue;
            }
            let (less, more) = if small[a].1.area < small[b].1.area { (a, b) } else { (b, a) };
            let lying = small[less].1.on(&small[more].1, near);
            let hangs = (stringy(a) || stringy(b)) && (lying > 0.0 || small[more].1.on(&small[less].1, near) > 0.0);
            if hangs || lying >= LYING {
                pairs.push((hangs, lying, a, b));
            }
        }
    }
    // What hangs together first, and then from the closest contact on.
    pairs.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.total_cmp(&a.1)));
    let mut cluster: Vec<usize> = (0..small.len()).collect();
    // How far each cluster reaches, and how far across its largest piece is.
    let mut reach: Vec<(Box3, f32)> = small.iter().map(|(i, _)| (boxes[*i], across(*i))).collect();
    for (hangs, _, a, b) in pairs {
        let (a, b) = (find(&mut cluster, a), find(&mut cluster, b));
        if a == b {
            continue;
        }
        let ((one, first), (two, second)) = (reach[a], reach[b]);
        let both = (one.0.min(two.0), one.1.max(two.1));
        let largest = first.max(second);
        if !hangs && both.0.distance(both.1) > largest * COMPACT {
            continue;
        }
        cluster[a] = b;
        reach[b] = (both, largest);
    }
    let mut clusters = std::collections::BTreeMap::<usize, Vec<usize>>::new();
    for i in 0..small.len() {
        clusters.entry(find(&mut cluster, i)).or_default().push(i);
    }
    let mut place = vec![None; points.len()];
    // Step by step from the garment out, each onto what the steps before it have.
    // Below this a small thing on what goes round the trunk is on a belt and not on the chest.
    let waist = dress.bones.iter().find(|b| b.name == "spine_02").map_or(f32::MIN, |b| b.at.y);
    let mut hard = vec![false; islands.len()];
    // What of a limb is inside a garment of the trunk, such as the end of a sleeve in a shirt or the foot of a
    // neck, is hidden there, and nothing lies on it.
    let round: Vec<usize> = (0..islands.len()).filter(|i| garment[*i] && goes_round(*i)).collect();
    let hidden: Vec<bool> = (0..points.len())
        .into_par_iter()
        .map(|p| {
            let limb = island[p] != usize::MAX && garment[island[p]] && !goes_round(island[p]);
            limb && round.iter().any(|k| inside(points[p], boxes[*k], &triangles[*k]))
        })
        .collect();
    let seen = |corners: [usize; 3], shares: [f32; 3]| {
        (0..3).filter(|k| hidden[corners[*k]]).map(|k| shares[k]).sum::<f32>() <= 0.5
    };
    for step in 1..=STEPS {
        let now: Vec<usize> = (0..islands.len()).filter(|i| band[*i] && step_of[*i] == Some(step)).collect();
        if now.is_empty() {
            continue;
        }
        let under = layers.surface(height * DEEPEST, &|i| garment[i] || band[i] && step_of[i] < Some(step));
        // A strap on a shoulder goes with the shirt, not with the sleeve that is in it there.
        let trunk_under = now.iter().any(|i| shouldered[*i]).then(|| {
            layers.surface(height * DEEPEST, &|i| garment[i] && goes_round(i) || band[i] && step_of[i] < Some(step))
        });
        let held = weights.to_vec();
        for i in now {
            let under = match &trunk_under {
                Some(trunk) if shouldered[i] => trunk,
                _ => &under,
            };
            let mut all = vec![0.0; dress.bones.len()];
            // How many of its places have under them what goes round the trunk, or is hard on that.
            let (mut places, mut round) = (0, 0);
            let mut on = std::collections::BTreeMap::<usize, usize>::new();
            for p in islands[i] {
                let Some((spot, _)) = under.spot_where(points[*p], seen) else { continue };
                let below = island[spot[0].0];
                places += 1;
                *on.entry(below).or_default() += 1;
                round += usize::from(goes_round(below) || hard[below]);
                let mut sums = vec![0.0; dress.bones.len()];
                for (corner, share) in spot {
                    held[dress.first[corner]].iter().for_each(|(b, w)| sums[usize::from(*b)] += w * share);
                }
                all.iter_mut().zip(&sums).for_each(|(a, s)| *a += s);
                place[*p] = Some(strongest(sums.into_iter().enumerate().map(|(b, w)| (b as u16, w))));
            }
            // A small thing at the waist, such as a buckle on a belt or a pin on it, is hard: all of it takes what
            // the belt right behind it has. What an arm moves, as a strap over a shoulder, bends.
            let (low, high) = boxes[i];
            let carried_on = on.iter().max_by_key(|(_, places)| **places).map_or(0.0, |(k, _)| across(*k));
            let small = across(i) < height * SMALL || across(i) < carried_on * ON_IT;
            if !small || (low.y + high.y) / 2.0 >= waist || places == 0 || round * 2 < places {
                continue;
            }
            let one = strongest(all.into_iter().enumerate().map(|(b, w)| (b as u16, w)));
            let of_an_arm = |w: &&(u16, f32)| {
                let name = &dress.bones[usize::from(w.0)].name;
                ["upperarm", "lowerarm", "hand"].iter().any(|n| name.starts_with(n))
            };
            if one.iter().filter(of_an_arm).map(|w| w.1).sum::<f32>() > FREE {
                continue;
            }
            hard[i] = true;
            // Half the sum of the differences, as both add up to one.
            let bends = islands[i].iter().filter_map(|p| place[*p]).any(|w| {
                let has = |bone: u16| one.iter().filter(|o| o.0 == bone).map(|o| o.1).sum::<f32>();
                w.iter().map(|w| (w.1 - has(w.0)).max(0.0)).sum::<f32>() > NEARLY
            });
            islands[i].iter().for_each(|p| place[*p] = Some(one));
            // Where the belt bends much within it, the belt under it is as hard, or would come through.
            if !bends {
                continue;
            }
            let own = Skin::new(triangles[i].clone());
            let covered = |q: &usize| {
                let k = island[*q];
                k != usize::MAX && goes_round(k) && own.touches(points[*q], height * ALONG)
            };
            (0..points.len()).filter(covered).for_each(|q| place[q] = Some(one));
        }
        for (weights, first) in weights.iter_mut().zip(dress.first) {
            if let Some(one) = place[*first] {
                *weights = one;
            }
        }
    }
    // Below the waist a flap with its snap is one hard stack on what carries the flap. A net's strands
    // and knots are no flap.
    let low_on_the_trunk = |i: usize| (boxes[i].0.y + boxes[i].1.y) / 2.0 < waist;
    let flat: Vec<usize> = (1..islands.len())
        .filter(|i| band[*i] && !strand(*i) && across(*i) < height * LARGE * 0.8 && low_on_the_trunk(*i))
        .collect();
    let mut stacks = std::collections::BTreeMap::<usize, Vec<usize>>::new();
    for k in (1..islands.len()).filter(|k| !garment[*k] && !strand(*k)) {
        let margin = Vec3::splat(height * CONTACT);
        let (low, high) = boxes[k];
        let near: Vec<usize> = flat
            .iter()
            .copied()
            .filter(|i| {
                let (other_low, other_high) = boxes[*i];
                across(k) <= across(*i) * DOT
                    && (high + margin).cmpge(other_low).all()
                    && (low - margin).cmple(other_high).all()
            })
            .collect();
        if near.is_empty() {
            continue;
        }
        // It sits on the smallest piece that has that much of it: on the flap and not on the pocket.
        let own = Skin::new(triangles[k].clone());
        let under = near.into_iter().filter(|i| own.on(&Skin::new(triangles[*i].clone()), height * CONTACT) >= SITS);
        if let Some(flap) = under.min_by(|a, b| across(*a).total_cmp(&across(*b))) {
            stacks.entry(flap).or_default().push(k);
        }
    }
    for (i, on) in &stacks {
        let mut sums = vec![0.0; dress.bones.len()];
        for p in islands[*i] {
            weights[*p].iter().for_each(|(b, w)| sums[usize::from(*b)] += w);
        }
        let total: f32 = sums.iter().sum();
        let one = strongest(sums.into_iter().enumerate().map(|(b, w)| (b as u16, w / total)));
        let of_an_arm = |w: &&(u16, f32)| {
            let name = &dress.bones[usize::from(w.0)].name;
            ["upperarm", "lowerarm", "hand"].iter().any(|n| name.starts_with(n))
        };
        if one.iter().filter(of_an_arm).map(|w| w.1).sum::<f32>() > FREE {
            continue;
        }
        let stack = std::iter::once(i).chain(on).flat_map(|k| islands[*k].iter());
        // The first of a welded place speaks for the rest, here as above.
        stack.for_each(|p| (weights[*p], place[*p]) = (one, Some(one)));
    }
    let mut own = hung.clone();
    small.iter().for_each(|(i, _)| own[*i] = true);
    // What the clusters sit on, as a whole and piece by piece, each sorted once. No place beyond
    // reach counts.
    let near_enough = height * FREE + near;
    let rest = layers.surface(near_enough, &|i| !own[i]);
    let mut apart = std::collections::HashMap::new();
    let mut moved = Vec::new();
    let mut together: Vec<(Group, bool)> = clusters
        .values()
        .map(|members| {
            let of = |k: &usize| (small[*k].0, small[*k].1.places.iter().map(|p| p.0).collect());
            (members.iter().map(of).collect(), false)
        })
        .collect();
    together.extend(hanging.iter().map(|members| {
        let of = |i: &usize| (*i, Skin::new(triangles[*i].clone()).places.iter().map(|p| p.0).collect());
        (members.iter().map(of).collect(), true)
    }));
    for (members, hangs) in &together {
        let all: Vec<usize> = members.iter().flat_map(|m| islands[m.0].iter().copied()).collect();
        let (low, high) = bounds(points, &all);
        // What hangs may be of any size.
        if !hangs && low.distance(high) > height * LARGE {
            continue;
        }
        // What it sits on is the piece that is nearest to most of the places where it is attached,
        // and the place is the one right behind the middle of those.
        let samples: Vec<Vec3> = members.iter().flat_map(|m| m.1.iter().copied()).collect();
        let step = samples.len().div_ceil(200).max(1);
        let spots: Vec<(Vec3, usize, f32)> = samples
            .par_iter()
            .step_by(step)
            .filter_map(|p| rest.spot(*p).map(|(corners, far)| (*p, island[corners[0].0], far)))
            .collect();
        let Some(closest) = spots.iter().map(|s| s.2).min_by(f32::total_cmp) else { continue };
        if closest > height * FREE {
            continue;
        }
        let mut attached: Vec<_> = spots.iter().filter(|s| s.2 <= closest + near).collect();
        // What hangs, hangs from what it touches at its top. Lower down it only brushes things.
        if *hangs {
            let touching = || spots.iter().filter(|s| s.2 <= height * CONTACT);
            if let Some(top) = touching().map(|s| s.0.y).max_by(f32::total_cmp) {
                attached = touching().filter(|s| s.0.y >= top - height * ALONG).collect();
            }
        }
        let votes = |i: usize| attached.iter().filter(|s| s.1 == i).count();
        let Some(under) = attached.iter().map(|s| s.1).max_by_key(|i| (votes(*i), std::cmp::Reverse(*i))) else {
            continue;
        };
        let held: Vec<Vec3> = attached.iter().filter(|s| s.1 == under).map(|s| s.0).collect();
        let middle = held.iter().sum::<Vec3>() / held.len() as f32;
        let support = apart.entry(under).or_insert_with(|| layers.surface(near_enough, &|i| i == under));
        // The middle of what is held around a bend may be farther off than any one of its places.
        let nearest = || held.iter().min_by(|a, b| a.distance_squared(middle).total_cmp(&b.distance_squared(middle)));
        let Some((spot, _)) = support.spot(middle).or_else(|| support.spot(*nearest()?)) else { continue };
        let mut sums = vec![0.0; dress.bones.len()];
        for (corner, share) in spot {
            weights[dress.first[corner]].iter().for_each(|(b, w)| sums[usize::from(*b)] += w * share);
        }
        let one = strongest(sums.into_iter().enumerate().map(|(b, w)| (b as u16, w)));
        // What already moves nearly as the place under it does, such as an eye in a head, stays.
        // What lies on a hand is its skin, or moves finely with it.
        if one.iter().filter(|w| hand(w.0)).map(|w| w.1).sum::<f32>() > 0.3 {
            continue;
        }
        // Half the sum of the differences, as both add up to one.
        let differs = |w: &Weights, from: &Weights| {
            let has = |bone: u16| w.iter().filter(|w| w.0 == bone).map(|w| w.1).sum::<f32>();
            from.iter().map(|o| (o.1 - has(o.0)).max(0.0)).sum::<f32>()
        };
        let first = weights[all[0]];
        // What is stacked has to be one hard thing, or one part of it comes through another. On a
        // stout trunk a small thing takes what is under it closely, such as a buckle the belt's.
        let on_trunk = goes_round(under);
        let nearly = if on_trunk { NEARLY / 5.0 } else { NEARLY };
        let slack = if members.len() > 1 { 0.01 } else { nearly };
        if !hangs && all.iter().all(|p| differs(&weights[*p], &one) <= nearly && differs(&weights[*p], &first) <= slack)
        {
            continue;
        }
        all.iter().for_each(|p| place[*p] = Some(one));
        // What hangs keeps its shape whatever that does elsewhere. Bent, it looks far worse.
        if !hangs {
            moved.push(all);
        }
    }
    for (weights, first) in weights.iter_mut().zip(dress.first) {
        if let Some(one) = place[*first] {
            *weights = one;
        }
    }
    moved
}

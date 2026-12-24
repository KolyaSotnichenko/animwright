//! Closes the holes that are left where a part had grown onto the body: a sculpted model has no skin
//! under hair that lies on a back, and the hair is open there as well. Each hole gets a cap that is bent like the skin around it, moves with
//! it and takes over its colours.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Cursor;

use anyhow::{Context, Result};
use glam::{Mat4, Vec3};
use image::{ImageFormat, Rgb, RgbImage};

use crate::bind::{Cut, Skin, Weights, strongest};
use crate::model::{Model, Surface};
use crate::region::Regions;

pub const NAME: &str = "SkinUnderParts";
/// Pixels of the picture for each hole: around it and from its rim to its middle.
const TILE: [u32; 2] = [64, 16];
const ROW: u32 = 16;
/// How far beside the rim the colour of the skin is taken, in parts of the height. Right at the rim the
/// model still has the colour and the shadow of what grew there.
const CLEAR: [f32; 2] = [0.008, 0.03];
/// A hole with a shorter rim cannot be seen.
const SMALL: f32 = 0.004;

pub struct Patch {
    pub surface: Surface,
    pub weights: Vec<Weights>,
    pub picture: Vec<u8>,
    pub holes: usize,
}

/// None when nothing was cut out of the body.
pub fn close(
    model: &Model,
    regions: &Regions,
    weights: &[Vec<Weights>],
    cut: &Cut,
    colors: &[[f32; 3]],
) -> Result<Option<Patch>> {
    let skin = Skin::new(model);
    let points: Vec<Vec3> = model.parts.iter().flat_map(|p| p.points.iter().copied()).collect();
    let weights: Vec<Weights> = weights.iter().flatten().copied().collect();
    // Both the body and what had grown onto it are open there.
    let mut rims: Vec<Vec<usize>> = [false, true]
        .into_iter()
        .flat_map(|woven| rims(model, regions, &skin, cut, woven))
        .filter(|rim| around(&points, rim) > model.height * SMALL)
        .collect();
    if rims.is_empty() {
        return Ok(None);
    }
    // The longest first, so that the picture has the same order as what is seen.
    rims.sort_by(|a, b| around(&points, b).total_cmp(&around(&points, a)));
    let normals = normals(model, &skin, cut);
    let beside = skin.beside();

    let rows = (rims.len() as u32).div_ceil(ROW);
    let mut picture = RgbImage::new(TILE[0] * ROW.min(rims.len() as u32), TILE[1] * rows);
    let size = [picture.width() as f32, picture.height() as f32];
    let mut out = Surface {
        node: usize::MAX,
        primitive: 0,
        name: NAME.into(),
        points: Vec::new(),
        normals: Vec::new(),
        tangents: Vec::new(),
        uv: Vec::new(),
        triangles: Vec::new(),
        color: [1.0; 3],
        texture: Some(model.textures.len()),
        place: Mat4::IDENTITY,
        was_skinned: false,
    };
    let mut held = Vec::new();
    for (k, rim) in rims.iter().enumerate() {
        let corner = [k as u32 % ROW * TILE[0], k as u32 / ROW * TILE[1]];
        let woven = regions.is_woven(rim[0]);
        let same = |p: usize| regions.is_woven(p) == woven;
        let rim_colors: Vec<[f32; 3]> =
            rim.iter().map(|p| clear_color(*p, &points, &beside, &same, colors, model.height)).collect();
        paint(&mut picture, corner, &even(&rim_colors));

        let count = rim.len();
        let middle = rim.iter().map(|p| points[*p]).sum::<Vec3>() / count as f32;
        let out_way = rim.iter().map(|p| normals[*p]).sum::<Vec3>().normalize_or(Vec3::Y);
        let width = rim.iter().map(|p| points[*p].distance(middle)).sum::<f32>() / count as f32;
        let bulge = width * bend(rim, &points, &normals, middle, out_way);
        let mean = blend(rim.iter().map(|p| (&weights[*p], 1.0 / count as f32)));
        let step = around(&points, rim) / count as f32;
        let rings = ((width / step.max(1e-9)).ceil() as usize).clamp(1, 12);
        let first = out.points.len() as u32;
        // One column more than the rim has points, because the picture ends where it begins.
        let columns = count as u32 + 1;
        for ring in 0..=rings {
            let t = 1.0 - ring as f32 / rings as f32;
            for i in 0..=count {
                let p = rim[i % count];
                out.points.push(middle.lerp(points[p], t) + out_way * bulge * (1.0 - t * t));
                let flat = (points[p] - middle).reject_from_normalized(out_way).normalize_or_zero();
                let tilt = (out_way + flat * (2.0 * bulge * t / width.max(1e-9))).normalize_or(out_way);
                out.normals.push(tilt.lerp(normals[p], t).normalize_or(out_way));
                let u = corner[0] as f32 + 0.5 + i as f32 / count as f32 * (TILE[0] - 1) as f32;
                let v = corner[1] as f32 + 0.5 + (1.0 - t) * (TILE[1] - 1) as f32;
                out.uv.push([u / size[0], v / size[1]]);
                held.push(blend([(&weights[p], t), (&mean, 1.0 - t)].into_iter()));
            }
        }
        for ring in 0..rings as u32 {
            for i in 0..count as u32 {
                let a = first + ring * columns + i;
                let (b, c, d) = (a + 1, a + columns, a + columns + 1);
                // The rim runs as the skin beside it does, so the cap runs the other way.
                out.triangles.extend([[b, a, c], [b, c, d]]);
            }
        }
    }
    let mut bytes = Vec::new();
    picture.write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png).context("cannot write the picture of the skin")?;
    Ok(Some(Patch { surface: out, weights: held, picture: bytes, holes: rims.len() }))
}

fn around(points: &[Vec3], rim: &[usize]) -> f32 {
    (0..rim.len()).map(|i| points[rim[i]].distance(points[rim[(i + 1) % rim.len()]])).sum()
}

/// Triangles as numbers of welded points, with whether each is left out.
fn triangles<'a>(model: &'a Model, skin: &'a Skin, cut: &'a Cut) -> impl Iterator<Item = ([usize; 3], bool)> + 'a {
    let mut base = 0;
    model.parts.iter().enumerate().flat_map(move |(p, part)| {
        let from = base;
        base += part.points.len();
        let out = move |t: usize| cut.get(p).is_some_and(|c| c[t]);
        part.triangles.iter().enumerate().map(move |(t, ids)| (ids.map(|i| skin.first[from + i as usize]), out(t)))
    })
}

/// The lines along which the body, or what had grown onto it, ends because a triangle was left out there.
fn rims(model: &Model, regions: &Regions, skin: &Skin, cut: &Cut, woven: bool) -> Vec<Vec<usize>> {
    let sides = |[a, b, c]: [usize; 3]| [(a, b), (b, c), (c, a)];
    let gone: HashSet<(usize, usize)> =
        triangles(model, skin, cut).filter(|t| t.1).flat_map(|(t, _)| sides(t)).collect();
    let mut next: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut starts = Vec::new();
    for (t, _) in triangles(model, skin, cut).filter(|t| !t.1) {
        if t.iter().any(|p| regions.is_woven(*p) != woven) {
            continue;
        }
        for (a, b) in sides(t).into_iter().filter(|(a, b)| a != b && gone.contains(&(*b, *a))) {
            next.entry(a).or_default().push(b);
            starts.push(a);
        }
    }
    // A line that does not close begins where nothing leads to it.
    let led: HashSet<usize> = next.values().flatten().copied().collect();
    starts.sort_by_key(|p| led.contains(p));
    let mut rims = Vec::new();
    for start in starts {
        let mut line = Vec::new();
        let mut seen: HashMap<usize, usize> = HashMap::new();
        let mut at = start;
        while let Some(to) = next.get_mut(&at).and_then(Vec::pop) {
            seen.insert(at, line.len());
            line.push(at);
            if let Some(from) = seen.get(&to).copied() {
                // The line has met itself, so this much of it goes round a hole.
                let round = line.split_off(from);
                round.iter().for_each(|p| {
                    seen.remove(p);
                });
                rims.push(round);
            }
            at = to;
        }
        if !line.is_empty() {
            line.push(at);
            rims.push(line);
        }
    }
    rims.retain(|r| r.len() >= 3);
    rims
}

/// Of the skin that is still there, for the first point of every place.
fn normals(model: &Model, skin: &Skin, cut: &Cut) -> Vec<Vec3> {
    let points: Vec<Vec3> = model.parts.iter().flat_map(|p| p.points.iter().copied()).collect();
    let mut normals = vec![Vec3::ZERO; points.len()];
    for (t, _) in triangles(model, skin, cut).filter(|t| !t.1) {
        let [a, b, c] = t.map(|i| points[i]);
        let normal = (b - a).cross(c - a);
        t.iter().for_each(|i| normals[*i] += normal);
    }
    normals.into_iter().map(|n| n.normalize_or(Vec3::Y)).collect()
}

/// How far the middle of the cap stands out, in parts of its width, for it to go on as round as the skin.
fn bend(rim: &[usize], points: &[Vec3], normals: &[Vec3], middle: Vec3, way: Vec3) -> f32 {
    let mut lean: Vec<f32> = rim
        .iter()
        .map(|p| {
            let aside = (points[*p] - middle).reject_from_normalized(way).normalize_or_zero();
            normals[*p].dot(aside).atan2(normals[*p].dot(way))
        })
        .collect();
    lean.sort_by(f32::total_cmp);
    (lean[lean.len() / 2].clamp(-0.8, 0.8) / 2.0).tan()
}

fn blend<'a>(all: impl Iterator<Item = (&'a Weights, f32)>) -> Weights {
    let mut sum: Vec<(u16, f32)> = Vec::new();
    for (weights, share) in all {
        for (bone, weight) in weights.iter().filter(|w| w.1 > 0.0) {
            match sum.iter_mut().find(|s| s.0 == *bone) {
                Some(known) => known.1 += weight * share,
                None => sum.push((*bone, weight * share)),
            }
        }
    }
    strongest(sum.into_iter())
}

/// The colour of the same part a little away from the hole.
fn clear_color(
    start: usize,
    points: &[Vec3],
    beside: &crate::bind::Beside,
    same: &dyn Fn(usize) -> bool,
    colors: &[[f32; 3]],
    height: f32,
) -> [f32; 3] {
    const MOST: usize = 4000;
    let mut seen = HashSet::from([start]);
    let mut open = VecDeque::from([start]);
    let mut found: Vec<[f32; 3]> = Vec::new();
    while let Some(p) = open.pop_front() {
        let far = points[p].distance(points[start]) / height;
        if far > CLEAR[0] {
            found.push(colors[p]);
        }
        if seen.len() < MOST && far < CLEAR[1] {
            open.extend(beside.of(p).iter().map(|n| *n as usize).filter(|n| same(*n) && seen.insert(*n)));
        }
    }
    if found.is_empty() {
        return colors[start];
    }
    // The middle one by brightness is a colour that the skin really has.
    let light = |c: &[f32; 3]| c.iter().sum::<f32>();
    let half = found.len() / 2;
    *found.select_nth_unstable_by(half, |a, b| light(a).total_cmp(&light(b))).1
}

/// Colours around the rim for every column of a tile, without the noise from point to point.
fn even(rim: &[[f32; 3]]) -> Vec<[f32; 3]> {
    let wide = (rim.len() / 16).max(1) as i64;
    let mean = |at: usize| {
        let sum = (-wide..=wide).fold([0.0; 3], |sum: [f32; 3], d| {
            let c = rim[(at as i64 + d).rem_euclid(rim.len() as i64) as usize];
            [sum[0] + c[0], sum[1] + c[1], sum[2] + c[2]]
        });
        sum.map(|s| s / (2 * wide + 1) as f32)
    };
    let last = TILE[0] as usize - 1;
    (0..=last).map(|x| mean((x * rim.len() + last / 2) / last % rim.len())).collect()
}

/// Every place of the cap has the mean of the rim, weighted by how near each part of it is.
fn paint(picture: &mut RgbImage, corner: [u32; 2], rim: &[[f32; 3]]) {
    let turn = |i: usize| (i as f32 / (TILE[0] - 1) as f32 * std::f32::consts::TAU).sin_cos();
    for y in 0..TILE[1] {
        let out = 1.0 - y as f32 / (TILE[1] - 1) as f32;
        for x in 0..TILE[0] {
            let (sin, cos) = turn(x as usize);
            let (mut sum, mut all) = ([0.0; 3], 0.0);
            for (i, color) in rim.iter().enumerate() {
                let (s, c) = turn(i);
                let far = (s - sin * out).powi(2) + (c - cos * out).powi(2);
                let weight = 1.0 / (far + 0.003);
                (0..3).for_each(|k| sum[k] += color[k] * weight);
                all += weight;
            }
            picture.put_pixel(corner[0] + x, corner[1] + y, Rgb(sum.map(|s| (s / all).clamp(0.0, 255.0) as u8)));
        }
    }
}

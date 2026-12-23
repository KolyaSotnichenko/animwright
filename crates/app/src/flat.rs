//! A character made of flat parts, in the form that the window shows.

use aviato_sprites::parts::{Measured, PuppetFrame};
use aviato_sprites::{Puppet, PuppetClip, PuppetReport};
use glam::DVec2;
use image::{Rgb, RgbImage};
use serde_json::{Map, Value, json};

use crate::session::picture;

/// Behind the figure in small pictures, the same as behind a 3D model.
const PAPER: [u8; 3] = [204, 212, 222];

/// Everything that does not move: the pictures and what hangs on what.
pub fn model(puppet: &Puppet) -> anyhow::Result<Value> {
    let mut parts = Vec::new();
    for (i, part) in puppet.drawing.parts.iter().enumerate() {
        let mut images = Map::new();
        for (name, image) in puppet.images(i) {
            images.insert(name.clone(), json!(picture(image)?));
        }
        let parent = part.parent.as_deref().and_then(|p| puppet.part(p));
        parts
            .push(json!({ "name": part.name, "images": images, "at": part.at, "pivot": part.pivot, "parent": parent }));
    }
    Ok(json!({ "flat": true, "parts": parts, "ground": puppet.ground.to_array(), "height": puppet.height }))
}

pub fn clip(puppet: &Puppet, clip: &PuppetClip) -> Value {
    let motion = puppet.solve(clip);
    let report = puppet.check(clip, &motion);
    let limbs = &puppet.drawing.limbs;
    let standing = limbs.iter().enumerate().filter(|(_, limb)| limb.stands);
    let contacts: Map<_, _> = standing
        .map(|(l, limb)| (limb.name.clone(), json!(motion.iter().map(|f| puppet.stands(l, f)).collect::<Vec<_>>())))
        .collect();
    let channels = ["root"]
        .into_iter()
        .chain(limbs.iter().map(|l| l.name.as_str()))
        .chain(puppet.drawing.parts.iter().map(|p| p.name.as_str()));
    let rows: Vec<Value> = channels
        .filter_map(|name| {
            let named = clip.pose.values().any(|p| p.contains_key(name));
            let keyed = clip.keys.iter().filter(|k| k.set.contains_key(name) || (named && k.pose.is_some()));
            let frames: Vec<f64> = keyed.map(|k| k.frame).collect();
            (!frames.is_empty()).then(|| json!({ "name": name, "keys": frames }))
        })
        .collect();
    json!({
        "name": clip.name,
        "frames": clip.frames,
        "fps": clip.fps,
        "loop": clip.looped,
        "keys": clip.keys.iter().map(|k| json!({"frame": k.frame, "phase": k.phase, "pose": k.pose})).collect::<Vec<_>>(),
        "rows": rows,
        "contacts": contacts,
        "checks": checks(clip, &report),
        "fastest": report.fastest,
        "motion": motion.iter().map(placed).collect::<Vec<_>>(),
        "striker": clip.require.hit_with,
        "tip": puppet.strike_path(clip, &motion).iter().map(|p| p.to_array()).collect::<Vec<_>>(),
    })
}

pub fn rest(puppet: &Puppet) -> Value {
    // From the back to the front.
    let parts: Vec<Value> = (0..puppet.drawing.parts.len()).rev().map(|i| json!([i, [1, 0, 0, 1, 0, 0], ""])).collect();
    json!({
        "name": "", "frames": 1, "fps": 30, "loop": true, "keys": [], "rows": [], "contacts": {}, "checks": [],
        "fastest": null, "motion": [parts, parts], "striker": null, "tip": [],
    })
}

/// Part, matrix as a canvas takes it, and which of its pictures, from the back to the front.
fn placed(frame: &PuppetFrame) -> Vec<Value> {
    frame.parts.iter().map(|p| json!([p.part, p.place.to_cols_array(), p.image])).collect()
}

/// The worst of each kind, in pixels of the drawing.
pub fn checks(clip: &PuppetClip, report: &PuppetReport) -> Vec<Value> {
    ["hit", "slide", "ground", "turn", "reach"]
        .into_iter()
        .filter_map(|kind| {
            let strain = |c: &Measured| c.value / c.limit.max(1e-9);
            let all = report.checks.iter().filter(|c| c.kind == kind);
            let worst = all.max_by(|a, b| strain(a).total_cmp(&strain(b)))?;
            let hit = kind == "hit";
            Some(json!({
                "kind": kind,
                "passed": worst.passed,
                "value": if hit { report.fastest? as f64 } else { worst.value },
                "limit": if hit { clip.require.hit_frame? as f64 } else { worst.limit },
                "from": worst.from,
                "to": worst.to,
                "what": worst.what,
                "pixels": true,
            }))
        })
        .collect()
}

/// Draws some frames side by side.
pub fn strip(puppet: &Puppet, clip: &PuppetClip, frames: &[usize], size: u32, strip: &mut RgbImage) {
    let motion = puppet.solve(clip);
    let [left, right, up, down] = puppet.reach_of(&motion.iter().collect::<Vec<_>>());
    let room = f64::from(size) * 0.92;
    let scale = (room / (left + right).max(1.0)).min(room / (up + down).max(1.0));
    let middle = f64::from(size) / 2.0;
    let pivot = DVec2::new(middle + (left - right) / 2.0 * scale, middle + (up - down) / 2.0 * scale);
    strip.pixels_mut().for_each(|p| *p = Rgb(PAPER));
    for (i, frame) in frames.iter().enumerate() {
        let cell = puppet.draw(&motion[(*frame).min(motion.len() - 1)], size, pivot, scale, false);
        for (x, y, pixel) in cell.enumerate_pixels() {
            let alpha = f64::from(pixel[3]) / 255.0;
            let under = strip.get_pixel_mut(i as u32 * size + x, y);
            for c in 0..3 {
                under[c] = (f64::from(pixel[c]) * alpha + f64::from(under[c]) * (1.0 - alpha)).round() as u8;
            }
        }
    }
}

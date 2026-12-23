//! Makes a character of parts from a 3D model: draws every part of the body alone, from the side.

use std::path::{Path, PathBuf};

use animwright_core::{Bone, Clip, Rig, Side, solve};
use animwright_view::{Framing, Renderer};
use anyhow::{Context, Result, bail};
use glam::DVec3;
use image::RgbaImage;

use crate::parts::{Bend, Drawing, KIND, Limb, Part};
use crate::picture::bounds;
use crate::settings::Direction;

/// Name, bones that belong to it, the bone it turns around and its parent.
type Piece = (String, Vec<Bone>, Bone, Option<String>);

/// From the front to the back for a character that looks to the right: its right side is nearer.
fn pieces() -> Vec<Piece> {
    let arm = |s: Side| {
        let n = s.suffix();
        [
            (format!("hand_{n}"), vec![Bone::Hand(s)], Bone::Hand(s), Some(format!("lower_arm_{n}"))),
            (format!("lower_arm_{n}"), vec![Bone::LowerArm(s)], Bone::LowerArm(s), Some(format!("upper_arm_{n}"))),
            (format!("upper_arm_{n}"), vec![Bone::UpperArm(s)], Bone::UpperArm(s), Some("body".into())),
        ]
    };
    let leg = |s: Side| {
        let n = s.suffix();
        [
            (format!("foot_{n}"), vec![Bone::Foot(s), Bone::Toes(s)], Bone::Foot(s), Some(format!("shin_{n}"))),
            (format!("shin_{n}"), vec![Bone::LowerLeg(s)], Bone::LowerLeg(s), Some(format!("thigh_{n}"))),
            (format!("thigh_{n}"), vec![Bone::UpperLeg(s)], Bone::UpperLeg(s), Some("body".into())),
        ]
    };
    let mut all: Vec<Piece> = arm(Side::Right).into();
    all.push(("head".into(), vec![Bone::Head], Bone::Head, Some("body".into())));
    all.push(("body".into(), vec![Bone::Hips, Bone::Spine, Bone::Chest], Bone::Hips, None));
    all.extend(leg(Side::Right));
    all.extend(leg(Side::Left));
    all.extend(arm(Side::Left));
    all
}

/// Writes `character.toml` and a PNG for every part into `folder`. `height` is that of the standing
/// character in pixels.
pub fn cut(rig: &Rig, folder: &Path, height: u32) -> Result<PathBuf> {
    if !(32..=2048).contains(&height) {
        bail!("height must be from 32 to 2048 pixels");
    }
    let character = folder.join("character.toml");
    if character.exists() {
        bail!("{} exists already, choose another folder", character.display());
    }
    // Arms down, because from the side they would point at the viewer in the pose of the model.
    let stand = Clip::parse(
        "name = \"stand\"\nframes = 1\n[[key]]\nframe = 0\n[key.set]\narm_r = [-0.1, 0.1, -1]\narm_l = [0.1, 0.1, -1]\nweapon = [0, 1, 0]\n",
    )?;
    stand.fits(rig)?;
    let motion = solve(&stand, rig);
    let frame = &motion.frames[0];
    let renderer = Renderer::new(rig)?;
    let turn = Direction::Right.turn();
    let scale = f64::from(height) / rig.height;
    let reach = renderer.reach(turn, 0.0, frame).map(|r| (r * scale).ceil() as u32 + 2);
    let size = (2 * reach[0].max(reach[1])).max(reach[2] + reach[3]);
    let ground = [f64::from(size / 2), f64::from(reach[2])];
    let framing = Framing::sprite(turn, 0.0, scale, size, ground);
    let on_page = |p: DVec3| {
        let [x, y, _] = framing.project(p);
        [x, y].map(|v| (v * f64::from(size) * 10.0).round() / 10.0)
    };

    std::fs::create_dir_all(folder).with_context(|| format!("cannot create {}", folder.display()))?;
    let mut parts = Vec::new();
    for (name, bones, pivot, parent) in pieces() {
        let image = renderer.cutout(&framing, frame, size, false, Some(&bones));
        let Some([left, top, right, bottom]) = bounds(&image) else {
            bail!("nothing of the model follows {name}, so it cannot be cut into parts");
        };
        let image: RgbaImage = image::imageops::crop_imm(&image, left, top, right - left, bottom - top).to_image();
        let file = PathBuf::from(format!("{name}.png"));
        image.save(folder.join(&file)).with_context(|| format!("cannot write {}", folder.join(&file).display()))?;
        parts.push(Part {
            name,
            image: file,
            images: Default::default(),
            at: [f64::from(left), f64::from(top)],
            pivot: on_page(frame.bones[&pivot].position),
            parent,
        });
    }
    let limbs = Side::BOTH
        .into_iter()
        .map(|side| {
            let s = side.suffix();
            Limb {
                name: format!("leg_{s}"),
                parts: vec![format!("thigh_{s}"), format!("shin_{s}"), format!("foot_{s}")],
                tip: on_page(frame.bones[&Bone::Foot(side)].position),
                bend: Bend::Right,
                stands: true,
            }
        })
        .collect();
    let drawing = Drawing { kind: KIND.into(), facing: Direction::Right, ground: Some(ground), parts, limbs };
    std::fs::write(&character, toml::to_string(&drawing)?)
        .with_context(|| format!("cannot write {}", character.display()))?;
    Ok(character)
}

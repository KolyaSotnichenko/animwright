use std::path::Path;

use aviato_core::{Character, Clip, check, solve};
use aviato_view::{Renderer, View, closeup, overview};

use image::{Rgb, RgbImage};

#[test]
fn the_knight_is_visible_and_moves() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/knight");
    let (_, rig) = Character::load(&folder.join("character.toml")).unwrap();
    let clip = Clip::load(&folder.join("attack.toml"), &rig).unwrap();
    let motion = solve(&clip, &rig);
    let renderer = Renderer::new(&rig).unwrap();
    let framing = renderer.framing(View::Front, &[&motion]);
    let start = renderer.draw(&framing, &motion.frames[0], None, 120);
    let strike = renderer.draw(&framing, &motion.frames[12], None, 120);
    // The cape and the medal are the only red things in the picture.
    assert!(start.pixels().filter(|p| p[0] > 150 && p[1] < 60).count() > 20);
    let changed = start.pixels().zip(strike.pixels()).filter(|(a, b)| a != b).count();
    assert!(changed > 1000, "only {changed} pixels changed");

    let report = check(&clip, &rig, &motion);
    let plain = overview(&renderer, &clip, &motion, &report, None, View::Right, None);
    let compared = overview(
        &renderer,
        &clip,
        &motion,
        &report,
        Some(&solve(
            &{
                let mut before = clip.clone();
                before.keys.truncate(1);
                before
            },
            &rig,
        )),
        View::Right,
        None,
    );
    let blue = |_: usize, size: u32| Some(RgbImage::from_pixel(size, size, Rgb([0, 0, 255])));
    let filmed = overview(&renderer, &clip, &motion, &report, None, View::Right, Some(&blue));
    let shown = filmed.pixels().filter(|p| p.0 == [0, 0, 255]).count();
    assert_eq!(shown, 2 * 8 * 188 * 188, "a row of the video above the whole motion and above the strike");
    assert_eq!(plain.width(), compared.width());
    assert_ne!(plain.as_raw(), compared.as_raw());

    let large = |side| closeup(&renderer, &clip, &motion, &report, None, side, &[7, 12], None);
    assert!(large(View::Right).width() < plain.width());
    assert_ne!(large(View::Right).as_raw(), large(View::Left).as_raw());
}

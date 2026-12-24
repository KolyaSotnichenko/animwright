use std::path::Path;

use animwright_core::rig::Side;
use animwright_core::{Bone, Character, Clip, check, solve};
use animwright_view::{Renderer, View, Zoom, closeup, overview, zoomed};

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
    let plain = overview(&renderer, &clip, &motion, &report, None, View::Right);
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
    );
    assert_eq!(plain.width(), compared.width());
    assert_ne!(plain.as_raw(), compared.as_raw());

    let large = |side| closeup(&renderer, &clip, &motion, &report, None, side, &[7, 12]);
    assert!(large(View::Right).width() < plain.width());
    assert_ne!(large(View::Right).as_raw(), large(View::Left).as_raw());
}

#[test]
fn a_close_picture_shows_what_it_is_about() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let (_, rig) = Character::load(&folder.join("human/character.toml")).unwrap();
    let clip = Clip::load(&folder.join("human/talk.toml"), &rig).unwrap();
    let motion = solve(&clip, &rig);
    let renderer = Renderer::new(&rig).unwrap();
    let draw = |zoom, frame: usize| {
        let framing = renderer.close(zoom, &motion.frames[frame], false).unwrap();
        renderer.draw(&framing, &motion.frames[frame], None, 200)
    };
    // The eyes are shut in frame 30, the hand points in frame 40.
    for (zoom, a, b) in [(Zoom::Face, 24, 30), (Zoom::Hand(Side::Left), 9, 40)] {
        let changed = draw(zoom, a).pixels().zip(draw(zoom, b).pixels()).filter(|(a, b)| a != b).count();
        assert!(changed > 400, "{zoom:?}: only {changed} pixels changed");
    }
}

#[test]
fn a_hand_without_fingers_can_be_seen_too() {
    let (_, rig) =
        Character::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/knight/character.toml")).unwrap();
    assert!(rig.details.hands.is_empty());
    let clip = Clip::parse("name = \"still\"\nframes = 4\n[[key]]\nframe = 0\n[key.set]\nhips = [0, 0, 0]").unwrap();
    let motion = solve(&clip, &rig);
    let report = check(&clip, &rig, &motion);
    let renderer = Renderer::new(&rig).unwrap();
    let zoom = Zoom::named("hand_l").unwrap();
    zoomed(&renderer, &clip, &motion, &report, None, View::Left, zoom, &[0]).unwrap();
}

#[test]
fn a_joint_can_be_seen_closely_from_any_side() {
    let zoom = Zoom::named("hips").unwrap();
    assert_eq!(zoom, Zoom::Around(Bone::Hips));
    assert!(Zoom::named("nose").is_none());
    let (_, rig) =
        Character::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/knight/character.toml")).unwrap();
    let clip = Clip::parse("name = \"still\"\nframes = 4\n[[key]]\nframe = 0\n[key.set]\nhips = [0, 0, 0]").unwrap();
    let motion = solve(&clip, &rig);
    let renderer = Renderer::new(&rig).unwrap();
    for view in [View::Front, View::Back, View::Left] {
        let framing = renderer.around(Bone::Hips, view, &motion.frames[0]).unwrap();
        let [x, y, _] = framing.project(motion.frames[0].bones[&Bone::Hips].position);
        assert!((x - 0.5).abs() < 1e-9 && (y - 0.5).abs() < 1e-9, "the joint is in the middle");
    }
}

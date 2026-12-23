//! The same faults that a motion model makes are put into a known motion, and must be gone afterwards.

use std::collections::BTreeMap;
use std::f64::consts::PI;
use std::path::Path;

use aviato_core::base::{FORMAT, REQUIRED, Recording, Video};
use aviato_core::{Bone, Character, Clip, Rig, check, solve};
use aviato_video::{Options, clean, strikes};
use glam::{DQuat, DVec3};

const PLAIN: Options = Options { slowed: 1.0, whole_body: None, turn: 0.0 };

fn knight() -> Rig {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/knight/character.toml");
    Character::load(&path).unwrap().1
}

/// A person of 1.7 m who steps forward with the left foot and punches with the right hand.
fn punch(rig: &Rig) -> Recording {
    let text = "name = 'punch'\nframes = 60\nfps = 30\n\
        [pose.guard]\nhips = [0, 0, -0.05]\nchest = [6, -20, 0]\nhead = [0, 20, 0]\narm_r = [0.1, 0.7, 0]\nreach_r = 0.45\narm_l = [-0.1, 0.8, 0]\nreach_l = 0.5\nfoot_l = [0.02, 0.1, 0]\nfoot_r = [-0.02, 0, 0]\n\
        [[key]]\nframe = 0\npose = 'guard'\n[[key]]\nframe = 14\npose = 'guard'\n\
        [[key]]\nframe = 19\npose = 'guard'\n[key.set]\nfoot_l = [0.02, 0.16, 0.05]\nhips = [0, 0.05, -0.05]\n\
        [[key]]\nframe = 24\npose = 'guard'\n[key.set]\nfoot_l = [0.02, 0.22, 0]\nhips = [0, 0.1, -0.06]\nchest = [6, -40, 0]\n\
        [[key]]\nframe = 28\npose = 'guard'\n[key.set]\nfoot_l = [0.02, 0.22, 0]\nhips = [0, 0.12, -0.06]\nchest = [8, 40, 0]\narm_r = [0.4, 1, 0]\nreach_r = 0.98\n\
        [[key]]\nframe = 42\npose = 'guard'\n[key.set]\nfoot_l = [0.02, 0.22, 0]\nhips = [0, 0.1, -0.05]\n\
        [[key]]\nframe = 60\npose = 'guard'\n[key.set]\nfoot_l = [0.02, 0.22, 0]\nhips = [0, 0.1, -0.05]\n";
    let clip = Clip::parse(text).unwrap();
    clip.fits(rig).unwrap();
    let motion = solve(&clip, rig);
    let report = check(&clip, rig, &motion);
    let size = 1.7 / rig.height;
    let gltf = |v: DVec3| [v.x * size, v.z * size, -v.y * size];
    let bones: Vec<Bone> = REQUIRED.iter().map(|n| Bone::named(n).unwrap()).collect();
    let mut contacts = BTreeMap::new();
    for (foot, on) in rig.feet.iter().zip(&report.contacts) {
        contacts.insert(foot.name.clone(), on.iter().map(|on| if *on { 0.9 } else { 0.1 }).collect());
    }
    Recording {
        format: FORMAT.into(),
        fps: 30.0,
        made_by: "test".into(),
        video: Some(Video { file: "a.mp4".into(), start: 0.0, duration: 2.0, fps: 30.0 }),
        bones: REQUIRED.map(String::from).to_vec(),
        rest: bones.iter().map(|b| gltf(rig.joints[b])).collect(),
        positions: motion.frames.iter().map(|f| bones.iter().map(|b| gltf(f.bones[b].position)).collect()).collect(),
        turns: motion
            .frames
            .iter()
            .map(|f| {
                let turn = |b: &Bone| {
                    let q = DQuat::from_mat3(&f.bones[b].turn);
                    [q.x, q.z, -q.y, q.w]
                };
                bones.iter().map(turn).collect()
            })
            .collect(),
        contacts,
        legs_seen: 1.0,
    }
}

fn at(recording: &Recording, frame: usize, bone: &str) -> DVec3 {
    DVec3::from_array(recording.positions[frame][recording.index(bone)])
}

fn top_speed(recording: &Recording, bone: &str) -> (usize, f64) {
    (1..recording.positions.len())
        .map(|f| (f, at(recording, f, bone).distance(at(recording, f - 1, bone)) * recording.fps))
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap()
}

/// How far a joint is from the mean of its neighbours in time: trembling, in metres.
fn tremble(recording: &Recording, bone: &str, frames: std::ops::Range<usize>) -> f64 {
    let count = frames.len() as f64;
    let off = |f: usize| at(recording, f, bone) - (at(recording, f - 1, bone) + at(recording, f + 1, bone)) / 2.0;
    (frames.map(|f| off(f).length_squared()).sum::<f64>() / count).sqrt()
}

/// Noise that is the same in every run.
fn noise(i: usize) -> f64 {
    let x = (i as f64 * 12.9898).sin() * 43758.5453;
    (x - x.floor()) * 2.0 - 1.0
}

#[test]
fn floating_sliding_and_trembling_go_away_and_the_punch_stays() {
    let rig = knight();
    let truth = punch(&rig);
    let mut raw = truth.clone();
    let bones = raw.bones.len();
    for (f, frame) in raw.positions.iter_mut().enumerate() {
        for (b, p) in frame.iter_mut().enumerate() {
            let shake = |axis: usize| noise((f * bones + b) * 3 + axis) * 0.005;
            // Up by 9 cm and aside by 12 cm over the take.
            p[0] += 0.12 * f as f64 / 60.0 + shake(0);
            p[1] += 0.09 * f as f64 / 60.0 + shake(1);
            p[2] += shake(2);
        }
    }
    let mut done = raw.clone();
    assert!(clean(&mut done, &PLAIN));
    done.validate().unwrap();

    for (foot, stands) in [("toes_r", 2..58), ("toes_l", 2..13), ("toes_l", 28..58)] {
        let places: Vec<DVec3> = stands.map(|f| at(&done, f, foot)).collect();
        let slide = places.iter().map(|p| p.distance(places[0])).fold(0.0, f64::max);
        assert!(slide < 0.012, "{foot} slides {slide}");
        assert!((places[0].y - done.rest[done.index(foot)][1]).abs() < 0.012, "{foot} is at {}", places[0].y);
    }
    let step = at(&done, 40, "toes_l").z - at(&done, 5, "toes_l").z;
    let wanted = at(&truth, 40, "toes_l").z - at(&truth, 5, "toes_l").z;
    assert!((step - wanted).abs() < 0.03, "the step is {step}, not {wanted}");
    let hips = at(&done, 58, "hips").y - at(&truth, 58, "hips").y;
    assert!(hips.abs() < 0.015, "the hips float by {hips}");

    let (raw_shake, shake) = (tremble(&raw, "hand_r", 2..12), tremble(&done, "hand_r", 2..12));
    assert!(shake < raw_shake / 3.0, "trembling {raw_shake} became {shake}");
    let (hit, speed) = top_speed(&truth, "hand_r");
    let (found, kept) = top_speed(&done, "hand_r");
    assert!(found.abs_diff(hit) <= 1, "fastest at {found}, not {hit}");
    assert!(kept > speed * 0.92, "the punch slowed from {speed} to {kept}");
}

#[test]
fn repeated_frames_are_filled() {
    let rig = knight();
    let truth = punch(&rig);
    let mut raw = truth.clone();
    raw.video.as_mut().unwrap().fps = 25.0;
    for f in 0..raw.positions.len() {
        // The latest picture of the 25 fps video that is already due.
        let picture = (0..).take_while(|k| (*k as f64 * 1.2).round() as usize <= f).last().unwrap() as f64 * 1.2;
        let (a, t) = (picture.floor() as usize, picture.fract());
        let b = (a + 1).min(60);
        for bone in 0..raw.bones.len() {
            let place = |f: usize| DVec3::from_array(truth.positions[f][bone]);
            raw.positions[f][bone] = place(a).lerp(place(b), t).to_array();
            let turn = |f: usize| DQuat::from_array(truth.turns[f][bone]);
            raw.turns[f][bone] = turn(a).slerp(turn(b), t).to_array();
        }
    }
    let stops = |r: &Recording| {
        let step = |f: usize| at(r, f, "hand_r").distance(at(r, f - 1, "hand_r"));
        (25..29).filter(|f| step(*f) < step(f - 1).min(step(f + 1)) * 0.5).count()
    };
    assert!(stops(&raw) > 0);
    let mut done = raw.clone();
    clean(&mut done, &PLAIN);
    assert_eq!(stops(&done), 0);
    let mut calm = truth.clone();
    clean(&mut calm, &PLAIN);
    for f in 0..=59 {
        let off = at(&done, f, "hand_r").distance(at(&calm, f, "hand_r"));
        assert!(off < 0.04, "frame {f} is {off} away");
    }
}

#[test]
fn the_person_faces_forward_wherever_the_camera_stood() {
    let rig = knight();
    let truth = punch(&rig);
    let mut raw = truth.clone();
    let away = DQuat::from_rotation_y(1.9);
    raw.positions.iter_mut().flatten().for_each(|p| *p = (away * DVec3::from_array(*p) + DVec3::X * 3.0).to_array());
    raw.turns.iter_mut().flatten().for_each(|q| *q = (away * DQuat::from_array(*q)).to_array());
    let mut left = raw.clone();
    clean(&mut raw, &PLAIN);
    clean(&mut left, &Options { turn: 90.0, ..PLAIN });
    let blow = |r: &Recording| (at(r, 28, "hand_r") - at(r, 28, "upper_arm_r")).normalize();
    let wanted = blow(&truth);
    assert!(blow(&raw).dot(wanted) > 0.99, "{} is not {wanted}", blow(&raw));
    assert!(blow(&left).dot(DQuat::from_rotation_y(PI / 2.0) * wanted) > 0.99, "{}", blow(&left));
    let feet = (at(&raw, 0, "toes_r") + at(&raw, 0, "toes_l")) / 2.0;
    assert!(feet.x.abs() < 0.05, "{feet}");
}

#[test]
fn legs_out_of_the_picture_are_left_alone() {
    let rig = knight();
    let mut raw = punch(&rig);
    raw.legs_seen = 0.2;
    assert!(!clean(&mut raw.clone(), &PLAIN));
    assert!(clean(&mut raw, &Options { whole_body: Some(true), ..PLAIN }));
}

#[test]
fn the_punch_is_found() {
    let rig = knight();
    let mut take = punch(&rig);
    clean(&mut take, &PLAIN);
    let found = strikes(&take, 1.0, true);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].with, "hand_r");
    assert_eq!(found[0].hit, top_speed(&take, "hand_r").0);
    assert!((22..=25).contains(&found[0].start), "{found:?}");
}

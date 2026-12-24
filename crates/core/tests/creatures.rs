//! Creatures: finding what a model is made of, posing it, and exporting it.

use std::path::{Path, PathBuf};

use animwright_core::adopt::inspect;
use animwright_core::rig::Kind;
use animwright_core::{Character, Clip, Motion, Rig, check, solve};
use glam::DVec3;

const ALL: [&str; 6] = ["wolf", "eagle", "spider", "piranha", "dragon", "snake"];

fn folder(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples").join(name)
}

fn rig(name: &str) -> Rig {
    Character::load(&folder(name).join("character.toml")).unwrap().1
}

/// The clips beside a creature.
fn clips(name: &str) -> Vec<PathBuf> {
    let files = std::fs::read_dir(folder(name)).unwrap().map(|f| f.unwrap().path());
    files.filter(|p| p.extension().is_some_and(|e| e == "toml") && !p.ends_with("character.toml")).collect()
}

fn posed(rig: &Rig, keys: &str) -> Motion {
    let clip = Clip::parse(&format!("name = \"test\"\nframes = 20\n{keys}")).unwrap();
    clip.fits(rig).unwrap();
    solve(&clip, rig)
}

fn at(rig: &Rig, motion: &Motion, frame: usize, bone: &str) -> DVec3 {
    motion.frames[frame].bones[&rig.find(bone).unwrap()].position
}

/// The parts of a model, as `animwright rig` lists them, without the numbers of the bones.
fn parts(name: &str) -> Vec<String> {
    let model = std::fs::read(Character::load(&folder(name).join("character.toml")).unwrap().0.model).unwrap();
    let found = inspect(&model, &Character { kind: Kind::Creature, ..Character::default() }).unwrap();
    let mut names: Vec<_> = found.limbs.into_iter().map(|l| l.name).collect();
    names.sort();
    names
}

#[test]
fn the_build_of_every_example_is_found() {
    let four = ["leg_back_l", "leg_back_r", "leg_front_l", "leg_front_r", "neck", "spine", "tail"];
    let wolf = parts("wolf");
    assert!(four.iter().all(|p| wolf.contains(&p.to_string())), "{wolf:?}");
    for name in ["eagle", "dragon"] {
        let found = parts(name);
        for part in ["leg_l", "leg_r", "wing_l", "wing_r", "tail", "neck", "head"] {
            assert!(found.contains(&part.to_string()), "{name}: {found:?}");
        }
    }
    let spider = parts("spider");
    assert_eq!(spider.iter().filter(|p| p.starts_with("leg_")).count(), 8, "{spider:?}");
    let piranha = parts("piranha");
    assert!(["fin_l", "fin_r", "tail"].iter().all(|p| piranha.contains(&p.to_string())), "{piranha:?}");
    assert_eq!(parts("snake"), ["head", "neck", "tail"]);
}

#[test]
fn a_creature_is_told_from_a_person() {
    let kind = |file: PathBuf| inspect(&std::fs::read(file).unwrap(), &Character::default()).unwrap().kind;
    assert_eq!(kind(folder("knight").join("Knight.glb")), Kind::Biped);
    for name in ALL {
        let model = Character::load(&folder(name).join("character.toml")).unwrap().0.model;
        assert_eq!(kind(model), Kind::Creature, "{name}");
    }
}

#[test]
fn heads_are_in_front_and_nothing_is_under_the_ground() {
    for name in ALL {
        let rig = rig(name);
        let motion = Motion::at_rest(&rig);
        // The abdomen of a spider is behind, everything else here has a head.
        let (front, back) = if name == "spider" { ("body", "abdomen") } else { ("head", "body") };
        assert!(at(&rig, &motion, 0, front).y < at(&rig, &motion, 0, back).y, "{name}");
        assert!(rig.mesh.vertices.iter().all(|v| v.position.z > -0.021 * rig.height), "{name}");
    }
}

#[test]
fn every_example_passes_its_checks_and_loops_close() {
    for name in ALL {
        let rig = rig(name);
        assert!(!clips(name).is_empty());
        for path in clips(name) {
            let clip = Clip::load(&path, &rig).unwrap();
            let motion = solve(&clip, &rig);
            let report = check(&clip, &rig, &motion);
            assert!(report.passed(), "{}: {:?}", path.display(), report.issues().collect::<Vec<_>>());
            let last = motion.frames.last().unwrap();
            for bone in rig.bones.iter().filter(|_| clip.looped) {
                let off = motion.frames[0].bones[&bone.bone].position.distance(last.bones[&bone.bone].position);
                assert!(off < 1e-9, "{}: {} jumps by {off}", path.display(), bone.name);
            }
        }
    }
}

#[test]
fn at_rest_every_joint_is_where_the_model_has_it() {
    for name in ALL {
        let rig = rig(name);
        let motion = posed(&rig, "[[key]]\nframe = 0");
        let rest = Motion::at_rest(&rig);
        for bone in &rig.bones {
            let off = motion.frames[0].bones[&bone.bone].position.distance(rest.frames[0].bones[&bone.bone].position);
            assert!(off < 1e-3 * rig.scale.max(1.0), "{name}: {} is off by {off}", bone.name);
        }
    }
}

#[test]
fn a_planted_paw_stays_while_the_body_moves() {
    for name in ["wolf", "spider"] {
        let rig = rig(name);
        let drop = -0.1 * rig.height;
        let body = format!("body = [{0}, {0}, {drop}]\nbody_turn = [3, 4, 2]", drop / 3.0);
        let motion = posed(&rig, &format!("[[key]]\nframe = 0\n[key.set]\n{body}"));
        let rest = Motion::at_rest(&rig);
        for foot in &rig.feet {
            let off = rig.sole(foot, &motion.frames[0]).distance(rig.sole(foot, &rest.frames[0]));
            assert!(off < 1e-3 * rig.height, "{name}: {} by {off}", rig.name(foot.bone));
        }
        assert!(at(&rig, &motion, 0, "body").z < at(&rig, &rest, 0, "body").z);
    }
}

#[test]
fn limbs_keep_their_lengths() {
    // The joints of the piranha and of the snake's neck run towards the body, so there a joint is the
    // tip of its bone.
    for name in ["wolf", "eagle", "spider", "dragon"] {
        let rig = rig(name);
        for path in clips(name) {
            let motion = solve(&Clip::load(&path, &rig).unwrap(), &rig);
            let rest = &Motion::at_rest(&rig).frames[0];
            for bone in &rig.bones {
                let Some(parent) = bone.parent else { continue };
                let length = |f: &animwright_core::solve::Frame| {
                    let (a, b) = (&f.bones[&parent], &f.bones[&bone.bone]);
                    a.turn.transpose() * (b.position - a.position)
                };
                for (i, frame) in motion.frames.iter().enumerate() {
                    let off = length(frame).distance(length(rest));
                    assert!(off < 1e-6 * rig.height.max(1.0), "{} {i}: {} by {off}", path.display(), bone.name);
                }
            }
        }
    }
}

#[test]
fn wings_mirror_and_a_wave_runs_along_a_tail() {
    let dragon = rig("dragon");
    let motion = posed(&dragon, "[[key]]\nframe = 0\n[key.set]\nwing_l = [30, 10, 5]\nwing_r = [30, 10, 5]");
    let (l, r) = (at(&dragon, &motion, 0, "wing_l_4"), at(&dragon, &motion, 0, "wing_r_4"));
    assert!((l.x + r.x).abs() < 0.02 * dragon.height && (l.z - r.z).abs() < 0.02 * dragon.height, "{l} {r}");
    assert!(l.z > at(&dragon, &Motion::at_rest(&dragon), 0, "wing_l_4").z);

    // With a trail the tip starts later than the base.
    let wolf = rig("wolf");
    let swing = "[[key]]\nframe = 0\n[key.set]\ntail = [0, 0, 0]\n[[key]]\nframe = 10\n[key.set]\ntail = [0, 60, 0]";
    let (stiff, wave) = (posed(&wolf, swing), posed(&wolf, &format!("[trail]\ntail = 2.0\n{swing}")));
    let tip = |m: &Motion| at(&wolf, m, 5, "tail_4").x.abs();
    assert!(tip(&wave) < tip(&stiff), "{} {}", tip(&wave), tip(&stiff));
}

#[test]
fn a_build_can_be_given_and_mistakes_are_explained() {
    let model = std::fs::read(folder("snake").join("Snake.glb")).unwrap();
    let given = |text: &str| -> animwright_core::Result<Rig> {
        let character: Character = toml::from_str(&format!("kind = \"creature\"\nmodel = \"x\"\n{text}")).unwrap();
        Rig::from_glb(&model, &character)
    };
    let own = given("root = \"root\"\n[[part]]\nname = \"rear\"\nkind = \"chain\"\nbones = [\"body_01\", \"body_02\"]");
    let own = own.unwrap();
    assert!(own.channel("rear_curl").is_some() && own.channel("tail").is_none());
    let error = |text: &str| {
        let Err(error) = given(text) else { panic!("this is a mistake") };
        error.to_string()
    };
    let missing = error("root = \"root\"\n[[part]]\nname = \"rear\"\nkind = \"chain\"\nbones = [\"nothing\"]");
    assert!(missing.contains("nothing"), "{missing}");
    assert!(error("weapon = \"head\"").contains("weapon"));
    let reserved = error("root = \"root\"\n[[part]]\nname = \"body\"\nkind = \"chain\"\nbones = [\"body_01\"]");
    assert!(reserved.contains("body"), "{reserved}");

    let unknown = Clip::parse("name = \"a\"\nframes = 5\n[trail]\nhead = 1.0\n[[key]]\nframe = 0").unwrap();
    assert!(unknown.fits(&rig("snake")).unwrap_err().to_string().contains("head"));
}

#[test]
fn a_walk_goes_along_to_a_smaller_animal() {
    let wolf = rig("wolf");
    let path = folder("wolf").join("character.toml");
    let mut character = Character::load(&path).unwrap().0;
    character.scale = character.scale.map(|s| s * 0.25);
    let cub = Rig::from_glb(&std::fs::read(&character.model).unwrap(), &character).unwrap();
    let text = std::fs::read_to_string(folder("wolf").join("walk.toml")).unwrap();
    let clip = Clip::parse(&animwright_core::carry::carry(&text, &wolf, &cub).unwrap()).unwrap();
    let small = solve(&clip, &cub);
    let large = solve(&Clip::parse(&text).unwrap(), &wolf);
    assert!(check(&clip, &cub, &small).passed());
    let (a, b) = (at(&cub, &small, 5, "body"), at(&wolf, &large, 5, "body"));
    assert!(a.distance(b * 0.25) < 1e-3 * wolf.height, "{a} {b}");
}

#[test]
fn a_foot_with_toes_stays_flat_and_knees_bend_forward() {
    // A person read as a creature, because it has a flat foot, toes and straight legs.
    let mut character = Character::load(&folder("knight").join("character.toml")).unwrap().0;
    (character.kind, character.weapon) = (Kind::Creature, None);
    let rig = Rig::from_glb(&std::fs::read(&character.model).unwrap(), &character).unwrap();
    let motion = posed(&rig, "[[key]]\nframe = 0\n[key.set]\nbody = [0, 0, -0.12]");
    let rest = Motion::at_rest(&rig);
    let bone = |node: &str| rig.bones.iter().find(|b| b.node.as_deref() == Some(node)).unwrap().bone;
    for side in ["l", "r"] {
        for part in ["foot", "toes"] {
            let bone = bone(&format!("{part}.{side}"));
            let (now, then) = (&motion.frames[0].bones[&bone], &rest.frames[0].bones[&bone]);
            assert!(now.position.distance(then.position) < 1e-3, "{part}.{side}");
            assert!((now.turn.x_axis - then.turn.x_axis).length() < 1e-6, "{part}.{side}");
        }
        let lifted = posed(&rig, &format!("[[key]]\nframe = 0\n[key.set]\nleg_{side}_turn = [30, 0]"));
        let place = |motion: &Motion, part: &str| motion.frames[0].bones[&bone(&format!("{part}.{side}"))].position;
        assert!(place(&lifted, "toes").distance(place(&rest, "toes")) < 1e-6, "toes.{side} slide");
        assert!(place(&lifted, "foot").z > place(&rest, "foot").z + 0.02, "heel.{side} stays down");
        let knee = bone(&format!("lowerleg.{side}"));
        let moved = motion.frames[0].bones[&knee].position - rest.frames[0].bones[&knee].position;
        assert!(moved.y < -0.05 && moved.x.abs() < 0.01, "{moved}");
    }
}

#[test]
fn examples_have_the_size_of_what_they_show() {
    for (name, least, most) in [("wolf", 0.7, 1.1), ("eagle", 0.8, 1.3), ("spider", 0.6, 1.0), ("piranha", 0.1, 0.4)] {
        let height = rig(name).height;
        assert!((least..most).contains(&height), "{name}: {height}");
    }
}

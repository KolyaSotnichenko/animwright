use std::path::{Path, PathBuf};

use animwright_core::{Character, Clip, solve};
use animwright_sprites::parts::is_puppet;
use animwright_sprites::{Direction, Job, Puppet, Settings, align, bake, cut};
use image::{Rgba, RgbaImage};

fn example(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples").join(path)
}

fn solid(image: &RgbaImage) -> usize {
    image.pixels().filter(|p| p[3] > 0).count()
}

#[test]
fn an_attack_becomes_sprites_from_eight_directions() {
    let (_, rig) = Character::load(&example("knight/character.toml")).unwrap();
    let clip = Clip::load(&example("knight/attack.toml"), &rig).unwrap();
    let motion = solve(&clip, &rig);
    let settings = Settings { frames: 8, colors: Some(16), ..Settings::default() };
    let atlas = bake(&rig, &clip, &motion, &settings).unwrap();
    assert_eq!((atlas.strips.len(), atlas.durations.len()), (8, 8));
    let length: f64 = atlas.durations.iter().sum();
    assert!((length - 27.0 * 1000.0 / clip.fps).abs() < 1e-6);

    let mut colors: Vec<_> = Vec::new();
    for strip in &atlas.strips {
        for frame in &strip.frames {
            assert!(solid(frame) > 300);
            assert!(frame.pixels().all(|p| p[3] == 0 || p[3] == 255));
            let edge = |x: u32, y: u32| x == 0 || y == 0 || x == frame.width() - 1 || y == frame.height() - 1;
            assert!(frame.enumerate_pixels().all(|(x, y, p)| p[3] == 0 || !edge(x, y)), "cut off at the edge");
            colors.extend(frame.pixels().filter(|p| p[3] > 0).map(|p| p.0));
        }
    }
    colors.sort_unstable();
    colors.dedup();
    assert!(colors.len() <= 16);

    // The cape hangs on the back: from behind there is much of it, from the front little.
    let red = |d: Direction| {
        let strip = atlas.strips.iter().find(|s| s.direction == Some(d)).unwrap();
        strip.frames[0].pixels().filter(|p| p[3] > 0 && p[0] > 110 && p[1] < 80).count()
    };
    assert!(red(Direction::Up) > 3 * red(Direction::Down), "{} {}", red(Direction::Up), red(Direction::Down));

    let folder = tempfile::tempdir().unwrap();
    let saved = atlas.save(folder.path()).unwrap();
    let data: serde_json::Value = serde_json::from_slice(&std::fs::read(saved.data).unwrap()).unwrap();
    let sheet = image::open(saved.image).unwrap().to_rgba8();
    assert_eq!(data["meta"]["size"]["w"], sheet.width());
    let attack = &data["animations"][4];
    assert_eq!((attack["name"].as_str(), attack["direction"].as_str()), (Some("attack_left"), Some("left")));
    let hit = attack["hit"].as_u64().unwrap() as usize;
    let place = &data["frames"][attack["frames"][hit].as_str().unwrap()]["frame"];
    let at = |k: &str| place[k].as_u64().unwrap() as u32;
    let cell = image::imageops::crop_imm(&sheet, at("x"), at("y"), at("w"), at("h")).to_image();
    assert_eq!(cell, atlas.strips[4].frames[hit]);
}

#[test]
fn the_character_keeps_its_size_and_place_from_clip_to_clip() {
    let (_, rig) = Character::load(&example("knight/character.toml")).unwrap();
    let mut scales = Vec::new();
    for name in ["idle", "run", "death", "jump"] {
        let clip = Clip::load(&example(&format!("knight/{name}.toml")), &rig).unwrap();
        let settings = Settings { size: 48, height: Some(40.0), ..Settings::default() };
        let atlas = bake(&rig, &clip, &solve(&clip, &rig), &settings).unwrap();
        assert!(atlas.cell[0] > 48 && atlas.cell[0].is_multiple_of(8), "{name} {:?}", atlas.cell);
        assert_eq!(atlas.pivot[0], atlas.cell[0] / 2);
        scales.push(atlas.pixels_per_unit);
    }
    assert!(scales.windows(2).all(|s| s[0] == s[1]));
}

#[test]
fn the_2d_knight_passes_its_checks_and_keeps_its_feet() {
    let character = example("knight-2d/character.toml");
    assert!(is_puppet(&character) && !is_puppet(&example("knight/character.toml")));
    let puppet = Puppet::load(&character).unwrap();
    for name in ["idle", "attack"] {
        let clip = puppet.clip(&example(&format!("knight-2d/{name}.toml"))).unwrap();
        let motion = puppet.solve(&clip);
        let report = puppet.check(&clip, &motion);
        assert!(report.passed(), "{name}: {:?}", report.checks);
        // The foot is drawn where the limb ends.
        let (limb, foot) = (&puppet.drawing.limbs[0], puppet.part("foot_r").unwrap());
        assert_eq!(limb.name, "leg_r");
        for frame in &motion {
            let ankle = frame.placed(foot).transform_point2(limb.tip.into());
            assert!(ankle.distance(frame.tips[0]) < 0.2, "{ankle} {}", frame.tips[0]);
        }
        let atlas = puppet.bake(&clip, &Settings::default()).unwrap();
        assert_eq!(atlas.strips.len(), 1);
        assert!(atlas.strips[0].frames.iter().all(|f| solid(f) > 300));
    }
}

#[test]
fn a_part_moves_to_another_layer_and_shows_another_picture() {
    let folder = tempfile::tempdir().unwrap();
    let paint = |name: &str, color: [u8; 4]| {
        RgbaImage::from_pixel(20, 20, Rgba(color)).save(folder.path().join(name)).unwrap();
    };
    paint("a.png", [255, 0, 0, 255]);
    paint("a2.png", [255, 255, 0, 255]);
    paint("b.png", [0, 0, 255, 255]);
    let character = folder.path().join("character.toml");
    std::fs::write(
        &character,
        "kind = \"parts\"\n[[part]]\nname = \"b\"\nimage = \"b.png\"\npivot = [10, 10]\n\
         [[part]]\nname = \"a\"\nimage = \"a.png\"\nimages = { open = \"a2.png\" }\npivot = [10, 10]\n",
    )
    .unwrap();
    let puppet = Puppet::load(&character).unwrap();
    let clip = puppet
        .parse("name = \"x\"\nframes = 4\n[[key]]\nframe = 0\n[key.set]\na = 0\n[[key]]\nframe = 2\n[key.set]\na = { over = \"b\", image = \"open\" }\n")
        .unwrap();
    let motion = puppet.solve(&clip);
    let middle = |i: usize| {
        let picture = puppet.draw(&motion[i], 20, puppet.ground, 1.0, true);
        picture.get_pixel(10, 10).0
    };
    assert_eq!(
        [middle(0), middle(1), middle(2), middle(4)],
        [[0, 0, 255, 255], [0, 0, 255, 255], [255, 255, 0, 255], [255, 255, 0, 255]]
    );
    let wrong = puppet.parse("name = \"x\"\nframes = 4\n[[key]]\nframe = 0\n[key.set]\nc = 0\n").unwrap_err();
    assert!(wrong.to_string().contains("no \"c\", there are: root, b, a"), "{wrong}");
}

#[test]
fn trembling_sprites_are_put_in_line() {
    let (_, rig) = Character::load(&example("knight/character.toml")).unwrap();
    let clip = Clip::load(&example("knight/idle.toml"), &rig).unwrap();
    let settings = Settings { frames: 8, directions: vec![Direction::Right], ..Settings::default() };
    let steady = bake(&rig, &clip, &solve(&clip, &rig), &settings).unwrap();
    let shake = [[0, 0], [4, -2], [-3, 1], [2, 3], [-5, 0], [1, -4], [3, 2], [-2, -1]];
    let folder = tempfile::tempdir().unwrap();
    let mut sheet = RgbaImage::from_pixel(8 * 120, 120, Rgba([250, 250, 250, 255]));
    for (i, (frame, [x, y])) in steady.strips[0].frames.iter().zip(shake).enumerate() {
        image::imageops::overlay(&mut sheet, frame, i as i64 * 120 + 12 + x, 12 + y);
    }
    sheet.save(folder.path().join("sheet.png")).unwrap();
    for (grid, height) in [("grid = [8, 1]\n", ""), ("", ""), ("grid = [8, 1]\n", "height = 96\n")] {
        let job = folder.path().join("job.toml");
        std::fs::write(&job, format!("name = \"idle\"\nsheet = \"sheet.png\"\n{grid}{height}")).unwrap();
        let aligned = align(&Job::load(&job).unwrap(), folder.path()).unwrap();
        assert_eq!(aligned.moved.len(), 8);
        if !grid.is_empty() {
            let first = aligned.moved[0].was_off[0];
            for (moved, [x, _]) in aligned.moved.iter().zip(shake) {
                assert!((moved.was_off[0] - first - x as f64).abs() <= 1.0, "{:?} {x}", moved.was_off);
            }
        }
        // Laid over each other the frames are sharp: few pixels are half empty.
        let pale = |i: &RgbaImage| i.pixels().filter(|p| p[3] > 0 && p[3] < 200).count() as f64 / solid(i) as f64;
        assert!(pale(&aligned.after) < pale(&aligned.before) || grid.is_empty());
        let tall = if height.is_empty() { 40.0..60.0 } else { 90.0..110.0 };
        assert!(tall.contains(&f64::from(aligned.atlas.pivot[1])), "{:?}", aligned.atlas.pivot);
    }
}

#[test]
fn a_model_is_cut_only_into_a_new_folder() {
    let (_, rig) = Character::load(&example("knight/character.toml")).unwrap();
    let folder = tempfile::tempdir().unwrap();
    let made = cut(&rig, folder.path(), 64).unwrap();
    let puppet = Puppet::load(&made).unwrap();
    assert!((puppet.height - 64.0).abs() < 4.0, "{}", puppet.height);
    assert!(cut(&rig, folder.path(), 64).unwrap_err().to_string().contains("exists already"));
}

#[test]
fn variants_of_a_2d_clip_pass_differ_and_can_be_saved() {
    let knight = Puppet::load(&example("knight-2d/character.toml")).unwrap();
    let clip = knight.clip(&example("knight-2d/attack.toml")).unwrap();
    let found = knight.search(&clip, 120, 4, 1).unwrap();
    assert!(found.best.len() == 4 && found.passed >= 4 && found.tried <= 120, "{} {}", found.passed, found.tried);
    for variant in &found.best {
        for (vary, value) in clip.vary.iter().zip(&variant.values) {
            assert!((vary.range[0]..=vary.range[1]).contains(value));
        }
        // What is saved is what was checked, and the settings that vary did not name are kept.
        let saved = knight.parse(&variant.clip.to_toml().unwrap()).unwrap();
        assert!(saved.vary.is_empty() && knight.check(&saved, &knight.solve(&saved)).passed());
        let turn = 18.0 * variant.values[1];
        let body = toml::Value::try_from(&saved.keys.iter().find(|k| k.frame == 11.0).unwrap().set["body"]).unwrap();
        assert!((body["turn"].as_float().unwrap() - turn).abs() < 1e-3);
        assert_eq!(body["move"][1].as_float(), Some(-11.0));
    }
    let again = knight.search(&clip, 120, 4, 1).unwrap();
    assert_eq!(again.best[3].values, found.best[3].values);

    let text = clip.to_toml().unwrap();
    let wrong = knight.parse(&text.replace("leg_l.right", "leg_l.turn")).unwrap_err();
    assert!(format!("{wrong:#}").contains("write leg_l.right or leg_l.up"), "{wrong:#}");
}

#[test]
fn a_flat_clip_and_a_job_with_wrong_numbers_are_refused() {
    let puppet = Puppet::load(&example("knight-2d/character.toml")).unwrap();
    let clip = std::fs::read_to_string(example("knight-2d/attack.toml")).unwrap();
    let parsed = puppet.parse(&clip).unwrap();
    for (frames, fps, limit) in [(100_000_000, 24.0, "from 1 to 7200"), (26, 1e9, "at most 240")] {
        let mut wrong = parsed.clone();
        (wrong.frames, wrong.fps) = (frames, fps);
        let error = puppet.parse(&wrong.to_toml().unwrap()).unwrap_err().to_string();
        assert!(error.contains(limit), "{error}");
    }
    let empty = puppet.parse("").unwrap_err().to_string();
    assert!(empty.contains("a clip file needs `name`"), "{empty}");

    let folder = tempfile::tempdir().unwrap();
    RgbaImage::from_pixel(8, 8, Rgba([255; 4])).save(folder.path().join("sheet.png")).unwrap();
    for (more, limit) in [("grid = [100000, 100000]", "at most 1024 cells"), ("height = nan", "height must be")] {
        let text = format!("name = \"a\"\nsheet = \"sheet.png\"\n{more}\n");
        let error = align(&toml::from_str::<Job>(&text).unwrap(), folder.path()).err().unwrap().to_string();
        assert!(error.contains(limit), "{error}");
    }
}

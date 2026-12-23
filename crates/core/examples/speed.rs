//! Time to solve and check one variant: `cargo run --release --example speed -- <character.toml> <clip.toml>`

use std::path::Path;
use std::time::Instant;

use animwright_core::{Character, Clip, check, solve};

fn main() -> animwright_core::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let [_, character, clip] = args.as_slice() else {
        eprintln!("usage: speed <character.toml> <clip.toml>");
        std::process::exit(2);
    };
    let (_, rig) = Character::load(Path::new(character))?;
    let clip = Clip::load(Path::new(clip), &rig)?;
    const RUNS: u32 = 2000;
    let start = Instant::now();
    for _ in 0..RUNS {
        std::hint::black_box(check(&clip, &rig, &solve(&clip, &rig)));
    }
    println!(
        "{} frames: {:.3} ms per variant on one core",
        clip.frames + 1,
        start.elapsed().as_secs_f64() * 1000.0 / f64::from(RUNS)
    );
    Ok(())
}

//! Prints which bones the engine finds in models that have no `character.toml` yet:
//! `cargo run -p animwright-core --example bones -- model.glb...`

use animwright_core::{Character, Rig};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    for path in std::env::args().skip(1) {
        println!("{path}");
        match Rig::from_glb(&std::fs::read(&path)?, &Character::default()) {
            Ok(rig) => {
                for bone in &rig.bones {
                    let p = rig.joints[&bone.bone];
                    let node = bone.node.as_deref().unwrap_or("-");
                    println!("  {:<12} {node:<28} {:>6.2} {:>6.2} {:>6.2}", bone.name, p.x, -p.y, p.z);
                }
            }
            Err(error) => println!("  {error}"),
        }
    }
    Ok(())
}

//! Aviato animation engine.
//!
//! Engine space is right-handed and Z-up: +X is the character's left, -Y is
//! forward. Clip files use the friendlier `[left, forward, up]` order.

pub mod adopt;
pub mod base;
pub mod biped;
pub mod check;
pub mod clip;
pub mod export;
pub mod math;
pub mod rig;
mod skeleton;
pub mod solve;
pub mod vary;

pub use base::{Base, Recording, Reference};
pub use check::{Check, Report, check};
pub use clip::Clip;
pub use rig::{Bone, Character, Rig, Side};
pub use solve::{Motion, pose_at, solve};
pub use vary::{Search, search};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("cannot read {path}: {source}")]
    Io { path: String, source: std::io::Error },
    #[error("{0}")]
    Toml(#[from] toml::de::Error),
    #[error("cannot read the model: {0}")]
    Gltf(#[from] gltf::Error),
    #[error("{0}")]
    Invalid(String),
}

pub type Result<T> = std::result::Result<T, Error>;

pub(crate) fn read(path: &std::path::Path) -> Result<Vec<u8>> {
    std::fs::read(path).map_err(|source| Error::Io { path: path.display().to_string(), source })
}

pub(crate) fn read_text(path: &std::path::Path) -> Result<String> {
    std::fs::read_to_string(path).map_err(|source| Error::Io { path: path.display().to_string(), source })
}

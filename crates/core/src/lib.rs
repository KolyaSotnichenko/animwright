//! Animwright animation engine.
//!
//! Engine space is right-handed and Z-up: +X is the character's left, -Y is
//! forward. Clip files use the friendlier `[left, forward, up]` order.

pub mod adopt;
pub mod anatomy;
mod attach;
pub mod biped;
pub mod carry;
pub mod check;
pub mod clean;
pub mod clip;
pub mod creature;
pub mod detail;
pub mod export;
pub mod material;
pub mod math;
pub mod object;
pub mod own;
mod path;
pub mod rig;
pub mod shell;
mod skeleton;
mod solid;
pub mod solve;
pub mod textures;
pub mod vary;

pub use biped::{own_pose, upright};
pub use check::{Check, Report, check};
pub use clip::Clip;
pub use rig::{Bone, Character, Rig, Side};
pub use solve::{Frame, Motion, solve};
pub use vary::{Search, search};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    // The cause is part of the text, so it must not be a `source` too: it would be printed twice.
    #[error("cannot read {path}: {why}")]
    Io { path: String, why: std::io::Error },
    #[error(transparent)]
    Toml(#[from] toml::de::Error),
    #[error("cannot read the model: {0}")]
    Gltf(gltf::Error),
    #[error("{0}")]
    Invalid(String),
}

impl From<gltf::Error> for Error {
    fn from(error: gltf::Error) -> Self {
        Self::Gltf(error)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

pub(crate) fn read(path: &std::path::Path) -> Result<Vec<u8>> {
    std::fs::read(path).map_err(|why| Error::Io { path: path.display().to_string(), why })
}

pub(crate) fn read_text(path: &std::path::Path) -> Result<String> {
    std::fs::read_to_string(path).map_err(|why| Error::Io { path: path.display().to_string(), why })
}

/// The binary part of a GLB, with a clear word on what is wrong when it cannot be animated.
pub(crate) fn binary(document: &gltf::Document, blob: Option<Vec<u8>>) -> Result<Vec<u8>> {
    if document.meshes().len() == 0 {
        return Err(Error::Invalid(
            "the model has no mesh, only nodes: export it again with its mesh, not the skeleton or animations alone"
                .into(),
        ));
    }
    blob.ok_or_else(|| Error::Invalid("the model must be a single .glb file".into()))
}

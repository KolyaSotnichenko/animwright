//! The 2D side of Animwright: sprites of a 3D clip from several directions, characters made of
//! separate pictures, and ready-made sprites put in line. All of them end up in the same atlas.

pub mod align;
pub mod atlas;
pub mod bake;
pub mod cut;
pub mod parts;
mod picture;
pub mod settings;
mod sheet;
pub mod vary;

pub use align::{Aligned, Job, align};
pub use atlas::{Atlas, Strip};
pub use bake::bake;
pub use cut::cut;
pub use parts::{Puppet, PuppetClip, PuppetReport};
pub use settings::{Direction, Settings};
pub use vary::{PuppetSearch, PuppetVariant};

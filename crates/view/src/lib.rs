//! What the agent sees: frame sheets drawn on the processor, so they look the
//! same on every computer and need no graphics card.

pub mod paint;
mod render;
mod sheet;

pub use render::{Framing, Renderer, View, Zoom};
pub use sheet::{closeup, overview, variants, zoomed};

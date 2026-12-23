//! What the agent sees: frame sheets drawn on the processor, so they look the
//! same on every computer and need no graphics card.

mod paint;
mod render;
mod sheet;

pub use render::{Renderer, View};
pub use sheet::{Stills, closeup, overview, variants};

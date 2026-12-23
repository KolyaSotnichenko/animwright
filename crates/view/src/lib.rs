//! What the agent sees: frame sheets drawn on the processor, so they look the
//! same on every computer and need no graphics card.

mod paint;
mod render;
mod sheet;

pub use paint::{Color, LETTER, line, text};
pub use render::{Renderer, View, fill};
pub use sheet::{closeup, overview, variants};

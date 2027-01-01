//! The image engine: pixels, selections, painting, effects and codecs.
//!
//! Nothing in here knows about windows or GPUs, so it can be tested headlessly
//! and behaves identically on desktop and in the browser.

pub mod arrange;
mod clipboard;
pub mod codec;
pub mod color;
pub mod document;
pub mod effects;
pub mod fill;
pub mod geometry;
pub mod histogram;
pub mod layer;
pub mod material;
pub mod paint;
pub mod palette;
pub mod quantize;
pub mod raster;
pub mod selection;
pub mod text;
pub mod tiles;

pub use document::Document;
pub use raster::{Image, Rect, Rgba};
pub use selection::Mask;

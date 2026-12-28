//! Framework-agnostic off-thread font specimen renderer built on
//! `skrifa`, `rustybuzz`, and `zeno`.

pub mod cache;
pub mod error;
pub mod raster;
pub mod types;
pub mod worker;

pub use cache::SpecimenCache;
pub use error::{RenderError, Result};
pub use raster::{check_text_coverage, inspect_font_bytes, render_specimen_bytes};
pub use types::{
    CharsetGroup, FontInspection, InspectedAxis, NamedInstanceInfo, OpenTypeFeatureInfo,
    RenderRequest, RenderedSpecimen, SpecimenCacheKey, TextAlign, TextCoverage,
};
pub use worker::FontRenderer;

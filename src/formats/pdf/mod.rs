//! PDF vector import.
//!
//! Reads pages of a PDF and extracts the geometry they paint. The reader
//! interprets the page content stream directly, so no external PDF library,
//! C library or rasterizer is needed. Text is converted to glyph outlines
//! with the file's embedded fonts (or the closest system font when none is
//! embedded); images, fills and stroke widths are ignored. The result is the
//! centre-line geometry of every painted path, in PDF points, Y-up, with the
//! origin at the bottom-left corner of the page as it is displayed: the
//! page's crop box and rotation are applied, and content outside that page
//! box is not returned.
//!
//! Optional-content groups (PDF layers) become separate geometries, so the
//! embedding application can offer them for layer selection. Form XObjects
//! are expanded, including nested ones.
//!
//! Documents that need a password are rejected. Documents that are only
//! restricted with an owner password are rejected as well: the parser
//! cannot authenticate them. The embedding application can still render
//! such documents to a raster image with its own PDF renderer and trace
//! that instead.
//!
//! The work done for a file is bounded so that damaged or hostile input
//! cannot exhaust memory: unreadable tokens are skipped rather than ending
//! the page, recursive forms, very deep graphics state nesting and pages
//! beyond a fixed size are cut off and reported as issues.
//!
//! - `info`: document metadata, page boxes and optional-content layers
//! - `stream`: tolerant tokenizing of content streams
//! - `content`: page content-stream interpretation and path extraction
//! - `text`: text state, font resources and glyph outlines
//! - `encodings`: predefined character encodings and glyph names
//! - `cff`: bare CFF font programs
//! - `dash`: dash-pattern expansion
//! - `clip`: cropping geometry to the page box
//! - `writer`: a minimal single-image page writer

pub(crate) mod cff;
pub(crate) mod clip;
pub mod content;
pub(crate) mod dash;
mod encodings;
pub mod info;
pub(crate) mod stream;
pub(crate) mod text;
pub mod writer;

/// Multiplier converting PDF points to millimetres.
pub const POINTS_TO_MM: f64 = 25.4 / 72.0;

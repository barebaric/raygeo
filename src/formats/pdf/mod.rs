//! PDF vector import.
//!
//! Reads the first page of a PDF and extracts the paths it paints. The
//! reader interprets the page content stream directly, so no external
//! PDF library, C library or rasterizer is needed. Text is converted to
//! glyph outlines with the file's embedded fonts (or the closest system
//! font when none is embedded); images, fills and stroke widths are
//! ignored. The result is the centre-line geometry of every painted
//! path, in PDF points with the origin at the page's bottom-left corner.
//!
//! Optional-content groups (PDF layers) become separate geometries, so
//! the embedding application can offer them for layer selection. Form
//! XObjects are expanded, including nested ones. Encrypted documents are
//! rejected.
//!
//! - `info`: document metadata, page size and optional-content layers
//! - `content`: page content-stream interpretation and path extraction
//! - `text`: text state, font resources and glyph outlines
//! - `dash`: dash-pattern expansion
//! - `writer`: a minimal single-image page writer

pub(crate) mod content;
mod dash;
mod info;
mod text;
mod writer;

use crate::error::RaygeoResult;

pub use info::{PdfInfo, PdfLayer, PdfPage};
pub use writer::write_image_page;

/// Multiplier converting PDF points to millimetres.
pub const POINTS_TO_MM: f64 = 25.4 / 72.0;

/// Reads the page count, first-page size and title of a PDF.
///
/// Errors are [`crate::error::RaygeoError::PdfEncrypted`] for encrypted
/// documents and [`crate::error::RaygeoError::PdfParseError`] when the
/// object structure is damaged.
pub fn read_info(data: &[u8]) -> RaygeoResult<PdfInfo> {
    info::read_info(data)
}

/// Lists the optional-content groups (layers) of a PDF's first page.
pub fn read_layers(data: &[u8]) -> RaygeoResult<Vec<PdfLayer>> {
    info::read_layers(data)
}

/// Extracts the painted path geometry of one page.
///
/// `page_index` is zero-based. Geometries are in PDF points, Y-up, with
/// the page's bottom-left corner at the origin. Layers follow the
/// optional-content groups; content that is not inside one is reported
/// under `None`.
pub fn read_page_geometry(
    data: &[u8],
    page_index: usize,
) -> RaygeoResult<PdfPage> {
    content::read_page(data, page_index)
}

/// True when the data starts with the PDF file marker.
pub fn is_pdf(data: &[u8]) -> bool {
    data.starts_with(b"%PDF-")
}

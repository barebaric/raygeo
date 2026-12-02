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
mod clip;
pub(crate) mod content;
mod dash;
mod encodings;
mod info;
pub(crate) mod stream;
mod text;
mod writer;

use crate::error::RaygeoResult;
use crate::geo::geometry::Geometry;

pub use info::{PdfInfo, PdfLayer};
pub use writer::write_image_page;

/// Multiplier converting PDF points to millimetres.
pub const POINTS_TO_MM: f64 = 25.4 / 72.0;

/// Reads the page count, first-page size and title of a PDF.
///
/// The size is the one the page is displayed with: its crop box, with width
/// and height swapped for pages that are rotated by 90 or 270 degrees.
///
/// Errors are [`crate::error::RaygeoError::PdfEncrypted`] for documents
/// that need a password and [`crate::error::RaygeoError::PdfParseError`]
/// when the object structure is damaged.
pub fn read_info(data: &[u8]) -> RaygeoResult<PdfInfo> {
    info::read_info(data)
}

/// Lists the optional-content groups (layers) of a PDF.
pub fn read_layers(data: &[u8]) -> RaygeoResult<Vec<PdfLayer>> {
    info::read_layers(data)
}

/// Extracts the painted geometry of one page.
///
/// `page_index` is zero-based. Geometries are in PDF points, Y-up, in the
/// frame of the displayed page. Layers follow the optional-content groups;
/// content that is not inside one is reported under `None`.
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

/// The geometry one PDF page paints.
#[derive(Clone, Debug)]
pub struct PdfPage {
    /// Page width in PDF points, as displayed.
    pub width_pt: f64,
    /// Page height in PDF points, as displayed.
    pub height_pt: f64,
    /// One geometry per optional-content layer, in painting order.
    pub layers: Vec<(Option<String>, Geometry)>,
    /// Content the reader skipped or approximated.
    pub issues: Vec<PdfIssue>,
}

/// What a [`PdfIssue`] is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PdfIssueCode {
    /// The content stream contained unreadable tokens, which were skipped.
    ContentDamaged,
    /// The page exceeded the reader's limits; part of it was not read.
    PageTooComplex,
    /// A form XObject invokes itself and was skipped.
    FormRecursion,
    /// The graphics state is nested deeper than the reader follows.
    GraphicsStateDepth,
    /// Dotted lines, i.e. dashes of zero length, are not returned.
    DottedLines,
    /// Images are not returned.
    InlineImages,
    /// The page has no usable MediaBox; a default size was assumed.
    PageBoxDefaulted,
    /// A font is not embedded; a system font was used.
    FontNotEmbedded,
    /// A font program could not be read; a system font was used.
    FontUnsupported,
    /// Text could not be read at all.
    TextUnsupported,
    /// Glyphs of an embedded font could not be found; a system font was
    /// used for them.
    GlyphMissing,
}

impl PdfIssueCode {
    /// A stable, lower-case identifier for embedding applications that
    /// translate issues themselves.
    pub fn as_str(self) -> &'static str {
        match self {
            PdfIssueCode::ContentDamaged => "content_damaged",
            PdfIssueCode::PageTooComplex => "page_too_complex",
            PdfIssueCode::FormRecursion => "form_recursion",
            PdfIssueCode::GraphicsStateDepth => "graphics_state_depth",
            PdfIssueCode::DottedLines => "dotted_lines",
            PdfIssueCode::InlineImages => "inline_images",
            PdfIssueCode::PageBoxDefaulted => "page_box_defaulted",
            PdfIssueCode::FontNotEmbedded => "font_not_embedded",
            PdfIssueCode::FontUnsupported => "font_unsupported",
            PdfIssueCode::TextUnsupported => "text_unsupported",
            PdfIssueCode::GlyphMissing => "glyph_missing",
        }
    }
}

/// Content the reader skipped or approximated.
///
/// `code` and `detail` are meant for applications that translate the note
/// themselves; [`PdfIssue::message`] is the English sentence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PdfIssue {
    /// What the issue is about.
    pub code: PdfIssueCode,
    /// What the issue refers to, such as a font name or an operator.
    pub detail: Option<String>,
}

impl PdfIssue {
    pub(crate) fn new(code: PdfIssueCode) -> Self {
        PdfIssue { code, detail: None }
    }

    pub(crate) fn with_detail(
        code: PdfIssueCode,
        detail: impl Into<String>,
    ) -> Self {
        PdfIssue {
            code,
            detail: Some(detail.into()),
        }
    }

    /// The issue as an English sentence.
    pub fn message(&self) -> String {
        let detail = self.detail.as_deref().unwrap_or("");
        match self.code {
            PdfIssueCode::ContentDamaged => format!(
                "unreadable tokens were skipped in the page content ({detail})"
            ),
            PdfIssueCode::PageTooComplex if detail.is_empty() => {
                "the page is too complex; part of it was not read".to_string()
            }
            PdfIssueCode::PageTooComplex => {
                format!("the page is too complex ({detail}); part of it was not read")
            }
            PdfIssueCode::FormRecursion => {
                format!("form XObject {detail} invokes itself and was skipped")
            }
            PdfIssueCode::GraphicsStateDepth => {
                "the graphics state is nested too deeply".to_string()
            }
            PdfIssueCode::DottedLines => {
                "dotted lines (zero-length dashes) are not imported".to_string()
            }
            PdfIssueCode::InlineImages => "images are not imported".to_string(),
            PdfIssueCode::PageBoxDefaulted => {
                "the page has no usable MediaBox; a default size was assumed"
                    .to_string()
            }
            PdfIssueCode::FontNotEmbedded => {
                format!("font {detail} is not embedded; using a system font")
            }
            PdfIssueCode::FontUnsupported => {
                format!("font program {detail} could not be read; using a system font")
            }
            PdfIssueCode::TextUnsupported => {
                format!("text could not be imported: {detail}")
            }
            PdfIssueCode::GlyphMissing => format!(
                "some glyphs of font {detail} are not available; using a system font"
            ),
        }
    }
}

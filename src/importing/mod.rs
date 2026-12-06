//! Format-independent import pipeline.
//!
//! Importers in [`crate::formats`] answer what a file draws. This layer
//! turns that answer into the facts an application needs to place the
//! content in a document: the source page size and coordinate system,
//! the layers, and one layout item per resulting workpiece.
//!
//! The pipeline is deliberately independent of any application's
//! document model. It produces plain geometry, rectangles and affine
//! matrices; the embedding application creates its own objects from
//! them.

pub mod layout;
mod pdf;

use crate::geo::geometry::Geometry;
use crate::geo::matrix::Matrix;
use crate::geo::types::Rect;

/// How a source is turned into vectors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportMode {
    /// Use the geometry stored in the file.
    Passthrough,
    /// Trace a raster representation of the file.
    Trace,
}

/// How source layers map to the embedding application's documents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayerImportMode {
    /// Merge source layers into the existing content.
    MapToExisting,
    /// Give each source layer its own document layer.
    NewWorkflows,
    /// Merge everything into one item.
    Flatten,
}

/// Options controlling how a file is imported.
#[derive(Clone, Debug)]
pub struct ImportSpec {
    /// Whether to use stored vectors or trace a raster.
    pub mode: ImportMode,
    /// Restrict the import to these source layer ids. `None` imports all.
    pub active_layer_ids: Option<Vec<String>>,
    /// How source layers are mapped into the document.
    pub layer_import_mode: LayerImportMode,
    /// Wrap the imported items in one group.
    pub group_imported_layers: bool,
    /// Trace threshold in the 0..1 range.
    pub trace_threshold: f64,
    /// Derive the trace threshold from the image's histogram.
    pub trace_auto_threshold: bool,
    /// Trace light content instead of dark content.
    pub trace_invert: bool,
    /// Pixels per inch used for raster-derived sources.
    pub ppi: f64,
}

impl Default for ImportSpec {
    fn default() -> Self {
        ImportSpec {
            mode: ImportMode::Passthrough,
            active_layer_ids: None,
            layer_import_mode: LayerImportMode::MapToExisting,
            group_imported_layers: false,
            trace_threshold: 0.5,
            trace_auto_threshold: true,
            trace_invert: false,
            ppi: 96.0,
        }
    }
}

/// A layer discovered during the scan phase.
#[derive(Clone, Debug)]
pub struct LayerInfo {
    /// The layer's identifier within the file.
    pub id: String,
    /// The layer's display name.
    pub name: String,
    /// Display colour in the 0..1 range, if the file states one.
    pub color: Option<(f64, f64, f64)>,
    /// Whether the layer is visible by default.
    pub default_active: bool,
    /// Number of geometric features on the layer, if known.
    pub feature_count: Option<usize>,
}

/// What a warning or error is about.
///
/// An embedding application translates a notice by matching on this
/// value, so the set of possible notices is part of the API rather than
/// something a caller has to discover by reading strings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ImportNoticeCode {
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
    /// Glyphs of an embedded font could not be found.
    GlyphMissing,
    /// The file contains no vector geometry.
    NoVectorGeometry,
    /// The file contains no pages.
    NoPages,
    /// The file is encrypted and cannot be read.
    Encrypted,
    /// The file could not be read for a reason without a code of its own.
    ImportFailed,
    /// The requested mode is not implemented by the reader.
    ModeUnsupported,
}

impl ImportNoticeCode {
    /// A stable, lower-case identifier for logs and stored config.
    pub fn as_str(self) -> &'static str {
        match self {
            ImportNoticeCode::ContentDamaged => "content_damaged",
            ImportNoticeCode::PageTooComplex => "page_too_complex",
            ImportNoticeCode::FormRecursion => "form_recursion",
            ImportNoticeCode::GraphicsStateDepth => "graphics_state_depth",
            ImportNoticeCode::DottedLines => "dotted_lines",
            ImportNoticeCode::InlineImages => "inline_images",
            ImportNoticeCode::PageBoxDefaulted => "page_box_defaulted",
            ImportNoticeCode::FontNotEmbedded => "font_not_embedded",
            ImportNoticeCode::FontUnsupported => "font_unsupported",
            ImportNoticeCode::TextUnsupported => "text_unsupported",
            ImportNoticeCode::GlyphMissing => "glyph_missing",
            ImportNoticeCode::NoVectorGeometry => "no_vector_geometry",
            ImportNoticeCode::NoPages => "no_pages",
            ImportNoticeCode::Encrypted => "encrypted",
            ImportNoticeCode::ImportFailed => "import_failed",
            ImportNoticeCode::ModeUnsupported => "mode_unsupported",
        }
    }
}

/// A warning or error raised while importing.
///
/// Applications that translate notices themselves match on `code` and
/// interpolate `detail`; `message` is the complete English sentence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportNotice {
    /// What the notice is about.
    pub code: ImportNoticeCode,
    /// What the notice refers to, such as a font name.
    pub detail: Option<String>,
    /// The notice as an English sentence.
    pub message: String,
}

impl ImportNotice {
    pub fn new(code: ImportNoticeCode, message: impl Into<String>) -> Self {
        ImportNotice {
            code,
            detail: None,
            message: message.into(),
        }
    }

    pub fn with_detail(
        code: ImportNoticeCode,
        detail: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        ImportNotice {
            code,
            detail: Some(detail.into()),
            message: message.into(),
        }
    }
}

/// The result of the scan phase.
#[derive(Clone, Debug, Default)]
pub struct ImportManifest {
    /// Layers the file contains.
    pub layers: Vec<LayerInfo>,
    /// Document size in millimetres, if the format defines one.
    pub natural_size_mm: Option<(f64, f64)>,
    /// Document title.
    pub title: Option<String>,
    /// Non-critical issues found while scanning.
    pub warnings: Vec<ImportNotice>,
    /// Problems that may prevent a complete import.
    pub errors: Vec<ImportNotice>,
    /// Whether the file does not state a unit.
    pub is_unitless: bool,
    /// Whether the file's geometry spans several Z levels.
    pub has_z_variation: bool,
}

/// The geometry of one layer, in native coordinates.
#[derive(Clone, Debug)]
pub struct LayerGeometry {
    /// The layer's identifier.
    pub layer_id: String,
    /// The layer's display name.
    pub name: String,
    /// Bounding rectangle of the layer's content.
    pub content_bounds: Rect,
    /// Display colour as a hex string, if known.
    pub color: Option<String>,
}

/// The result of the parse phase.
#[derive(Clone, Debug)]
pub struct ParsedDocument {
    /// The document's bounds in native coordinates.
    pub document_bounds: Rect,
    /// Multiplier converting native units to millimetres.
    pub native_unit_to_mm: f64,
    /// Whether the native Y axis points down.
    pub is_y_down: bool,
    /// One entry per layer.
    pub layers: Vec<LayerGeometry>,
    /// The document's frame in world coordinates (millimetres, Y-up).
    pub world_frame_of_reference: Rect,
    /// Transform placing a background image in the world frame.
    pub background_world_transform: Matrix,
    /// Bounds of the original page before trimming, if any.
    pub untrimmed_document_bounds: Option<Rect>,
    /// Whether geometry is relative to its content bounds.
    pub geometry_is_relative_to_bounds: bool,
    /// Whether the bounds are already cropped to the content.
    pub is_cropped_to_content: bool,
}

/// The result of the vectorize phase.
#[derive(Clone, Debug, Default)]
pub struct VectorizedDocument {
    /// One geometry per layer, keyed by layer id.
    pub geometries_by_layer: Vec<(String, Geometry)>,
    /// The file's structure as a tree, empty when it has none.
    pub nodes: Vec<ImportNode>,
    /// The nodes each layer covers, keyed by layer id.
    ///
    /// The reference points from the layer to the node, so a node can be
    /// covered by several layers and no node has to carry a layer.
    pub layer_node_ids: Vec<(String, Vec<String>)>,
}

/// One node of a vectorized document's tree.
///
/// A shape is a leaf and becomes one workpiece; a group becomes one
/// object holding its children. The nesting is the file's own, so
/// nothing downstream rebuilds it from ids.
#[derive(Clone, Debug)]
pub enum ImportNode {
    /// A shape, the leaf of the tree.
    Shape(ImportShape),
    /// A group, holding the shapes and groups inside it.
    Group(ImportGroup),
}

impl ImportNode {
    /// The node's identifier in the file.
    pub fn id(&self) -> &str {
        match self {
            ImportNode::Shape(shape) => &shape.id,
            ImportNode::Group(group) => &group.id,
        }
    }
}

/// One shape of a source file: a leaf of the import tree.
#[derive(Clone, Debug)]
pub struct ImportShape {
    /// Identifier of this shape in the file.
    pub id: String,
    /// The shape's geometry in native coordinates.
    pub geometry: Geometry,
}

/// One group of a source file, with the nodes inside it.
#[derive(Clone, Debug)]
pub struct ImportGroup {
    /// Identifier of this group in the file.
    pub id: String,
    /// Display name for the resulting group.
    pub name: String,
    /// The shapes and groups inside this one, in file order.
    pub children: Vec<ImportNode>,
}

/// One item to turn into a workpiece, or into a group of them.
#[derive(Clone, Debug)]
pub struct LayoutItem {
    /// Display colour as a hex string, if known.
    pub color: Option<String>,
    /// Transform from normalized (0..1, Y-up) to world millimetres.
    pub world_matrix: Matrix,
    /// Transform from native coordinates to normalized (0..1, Y-up).
    pub normalization_matrix: Matrix,
    /// The part of the source the item uses, in native coordinates.
    pub crop_window: Rect,
    /// The node of the tree this item stands for, if any.
    pub node_id: Option<String>,
    /// The node's display name, when it has one.
    pub node_name: Option<String>,
    /// The layers covering this item, in layer order.
    ///
    /// A node is one thing and may be covered by several layers; the
    /// covering layers are what the embedding application turns into one
    /// step per layer.
    pub layer_ids: Vec<String>,
    /// The items inside this one, when it stands for a group.
    pub children: Vec<LayoutItem>,
    /// Whether this item stands for a group of one merged part.
    pub as_group: bool,
    /// Explicit geometry for the item, or `None` to use the layer's.
    ///
    /// An item that stands for a group carries the group's geometry in
    /// native coordinates here, so the embedding application can render
    /// and place it on its own.
    pub geometry: Option<Geometry>,
}

/// The complete result of an import.
#[derive(Clone, Debug)]
pub struct ImportResult {
    /// File metadata and layer discovery.
    pub manifest: ImportManifest,
    /// Geometric facts, or `None` when parsing failed.
    pub parsed: Option<ParsedDocument>,
    /// Vectorized geometry, or `None` when vectorization failed.
    pub vectorized: Option<VectorizedDocument>,
    /// One entry per workpiece to create.
    pub layout: Vec<LayoutItem>,
    /// Non-critical issues.
    pub warnings: Vec<ImportNotice>,
    /// Problems that prevented a complete import.
    pub errors: Vec<ImportNotice>,
}

impl ImportResult {
    /// A result that failed before any geometry was read.
    pub fn failure(code: ImportNoticeCode, message: impl Into<String>) -> Self {
        ImportResult {
            manifest: ImportManifest::default(),
            parsed: None,
            vectorized: None,
            layout: Vec::new(),
            warnings: Vec::new(),
            errors: vec![ImportNotice::new(code, message)],
        }
    }
}

/// Reads a PDF through the import pipeline.
///
/// Only the passthrough mode is implemented: PDF trace vectorization
/// belongs to the raster pipeline and is not part of the format reader.
/// The result always carries the scan manifest, even when parsing fails.
pub fn import_pdf(data: &[u8], spec: &ImportSpec) -> ImportResult {
    pdf::import(data, spec)
}

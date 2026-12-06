use pyo3::prelude::*;
use pyo3_stub_gen::derive::{
    gen_stub_pyclass, gen_stub_pyclass_enum, gen_stub_pyfunction,
};

use crate::geo::types::Rect;
use crate::importing::{
    import_pdf as import_pdf_core, ImportManifest, ImportMode, ImportNode,
    ImportNotice, ImportNoticeCode, ImportResult, ImportSpec, LayerGeometry,
    LayerImportMode, LayerInfo, LayoutItem, ParsedDocument, VectorizedDocument,
};
use crate::python::geo::geometry::Geometry;
use crate::python::geo::matrix::Matrix;

pyo3_stub_gen::module_doc!("raygeo.importing", "{}", MODULE_DOC);

pub(crate) const MODULE_DOC: &str = "\
Format-independent import pipeline.

The format readers answer what a file draws. This module turns that
answer into the facts an application needs to place the content in a
document: the source page size and coordinate system, the layers, and one
layout item per resulting workpiece. The result contains plain geometry,
rectangles and affine matrices; the embedding application creates its own
document objects from them.

Warnings and errors are notices with a stable code, so the embedding
application can translate them.
";

/// How a source is turned into vectors.
#[gen_stub_pyclass_enum]
#[pyclass(
    module = "raygeo.importing",
    name = "ImportMode",
    eq,
    hash,
    frozen,
    from_py_object
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PyImportMode {
    /// Use the geometry stored in the file.
    #[pyo3(name = "PASSTHROUGH")]
    Passthrough,
    /// Trace a raster representation of the file.
    #[pyo3(name = "TRACE")]
    Trace,
}

impl From<PyImportMode> for ImportMode {
    fn from(mode: PyImportMode) -> Self {
        match mode {
            PyImportMode::Passthrough => ImportMode::Passthrough,
            PyImportMode::Trace => ImportMode::Trace,
        }
    }
}

/// How source layers map to the embedding application's documents.
#[gen_stub_pyclass_enum]
#[pyclass(
    module = "raygeo.importing",
    name = "LayerImportMode",
    eq,
    hash,
    frozen,
    from_py_object
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PyLayerImportMode {
    /// Merge source layers into the existing content.
    #[pyo3(name = "MAP_TO_EXISTING")]
    MapToExisting,
    /// Give each source layer its own document layer.
    #[pyo3(name = "NEW_WORKFLOWS")]
    NewWorkflows,
    /// Merge everything into one item.
    #[pyo3(name = "FLATTEN")]
    Flatten,
}

impl From<PyLayerImportMode> for LayerImportMode {
    fn from(mode: PyLayerImportMode) -> Self {
        match mode {
            PyLayerImportMode::MapToExisting => LayerImportMode::MapToExisting,
            PyLayerImportMode::NewWorkflows => LayerImportMode::NewWorkflows,
            PyLayerImportMode::Flatten => LayerImportMode::Flatten,
        }
    }
}

/// Options controlling how a file is imported.
#[gen_stub_pyclass(module = "raygeo.importing")]
#[pyclass(
    name = "ImportSpec",
    skip_from_py_object,
    module = "raygeo.importing"
)]
#[derive(Clone)]
pub struct PyImportSpec {
    /// Whether to use stored vectors or trace a raster.
    #[pyo3(get, set)]
    pub mode: PyImportMode,
    /// Restrict the import to these source layer ids.
    #[pyo3(get, set)]
    pub active_layer_ids: Option<Vec<String>>,
    /// How source layers are mapped into the document.
    #[pyo3(get, set)]
    pub layer_import_mode: PyLayerImportMode,
    /// Wrap the imported items in one group.
    #[pyo3(get, set)]
    pub group_imported_layers: bool,
    /// Trace threshold in the 0..1 range.
    #[pyo3(get, set)]
    pub trace_threshold: f64,
    /// Derive the trace threshold from the image's histogram.
    #[pyo3(get, set)]
    pub trace_auto_threshold: bool,
    /// Trace light content instead of dark content.
    #[pyo3(get, set)]
    pub trace_invert: bool,
    /// Pixels per inch used for raster-derived sources.
    #[pyo3(get, set)]
    pub ppi: f64,
}

#[pyo3_stub_gen::derive::gen_stub_pymethods]
#[pymethods]
impl PyImportSpec {
    /// Creates an import specification.
    #[new]
    #[pyo3(signature = (
        mode=PyImportMode::Passthrough,
        active_layer_ids=None,
        layer_import_mode=PyLayerImportMode::MapToExisting,
        group_imported_layers=false,
        trace_threshold=0.5,
        trace_auto_threshold=true,
        trace_invert=false,
        ppi=96.0,
    ))]
    #[allow(clippy::too_many_arguments)]
    fn new(
        mode: PyImportMode,
        active_layer_ids: Option<Vec<String>>,
        layer_import_mode: PyLayerImportMode,
        group_imported_layers: bool,
        trace_threshold: f64,
        trace_auto_threshold: bool,
        trace_invert: bool,
        ppi: f64,
    ) -> Self {
        PyImportSpec {
            mode,
            active_layer_ids,
            layer_import_mode,
            group_imported_layers,
            trace_threshold,
            trace_auto_threshold,
            trace_invert,
            ppi,
        }
    }
}

impl From<&PyImportSpec> for ImportSpec {
    fn from(spec: &PyImportSpec) -> Self {
        ImportSpec {
            mode: spec.mode.into(),
            active_layer_ids: spec.active_layer_ids.clone(),
            layer_import_mode: spec.layer_import_mode.into(),
            group_imported_layers: spec.group_imported_layers,
            trace_threshold: spec.trace_threshold,
            trace_auto_threshold: spec.trace_auto_threshold,
            trace_invert: spec.trace_invert,
            ppi: spec.ppi,
        }
    }
}

/// What a warning or error is about.
///
/// An embedding application translates a notice by matching on this
/// value, so the set of possible notices is part of the API rather than
/// something a caller has to discover by reading strings.
#[gen_stub_pyclass_enum]
#[pyclass(
    module = "raygeo.importing",
    name = "ImportNoticeCode",
    eq,
    hash,
    frozen,
    from_py_object
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PyImportNoticeCode {
    /// Unreadable tokens were skipped in the page content.
    #[pyo3(name = "CONTENT_DAMAGED")]
    ContentDamaged,
    /// The page is too complex; part of it was not read.
    #[pyo3(name = "PAGE_TOO_COMPLEX")]
    PageTooComplex,
    /// A form XObject invokes itself and was skipped.
    #[pyo3(name = "FORM_RECURSION")]
    FormRecursion,
    /// The graphics state is nested too deeply.
    #[pyo3(name = "GRAPHICS_STATE_DEPTH")]
    GraphicsStateDepth,
    /// Dotted lines are not returned.
    #[pyo3(name = "DOTTED_LINES")]
    DottedLines,
    /// Images are not returned.
    #[pyo3(name = "INLINE_IMAGES")]
    InlineImages,
    /// The page has no usable MediaBox.
    #[pyo3(name = "PAGE_BOX_DEFAULTED")]
    PageBoxDefaulted,
    /// A font is not embedded; a system font was used.
    #[pyo3(name = "FONT_NOT_EMBEDDED")]
    FontNotEmbedded,
    /// A font program could not be read.
    #[pyo3(name = "FONT_UNSUPPORTED")]
    FontUnsupported,
    /// Text could not be read at all.
    #[pyo3(name = "TEXT_UNSUPPORTED")]
    TextUnsupported,
    /// Glyphs of an embedded font could not be found.
    #[pyo3(name = "GLYPH_MISSING")]
    GlyphMissing,
    /// The file contains no vector geometry.
    #[pyo3(name = "NO_VECTOR_GEOMETRY")]
    NoVectorGeometry,
    /// The file contains no pages.
    #[pyo3(name = "NO_PAGES")]
    NoPages,
    /// The file is encrypted and cannot be read.
    #[pyo3(name = "ENCRYPTED")]
    Encrypted,
    /// The file could not be read for a reason without a code of its own.
    #[pyo3(name = "IMPORT_FAILED")]
    ImportFailed,
    /// The requested mode is not implemented by the reader.
    #[pyo3(name = "MODE_UNSUPPORTED")]
    ModeUnsupported,
}

impl PyImportNoticeCode {
    fn from_core(code: ImportNoticeCode) -> Self {
        match code {
            ImportNoticeCode::ContentDamaged => Self::ContentDamaged,
            ImportNoticeCode::PageTooComplex => Self::PageTooComplex,
            ImportNoticeCode::FormRecursion => Self::FormRecursion,
            ImportNoticeCode::GraphicsStateDepth => Self::GraphicsStateDepth,
            ImportNoticeCode::DottedLines => Self::DottedLines,
            ImportNoticeCode::InlineImages => Self::InlineImages,
            ImportNoticeCode::PageBoxDefaulted => Self::PageBoxDefaulted,
            ImportNoticeCode::FontNotEmbedded => Self::FontNotEmbedded,
            ImportNoticeCode::FontUnsupported => Self::FontUnsupported,
            ImportNoticeCode::TextUnsupported => Self::TextUnsupported,
            ImportNoticeCode::GlyphMissing => Self::GlyphMissing,
            ImportNoticeCode::NoVectorGeometry => Self::NoVectorGeometry,
            ImportNoticeCode::NoPages => Self::NoPages,
            ImportNoticeCode::Encrypted => Self::Encrypted,
            ImportNoticeCode::ImportFailed => Self::ImportFailed,
            ImportNoticeCode::ModeUnsupported => Self::ModeUnsupported,
        }
    }
}

/// A warning or error raised while importing.
#[gen_stub_pyclass(module = "raygeo.importing")]
#[pyclass(
    name = "ImportNotice",
    skip_from_py_object,
    module = "raygeo.importing"
)]
#[derive(Clone)]
pub struct PyImportNotice {
    /// What the notice is about, for applications that translate it
    /// themselves.
    #[pyo3(get)]
    pub code: PyImportNoticeCode,
    /// What the notice refers to, if anything.
    #[pyo3(get)]
    pub detail: Option<String>,
    /// The notice as an English sentence.
    #[pyo3(get)]
    pub message: String,
}

impl From<ImportNotice> for PyImportNotice {
    fn from(notice: ImportNotice) -> Self {
        PyImportNotice {
            code: PyImportNoticeCode::from_core(notice.code),
            detail: notice.detail,
            message: notice.message,
        }
    }
}

/// A layer discovered during the scan phase.
#[gen_stub_pyclass(module = "raygeo.importing")]
#[pyclass(name = "LayerInfo", skip_from_py_object, module = "raygeo.importing")]
#[derive(Clone)]
pub struct PyLayerInfo {
    /// The layer's identifier within the file.
    #[pyo3(get)]
    pub id: String,
    /// The layer's display name.
    #[pyo3(get)]
    pub name: String,
    /// Display colour in the 0..1 range, if the file states one.
    #[pyo3(get)]
    pub color: Option<(f64, f64, f64)>,
    /// Whether the layer is visible by default.
    #[pyo3(get)]
    pub default_active: bool,
    /// Number of geometric features on the layer, if known.
    #[pyo3(get)]
    pub feature_count: Option<usize>,
}

impl From<LayerInfo> for PyLayerInfo {
    fn from(layer: LayerInfo) -> Self {
        PyLayerInfo {
            id: layer.id,
            name: layer.name,
            color: layer.color,
            default_active: layer.default_active,
            feature_count: layer.feature_count,
        }
    }
}

/// The result of the scan phase.
#[gen_stub_pyclass(module = "raygeo.importing")]
#[pyclass(
    name = "ImportManifest",
    skip_from_py_object,
    module = "raygeo.importing"
)]
#[derive(Clone)]
pub struct PyImportManifest {
    /// Layers the file contains.
    #[pyo3(get)]
    pub layers: Vec<PyLayerInfo>,
    /// Document size in millimetres, if the format defines one.
    #[pyo3(get)]
    pub natural_size_mm: Option<(f64, f64)>,
    /// Document title.
    #[pyo3(get)]
    pub title: Option<String>,
    /// Non-critical issues found while scanning.
    #[pyo3(get)]
    pub warnings: Vec<PyImportNotice>,
    /// Problems that may prevent a complete import.
    #[pyo3(get)]
    pub errors: Vec<PyImportNotice>,
    /// Whether the file does not state a unit.
    #[pyo3(get)]
    pub is_unitless: bool,
    /// Whether the file's geometry spans several Z levels.
    #[pyo3(get)]
    pub has_z_variation: bool,
}

impl From<ImportManifest> for PyImportManifest {
    fn from(manifest: ImportManifest) -> Self {
        PyImportManifest {
            layers: manifest
                .layers
                .into_iter()
                .map(PyLayerInfo::from)
                .collect(),
            natural_size_mm: manifest.natural_size_mm,
            title: manifest.title,
            warnings: manifest
                .warnings
                .into_iter()
                .map(PyImportNotice::from)
                .collect(),
            errors: manifest
                .errors
                .into_iter()
                .map(PyImportNotice::from)
                .collect(),
            is_unitless: manifest.is_unitless,
            has_z_variation: manifest.has_z_variation,
        }
    }
}

/// The geometry of one layer, in native coordinates.
#[gen_stub_pyclass(module = "raygeo.importing")]
#[pyclass(
    name = "LayerGeometry",
    skip_from_py_object,
    module = "raygeo.importing"
)]
#[derive(Clone)]
pub struct PyLayerGeometry {
    /// The layer's identifier.
    #[pyo3(get)]
    pub layer_id: String,
    /// The layer's display name.
    #[pyo3(get)]
    pub name: String,
    /// Bounding rectangle as ``(x, y, width, height)``.
    #[pyo3(get)]
    pub content_bounds: (f64, f64, f64, f64),
    /// Display colour as a hex string, if known.
    #[pyo3(get)]
    pub color: Option<String>,
}

impl From<LayerGeometry> for PyLayerGeometry {
    fn from(layer: LayerGeometry) -> Self {
        PyLayerGeometry {
            layer_id: layer.layer_id,
            name: layer.name,
            content_bounds: rect_to_tuple(layer.content_bounds),
            color: layer.color,
        }
    }
}

/// The result of the parse phase.
#[gen_stub_pyclass(module = "raygeo.importing")]
#[pyclass(
    name = "ParsedDocument",
    skip_from_py_object,
    module = "raygeo.importing"
)]
#[derive(Clone)]
pub struct PyParsedDocument {
    /// The document's bounds as ``(x, y, width, height)``.
    #[pyo3(get)]
    pub document_bounds: (f64, f64, f64, f64),
    /// Multiplier converting native units to millimetres.
    #[pyo3(get)]
    pub native_unit_to_mm: f64,
    /// Whether the native Y axis points down.
    #[pyo3(get)]
    pub is_y_down: bool,
    /// One entry per layer.
    #[pyo3(get)]
    pub layers: Vec<PyLayerGeometry>,
    /// The document's frame in world coordinates.
    #[pyo3(get)]
    pub world_frame_of_reference: (f64, f64, f64, f64),
    /// Transform placing a background image in the world frame.
    #[pyo3(get)]
    pub background_world_transform: Matrix,
    /// Bounds of the original page before trimming, if any.
    #[pyo3(get)]
    pub untrimmed_document_bounds: Option<(f64, f64, f64, f64)>,
    /// Whether geometry is relative to its content bounds.
    #[pyo3(get)]
    pub geometry_is_relative_to_bounds: bool,
    /// Whether the bounds are already cropped to the content.
    #[pyo3(get)]
    pub is_cropped_to_content: bool,
}

impl From<ParsedDocument> for PyParsedDocument {
    fn from(parsed: ParsedDocument) -> Self {
        PyParsedDocument {
            document_bounds: rect_to_tuple(parsed.document_bounds),
            native_unit_to_mm: parsed.native_unit_to_mm,
            is_y_down: parsed.is_y_down,
            layers: parsed
                .layers
                .into_iter()
                .map(PyLayerGeometry::from)
                .collect(),
            world_frame_of_reference: rect_to_tuple(
                parsed.world_frame_of_reference,
            ),
            background_world_transform: Matrix {
                inner: parsed.background_world_transform,
            },
            untrimmed_document_bounds: parsed
                .untrimmed_document_bounds
                .map(rect_to_tuple),
            geometry_is_relative_to_bounds: parsed
                .geometry_is_relative_to_bounds,
            is_cropped_to_content: parsed.is_cropped_to_content,
        }
    }
}

/// The result of the vectorize phase.
#[gen_stub_pyclass(module = "raygeo.importing")]
#[pyclass(
    name = "VectorizedDocument",
    skip_from_py_object,
    module = "raygeo.importing"
)]
#[derive(Clone)]
pub struct PyVectorizedDocument {
    /// One geometry per layer, keyed by layer id.
    #[pyo3(get)]
    pub geometries_by_layer: Vec<(String, Geometry)>,
    /// The file's structure as a tree, empty when it has none.
    #[pyo3(get)]
    pub nodes: Vec<PyImportNode>,
    /// The nodes each layer covers, keyed by layer id.
    #[pyo3(get)]
    pub layer_node_ids: Vec<(String, Vec<String>)>,
}

impl From<VectorizedDocument> for PyVectorizedDocument {
    fn from(vectorized: VectorizedDocument) -> Self {
        PyVectorizedDocument {
            geometries_by_layer: vectorized
                .geometries_by_layer
                .into_iter()
                .map(|(id, geometry)| (id, Geometry { inner: geometry }))
                .collect(),
            nodes: vectorized
                .nodes
                .into_iter()
                .map(PyImportNode::from)
                .collect(),
            layer_node_ids: vectorized.layer_node_ids,
        }
    }
}

/// One node of a vectorized document's tree.
///
/// A shape is a leaf; a group holds the nodes inside it. The nesting is
/// the file's own, so nothing downstream rebuilds it from ids.
#[gen_stub_pyclass(module = "raygeo.importing")]
#[pyclass(
    name = "ImportNode",
    skip_from_py_object,
    module = "raygeo.importing"
)]
#[derive(Clone)]
pub struct PyImportNode {
    /// The node's identifier in the file.
    #[pyo3(get)]
    pub node_id: String,
    /// Display name, for a group.
    #[pyo3(get)]
    pub name: Option<String>,
    /// The shape's geometry in native coordinates, for a shape.
    #[pyo3(get)]
    pub geometry: Option<Geometry>,
    /// The nodes inside this one, for a group.
    #[pyo3(get)]
    pub children: Vec<PyImportNode>,
}

impl From<ImportNode> for PyImportNode {
    fn from(node: ImportNode) -> Self {
        match node {
            ImportNode::Shape(shape) => PyImportNode {
                node_id: shape.id,
                name: None,
                geometry: Some(Geometry {
                    inner: shape.geometry,
                }),
                children: Vec::new(),
            },
            ImportNode::Group(group) => PyImportNode {
                node_id: group.id,
                name: Some(group.name),
                geometry: None,
                children: group
                    .children
                    .into_iter()
                    .map(PyImportNode::from)
                    .collect(),
            },
        }
    }
}

/// One item to turn into a workpiece, or into a group of them.
#[gen_stub_pyclass(module = "raygeo.importing")]
#[pyclass(
    name = "LayoutItem",
    skip_from_py_object,
    module = "raygeo.importing"
)]
#[derive(Clone)]
pub struct PyLayoutItem {
    /// Display colour as a hex string, if known.
    #[pyo3(get)]
    pub color: Option<String>,
    /// Transform from normalized (0..1, Y-up) to world millimetres.
    #[pyo3(get)]
    pub world_matrix: Matrix,
    /// Transform from native coordinates to normalized (0..1, Y-up).
    #[pyo3(get)]
    pub normalization_matrix: Matrix,
    /// The part of the source the item uses, in native coordinates.
    #[pyo3(get)]
    pub crop_window: (f64, f64, f64, f64),
    /// The node of the tree this item stands for, if any.
    #[pyo3(get)]
    pub node_id: Option<String>,
    /// The node's display name, when it has one.
    #[pyo3(get)]
    pub node_name: Option<String>,
    /// The layers covering this item, in layer order.
    #[pyo3(get)]
    pub layer_ids: Vec<String>,
    /// The items inside this one, when it stands for a group.
    #[pyo3(get)]
    pub children: Vec<PyLayoutItem>,
    /// Whether this item stands for a group of one merged part.
    #[pyo3(get)]
    pub as_group: bool,
    /// Explicit geometry for the item, or ``None`` to use the layer's.
    #[pyo3(get)]
    pub geometry: Option<Geometry>,
}

impl From<LayoutItem> for PyLayoutItem {
    fn from(item: LayoutItem) -> Self {
        PyLayoutItem {
            color: item.color,
            world_matrix: Matrix {
                inner: item.world_matrix,
            },
            normalization_matrix: Matrix {
                inner: item.normalization_matrix,
            },
            crop_window: rect_to_tuple(item.crop_window),
            node_id: item.node_id,
            node_name: item.node_name,
            layer_ids: item.layer_ids,
            children: item
                .children
                .into_iter()
                .map(PyLayoutItem::from)
                .collect(),
            as_group: item.as_group,
            geometry: item
                .geometry
                .map(|geometry| Geometry { inner: geometry }),
        }
    }
}

/// The complete result of an import.
#[gen_stub_pyclass(module = "raygeo.importing")]
#[pyclass(
    name = "ImportResult",
    skip_from_py_object,
    module = "raygeo.importing"
)]
#[derive(Clone)]
pub struct PyImportResult {
    /// File metadata and layer discovery.
    #[pyo3(get)]
    pub manifest: PyImportManifest,
    /// Geometric facts, or ``None`` when parsing failed.
    #[pyo3(get)]
    pub parsed: Option<PyParsedDocument>,
    /// Vectorized geometry, or ``None`` when vectorization failed.
    #[pyo3(get)]
    pub vectorized: Option<PyVectorizedDocument>,
    /// One entry per workpiece to create.
    #[pyo3(get)]
    pub layout: Vec<PyLayoutItem>,
    /// Non-critical issues.
    #[pyo3(get)]
    pub warnings: Vec<PyImportNotice>,
    /// Problems that prevented a complete import.
    #[pyo3(get)]
    pub errors: Vec<PyImportNotice>,
}

impl From<ImportResult> for PyImportResult {
    fn from(result: ImportResult) -> Self {
        PyImportResult {
            manifest: result.manifest.into(),
            parsed: result.parsed.map(PyParsedDocument::from),
            vectorized: result.vectorized.map(PyVectorizedDocument::from),
            layout: result.layout.into_iter().map(PyLayoutItem::from).collect(),
            warnings: result
                .warnings
                .into_iter()
                .map(PyImportNotice::from)
                .collect(),
            errors: result
                .errors
                .into_iter()
                .map(PyImportNotice::from)
                .collect(),
        }
    }
}

#[gen_stub_pyfunction(
    python = r#"
    import raygeo
    import raygeo.importing

    def import_pdf(
        data: bytes,
        spec: raygeo.importing.ImportSpec | None = None,
    ) -> raygeo.importing.ImportResult:
        """Import a PDF through the generic pipeline.

        Only the passthrough mode is implemented. The result always
        carries the scan manifest, even when parsing fails. PDF trace
        vectorization belongs to the raster pipeline and is not part of
        the format reader.

        :param data: The PDF file's bytes.
        :param spec: Import options. Defaults to passthrough with no
            layer filter.
        :returns: Manifest, parsed facts, vectorized geometry and layout
            items.
        :complexity: O(n) where n = size of the page's content streams
        """
"#,
    module = "raygeo.importing"
)]
#[pyfunction(name = "import_pdf")]
#[pyo3(signature = (data, spec=None))]
fn py_import_pdf(data: &[u8], spec: Option<&PyImportSpec>) -> PyImportResult {
    let core_spec = spec.map(ImportSpec::from).unwrap_or_default();
    import_pdf_core(data, &core_spec).into()
}

fn rect_to_tuple(rect: Rect) -> (f64, f64, f64, f64) {
    (
        rect.min.x,
        rect.min.y,
        rect.max.x - rect.min.x,
        rect.max.y - rect.min.y,
    )
}

pub(crate) fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    let importing_mod = PyModule::new(m.py(), "importing")?;

    importing_mod.setattr("__doc__", MODULE_DOC)?;
    importing_mod.add_class::<PyImportMode>()?;
    importing_mod.add_class::<PyLayerImportMode>()?;
    importing_mod.add_class::<PyImportSpec>()?;
    importing_mod.add_class::<PyImportNoticeCode>()?;
    importing_mod.add_class::<PyImportNotice>()?;
    importing_mod.add_class::<PyLayerInfo>()?;
    importing_mod.add_class::<PyImportManifest>()?;
    importing_mod.add_class::<PyLayerGeometry>()?;
    importing_mod.add_class::<PyParsedDocument>()?;
    importing_mod.add_class::<PyVectorizedDocument>()?;
    importing_mod.add_class::<PyLayoutItem>()?;
    importing_mod.add_class::<PyImportNode>()?;
    importing_mod.add_class::<PyImportResult>()?;
    importing_mod
        .add_function(wrap_pyfunction!(py_import_pdf, &importing_mod)?)?;

    m.add_submodule(&importing_mod)?;

    let sys_modules = m.py().import("sys")?.getattr("modules")?;
    sys_modules.set_item("raygeo.importing", &importing_mod)?;

    Ok(())
}

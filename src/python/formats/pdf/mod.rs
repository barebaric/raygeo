use pyo3::prelude::*;
use pyo3_stub_gen::derive::{
    gen_stub_pyclass, gen_stub_pyfunction, gen_stub_pymethods,
};

use crate::formats::pdf::{
    is_pdf as is_pdf_core, read_info as read_info_core,
    read_layers as read_layers_core, read_page_geometry as read_page_core,
    write_image_page as write_image_page_core, PdfInfo, PdfIssue, PdfLayer,
    PdfPage, POINTS_TO_MM,
};
use crate::python::geo::geometry::Geometry;

pyo3_stub_gen::module_doc!("raygeo.formats.pdf", "{}", MODULE_DOC);

pub(crate) const MODULE_DOC: &str = "\
PDF vector import and single-image page writing.

Reads the painted path geometry of a PDF page without a rasterizer or an
external PDF library. Text is converted to glyph outlines with the file's
embedded fonts (or the closest system font when none is embedded); images,
fills and stroke widths are ignored. The result is the centre-line geometry
of every painted path, in PDF points, Y-up, in the frame of the page as it
is displayed: its crop box and rotation are applied, and content outside
that page box is not returned.

Optional-content groups (PDF layers) become separate geometries, form
XObjects are expanded, and documents that need a password are rejected.
What was skipped or cut off is reported as issues.
";

/// Content the reader skipped or approximated.
#[gen_stub_pyclass(module = "raygeo.formats.pdf")]
#[pyclass(
    name = "PdfIssue",
    skip_from_py_object,
    module = "raygeo.formats.pdf"
)]
#[derive(Clone)]
pub struct PyPdfIssue {
    /// Lower-case identifier of the issue, such as ``"dotted_lines"``,
    /// for applications that translate it themselves.
    #[pyo3(get)]
    pub code: String,
    /// What the issue refers to, such as a font name.
    #[pyo3(get)]
    pub detail: Option<String>,
    /// The issue as an English sentence.
    #[pyo3(get)]
    pub message: String,
}

impl From<PdfIssue> for PyPdfIssue {
    fn from(issue: PdfIssue) -> Self {
        PyPdfIssue {
            code: issue.code.as_str().to_string(),
            detail: issue.detail.clone(),
            message: issue.message(),
        }
    }
}

/// Metadata of a PDF document.
#[gen_stub_pyclass(module = "raygeo.formats.pdf")]
#[pyclass(name = "PdfInfo", skip_from_py_object, module = "raygeo.formats.pdf")]
#[derive(Clone)]
pub struct PyPdfInfo {
    /// The number of pages in the document.
    #[pyo3(get)]
    pub page_count: usize,
    /// First-page width in PDF points.
    #[pyo3(get)]
    pub width_pt: f64,
    /// First-page height in PDF points.
    #[pyo3(get)]
    pub height_pt: f64,
    /// The document title from the info dictionary, if any.
    #[pyo3(get)]
    pub title: Option<String>,
    /// Whether the document is encrypted.
    #[pyo3(get)]
    pub encrypted: bool,
}

impl From<PdfInfo> for PyPdfInfo {
    fn from(info: PdfInfo) -> Self {
        PyPdfInfo {
            page_count: info.page_count,
            width_pt: info.width_pt,
            height_pt: info.height_pt,
            title: info.title,
            encrypted: info.encrypted,
        }
    }
}

#[gen_stub_pymethods]
#[pymethods]
impl PyPdfInfo {
    /// First-page size in millimetres, as ``(width, height)``.
    #[getter]
    fn natural_size_mm(&self) -> (f64, f64) {
        (self.width_pt * POINTS_TO_MM, self.height_pt * POINTS_TO_MM)
    }
}

/// One optional-content group (PDF layer).
#[gen_stub_pyclass(module = "raygeo.formats.pdf")]
#[pyclass(
    name = "PdfLayer",
    skip_from_py_object,
    module = "raygeo.formats.pdf"
)]
#[derive(Clone)]
pub struct PyPdfLayer {
    /// The layer name stored in the OCG dictionary.
    #[pyo3(get)]
    pub name: String,
    /// Whether the layer is on in the default configuration.
    #[pyo3(get)]
    pub default_active: bool,
}

impl From<PdfLayer> for PyPdfLayer {
    fn from(layer: PdfLayer) -> Self {
        PyPdfLayer {
            name: layer.name,
            default_active: layer.default_active,
        }
    }
}

/// The geometry one PDF page paints.
#[gen_stub_pyclass(module = "raygeo.formats.pdf")]
#[pyclass(name = "PdfPage", skip_from_py_object, module = "raygeo.formats.pdf")]
#[derive(Clone)]
pub struct PyPdfPage {
    /// Page width in PDF points.
    #[pyo3(get)]
    pub width_pt: f64,
    /// Page height in PDF points.
    #[pyo3(get)]
    pub height_pt: f64,
    /// One geometry per optional-content layer, in painting order, as
    /// ``(layer_name, geometry)`` pairs. ``layer_name`` is ``None`` for
    /// content outside any optional-content group.
    #[pyo3(get)]
    pub layers: Vec<(Option<String>, Geometry)>,
    /// Content the reader skipped or approximated.
    #[pyo3(get)]
    pub issues: Vec<PyPdfIssue>,
}

impl From<PdfPage> for PyPdfPage {
    fn from(page: PdfPage) -> Self {
        PyPdfPage {
            width_pt: page.width_pt,
            height_pt: page.height_pt,
            layers: page
                .layers
                .into_iter()
                .map(|(name, geometry)| (name, Geometry { inner: geometry }))
                .collect(),
            issues: page.issues.into_iter().map(PyPdfIssue::from).collect(),
        }
    }
}

#[gen_stub_pyfunction(
    python = r#"
    import raygeo
    import raygeo.formats.pdf

    def is_pdf(data: bytes) -> bool:
        """Return whether ``data`` starts with the PDF file marker.

        :param data: The first bytes of the file, or the whole file.
        :complexity: O(1)
        """
"#,
    module = "raygeo.formats.pdf"
)]
#[pyfunction(name = "is_pdf")]
fn py_is_pdf(data: &[u8]) -> bool {
    is_pdf_core(data)
}

#[gen_stub_pyfunction(
    python = r#"
    import raygeo
    import raygeo.formats.pdf

    def read_info(data: bytes) -> raygeo.formats.pdf.PdfInfo:
        """Read the page count, first-page size and title of a PDF.

    :param data: The PDF file's bytes.
    :returns: The document metadata. The page size is the one the page is
        displayed with.
    :raises ValueError: When the document needs a password or is damaged.
    :complexity: O(n) where n = size of the document
    """
"#,
    module = "raygeo.formats.pdf"
)]
#[pyfunction(name = "read_info")]
fn py_read_info(data: &[u8]) -> PyResult<PyPdfInfo> {
    Ok(read_info_core(data)?.into())
}

#[gen_stub_pyfunction(
    python = r#"
    import raygeo
    import raygeo.formats.pdf

    def read_layers(data: bytes) -> list[raygeo.formats.pdf.PdfLayer]:
        """List the optional-content groups (layers) of a PDF.

        :param data: The PDF file's bytes.
        :returns: The layers in document order.
        :raises ValueError: When the document needs a password or is
            damaged.
        :complexity: O(n) where n = size of the document
        """
"#,
    module = "raygeo.formats.pdf"
)]
#[pyfunction(name = "read_layers")]
fn py_read_layers(data: &[u8]) -> PyResult<Vec<PyPdfLayer>> {
    Ok(read_layers_core(data)?
        .into_iter()
        .map(PyPdfLayer::from)
        .collect())
}

#[gen_stub_pyfunction(
    python = r#"
    import raygeo
    import raygeo.formats.pdf

    def read_page_geometry(
        data: bytes,
        page_index: int = 0,
    ) -> raygeo.formats.pdf.PdfPage:
        """Extract the painted path geometry of one PDF page.

        Coordinates are in PDF points, Y-up, in the frame of the page as
        it is displayed: its crop box and rotation are applied, and content
        outside the page is not returned. Text is converted to glyph
        outlines; images, fills and stroke widths are ignored.

        :param data: The PDF file's bytes.
        :param page_index: Zero-based page index. Defaults to the first
            page.
        :returns: Page size, one geometry per optional-content layer, and
            notes about skipped or incomplete content.
        :raises ValueError: When the document needs a password, is damaged,
            or the page does not exist.
        :complexity: O(n) where n = size of the page's content streams
        """
"#,
    module = "raygeo.formats.pdf"
)]
#[pyfunction(name = "read_page_geometry")]
#[pyo3(signature = (data, page_index=0))]
fn py_read_page_geometry(
    data: &[u8],
    page_index: usize,
) -> PyResult<PyPdfPage> {
    Ok(read_page_core(data, page_index)?.into())
}

#[gen_stub_pyfunction(
    python = r#"
    import raygeo
    import raygeo.formats.pdf

    def write_image_page(
        pixels: bytes,
        width: int,
        height: int,
        page_width_pt: float,
        page_height_pt: float,
        channels: int = 3,
    ) -> bytes:
        """Write a one-page PDF that fills the page with an image.

        ``pixels`` is raw 8-bit data, one byte per pixel for grayscale or
        three for RGB, row-major from the top-left. The page is written at
        the given point size and the image is stretched to fill it.

        :param pixels: Raw pixel data.
        :param width: Image width in pixels.
        :param height: Image height in pixels.
        :param page_width_pt: Page width in PDF points.
        :param page_height_pt: Page height in PDF points.
        :param channels: Bytes per pixel: 1 for grayscale, 3 for RGB.
        :returns: The PDF document's bytes.
        :raises ValueError: When the channel count or buffer size does
            not match the dimensions.
        :complexity: O(n) where n = size of the pixel data
        """
"#,
    module = "raygeo.formats.pdf"
)]
#[pyfunction(name = "write_image_page")]
#[pyo3(signature = (pixels, width, height, page_width_pt, page_height_pt, channels=3))]
fn py_write_image_page(
    pixels: &[u8],
    width: u32,
    height: u32,
    page_width_pt: f64,
    page_height_pt: f64,
    channels: u8,
) -> PyResult<Vec<u8>> {
    Ok(write_image_page_core(
        pixels,
        width,
        height,
        page_width_pt,
        page_height_pt,
        channels,
    )?)
}

pub(crate) fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    let pdf_mod = PyModule::new(m.py(), "pdf")?;

    pdf_mod.setattr("__doc__", MODULE_DOC)?;
    pdf_mod.add(
        "__all__",
        vec![
            "PdfIssue",
            "PdfInfo",
            "PdfLayer",
            "PdfPage",
            "POINTS_TO_MM",
            "is_pdf",
            "read_info",
            "read_layers",
            "read_page_geometry",
            "write_image_page",
        ],
    )?;
    pdf_mod.add("POINTS_TO_MM", POINTS_TO_MM)?;
    pdf_mod.add_class::<PyPdfIssue>()?;
    pdf_mod.add_class::<PyPdfInfo>()?;
    pdf_mod.add_class::<PyPdfLayer>()?;
    pdf_mod.add_class::<PyPdfPage>()?;
    pdf_mod.add_function(wrap_pyfunction!(py_is_pdf, &pdf_mod)?)?;
    pdf_mod.add_function(wrap_pyfunction!(py_read_info, &pdf_mod)?)?;
    pdf_mod.add_function(wrap_pyfunction!(py_read_layers, &pdf_mod)?)?;
    pdf_mod.add_function(wrap_pyfunction!(py_read_page_geometry, &pdf_mod)?)?;
    pdf_mod.add_function(wrap_pyfunction!(py_write_image_page, &pdf_mod)?)?;

    m.add_submodule(&pdf_mod)?;

    let sys_modules = m.py().import("sys")?.getattr("modules")?;
    sys_modules.set_item("raygeo.formats.pdf", &pdf_mod)?;

    Ok(())
}

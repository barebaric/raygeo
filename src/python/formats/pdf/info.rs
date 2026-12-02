use pyo3::prelude::*;
use pyo3_stub_gen::derive::{gen_stub_pyclass, gen_stub_pyfunction};

use crate::formats::pdf::info::{
    is_pdf as is_pdf_core, read_info as read_info_core,
    read_layers as read_layers_core, PdfInfo, PdfLayer,
};
use crate::formats::pdf::POINTS_TO_MM;

pyo3_stub_gen::module_doc!("raygeo.formats.pdf.info", "{}", MODULE_DOC);

pub(crate) const MODULE_DOC: &str = "\
Reading PDF metadata, page boxes and optional-content layers.

Everything the reader reports about a document before its content is
extracted: the page count, the size of the first page as it is displayed,
the document title and the optional-content groups with their default
on/off state. Documents that need a password are rejected.
";

/// Metadata of a PDF document.
#[gen_stub_pyclass(module = "raygeo.formats.pdf.info")]
#[pyclass(
    name = "PdfInfo",
    skip_from_py_object,
    module = "raygeo.formats.pdf.info"
)]
#[derive(Clone)]
pub struct PyPdfInfo {
    /// The number of pages in the document.
    #[pyo3(get)]
    pub page_count: usize,
    /// Width of the first page in PDF points, as displayed.
    #[pyo3(get)]
    pub width_pt: f64,
    /// Height of the first page in PDF points, as displayed.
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

#[pyo3_stub_gen::derive::gen_stub_pymethods]
#[pymethods]
impl PyPdfInfo {
    /// Width and height of the first page in millimetres.
    #[getter]
    fn natural_size_mm(&self) -> (f64, f64) {
        (self.width_pt * POINTS_TO_MM, self.height_pt * POINTS_TO_MM)
    }
}

/// One optional-content group (PDF layer).
#[gen_stub_pyclass(module = "raygeo.formats.pdf.info")]
#[pyclass(
    name = "PdfLayer",
    skip_from_py_object,
    module = "raygeo.formats.pdf.info"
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

#[gen_stub_pyfunction(
    python = r#"
    import raygeo
    import raygeo.formats.pdf.info

    def is_pdf(data: bytes) -> bool:
        """Return whether ``data`` starts with the PDF file marker.

        :param data: The first bytes of the file, or the whole file.
        :complexity: O(1)
        """
"#,
    module = "raygeo.formats.pdf.info"
)]
#[pyfunction(name = "is_pdf")]
fn py_is_pdf(data: &[u8]) -> bool {
    is_pdf_core(data)
}

#[gen_stub_pyfunction(
    python = r#"
    import raygeo
    import raygeo.formats.pdf.info

    def read_info(data: bytes) -> raygeo.formats.pdf.info.PdfInfo:
        """Read the page count, first-page size and title of a PDF.

        :param data: The PDF file's bytes.
        :returns: The document metadata. The page size is the one the page
            is displayed with.
        :raises ValueError: When the document needs a password or is
            damaged.
        :complexity: O(n) where n = size of the document
        """
"#,
    module = "raygeo.formats.pdf.info"
)]
#[pyfunction(name = "read_info")]
fn py_read_info(data: &[u8]) -> PyResult<PyPdfInfo> {
    Ok(read_info_core(data)?.into())
}

#[gen_stub_pyfunction(
    python = r#"
    import raygeo
    import raygeo.formats.pdf.info

    def read_layers(data: bytes) -> list[raygeo.formats.pdf.info.PdfLayer]:
        """List the optional-content groups (layers) of a PDF.

        :param data: The PDF file's bytes.
        :returns: The layers in document order.
        :raises ValueError: When the document needs a password or is
            damaged.
        :complexity: O(n) where n = size of the document
        """
"#,
    module = "raygeo.formats.pdf.info"
)]
#[pyfunction(name = "read_layers")]
fn py_read_layers(data: &[u8]) -> PyResult<Vec<PyPdfLayer>> {
    Ok(read_layers_core(data)?
        .into_iter()
        .map(PyPdfLayer::from)
        .collect())
}

pub(crate) fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    let sub = PyModule::new(m.py(), "info")?;
    sub.setattr("__doc__", MODULE_DOC)?;
    sub.add(
        "__all__",
        vec!["PdfInfo", "PdfLayer", "is_pdf", "read_info", "read_layers"],
    )?;
    sub.add_class::<PyPdfInfo>()?;
    sub.add_class::<PyPdfLayer>()?;
    sub.add_function(wrap_pyfunction!(py_is_pdf, &sub)?)?;
    sub.add_function(wrap_pyfunction!(py_read_info, &sub)?)?;
    sub.add_function(wrap_pyfunction!(py_read_layers, &sub)?)?;
    m.add_submodule(&sub)?;
    let sys_modules = m.py().import("sys")?.getattr("modules")?;
    sys_modules.set_item("raygeo.formats.pdf.info", &sub)?;
    Ok(())
}

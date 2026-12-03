use pyo3::prelude::*;
use pyo3_stub_gen::derive::{
    gen_stub_pyclass, gen_stub_pyfunction, gen_stub_pymethods,
};

use crate::formats::pdf::content::{
    read_page_geometry as read_page_core, PdfIssue, PdfPage,
};
use crate::python::geo::geometry::Geometry;

pyo3_stub_gen::module_doc!("raygeo.formats.pdf.content", "{}", MODULE_DOC);

pub(crate) const MODULE_DOC: &str = "\
Extracting the painted geometry of a PDF page.

The page content stream is interpreted directly: paths, dash patterns,
form XObjects and optional-content groups are extracted, and text is
converted to glyph outlines. Images, fills and stroke widths are ignored.
Coordinates are in PDF points, Y-up, in the frame of the page as it is
displayed: its crop box and rotation are applied, and content outside the
page is not returned.
";

/// Content the reader skipped or approximated.
#[gen_stub_pyclass(module = "raygeo.formats.pdf.content")]
#[pyclass(
    name = "PdfIssue",
    skip_from_py_object,
    module = "raygeo.formats.pdf.content"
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

#[gen_stub_pymethods]
#[pymethods]
impl PyPdfIssue {
    fn __repr__(&self) -> String {
        match &self.detail {
            Some(detail) => {
                format!("PdfIssue(code={:?}, detail={:?})", self.code, detail)
            }
            None => format!("PdfIssue(code={:?})", self.code),
        }
    }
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

/// The geometry one PDF page paints.
#[gen_stub_pyclass(module = "raygeo.formats.pdf.content")]
#[pyclass(
    name = "PdfPage",
    skip_from_py_object,
    module = "raygeo.formats.pdf.content"
)]
#[derive(Clone)]
pub struct PyPdfPage {
    /// Page width in PDF points, as displayed.
    #[pyo3(get)]
    pub width_pt: f64,
    /// Page height in PDF points, as displayed.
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
    import raygeo.formats.pdf.content

    def read_page_geometry(
        data: bytes,
        page_index: int = 0,
    ) -> raygeo.formats.pdf.content.PdfPage:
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
    module = "raygeo.formats.pdf.content"
)]
#[pyfunction(name = "read_page_geometry")]
#[pyo3(signature = (data, page_index=0))]
fn py_read_page_geometry(
    data: &[u8],
    page_index: usize,
) -> PyResult<PyPdfPage> {
    Ok(read_page_core(data, page_index)?.into())
}

pub(crate) fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    let sub = PyModule::new(m.py(), "content")?;
    sub.setattr("__doc__", MODULE_DOC)?;
    sub.add("__all__", vec!["PdfIssue", "PdfPage", "read_page_geometry"])?;
    sub.add_class::<PyPdfIssue>()?;
    sub.add_class::<PyPdfPage>()?;
    sub.add_function(wrap_pyfunction!(py_read_page_geometry, &sub)?)?;
    m.add_submodule(&sub)?;
    let sys_modules = m.py().import("sys")?.getattr("modules")?;
    sys_modules.set_item("raygeo.formats.pdf.content", &sub)?;
    Ok(())
}

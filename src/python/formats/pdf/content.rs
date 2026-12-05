use pyo3::prelude::*;
use pyo3_stub_gen::derive::{
    gen_stub_pyclass, gen_stub_pyfunction, gen_stub_pymethods,
};

use crate::formats::pdf::content::{
    read_page_geometry as read_page_core,
    read_page_geometry_with_forms as read_page_with_forms_core, PageRead,
    PdfFormNode, PdfIssue, PdfPage,
};
use crate::python::geo::geometry::Geometry;
use crate::python::geo::matrix::Matrix;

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

/// One form XObject a page paints, with the structure it contains.
#[gen_stub_pyclass(module = "raygeo.formats.pdf.content")]
#[pyclass(
    name = "PdfFormNode",
    skip_from_py_object,
    module = "raygeo.formats.pdf.content"
)]
#[derive(Clone)]
pub struct PyPdfFormNode {
    /// The name the form is known by in its resource dictionary.
    #[pyo3(get)]
    pub name: String,
    /// The transform placing the form in page coordinates, composed with
    /// the forms that paint it.
    #[pyo3(get)]
    pub transform: Matrix,
    /// The geometry the form draws itself, as ``(layer_name, geometry)``
    /// pairs in painting order. What the forms it paints draw is reported
    /// in ``children`` instead.
    #[pyo3(get)]
    pub layers: Vec<(Option<String>, Geometry)>,
    /// The forms the form paints, in painting order.
    #[pyo3(get)]
    pub children: Vec<PyPdfFormNode>,
}

impl PyPdfFormNode {
    fn from_core(node: PdfFormNode) -> Self {
        PyPdfFormNode {
            name: node.name,
            transform: Matrix {
                inner: node.transform,
            },
            layers: node
                .layers
                .into_iter()
                .map(|(name, geometry)| (name, Geometry { inner: geometry }))
                .collect(),
            children: node
                .children
                .into_iter()
                .map(PyPdfFormNode::from_core)
                .collect(),
        }
    }
}

/// A page read that keeps the placement of its forms.
#[gen_stub_pyclass(module = "raygeo.formats.pdf.content")]
#[pyclass(
    name = "PageRead",
    skip_from_py_object,
    module = "raygeo.formats.pdf.content"
)]
#[derive(Clone)]
pub struct PyPageRead {
    /// The same result ``read_page_geometry()`` returns, with every form
    /// merged into the layers.
    #[pyo3(get)]
    pub output: PyPdfPage,
    /// One entry per form XObject the page paints, in painting order,
    /// nested as in the content streams.
    #[pyo3(get)]
    pub forms: Vec<PyPdfFormNode>,
    /// The geometry the page draws outside every form, as
    /// ``(layer_name, geometry)`` pairs in painting order.
    #[pyo3(get)]
    pub own_layers: Vec<(Option<String>, Geometry)>,
}

impl From<PageRead> for PyPageRead {
    fn from(read: PageRead) -> Self {
        PyPageRead {
            output: read.output.into(),
            forms: read
                .forms
                .into_iter()
                .map(PyPdfFormNode::from_core)
                .collect(),
            own_layers: read
                .own_layers
                .into_iter()
                .map(|(name, geometry)| (name, Geometry { inner: geometry }))
                .collect(),
        }
    }
}

#[gen_stub_pyfunction(
    python = r#"
    import raygeo
    import raygeo.formats.pdf.content

    def read_page_geometry_with_forms(
        data: bytes,
        page_index: int = 0,
    ) -> raygeo.formats.pdf.content.PageRead:
        """Extract a PDF page's geometry, keeping the placement of its forms.

        The returned ``output`` is the same result ``read_page_geometry()``
        returns, with every form XObject merged into the layers. ``forms``
        holds one entry per form the page paints, nested as in the content
        streams, each with the geometry the form draws itself and the forms
        it paints. ``own_layers`` holds the geometry the page draws outside
        every form, so the two together cover the page without overlap.

        A form that is painted recursively or nested too deeply yields an
        entry without layers and children; the reason is in the page's
        ``issues``.

        :param data: The PDF file's bytes.
        :param page_index: Zero-based page index. Defaults to the first
            page.
        :returns: The flattened page, the nested forms and the content
            outside the forms.
        :raises ValueError: When the document needs a password, is damaged,
            or the page does not exist.
        :complexity: O(n) where n = size of the page's content streams
        """
"#,
    module = "raygeo.formats.pdf.content"
)]
#[pyfunction(name = "read_page_geometry_with_forms")]
#[pyo3(signature = (data, page_index=0))]
fn py_read_page_geometry_with_forms(
    data: &[u8],
    page_index: usize,
) -> PyResult<PyPageRead> {
    Ok(read_page_with_forms_core(data, page_index)?.into())
}

pub(crate) fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    let sub = PyModule::new(m.py(), "content")?;
    sub.setattr("__doc__", MODULE_DOC)?;
    sub.add_class::<PyPdfIssue>()?;
    sub.add_class::<PyPdfPage>()?;
    sub.add_class::<PyPdfFormNode>()?;
    sub.add_class::<PyPageRead>()?;
    sub.add_function(wrap_pyfunction!(py_read_page_geometry, &sub)?)?;
    sub.add_function(wrap_pyfunction!(
        py_read_page_geometry_with_forms,
        &sub
    )?)?;
    m.add_submodule(&sub)?;
    let sys_modules = m.py().import("sys")?.getattr("modules")?;
    sys_modules.set_item("raygeo.formats.pdf.content", &sub)?;
    Ok(())
}

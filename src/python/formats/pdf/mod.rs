use pyo3::prelude::*;

pub(crate) mod content;
pub(crate) mod info;
pub(crate) mod writer;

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

Sub-modules mirror the Rust layout: ``raygeo.formats.pdf.info`` reads
metadata and layers, ``raygeo.formats.pdf.content`` extracts the painted
geometry of a page, and ``raygeo.formats.pdf.writer`` writes single-image
pages.
";

pub(crate) fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = m.py();
    let pdf_mod = PyModule::new(py, "pdf")?;

    pdf_mod.setattr("__doc__", MODULE_DOC)?;
    pdf_mod
        .add("__all__", vec!["POINTS_TO_MM", "content", "info", "writer"])?;
    pdf_mod.add("POINTS_TO_MM", crate::formats::pdf::POINTS_TO_MM)?;

    info::register(&pdf_mod)?;
    content::register(&pdf_mod)?;
    writer::register(&pdf_mod)?;

    m.add_submodule(&pdf_mod)?;

    let sys_modules = py.import("sys")?.getattr("modules")?;
    sys_modules.set_item("raygeo.formats.pdf", &pdf_mod)?;

    Ok(())
}

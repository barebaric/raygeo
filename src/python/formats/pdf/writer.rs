use pyo3::prelude::*;
use pyo3_stub_gen::derive::gen_stub_pyfunction;

use crate::formats::pdf::writer::write_image_page as write_image_page_core;

pyo3_stub_gen::module_doc!("raygeo.formats.pdf.writer", "{}", MODULE_DOC);

pub(crate) const MODULE_DOC: &str = "\
Writing single-image PDF pages.

Writes a one-page PDF that fills the page with an 8-bit grayscale or RGB
image, so an application can produce printable documents without a PDF
library.
";

#[gen_stub_pyfunction(
    python = r#"
    import raygeo
    import raygeo.formats.pdf.writer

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
    module = "raygeo.formats.pdf.writer"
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
    let sub = PyModule::new(m.py(), "writer")?;
    sub.setattr("__doc__", MODULE_DOC)?;
    sub.add("__all__", vec!["write_image_page"])?;
    sub.add_function(wrap_pyfunction!(py_write_image_page, &sub)?)?;
    m.add_submodule(&sub)?;
    let sys_modules = m.py().import("sys")?.getattr("modules")?;
    sys_modules.set_item("raygeo.formats.pdf.writer", &sub)?;
    Ok(())
}

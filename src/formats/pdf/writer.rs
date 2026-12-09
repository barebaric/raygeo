//! A minimal PDF writer for single-image pages.

use std::io::Write;

use flate2::write::ZlibEncoder;
use flate2::Compression;
use lopdf::{dictionary, Document, Object, Stream};

use crate::error::{RaygeoError, RaygeoResult};

/// Writes a one-page PDF that places an 8-bit image on the whole page.
///
/// `pixels` is raw 8-bit data, `channels` bytes per pixel (1 for
/// grayscale, 3 for RGB), row-major from the top-left. `page_width_pt`
/// and `page_height_pt` are the page's dimensions in PDF points. The
/// image is stretched to fill the page.
///
/// Errors are [`RaygeoError::PdfWriteError`] when the channel count or
/// buffer size does not match the dimensions, or the document cannot be
/// serialized.
pub fn write_image_page(
    pixels: &[u8],
    width_px: u32,
    height_px: u32,
    page_width_pt: f64,
    page_height_pt: f64,
    channels: u8,
) -> RaygeoResult<Vec<u8>> {
    if width_px == 0 || height_px == 0 {
        return Err(RaygeoError::PdfWriteError(
            "image dimensions must be positive".to_string(),
        ));
    }
    if channels != 1 && channels != 3 {
        return Err(RaygeoError::PdfWriteError(
            "image must have one or three channels".to_string(),
        ));
    }
    let expected = width_px as usize * height_px as usize * channels as usize;
    if pixels.len() != expected {
        return Err(RaygeoError::PdfWriteError(format!(
            "expected {expected} bytes, got {}",
            pixels.len()
        )));
    }
    let color_space = if channels == 1 {
        "DeviceGray"
    } else {
        "DeviceRGB"
    };

    let compressed = compress(pixels)?;
    let image = Stream::new(
        dictionary! {
            "Type" => "XObject",
            "Subtype" => "Image",
            "Width" => width_px as i64,
            "Height" => height_px as i64,
            "ColorSpace" => color_space,
            "BitsPerComponent" => 8,
            "Filter" => "FlateDecode",
        },
        compressed,
    );

    let content =
        format!("q\n{page_width_pt} 0 0 {page_height_pt} 0 0 cm\n/Im0 Do\nQ\n");

    let mut document = Document::with_version("1.7");
    let image_id = document.add_object(image);
    let content_id =
        document.add_object(Stream::new(dictionary! {}, content.into_bytes()));

    let pages_id = document.new_object_id();
    let page_id = document.new_object_id();
    document.objects.insert(
        page_id,
        Object::Dictionary(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
            "MediaBox" => vec![
                Object::Real(0.0),
                Object::Real(0.0),
                Object::Real(page_width_pt as f64),
                Object::Real(page_height_pt as f64),
            ],
            "Contents" => content_id,
            "Resources" => dictionary! {
                "XObject" => dictionary! {
                    "Im0" => image_id,
                },
            },
        }),
    );
    document.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Kids" => vec![Object::Reference(page_id)],
            "Count" => 1,
        }),
    );

    let catalog_id = document.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => pages_id,
    });
    document.trailer.set("Root", catalog_id);

    let mut buffer = Vec::new();
    document
        .save_to(&mut buffer)
        .map_err(|error| RaygeoError::PdfWriteError(error.to_string()))?;
    Ok(buffer)
}

fn compress(data: &[u8]) -> RaygeoResult<Vec<u8>> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder
        .write_all(data)
        .map_err(|error| RaygeoError::PdfWriteError(error.to_string()))?;
    encoder
        .finish()
        .map_err(|error| RaygeoError::PdfWriteError(error.to_string()))
}

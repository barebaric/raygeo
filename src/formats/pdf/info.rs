//! PDF metadata, page boxes and optional-content layers.

use lopdf::{Dictionary, Document, Object, ObjectId, StringFormat};

use crate::error::{RaygeoError, RaygeoResult};
use crate::geo::matrix::Matrix;

/// Page size assumed for pages without a usable MediaBox (US Letter).
const DEFAULT_MEDIA_BOX: (f64, f64, f64, f64) = (0.0, 0.0, 612.0, 792.0);

/// Maximum depth of the page tree that is searched for get_inherited_entry entries.
const MAX_TREE_DEPTH: usize = 32;

/// Page count, first-page size and title of a PDF.
#[derive(Clone, Debug, Default)]
pub struct PdfInfo {
    /// The number of pages in the document.
    pub page_count: usize,
    /// Width of the first page in PDF points, as displayed.
    pub width_pt: f64,
    /// Height of the first page in PDF points, as displayed.
    pub height_pt: f64,
    /// The document title from the info dictionary, if any.
    pub title: Option<String>,
    /// Whether the document is encrypted.
    pub encrypted: bool,
}

/// One optional-content group of a PDF.
#[derive(Clone, Debug)]
pub struct PdfLayer {
    /// The layer name stored in the OCG dictionary.
    pub name: String,
    /// Whether the layer is on in the document's default configuration.
    pub default_active: bool,
}

/// The area of a page that is displayed, and how it is oriented.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PageBox {
    /// The crop box intersected with the media box, in PDF user space as
    /// `(x0, y0, x1, y1)`.
    pub crop: (f64, f64, f64, f64),
    /// Clockwise rotation of the displayed page in degrees.
    pub rotation: i64,
    /// The media box was missing or degenerate, so a default was assumed.
    pub defaulted: bool,
}

impl PageBox {
    /// Width and height of the displayed page.
    pub fn size(&self) -> (f64, f64) {
        let (x0, y0, x1, y1) = self.crop;
        if self.rotation % 180 == 0 {
            (x1 - x0, y1 - y0)
        } else {
            (y1 - y0, x1 - x0)
        }
    }

    /// Maps PDF user space to the displayed page: the origin moves to the
    /// bottom-left corner of the crop box, Y points up, and the page's
    /// rotation is applied.
    pub fn transform(&self) -> Matrix {
        let (x0, y0, x1, y1) = self.crop;
        let values = match self.rotation {
            90 => [0.0, -1.0, 1.0, 0.0, -y0, x1],
            180 => [-1.0, 0.0, 0.0, -1.0, x1, y1],
            270 => [0.0, 1.0, -1.0, 0.0, y1, -x0],
            _ => [1.0, 0.0, 0.0, 1.0, -x0, -y0],
        };
        parse_matrix(&values)
    }
}

/// Loads a PDF document from memory.
///
/// Encrypted documents are rejected later, by [`check_encrypted`]: the
/// parser reports encrypted ones only through the trailer, since it cannot
/// authenticate them.
pub(crate) fn load(data: &[u8]) -> RaygeoResult<Document> {
    Document::load_mem(data)
        .map_err(|error| RaygeoError::PdfParseError(error.to_string()))
}

/// True when the data starts with the PDF file marker.
pub fn is_pdf(data: &[u8]) -> bool {
    data.starts_with(b"%PDF-")
}

/// Rejects documents that still need a password after loading.
pub(crate) fn check_encrypted(document: &Document) -> RaygeoResult<()> {
    if document.is_encrypted() || document.trailer.has(b"Encrypt") {
        return Err(RaygeoError::PdfEncrypted);
    }
    Ok(())
}

/// Reads metadata and the first-page size.
pub fn read_info(data: &[u8]) -> RaygeoResult<PdfInfo> {
    let document = load(data)?;
    check_encrypted(&document)?;

    let mut info = PdfInfo {
        page_count: document.get_pages().len(),
        encrypted: false,
        ..PdfInfo::default()
    };
    info.title = get_document_title(&document);
    if let Some(page_id) = get_first_page_id(&document) {
        let (width, height) = get_page_box(&document, page_id).size();
        info.width_pt = width;
        info.height_pt = height;
    }
    Ok(info)
}

/// Lists the optional-content groups of the document.
pub fn read_layers(data: &[u8]) -> RaygeoResult<Vec<PdfLayer>> {
    let document = load(data)?;
    check_encrypted(&document)?;
    Ok(collect_ocg_layers(&document))
}

/// The first page's object id.
pub(crate) fn get_first_page_id(document: &Document) -> Option<ObjectId> {
    document.get_pages().into_values().next()
}

/// The page box a viewer displays, following get_inherited_entry `MediaBox`,
/// `CropBox` and `Rotate` entries up the page tree.
pub(crate) fn get_page_box(document: &Document, page_id: ObjectId) -> PageBox {
    let found = get_inherited_entry(document, page_id, b"MediaBox")
        .and_then(|object| parse_rectangle(document, object))
        .filter(|(x0, y0, x1, y1)| x1 - x0 > 0.0 && y1 - y0 > 0.0);
    let defaulted = found.is_none();
    let media = found.unwrap_or(DEFAULT_MEDIA_BOX);
    let crop = get_inherited_entry(document, page_id, b"CropBox")
        .and_then(|object| parse_rectangle(document, object))
        .map(|crop| intersect(crop, media))
        .filter(|(x0, y0, x1, y1)| x1 - x0 > 0.0 && y1 - y0 > 0.0)
        .unwrap_or(media);
    let rotation = get_inherited_entry(document, page_id, b"Rotate")
        .and_then(|object| object.as_i64().ok())
        .unwrap_or(0)
        .rem_euclid(360);
    PageBox {
        crop,
        rotation,
        defaulted,
    }
}

/// The value of an inheritable page entry.
fn get_inherited_entry<'a>(
    document: &'a Document,
    page_id: ObjectId,
    key: &[u8],
) -> Option<&'a Object> {
    let mut current = page_id;
    for _ in 0..MAX_TREE_DEPTH {
        let dictionary = document.get_dictionary(current).ok()?;
        if let Ok(object) = dictionary.get(key) {
            return document.dereference(object).ok().map(|(_, object)| object);
        }
        match dictionary.get(b"Parent") {
            Ok(Object::Reference(parent)) => current = *parent,
            _ => break,
        }
    }
    None
}

/// A rectangle in user space as `(x0, y0, x1, y1)`, normalized.
fn parse_rectangle(
    document: &Document,
    object: &Object,
) -> Option<(f64, f64, f64, f64)> {
    let values = object.as_array().ok()?;
    if values.len() != 4 {
        return None;
    }
    let mut numbers = [0.0; 4];
    for (slot, value) in numbers.iter_mut().zip(values) {
        *slot = parse_number(document, value)?;
    }
    Some((
        numbers[0].min(numbers[2]),
        numbers[1].min(numbers[3]),
        numbers[0].max(numbers[2]),
        numbers[1].max(numbers[3]),
    ))
}

fn intersect(
    inner: (f64, f64, f64, f64),
    outer: (f64, f64, f64, f64),
) -> (f64, f64, f64, f64) {
    (
        inner.0.max(outer.0),
        inner.1.max(outer.1),
        inner.2.min(outer.2),
        inner.3.min(outer.3),
    )
}

/// Builds a matrix from a PDF matrix `[a b c d e f]`.
pub(crate) fn parse_matrix(values: &[f64]) -> Matrix {
    Matrix::from_cols_arrays([
        [values[0], values[2], values[4]],
        [values[1], values[3], values[5]],
        [0.0, 0.0, 1.0],
    ])
}

/// The page's resources, following the parent chain.
pub(crate) fn get_page_resources(
    document: &Document,
    page_id: ObjectId,
) -> Option<&Dictionary> {
    let mut current = page_id;
    for _ in 0..MAX_TREE_DEPTH {
        let dictionary = document.get_dictionary(current).ok()?;
        if let Ok(Object::Dictionary(resources)) =
            dictionary.get_deref(b"Resources", document)
        {
            return Some(resources);
        }
        match dictionary.get(b"Parent") {
            Ok(Object::Reference(parent)) => current = *parent,
            _ => break,
        }
    }
    None
}

/// Reads the optional-content groups in document order.
pub(crate) fn collect_ocg_layers(document: &Document) -> Vec<PdfLayer> {
    let catalog = match document.catalog() {
        Ok(catalog) => catalog,
        Err(_) => return Vec::new(),
    };
    let properties = match catalog.get_deref(b"OCProperties", document) {
        Ok(Object::Dictionary(properties)) => properties,
        _ => return Vec::new(),
    };

    let mut on_ids = Vec::new();
    let mut off_ids = Vec::new();
    let mut base_on = true;
    if let Ok(Object::Dictionary(default)) =
        properties.get_deref(b"D", document)
    {
        for (key, target) in [
            (b"ON".as_slice(), &mut on_ids),
            (b"OFF".as_slice(), &mut off_ids),
        ] {
            if let Ok(Object::Array(items)) = default.get_deref(key, document) {
                for item in items {
                    if let Ok(reference) = item.as_reference() {
                        target.push(reference);
                    }
                }
            }
        }
        if let Ok(state) = default.get_deref(b"BaseState", document) {
            if let Ok(name) = state.as_name() {
                base_on = name != b"OFF";
            }
        }
    }

    let mut layers = Vec::new();
    if let Ok(Object::Array(items)) = properties.get_deref(b"OCGs", document) {
        let mut seen = Vec::new();
        for item in items {
            let reference = match item.as_reference() {
                Ok(reference) => reference,
                Err(_) => continue,
            };
            if seen.contains(&reference) {
                continue;
            }
            seen.push(reference);
            if let Some(name) = resolve_oc_name(document, item) {
                let default_active = if off_ids.contains(&reference) {
                    false
                } else if on_ids.contains(&reference) {
                    true
                } else {
                    base_on
                };
                layers.push(PdfLayer {
                    name,
                    default_active,
                });
            }
        }
    }
    layers
}

/// Resolves the display name of an optional-content group or membership
/// dictionary.
pub(crate) fn resolve_oc_name(
    document: &Document,
    object: &Object,
) -> Option<String> {
    resolve_oc_name_at(document, object, 0)
}

fn resolve_oc_name_at(
    document: &Document,
    object: &Object,
    depth: usize,
) -> Option<String> {
    if depth >= 8 {
        return None;
    }
    let (_, object) = document.dereference(object).ok()?;
    match object {
        Object::Dictionary(dictionary) => {
            if let Ok(value) = dictionary.get_deref(b"Name", document) {
                if let Ok(bytes) = value.as_str() {
                    return Some(decode_pdf_string(bytes));
                }
            }
            if let Ok(Object::Array(items)) =
                dictionary.get_deref(b"OCGs", document)
            {
                for item in items {
                    if let Some(name) =
                        resolve_oc_name_at(document, item, depth + 1)
                    {
                        return Some(name);
                    }
                }
            }
            None
        }
        Object::Array(items) => {
            for item in items {
                if let Some(name) =
                    resolve_oc_name_at(document, item, depth + 1)
                {
                    return Some(name);
                }
            }
            None
        }
        _ => None,
    }
}

/// Resolves the layer a marked-content property list or an XObject's `/OC`
/// entry refers to.
pub(crate) fn resolve_layer_for_property(
    document: &Document,
    resources: Option<&Dictionary>,
    property: &Object,
) -> Option<String> {
    let (_, property) = document.dereference(property).ok()?;
    match &property {
        Object::Name(name) => {
            let resources = resources?;
            let properties =
                resources.get_deref(b"Properties", document).ok()?;
            let Object::Dictionary(properties) = properties else {
                return None;
            };
            let object = properties.get_deref(name, document).ok()?;
            resolve_oc_name(document, object)
        }
        Object::Dictionary(_) | Object::Array(_) => {
            resolve_oc_name(document, property)
        }
        _ => None,
    }
}

/// The document title from the info dictionary.
fn get_document_title(document: &Document) -> Option<String> {
    let info = match document.trailer.get(b"Info") {
        Ok(info) => info,
        Err(_) => return None,
    };
    let (_, object) = document.dereference(info).ok()?;
    let Object::Dictionary(dictionary) = object else {
        return None;
    };
    let title = dictionary.get_deref(b"Title", document).ok()?;
    let bytes = title.as_str().ok()?;
    let decoded = decode_pdf_string(bytes);
    if decoded.is_empty() {
        None
    } else {
        Some(decoded)
    }
}

/// Decodes a PDF text string.
///
/// A byte order mark selects UTF-16 (either byte order) or UTF-8. Without
/// one, the string is in PDFDocEncoding.
pub(crate) fn decode_pdf_string(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xFE, 0xFF]) {
        return decode_utf16(&bytes[2..], true);
    }
    if bytes.starts_with(&[0xFF, 0xFE]) {
        return decode_utf16(&bytes[2..], false);
    }
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(&bytes[3..]).into_owned();
    }
    let object = Object::String(bytes.to_vec(), StringFormat::Literal);
    lopdf::decode_text_string(&object)
        .unwrap_or_else(|_| bytes.iter().map(|&byte| byte as char).collect())
}

fn decode_utf16(bytes: &[u8], big_endian: bool) -> String {
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| {
            if big_endian {
                u16::from_be_bytes(*pair)
            } else {
                u16::from_le_bytes(*pair)
            }
        })
        .collect();
    String::from_utf16_lossy(&units)
}

/// Extracts a number from a PDF object.
pub(crate) fn parse_number(
    document: &Document,
    object: &Object,
) -> Option<f64> {
    let (_, object) = document.dereference(object).ok()?;
    match object {
        Object::Integer(value) => Some(*value as f64),
        Object::Real(value) => Some(*value as f64),
        _ => None,
    }
}

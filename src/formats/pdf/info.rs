//! PDF metadata, page boxes and optional-content layers.

use lopdf::{Document, Object, ObjectId};

use crate::error::{RaygeoError, RaygeoResult};
use crate::geo::geometry::Geometry;

/// Page count, first-page size and title of a PDF.
#[derive(Clone, Debug, Default)]
pub struct PdfInfo {
    /// The number of pages in the document.
    pub page_count: usize,
    /// First-page width in PDF points.
    pub width_pt: f64,
    /// First-page height in PDF points.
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

/// The geometry one PDF page paints.
#[derive(Clone, Debug)]
pub struct PdfPage {
    /// Page width in PDF points.
    pub width_pt: f64,
    /// Page height in PDF points.
    pub height_pt: f64,
    /// One geometry per optional-content layer, in painting order.
    pub layers: Vec<(Option<String>, Geometry)>,
    /// Content the reader skipped or approximated.
    pub issues: Vec<String>,
}

/// Loads a PDF document from memory.
pub(crate) fn load(data: &[u8]) -> RaygeoResult<Document> {
    Document::load_mem(data)
        .map_err(|error| RaygeoError::PdfParseError(error.to_string()))
}

/// Rejects encrypted documents before they are read.
pub(crate) fn check_encrypted(document: &Document) -> RaygeoResult<()> {
    if document.is_encrypted()
        || document.was_encrypted()
        || document.trailer.has(b"Encrypt")
    {
        return Err(RaygeoError::PdfEncrypted);
    }
    Ok(())
}

/// Rejects encrypted documents before the object structure is read.
///
/// The trailer key is checked on the raw bytes as well: some writers
/// store the encryption dictionary directly in the trailer, which the
/// parser does not keep as a trailer entry.
pub(crate) fn reject_encrypted(data: &[u8]) -> RaygeoResult<()> {
    let tail_start = data.len().saturating_sub(4096);
    let tail = &data[tail_start..];
    if tail
        .windows(b"/Encrypt".len())
        .any(|window| window == b"/Encrypt")
    {
        return Err(RaygeoError::PdfEncrypted);
    }
    Ok(())
}

/// Reads metadata and the first-page size.
pub(crate) fn read_info(data: &[u8]) -> RaygeoResult<PdfInfo> {
    reject_encrypted(data)?;
    let document = load(data)?;
    check_encrypted(&document)?;

    let mut info = PdfInfo {
        page_count: document.get_pages().len(),
        encrypted: false,
        ..PdfInfo::default()
    };
    info.title = document_title(&document);
    if let Some(page_id) = first_page_id(&document) {
        if let Some(bounds) = media_box(&document, page_id) {
            info.width_pt = bounds.2 - bounds.0;
            info.height_pt = bounds.3 - bounds.1;
        }
    }
    Ok(info)
}

/// Lists the optional-content groups of the document.
pub(crate) fn read_layers(data: &[u8]) -> RaygeoResult<Vec<PdfLayer>> {
    reject_encrypted(data)?;
    let document = load(data)?;
    check_encrypted(&document)?;
    Ok(ocg_layers(&document))
}

/// The first page's object id.
pub(crate) fn first_page_id(document: &Document) -> Option<ObjectId> {
    document.get_pages().into_values().next()
}

/// The page's media box, following the parent chain.
pub(crate) fn media_box(
    document: &Document,
    page_id: ObjectId,
) -> Option<(f64, f64, f64, f64)> {
    let mut current = page_id;
    for _ in 0..32 {
        let dictionary = document.get_dictionary(current).ok()?;
        if let Ok(Object::Array(values)) =
            dictionary.get_deref(b"MediaBox", document)
        {
            let numbers: Vec<f64> = values
                .iter()
                .filter_map(|value| number_of(document, value))
                .collect();
            if numbers.len() == 4 {
                let x0 = numbers[0].min(numbers[2]);
                let y0 = numbers[1].min(numbers[3]);
                let x1 = numbers[0].max(numbers[2]);
                let y1 = numbers[1].max(numbers[3]);
                return Some((x0, y0, x1, y1));
            }
        }
        match dictionary.get(b"Parent") {
            Ok(Object::Reference(parent)) => current = *parent,
            _ => break,
        }
    }
    None
}

/// The page's resources, following the parent chain.
pub(crate) fn page_resources(
    document: &Document,
    page_id: ObjectId,
) -> Option<&lopdf::Dictionary> {
    let mut current = page_id;
    for _ in 0..32 {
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
pub(crate) fn ocg_layers(document: &Document) -> Vec<PdfLayer> {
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
            if let Some(name) = oc_name(document, item) {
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
pub(crate) fn oc_name(document: &Document, object: &Object) -> Option<String> {
    oc_name_at(document, object, 0)
}

fn oc_name_at(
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
                    return Some(pdf_string(bytes));
                }
            }
            if let Ok(Object::Array(items)) =
                dictionary.get_deref(b"OCGs", document)
            {
                for item in items {
                    if let Some(name) = oc_name_at(document, item, depth + 1) {
                        return Some(name);
                    }
                }
            }
            None
        }
        Object::Array(items) => {
            for item in items {
                if let Some(name) = oc_name_at(document, item, depth + 1) {
                    return Some(name);
                }
            }
            None
        }
        _ => None,
    }
}

/// Resolves the layer a marked-content property list refers to.
pub(crate) fn layer_for_property(
    document: &Document,
    resources: Option<&lopdf::Dictionary>,
    property: &Object,
) -> Option<String> {
    match property {
        Object::Name(name) => {
            let resources = resources?;
            let properties =
                resources.get_deref(b"Properties", document).ok()?;
            let Object::Dictionary(properties) = properties else {
                return None;
            };
            let object = properties.get_deref(name, document).ok()?;
            oc_name(document, object)
        }
        Object::Dictionary(_) | Object::Array(_) => oc_name(document, property),
        _ => None,
    }
}

/// The document title from the info dictionary.
fn document_title(document: &Document) -> Option<String> {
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
    let decoded = pdf_string(bytes);
    if decoded.is_empty() {
        None
    } else {
        Some(decoded)
    }
}

/// Decodes a PDF text string (UTF-16BE with BOM or PDFDocEncoding).
pub(crate) fn pdf_string(bytes: &[u8]) -> String {
    if bytes.len() >= 2 && bytes[0] == 0xFE && bytes[1] == 0xFF {
        let (pairs, _) = bytes[2..].as_chunks::<2>();
        let units: Vec<u16> =
            pairs.iter().map(|pair| u16::from_be_bytes(*pair)).collect();
        return String::from_utf16_lossy(&units);
    }
    bytes
        .iter()
        .map(|byte| {
            if *byte < 0x80 {
                *byte as char
            } else {
                char::from(*byte)
            }
        })
        .collect()
}

/// Extracts a number from a PDF object.
pub(crate) fn number_of(document: &Document, object: &Object) -> Option<f64> {
    let (_, object) = document.dereference(object).ok()?;
    match object {
        Object::Integer(value) => Some(*value as f64),
        Object::Real(value) => Some(*value as f64),
        _ => None,
    }
}

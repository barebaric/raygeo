use crate::error::{RaygeoError, RaygeoResult};
use crate::formats::svg::length::parse_svg_length;
use crate::formats::svg::parse_xml;

// ── SVG Metadata extraction ───────────────────────────────────────

/// Parse an SVG `viewBox` attribute value into
/// `(min_x, min_y, width, height)`.
pub(crate) fn parse_viewbox(raw: &str) -> Option<(f64, f64, f64, f64)> {
    let parts: Vec<f64> = raw
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|part| !part.is_empty())
        .filter_map(|part| part.parse().ok())
        .collect();
    if parts.len() != 4 {
        return None;
    }
    Some((parts[0], parts[1], parts[2], parts[3]))
}

/// Metadata extracted from the root `<svg>` element.
#[derive(Debug, Clone)]
pub struct SvgMetadata {
    pub width: Option<f64>,
    pub height: Option<f64>,
    pub width_unit: String,
    pub height_unit: String,
    pub viewbox: Option<(f64, f64, f64, f64)>,
}

/// Extract metadata (width, height, units, viewBox) from an SVG string.
pub fn extract_svg_metadata(svg_str: &str) -> RaygeoResult<SvgMetadata> {
    let doc = parse_xml(svg_str)
        .map_err(|e| RaygeoError::SvgParseError(format!("{e}")))?;
    let root = doc.root_element();
    if root.tag_name().name() != "svg" {
        return Err(RaygeoError::SvgParseError(
            "root element is not <svg>".into(),
        ));
    }

    let (width, width_unit) = if let Some(w) = root.attribute("width") {
        let pl = parse_svg_length(w)?;
        (Some(pl.value), pl.unit)
    } else {
        (None, "px".into())
    };

    let (height, height_unit) = if let Some(h) = root.attribute("height") {
        let pl = parse_svg_length(h)?;
        (Some(pl.value), pl.unit)
    } else {
        (None, "px".into())
    };

    let viewbox = root.attribute("viewBox").and_then(parse_viewbox);

    Ok(SvgMetadata {
        width,
        height,
        width_unit,
        height_unit,
        viewbox,
    })
}

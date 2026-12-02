//! Preparation of SVG documents for rasterization.
//!
//! Rasterizers have no notion of a minimum stroke width, so hairline
//! strokes can vanish when a document is rendered at a small pixel
//! size. The functions here rewrite the small number of attributes
//! that control the output viewport and, optionally, raise stroke
//! widths so that they remain visible.

use std::collections::HashMap;
use std::ops::Range;

use crate::error::{RaygeoError, RaygeoResult};
use crate::formats::svg::length::parse_svg_length;
use crate::formats::svg::metadata::parse_viewbox;
use crate::formats::svg::parse_xml;
use crate::formats::svg::transform::parse_svg_transform;
use crate::geo::matrix::Matrix;

/// A replacement of a byte range in the source document.
struct Edit {
    range: Range<usize>,
    text: String,
}

/// A style attribute whose properties are being rewritten.
struct PendingStyle {
    /// The range of the style attribute value, or `None` when the
    /// attribute does not exist yet and has to be added.
    range: Option<Range<usize>>,
    value: String,
}

/// Attribute edits accumulated while walking the document.
#[derive(Default)]
struct Edits {
    replacements: Vec<Edit>,
    additions: HashMap<usize, Vec<(String, String)>>,
    styles: HashMap<usize, PendingStyle>,
}

impl Edits {
    fn set_attribute(
        &mut self,
        src: &str,
        element: roxmltree::Node,
        name: &str,
        value: &str,
    ) {
        if let Some(attr) = element.attribute_node(name) {
            self.replacements.push(Edit {
                range: attr.range_value(),
                text: escape_attr(value),
            });
        } else if let Some(position) =
            attribute_insert_pos(src, element.range().start)
        {
            self.add_attribute(position, name, &escape_attr(value));
        }
    }

    fn set_style_property(
        &mut self,
        element: roxmltree::Node,
        name: &str,
        value: &str,
    ) {
        let key = element.range().start;
        if let Some(pending) = self.styles.get_mut(&key) {
            pending.value = set_style_property(&pending.value, name, value);
            return;
        }
        let (range, current) = match element.attribute_node("style") {
            Some(attr) => (Some(attr.range_value()), attr.value().to_string()),
            None => (None, String::new()),
        };
        self.styles.insert(
            key,
            PendingStyle {
                range,
                value: set_style_property(&current, name, value),
            },
        );
    }

    fn add_attribute(&mut self, position: usize, name: &str, value: &str) {
        let attributes = self.additions.entry(position).or_default();
        if let Some(existing) =
            attributes.iter_mut().find(|(key, _)| key == name)
        {
            existing.1 = value.to_string();
        } else {
            attributes.push((name.to_string(), value.to_string()));
        }
    }

    fn finish(mut self, src: &str) -> String {
        let styles = std::mem::take(&mut self.styles);
        for (key, pending) in styles {
            match pending.range {
                Some(range) => self.replacements.push(Edit {
                    range,
                    text: escape_attr(&pending.value),
                }),
                None => {
                    if let Some(position) = attribute_insert_pos(src, key) {
                        self.add_attribute(
                            position,
                            "style",
                            &escape_attr(&pending.value),
                        );
                    }
                }
            }
        }
        let additions = std::mem::take(&mut self.additions);
        for (position, attributes) in additions {
            let text = attributes
                .iter()
                .map(|(name, value)| format!("{name}=\"{value}\""))
                .collect::<Vec<_>>()
                .join(" ");
            self.replacements.push(Edit {
                range: position..position,
                text: format!(" {text}"),
            });
        }
        self.replacements.sort_by_key(|edit| edit.range.start);

        let mut out = String::with_capacity(src.len());
        let mut position = 0;
        for edit in self.replacements {
            if edit.range.start < position {
                continue;
            }
            out.push_str(&src[position..edit.range.start]);
            out.push_str(&edit.text);
            position = edit.range.end;
        }
        out.push_str(&src[position..]);
        out
    }
}

/// The stroke width an element declares, if any.
enum DeclaredWidth {
    /// The value is inherited from the parent element.
    Inherit,
    /// A concrete width in user units.
    Value(f64),
    /// A declared value whose unit cannot be compared with user units.
    Unknown,
}

/// Prepare an SVG document for rasterization at a pixel size.
///
/// The root width, height, `preserveAspectRatio` and `overflow` are
/// set so that the document fills a raster of the given size. An
/// optional *viewbox* overrides the document's viewBox.
///
/// When *min_stroke_px* is positive, every stroke is raised to at
/// least that many output pixels. The walk honours presentation
/// attributes, inline `style` declarations, inheritance, absolute
/// length units and nested transforms.
pub fn prepare_svg_for_raster(
    svg_str: &str,
    width_px: u32,
    height_px: u32,
    viewbox: Option<(f64, f64, f64, f64)>,
    preserve_aspect_ratio: &str,
    min_stroke_px: f64,
) -> RaygeoResult<String> {
    if width_px == 0 || height_px == 0 {
        return Err(RaygeoError::SvgParseError(
            "raster size must be non-zero".into(),
        ));
    }
    let doc = parse_xml(svg_str)
        .map_err(|e| RaygeoError::SvgParseError(format!("{e}")))?;
    let root = doc.root_element();
    if root.tag_name().name() != "svg" {
        return Err(RaygeoError::SvgParseError(
            "root element is not <svg>".into(),
        ));
    }

    let mut edits = Edits::default();
    edits.set_attribute(svg_str, root, "width", &format!("{width_px}px"));
    edits.set_attribute(svg_str, root, "height", &format!("{height_px}px"));
    edits.set_attribute(
        svg_str,
        root,
        "preserveAspectRatio",
        preserve_aspect_ratio,
    );
    if let Some((x, y, w, h)) = viewbox {
        let value = format!(
            "{} {} {} {}",
            fmt_num(x),
            fmt_num(y),
            fmt_num(w),
            fmt_num(h)
        );
        edits.set_attribute(svg_str, root, "viewBox", &value);
    }
    edits.set_style_property(root, "overflow", "visible");

    if min_stroke_px > 0.0 {
        let effective_viewbox = viewbox
            .or_else(|| root.attribute("viewBox").and_then(parse_viewbox));
        let min_width = min_stroke_px
            * units_per_px(effective_viewbox, width_px, height_px);
        clamp_strokes(
            svg_str,
            root,
            Matrix::identity(),
            Some(1.0),
            min_width,
            &mut edits,
        );
    }

    Ok(edits.finish(svg_str))
}

/// Convert a viewBox and output size to user units per pixel.
///
/// The larger of the two axes is used so that the clamp holds in the
/// thinnest direction, including stretched viewports.
fn units_per_px(
    viewbox: Option<(f64, f64, f64, f64)>,
    width_px: u32,
    height_px: u32,
) -> f64 {
    match viewbox {
        Some((_, _, w, h)) if w > 0.0 && h > 0.0 => {
            f64::max(w / f64::from(width_px), h / f64::from(height_px))
        }
        _ => 1.0,
    }
}

fn clamp_strokes(
    src: &str,
    node: roxmltree::Node,
    parent_transform: Matrix,
    inherited: Option<f64>,
    min_width: f64,
    edits: &mut Edits,
) {
    let local = parse_svg_transform(node.attribute("transform").unwrap_or(""));
    let transform = parent_transform * local;
    let scale = transform.determinant_2x2().abs().sqrt();
    let scale = if scale > 1e-9 { scale } else { 1.0 };

    let (declared, from_style) = declared_stroke_width(node);
    let inherited = match declared {
        Some(DeclaredWidth::Value(value)) => {
            let clamped = value.max(min_width / scale);
            if clamped > value {
                write_stroke_width(src, node, from_style, clamped, edits);
            }
            Some(clamped)
        }
        Some(DeclaredWidth::Inherit) => inherited,
        Some(DeclaredWidth::Unknown) => None,
        None => match inherited {
            Some(value) if value * scale < min_width => {
                let clamped = min_width / scale;
                write_stroke_width(src, node, from_style, clamped, edits);
                Some(clamped)
            }
            other => other,
        },
    };

    for child in node.children().filter(|child| child.is_element()) {
        clamp_strokes(src, child, transform, inherited, min_width, edits);
    }
}

fn declared_stroke_width(
    node: roxmltree::Node,
) -> (Option<DeclaredWidth>, bool) {
    if let Some(style) = node.attribute("style") {
        if let Some(raw) = style_property(style, "stroke-width") {
            return (parse_stroke_width(raw), true);
        }
    }
    if let Some(raw) = node.attribute("stroke-width") {
        return (parse_stroke_width(raw), false);
    }
    (None, false)
}

fn parse_stroke_width(raw: &str) -> Option<DeclaredWidth> {
    let value = raw.trim();
    if value.eq_ignore_ascii_case("inherit")
        || value.eq_ignore_ascii_case("unset")
        || value.eq_ignore_ascii_case("revert")
    {
        return Some(DeclaredWidth::Inherit);
    }
    if value.eq_ignore_ascii_case("initial") {
        return Some(DeclaredWidth::Value(1.0));
    }
    let length = match parse_svg_length(value) {
        Ok(length) => length,
        Err(_) => return Some(DeclaredWidth::Unknown),
    };
    match length.unit.as_str() {
        "px" => Some(DeclaredWidth::Value(length.value)),
        "mm" | "cm" | "dm" | "m" | "in" | "inch" | "pt" | "pc" => {
            Some(DeclaredWidth::Value(length.to_px(96.0)))
        }
        _ => Some(DeclaredWidth::Unknown),
    }
}

fn write_stroke_width(
    src: &str,
    node: roxmltree::Node,
    from_style: bool,
    value: f64,
    edits: &mut Edits,
) {
    let text = fmt_num(value);
    if from_style {
        edits.set_style_property(node, "stroke-width", &text);
    } else {
        edits.set_attribute(src, node, "stroke-width", &text);
    }
}

/// Returns the value of a property in an inline `style` block.
fn style_property<'a>(style: &'a str, name: &str) -> Option<&'a str> {
    style.split(';').find_map(|declaration| {
        let mut parts = declaration.splitn(2, ':');
        let key = parts.next()?.trim();
        if !key.eq_ignore_ascii_case(name) {
            return None;
        }
        parts.next().map(str::trim)
    })
}

/// Sets a property in an inline `style` block, preserving the others.
fn set_style_property(style: &str, name: &str, value: &str) -> String {
    let mut declarations = Vec::new();
    let mut replaced = false;
    for declaration in style.split(';') {
        let declaration = declaration.trim();
        if declaration.is_empty() {
            continue;
        }
        let mut parts = declaration.splitn(2, ':');
        let key = parts.next().unwrap_or("").trim();
        let old_value = parts.next().unwrap_or("").trim();
        if key.eq_ignore_ascii_case(name) {
            declarations.push(format!("{key}:{value}"));
            replaced = true;
        } else {
            declarations.push(format!("{key}:{old_value}"));
        }
    }
    if !replaced {
        declarations.push(format!("{name}:{value}"));
    }
    declarations.join(";")
}

/// Finds the position where an attribute can be inserted in a start tag.
///
/// The position is directly before the closing `>` (or before the `/`
/// of a self-closing tag). Quoted attribute values are skipped.
fn attribute_insert_pos(src: &str, node_start: usize) -> Option<usize> {
    let bytes = src.as_bytes();
    if bytes.get(node_start) != Some(&b'<') {
        return None;
    }
    let mut quote = None;
    for (offset, &byte) in bytes[node_start + 1..].iter().enumerate() {
        match quote {
            Some(delimiter) => {
                if byte == delimiter {
                    quote = None;
                }
            }
            None => match byte {
                b'\'' | b'"' => quote = Some(byte),
                b'>' => {
                    let tag_end = node_start + 1 + offset;
                    let mut insert = tag_end;
                    while insert > node_start
                        && bytes[insert - 1].is_ascii_whitespace()
                    {
                        insert -= 1;
                    }
                    if insert > node_start && bytes[insert - 1] == b'/' {
                        return Some(insert - 1);
                    }
                    return Some(tag_end);
                }
                _ => {}
            },
        }
    }
    None
}

fn fmt_num(value: f64) -> String {
    let mut text = format!("{value:.6}");
    if text.contains('.') {
        text = text.trim_end_matches('0').trim_end_matches('.').to_string();
    }
    if text == "-0" {
        text = "0".to_string();
    }
    text
}

fn escape_attr(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

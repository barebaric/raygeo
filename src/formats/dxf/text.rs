//! DXF text: style-table entries and glyph-outline conversion.
//!
//! The DXF reader converts `TEXT` and `MTEXT` entities to the same
//! outlines a laser cutter needs. Glyphs come from the system's closest
//! installed font: DXF names fonts by the file a CAD application used,
//! but the drawing only needs the shape, so the file name is mapped to a
//! family and the text engine falls back to its default when that family
//! is not installed.
//!
//! Sizes and positions stay in the drawing's native units. The text
//! height in DXF is the height of uppercase glyphs, which is smaller than
//! the font's em size, so the two are related by
//! [`CAP_HEIGHT_RATIO`] when the font size is chosen.

use std::collections::HashMap;

use glam::{DMat4, DVec3};

use crate::formats::dxf::entity_parser::{extrusion_of, find_point};
use crate::formats::dxf::group_code::{find, find_f64, Item};
use crate::formats::dxf::ocs::Ocs;
use crate::geo::geometry::Geometry;
use crate::geo::shape::text::{get_font_metrics, text_to_geometry, FontConfig};
use crate::geo::types::Rect;

/// Height of uppercase glyphs relative to the font's em size.
///
/// DXF text height measures the capital letters, while font sizes are
/// em sizes. This ratio was measured on the fallback sans-serif face and
/// keeps text at the intended size on the fonts typically used for CAD
/// labels.
const CAP_HEIGHT_RATIO: f64 = 0.73;

/// Point units per millimetre, used to turn a text height into the point
/// size the text engine expects.
const POINTS_PER_MM: f64 = 72.0 / 25.4;

/// A `STYLE` table entry, reduced to what drawing text needs.
#[derive(Clone, Debug)]
pub(crate) struct TextStyle {
    /// Font family to ask the system for, or `None` for the default.
    pub(crate) font_family: Option<String>,
    /// Height the style fixes its text to, or `0` when entities decide.
    pub(crate) fixed_height: f64,
    /// Horizontal scale applied to every glyph.
    pub(crate) width_factor: f64,
    /// Slant of the glyphs, in radians.
    pub(crate) oblique: f64,
}

impl Default for TextStyle {
    fn default() -> Self {
        Self {
            font_family: None,
            fixed_height: 0.0,
            width_factor: 1.0,
            oblique: 0.0,
        }
    }
}

/// Reads the `STYLE` table entries of a document.
pub(crate) fn parse_styles(records: &[&[Item]]) -> HashMap<String, TextStyle> {
    let mut styles = HashMap::new();
    for record in records {
        let is_style = record
            .first()
            .filter(|item| item.code == 0)
            .is_some_and(|item| item.as_str().eq_ignore_ascii_case("STYLE"));
        if !is_style {
            continue;
        }
        let Some(name) = find(record, 2) else {
            continue;
        };
        let font_file = find(record, 3).map(|item| item.as_str()).unwrap_or("");
        styles.insert(
            name.as_str().to_uppercase(),
            TextStyle {
                font_family: font_family(font_file),
                fixed_height: find_f64(record, 40).unwrap_or(0.0),
                width_factor: nonzero(find_f64(record, 41).unwrap_or(1.0), 1.0),
                oblique: find_f64(record, 50).unwrap_or(0.0).to_radians(),
            },
        );
    }
    styles
}

/// Parses a `TEXT` entity into glyph outlines in world space.
pub(crate) fn parse_text(
    record: &[Item],
    transform: DMat4,
    styles: &HashMap<String, TextStyle>,
    units_to_mm: f64,
) -> Option<Geometry> {
    let raw = find(record, 1).map(|item| item.as_str())?;
    if raw.is_empty() {
        return None;
    }
    let style = style_of(styles, record);
    let height =
        nonzero(find_f64(record, 40).unwrap_or(0.0), style.fixed_height);
    let width_factor =
        nonzero(find_f64(record, 41).unwrap_or(1.0), 1.0) * style.width_factor;
    let oblique = find_f64(record, 51)
        .map(f64::to_radians)
        .unwrap_or(style.oblique);

    let horizontal = find(record, 72).map(|i| i.as_i64_or(0)).unwrap_or(0);
    let vertical = find(record, 73).map(|i| i.as_i64_or(0)).unwrap_or(0);
    let justified = horizontal != 0 || vertical != 0;
    let mut point = find_point(record, 10, 0.0);
    if justified && find(record, 11).is_some() {
        point = find_point(record, 11, 0.0);
    }

    let text = decode_text_controls(raw);
    let mut geometry = render_lines(
        &[text.as_str()],
        &style,
        height,
        width_factor,
        oblique,
        1.0,
        units_to_mm,
    )?;
    let (dx, dy) = text_offset(geometry.rect(), horizontal, vertical);
    let rotation = find_f64(record, 50).unwrap_or(0.0).to_radians();
    let ocs = Ocs::from_extrusion(extrusion_of(record));
    place(&mut geometry, point, rotation, dx, dy, &ocs, transform);
    Some(geometry)
}

/// Parses an `MTEXT` entity into glyph outlines in world space.
pub(crate) fn parse_mtext(
    record: &[Item],
    transform: DMat4,
    styles: &HashMap<String, TextStyle>,
    units_to_mm: f64,
) -> Option<Geometry> {
    let raw = mtext_raw(record);
    if raw.is_empty() {
        return None;
    }
    let style = style_of(styles, record);
    let (text, inline_height) = decode_mtext(&raw);
    let nominal =
        nonzero(find_f64(record, 40).unwrap_or(0.0), style.fixed_height);
    let height = inline_height
        .filter(|value| *value > 0.0)
        .unwrap_or(nominal);
    let line_spacing = nonzero(find_f64(record, 44).unwrap_or(1.0), 1.0);
    let lines: Vec<&str> = text.split('\n').collect();
    let mut geometry = render_lines(
        &lines,
        &style,
        height,
        style.width_factor,
        style.oblique,
        line_spacing,
        units_to_mm,
    )?;
    let attachment = find(record, 71).map(|i| i.as_i64_or(1)).unwrap_or(1);
    let (dx, dy) = mtext_offset(geometry.rect(), attachment);
    let rotation = mtext_rotation(record);
    let point = find_point(record, 10, 0.0);
    place(
        &mut geometry,
        point,
        rotation,
        dx,
        dy,
        &Ocs::identity(),
        transform,
    );
    Some(geometry)
}

/// The style an entity names, or the default style when the table has no
/// matching entry.
fn style_of(styles: &HashMap<String, TextStyle>, record: &[Item]) -> TextStyle {
    let name = find(record, 7)
        .map(|item| item.as_str().to_uppercase())
        .unwrap_or_else(|| "STANDARD".to_string());
    styles.get(&name).cloned().unwrap_or_default()
}

/// Converts the entity's string to outlines in native units.
fn render_lines(
    lines: &[&str],
    style: &TextStyle,
    height: f64,
    width_factor: f64,
    oblique: f64,
    line_spacing: f64,
    units_to_mm: f64,
) -> Option<Geometry> {
    if height <= 0.0 || units_to_mm <= 0.0 {
        return None;
    }
    let family = style.font_family.as_deref().unwrap_or("sans-serif");
    let size_pt = height * units_to_mm / CAP_HEIGHT_RATIO * POINTS_PER_MM;
    let config = FontConfig::new(family, size_pt);

    let scale = 1.0 / units_to_mm;
    let sx = scale * width_factor;
    let shear = sx * oblique.tan();
    let line_step = get_font_metrics(&config)
        .map(|(_, _, height_mm)| height_mm / units_to_mm * line_spacing)
        .unwrap_or(height * line_spacing * 1.2);

    let mut geometry = Geometry::new();
    for (index, line) in lines.iter().enumerate() {
        if line.is_empty() {
            continue;
        }
        let Some(mut glyphs) = text_to_geometry(line, &config) else {
            continue;
        };
        if glyphs.is_empty() {
            continue;
        }
        glyphs.transform_2d(sx, shear, 0.0, scale, 0.0, 0.0);
        if index > 0 {
            let dy = -(index as f64) * line_step;
            glyphs.transform_2d(1.0, 0.0, 0.0, 1.0, 0.0, dy);
        }
        geometry.extend(&glyphs);
    }
    (!geometry.is_empty()).then_some(geometry)
}

/// Moves, rotates and places outlines at the entity's insertion point.
fn place(
    geometry: &mut Geometry,
    point: DVec3,
    rotation: f64,
    dx: f64,
    dy: f64,
    ocs: &Ocs,
    transform: DMat4,
) {
    let matrix = transform
        * ocs.matrix()
        * DMat4::from_translation(point)
        * DMat4::from_rotation_z(rotation)
        * DMat4::from_translation(DVec3::new(dx, dy, 0.0));
    geometry.transform(&matrix);
}

/// Alignment offsets for a `TEXT` entity.
fn text_offset(rect: Rect, horizontal: i64, vertical: i64) -> (f64, f64) {
    let dx = match horizontal {
        1 | 4 => -(rect.min.x + rect.max.x) / 2.0,
        2 => -rect.max.x,
        _ => -rect.min.x,
    };
    let dy = match vertical {
        1 => -rect.min.y,
        2 => -(rect.min.y + rect.max.y) / 2.0,
        3 => -rect.max.y,
        _ => 0.0,
    };
    (dx, dy)
}

/// Alignment offsets for an `MTEXT` attachment point.
fn mtext_offset(rect: Rect, attachment: i64) -> (f64, f64) {
    let index = (attachment.clamp(1, 9) - 1) as usize;
    let column = index % 3;
    let row = index / 3;
    let dx = match column {
        1 => -(rect.min.x + rect.max.x) / 2.0,
        2 => -rect.max.x,
        _ => -rect.min.x,
    };
    let dy = match row {
        0 => -rect.max.y,
        2 => -rect.min.y,
        _ => -(rect.min.y + rect.max.y) / 2.0,
    };
    (dx, dy)
}

/// The rotation of an `MTEXT`, preferring the explicit angle over the
/// direction vector writers may use instead.
fn mtext_rotation(record: &[Item]) -> f64 {
    if let Some(angle) = find_f64(record, 50) {
        return angle.to_radians();
    }
    let x = find_f64(record, 11).unwrap_or(1.0);
    let y = find_f64(record, 21).unwrap_or(0.0);
    if x.abs() < 1e-12 && y.abs() < 1e-12 {
        0.0
    } else {
        y.atan2(x)
    }
}

/// The text of an `MTEXT`, whose long strings are split over `3` codes
/// with the final part in code `1`.
fn mtext_raw(record: &[Item]) -> String {
    let mut text = String::new();
    for item in record.iter().filter(|item| item.code == 3) {
        text.push_str(item.as_str());
    }
    if let Some(last) = record.iter().find(|item| item.code == 1) {
        text.push_str(last.as_str());
    }
    text
}

/// Replaces the `%%` control sequences older `TEXT` entities use.
fn decode_text_controls(raw: &str) -> String {
    let mut out = String::new();
    let mut rest = raw;
    while let Some(position) = rest.find("%%") {
        out.push_str(&rest[..position]);
        rest = &rest[position + 2..];
        let Some(control) = rest.chars().next() else {
            out.push_str("%%");
            break;
        };
        rest = &rest[control.len_utf8()..];
        match control {
            'd' | 'D' => out.push('°'),
            'p' | 'P' => out.push('±'),
            'c' | 'C' => out.push('Ø'),
            '%' => out.push('%'),
            'u' | 'U' | 'o' | 'O' => {}
            _ => out.push_str("%%"),
        }
    }
    out.push_str(rest);
    out
}

/// Reduces an `MTEXT` string to plain text and the height an inline
/// `\H` code overrides it with.
///
/// Font, colour, tracking and paragraph codes are dropped: the outlines
/// come from the system font, so the DXF font selection cannot be
/// honoured exactly. Stacked fractions lose their layout but keep
/// nothing that would draw the wrong glyphs.
fn decode_mtext(raw: &str) -> (String, Option<f64>) {
    let mut out = String::new();
    let mut height = None;
    let mut chars = raw.chars().peekable();
    while let Some(character) = chars.next() {
        match character {
            '{' | '}' => {}
            '\\' => match chars.next() {
                Some('P') | Some('N') => out.push('\n'),
                Some('~') => out.push(' '),
                Some(next @ ('\\' | '{' | '}')) => out.push(next),
                Some(command) if parameter_command(command) => {
                    let mut parameter = String::new();
                    let mut terminated = false;
                    while let Some(&next) = chars.peek() {
                        chars.next();
                        if next == ';' {
                            terminated = true;
                            break;
                        }
                        parameter.push(next);
                    }
                    if terminated && matches!(command, 'H' | 'h') {
                        height = parse_height(&parameter).or(height);
                    }
                }
                Some(_) => {}
                None => out.push('\\'),
            },
            _ => out.push(character),
        }
    }
    (out, height)
}

/// Whether an `MTEXT` command letter takes a `;`-terminated parameter.
fn parameter_command(character: char) -> bool {
    matches!(
        character,
        'A' | 'C'
            | 'c'
            | 'F'
            | 'f'
            | 'H'
            | 'h'
            | 'Q'
            | 'S'
            | 'T'
            | 't'
            | 'W'
            | 'p'
    )
}

/// Reads an absolute `\H` value; relative (`x`-suffixed) values are left
/// to the entity's nominal height.
fn parse_height(parameter: &str) -> Option<f64> {
    let value = parameter.trim();
    if value.ends_with(['x', 'X']) {
        return None;
    }
    value.parse::<f64>().ok().filter(|height| *height > 0.0)
}

/// The given value, or the fallback when it is zero.
fn nonzero(value: f64, fallback: f64) -> f64 {
    if value.abs() < 1e-12 {
        fallback
    } else {
        value
    }
}

/// Maps a font file name from the `STYLE` table to a system font family.
///
/// SHX fonts are CAD-specific stroke fonts that are rarely installed, so
/// they map to the default family. TrueType files contribute their file
/// stem, which is usually the family name.
fn font_family(font_file: &str) -> Option<String> {
    let file = font_file.trim();
    if file.is_empty() {
        return None;
    }
    let name = file.rsplit(['/', '\\']).next().unwrap_or(file);
    let stem = name
        .rsplit_once('.')
        .map(|(stem, _)| stem)
        .unwrap_or(name)
        .trim();
    if stem.is_empty() {
        return None;
    }
    let is_shx = stem.eq_ignore_ascii_case("txt")
        || stem.eq_ignore_ascii_case("simplex")
        || stem.eq_ignore_ascii_case("romans")
        || stem.eq_ignore_ascii_case("romand")
        || stem.eq_ignore_ascii_case("romant")
        || stem.eq_ignore_ascii_case("complex")
        || stem.eq_ignore_ascii_case("iso")
        || stem.eq_ignore_ascii_case("monotxt");
    (!is_shx).then(|| stem.to_string())
}

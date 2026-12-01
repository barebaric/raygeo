//! PDF text extraction.
//!
//! Text in a PDF is a sequence of character codes painted with a font
//! resource. The reader maps each code to a glyph, takes the glyph
//! outline from the embedded font program (or the closest system font
//! when the file embeds none), and places it with the file's own text
//! matrix, so the result follows the producer's layout instead of being
//! re-shaped.
//!
//! Supported are simple TrueType/Type1 fonts with standard encodings
//! (Type1 programs fall back to a system substitute) and Type0 fonts
//! with an Identity CMap and an embedded TrueType or CFF descendant.
//! ToUnicode CMaps are honoured when present. Type3 fonts, vertical
//! writing and non-Identity CMaps are reported as unsupported.

use std::collections::HashMap;
use std::sync::Arc;

use encoding_rs::{MACINTOSH, WINDOWS_1252};
use lopdf::{Dictionary, Document, Object};

use crate::geo::geometry::Geometry;
use crate::geo::matrix::Matrix;
use crate::geo::shape::text::{
    glyph_advance, glyph_for_char, glyph_outline, system_font_data,
};

use super::info::{number_of, pdf_string};

/// Upper bound for a decoded font program.
const MAX_FONT_BYTES: usize = 64 * 1024 * 1024;
/// Width used when a simple font provides neither widths nor metrics.
const DEFAULT_SIMPLE_WIDTH: f64 = 500.0;

/// Text state parameters, saved and restored with the graphics state.
#[derive(Clone)]
pub(crate) struct TextState {
    pub font: Option<Arc<PdfFont>>,
    pub font_size: f64,
    pub char_spacing: f64,
    pub word_spacing: f64,
    pub horizontal_scale: f64,
    pub leading: f64,
    pub rise: f64,
    pub render_mode: i64,
}

impl Default for TextState {
    fn default() -> Self {
        TextState {
            font: None,
            font_size: 0.0,
            char_spacing: 0.0,
            word_spacing: 0.0,
            horizontal_scale: 1.0,
            leading: 0.0,
            rise: 0.0,
            render_mode: 0,
        }
    }
}

/// The text matrix and line matrix of the current text object.
#[derive(Clone)]
pub(crate) struct TextObject {
    pub matrix: Matrix,
    pub line_matrix: Matrix,
}

impl Default for TextObject {
    fn default() -> Self {
        TextObject {
            matrix: Matrix::identity(),
            line_matrix: Matrix::identity(),
        }
    }
}

impl TextObject {
    /// Applies a `Td`/`T*` translation in text space.
    pub fn translate_line(&mut self, tx: f64, ty: f64) {
        let matrix = self.line_matrix * Matrix::from_translation(tx, ty);
        self.line_matrix = matrix;
        self.matrix = matrix;
    }

    /// Sets both matrices from a `Tm` operand.
    pub fn set_matrix(&mut self, values: &[f64]) {
        let matrix = pdf_matrix(values);
        self.line_matrix = matrix;
        self.matrix = matrix;
    }
}

/// Moves the text matrix after a `TJ` adjustment.
pub(crate) fn adjust_position(
    text: &mut TextObject,
    amount: f64,
    state: &TextState,
) {
    let tx = -amount / 1000.0 * state.font_size * state.horizontal_scale;
    text.matrix = text.matrix * Matrix::from_translation(tx, 0.0);
}

/// Paints the outlines of one text-showing operand.
pub(crate) fn show_text(
    text: &mut TextObject,
    state: &TextState,
    ctm: &Matrix,
    bytes: &[u8],
    geometry: &mut Geometry,
) {
    let Some(font) = state.font.as_ref() else {
        return;
    };
    if state.font_size <= 0.0 {
        return;
    }
    let render = Matrix::from_cols_arrays([
        [state.horizontal_scale, 0.0, 0.0],
        [0.0, 1.0, state.rise],
        [0.0, 0.0, 1.0],
    ]);

    for code in font.codes(bytes) {
        let width = font.width_for_code(code) / 1000.0;
        if state.render_mode != 3 && state.render_mode != 7 {
            if let Some(mut glyph) = font.outline(code, state.font_size) {
                let transform = (*ctm * text.matrix * render).to_4x4();
                glyph.transform(&transform);
                geometry.extend(&glyph);
            }
        }

        let mut advance = width * state.font_size + state.char_spacing;
        if font.word_spacing_applies(code) {
            advance += state.word_spacing;
        }
        advance *= state.horizontal_scale;
        text.matrix = text.matrix * Matrix::from_translation(advance, 0.0);
    }
}

/// Resolves a font resource and loads what is needed to draw its glyphs.
///
/// Errors are user-facing notes; the caller reports them once per text
/// block and keeps the current font unset.
pub(crate) fn load_font(
    document: &Document,
    resources: Option<&Dictionary>,
    name: &[u8],
) -> Result<PdfFont, String> {
    let resources = resources
        .ok_or_else(|| "text has no resource dictionary".to_string())?;
    let fonts = match resources.get_deref(b"Font", document) {
        Ok(Object::Dictionary(fonts)) => fonts,
        _ => return Err("font resources are missing".to_string()),
    };
    let object = fonts.get_deref(name, document).map_err(|_| {
        format!(
            "font /{} is not in the resource dictionary",
            String::from_utf8_lossy(name)
        )
    })?;
    let Object::Dictionary(dictionary) = object else {
        return Err("font resource is not a dictionary".to_string());
    };
    let subtype = name_of(document, dictionary, b"Subtype").unwrap_or_default();
    match subtype.as_slice() {
        b"Type0" => load_type0(document, dictionary),
        b"TrueType" | b"Type1" | b"MMType1" => {
            load_simple(document, dictionary, subtype == b"TrueType")
        }
        other => Err(format!(
            "font subtype /{} is not supported",
            String::from_utf8_lossy(other)
        )),
    }
}

/// One font resource, ready to turn character codes into outlines.
#[derive(Clone)]
pub(crate) struct PdfFont {
    kind: FontKind,
    source: Option<FontSource>,
    system: Option<FontSource>,
    to_unicode: HashMap<u16, char>,
    widths: WidthMap,
    encoding: SimpleEncoding,
    cid_to_gid: Option<HashMap<u16, u16>>,
    vertical: bool,
    pub(crate) issues: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FontKind {
    Simple,
    Type0,
}

#[derive(Clone)]
struct FontSource {
    data: Arc<Vec<u8>>,
    index: u32,
}

#[derive(Clone, Default)]
struct WidthMap {
    values: HashMap<u16, f64>,
    default: f64,
}

#[derive(Clone, Copy)]
enum EncodingKind {
    WinAnsi,
    MacRoman,
    Standard,
}

#[derive(Clone)]
struct SimpleEncoding {
    base: EncodingKind,
    custom: HashMap<u16, char>,
}

impl PdfFont {
    fn codes(&self, bytes: &[u8]) -> Vec<u16> {
        match self.kind {
            FontKind::Simple => bytes.iter().map(|byte| *byte as u16).collect(),
            FontKind::Type0 => bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| u16::from_be_bytes(*pair))
                .collect(),
        }
    }

    fn char_for_code(&self, code: u16) -> Option<char> {
        if let Some(character) = self.to_unicode.get(&code) {
            return Some(*character);
        }
        if self.kind == FontKind::Simple {
            if let Some(character) = self.encoding.custom.get(&code) {
                return Some(*character);
            }
            if code <= 0xFF {
                return decode_single(self.encoding.base, code as u8);
            }
        }
        None
    }

    fn glyph_for_code(&self, code: u16) -> Option<u16> {
        match self.kind {
            FontKind::Simple => {
                let character = self.char_for_code(code)?;
                if let Some(source) = &self.source {
                    if let Some(glyph) =
                        glyph_for_char(&source.data, source.index, character)
                    {
                        return Some(glyph);
                    }
                }
                let source = self.system.as_ref()?;
                glyph_for_char(&source.data, source.index, character)
            }
            FontKind::Type0 => match &self.cid_to_gid {
                Some(map) => map.get(&code).copied(),
                None => Some(code),
            },
        }
    }

    fn outline(&self, code: u16, size_pt: f64) -> Option<Geometry> {
        if self.vertical {
            return None;
        }
        if self.kind == FontKind::Type0 {
            if let Some(glyph) = self.glyph_for_code(code) {
                if let Some(source) = &self.source {
                    if let Some(geometry) = glyph_outline(
                        &source.data,
                        source.index,
                        glyph,
                        size_pt,
                    ) {
                        return Some(geometry);
                    }
                }
            }
            let character = self.char_for_code(code)?;
            let source = self.system.as_ref()?;
            let glyph = glyph_for_char(&source.data, source.index, character)?;
            return glyph_outline(&source.data, source.index, glyph, size_pt);
        }

        let character = self.char_for_code(code)?;
        if let Some(source) = &self.source {
            if let Some(glyph) =
                glyph_for_char(&source.data, source.index, character)
            {
                if let Some(geometry) =
                    glyph_outline(&source.data, source.index, glyph, size_pt)
                {
                    return Some(geometry);
                }
            }
        }
        let source = self.system.as_ref()?;
        let glyph = glyph_for_char(&source.data, source.index, character)?;
        glyph_outline(&source.data, source.index, glyph, size_pt)
    }

    fn width_for_code(&self, code: u16) -> f64 {
        if let Some(width) = self.widths.values.get(&code) {
            if *width > 0.0 {
                return *width;
            }
        }
        if let Some(glyph) = self.glyph_for_code(code) {
            if let Some(source) = &self.source {
                if let Some(advance) =
                    glyph_advance(&source.data, source.index, glyph)
                {
                    if advance > 0.0 {
                        return advance * 1000.0;
                    }
                }
            }
        }
        if let Some(character) = self.char_for_code(code) {
            if let Some(source) = &self.system {
                if let Some(glyph) =
                    glyph_for_char(&source.data, source.index, character)
                {
                    if let Some(advance) =
                        glyph_advance(&source.data, source.index, glyph)
                    {
                        if advance > 0.0 {
                            return advance * 1000.0;
                        }
                    }
                }
            }
        }
        if self.widths.default > 0.0 {
            self.widths.default
        } else {
            DEFAULT_SIMPLE_WIDTH
        }
    }

    fn word_spacing_applies(&self, code: u16) -> bool {
        self.kind == FontKind::Simple && code == 32
    }
}

fn load_simple(
    document: &Document,
    dictionary: &Dictionary,
    is_truetype: bool,
) -> Result<PdfFont, String> {
    let base_font = name_of(document, dictionary, b"BaseFont")
        .map(|name| String::from_utf8_lossy(&name).into_owned())
        .unwrap_or_default();
    let descriptor = dictionary
        .get_deref(b"FontDescriptor", document)
        .ok()
        .and_then(|object| match object {
            Object::Dictionary(descriptor) => Some(descriptor),
            _ => None,
        });
    let family = descriptor
        .and_then(|descriptor| {
            string_field(document, descriptor, b"FontFamily")
        })
        .unwrap_or_else(|| clean_family(&base_font));
    let bold = base_font.to_lowercase().contains("bold");
    let italic = base_font.to_lowercase().contains("italic")
        || base_font.to_lowercase().contains("oblique");

    let mut issues = Vec::new();
    let (source, source_issues) = embedded_source(document, descriptor);
    issues.extend(source_issues);
    let system = system_source(&family, bold, italic);
    if source.is_none() && system.is_none() {
        issues.push(format!("font {base_font} has no usable font program"));
    }

    Ok(PdfFont {
        kind: FontKind::Simple,
        source,
        system,
        to_unicode: to_unicode_map(document, dictionary),
        widths: simple_widths(document, dictionary),
        encoding: simple_encoding(document, dictionary, is_truetype),
        cid_to_gid: None,
        vertical: false,
        issues,
    })
}

fn load_type0(
    document: &Document,
    dictionary: &Dictionary,
) -> Result<PdfFont, String> {
    let encoding =
        name_of(document, dictionary, b"Encoding").unwrap_or_default();
    let encoding_name = String::from_utf8_lossy(&encoding);
    if !encoding_name.starts_with("Identity-") {
        return Err(format!(
            "Type0 font encoding /{encoding_name} is not supported"
        ));
    }
    let vertical = encoding_name.ends_with("-V");

    let descendant = dictionary
        .get_deref(b"DescendantFonts", document)
        .ok()
        .and_then(|object| match object {
            Object::Array(descendants) => descendants.first(),
            _ => None,
        })
        .and_then(|object| document.dereference(object).ok())
        .and_then(|(_, object)| match object {
            Object::Dictionary(descendant) => Some(descendant),
            _ => None,
        })
        .ok_or_else(|| "Type0 font has no descendant font".to_string())?;

    let base_font = name_of(document, descendant, b"BaseFont")
        .or_else(|| name_of(document, dictionary, b"BaseFont"))
        .map(|name| String::from_utf8_lossy(&name).into_owned())
        .unwrap_or_default();
    let descriptor = descendant
        .get_deref(b"FontDescriptor", document)
        .ok()
        .and_then(|object| match object {
            Object::Dictionary(descriptor) => Some(descriptor),
            _ => None,
        });
    let family = descriptor
        .and_then(|descriptor| {
            string_field(document, descriptor, b"FontFamily")
        })
        .unwrap_or_else(|| clean_family(&base_font));
    let bold = base_font.to_lowercase().contains("bold");
    let italic = base_font.to_lowercase().contains("italic")
        || base_font.to_lowercase().contains("oblique");

    let mut issues = Vec::new();
    if vertical {
        issues.push("vertical text is not supported".to_string());
    }
    let (source, source_issues) = embedded_source(document, descriptor);
    issues.extend(source_issues);
    let system = system_source(&family, bold, italic);

    Ok(PdfFont {
        kind: FontKind::Type0,
        source,
        system,
        to_unicode: to_unicode_map(document, dictionary),
        widths: cid_widths(document, descendant),
        encoding: SimpleEncoding {
            base: EncodingKind::Standard,
            custom: HashMap::new(),
        },
        cid_to_gid: cid_to_gid_map(document, descendant),
        vertical,
        issues,
    })
}

fn embedded_source(
    document: &Document,
    descriptor: Option<&Dictionary>,
) -> (Option<FontSource>, Vec<String>) {
    let mut issues = Vec::new();
    let Some(descriptor) = descriptor else {
        return (None, issues);
    };
    for key in [b"FontFile2".as_slice(), b"FontFile3", b"FontFile"] {
        let Ok(Object::Stream(stream)) = descriptor.get_deref(key, document)
        else {
            continue;
        };
        if key == b"FontFile" {
            issues.push(
                "Type 1 font programs are not supported; using a system font"
                    .to_string(),
            );
            continue;
        }
        match stream.decompressed_content_with_limit(MAX_FONT_BYTES) {
            Ok(data) if !data.is_empty() => {
                return (
                    Some(FontSource {
                        data: Arc::new(data),
                        index: 0,
                    }),
                    issues,
                );
            }
            Ok(_) => issues.push(
                "embedded font program is empty; using a system font"
                    .to_string(),
            ),
            Err(error) => issues.push(format!(
                "embedded font program could not be decoded: {error}"
            )),
        }
    }
    (None, issues)
}

fn system_source(family: &str, bold: bool, italic: bool) -> Option<FontSource> {
    let (data, index) = system_font_data(family, bold, italic)?;
    Some(FontSource {
        data: Arc::new(data),
        index,
    })
}

fn simple_widths(document: &Document, dictionary: &Dictionary) -> WidthMap {
    let first = dictionary
        .get_deref(b"FirstChar", document)
        .ok()
        .and_then(|object| object.as_i64().ok())
        .unwrap_or(0) as u16;
    let mut values = HashMap::new();
    if let Ok(Object::Array(widths)) = dictionary.get_deref(b"Widths", document)
    {
        for (index, item) in widths.iter().enumerate() {
            if let Some(width) = number_of(document, item) {
                values.insert(first.wrapping_add(index as u16), width);
            }
        }
    }
    WidthMap {
        values,
        default: 0.0,
    }
}

fn cid_widths(document: &Document, dictionary: &Dictionary) -> WidthMap {
    let default = dictionary
        .get_deref(b"DW", document)
        .ok()
        .and_then(|object| number_of(document, object))
        .unwrap_or(1000.0);
    let mut values = HashMap::new();
    if let Ok(Object::Array(items)) = dictionary.get_deref(b"W", document) {
        let mut index = 0;
        while index < items.len() {
            let Some(first) = number_of(document, &items[index]) else {
                break;
            };
            index += 1;
            let Some(item) = items.get(index) else {
                break;
            };
            match item {
                Object::Array(widths) => {
                    for (offset, width) in widths.iter().enumerate() {
                        if let Some(width) = number_of(document, width) {
                            values.insert(
                                (first as u32 + offset as u32) as u16,
                                width,
                            );
                        }
                    }
                    index += 1;
                }
                _ => {
                    let Some(last) = number_of(document, item)
                        .filter(|value| *value >= first)
                    else {
                        break;
                    };
                    let Some(width) = items
                        .get(index + 1)
                        .and_then(|item| number_of(document, item))
                    else {
                        break;
                    };
                    for cid in first as u32..=last as u32 {
                        values.insert(cid as u16, width);
                    }
                    index += 2;
                }
            }
        }
    }
    WidthMap { values, default }
}

fn cid_to_gid_map(
    document: &Document,
    dictionary: &Dictionary,
) -> Option<HashMap<u16, u16>> {
    let Ok(Object::Stream(stream)) =
        dictionary.get_deref(b"CIDToGIDMap", document)
    else {
        return None;
    };
    let data = stream
        .decompressed_content_with_limit(MAX_FONT_BYTES)
        .ok()?;
    let mut map = HashMap::new();
    for (cid, pair) in data.as_chunks::<2>().0.iter().enumerate() {
        let gid = u16::from_be_bytes(*pair);
        if cid <= u16::MAX as usize {
            map.insert(cid as u16, gid);
        }
    }
    Some(map)
}

fn simple_encoding(
    document: &Document,
    dictionary: &Dictionary,
    is_truetype: bool,
) -> SimpleEncoding {
    let default = if is_truetype {
        EncodingKind::WinAnsi
    } else {
        EncodingKind::Standard
    };
    let Ok(object) = dictionary.get_deref(b"Encoding", document) else {
        return SimpleEncoding {
            base: default,
            custom: HashMap::new(),
        };
    };
    match object {
        Object::Name(name) => SimpleEncoding {
            base: encoding_kind(name),
            custom: HashMap::new(),
        },
        Object::Dictionary(dictionary) => {
            let base = name_of(document, dictionary, b"BaseEncoding")
                .map(|name| encoding_kind(&name))
                .unwrap_or(default);
            let mut custom = HashMap::new();
            if let Ok(Object::Array(items)) =
                dictionary.get_deref(b"Differences", document)
            {
                let mut code = 0u16;
                for item in items {
                    match item {
                        Object::Integer(value) => code = *value as u16,
                        Object::Name(name) => {
                            if let Some(character) = glyph_name_char(name) {
                                custom.insert(code, character);
                            }
                            code = code.wrapping_add(1);
                        }
                        _ => {}
                    }
                }
            }
            SimpleEncoding { base, custom }
        }
        _ => SimpleEncoding {
            base: default,
            custom: HashMap::new(),
        },
    }
}

fn encoding_kind(name: &[u8]) -> EncodingKind {
    match name {
        b"WinAnsiEncoding" => EncodingKind::WinAnsi,
        b"MacRomanEncoding" => EncodingKind::MacRoman,
        _ => EncodingKind::Standard,
    }
}

fn decode_single(kind: EncodingKind, byte: u8) -> Option<char> {
    match kind {
        EncodingKind::Standard => {
            if (32..=126).contains(&byte) {
                Some(byte as char)
            } else {
                None
            }
        }
        EncodingKind::WinAnsi => {
            let input = [byte];
            let (text, _, had_errors) = WINDOWS_1252.decode(&input);
            if had_errors {
                None
            } else {
                text.chars().next()
            }
        }
        EncodingKind::MacRoman => {
            let input = [byte];
            let (text, _, had_errors) = MACINTOSH.decode(&input);
            if had_errors {
                None
            } else {
                text.chars().next()
            }
        }
    }
}

fn glyph_name_char(name: &[u8]) -> Option<char> {
    if name.len() == 1 {
        return Some(name[0] as char);
    }
    if let Some(hex) = name.strip_prefix(b"uni") {
        let value =
            u32::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok()?;
        return char::from_u32(value);
    }
    if let Some(hex) = name.strip_prefix(b"u") {
        let value =
            u32::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok()?;
        return char::from_u32(value);
    }
    let character = match name {
        b"space" => ' ',
        b"exclam" => '!',
        b"quotedbl" => '"',
        b"numbersign" => '#',
        b"dollar" => '$',
        b"percent" => '%',
        b"ampersand" => '&',
        b"quotesingle" => '\'',
        b"parenleft" => '(',
        b"parenright" => ')',
        b"asterisk" => '*',
        b"plus" => '+',
        b"comma" => ',',
        b"hyphen" => '-',
        b"period" => '.',
        b"slash" => '/',
        b"colon" => ':',
        b"semicolon" => ';',
        b"less" => '<',
        b"equal" => '=',
        b"greater" => '>',
        b"question" => '?',
        b"at" => '@',
        b"bracketleft" => '[',
        b"backslash" => '\\',
        b"bracketright" => ']',
        b"asciicircum" => '^',
        b"underscore" => '_',
        b"grave" => '`',
        b"braceleft" => '{',
        b"bar" => '|',
        b"braceright" => '}',
        b"asciitilde" => '~',
        _ => return None,
    };
    Some(character)
}

fn to_unicode_map(
    document: &Document,
    dictionary: &Dictionary,
) -> HashMap<u16, char> {
    let Ok(Object::Stream(stream)) =
        dictionary.get_deref(b"ToUnicode", document)
    else {
        return HashMap::new();
    };
    let Ok(data) = stream.decompressed_content_with_limit(MAX_FONT_BYTES)
    else {
        return HashMap::new();
    };
    parse_cmap(&data)
}

#[derive(Debug, PartialEq)]
enum Token {
    Hex(Vec<u8>),
    Word(String),
    Number(i64),
    LBracket,
    RBracket,
}

fn tokenize(data: &[u8]) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut index = 0;
    while index < data.len() {
        let byte = data[index];
        match byte {
            b'%' => {
                while index < data.len() && data[index] != b'\n' {
                    index += 1;
                }
            }
            b'<' if data.get(index + 1) != Some(&b'<') => {
                index += 1;
                let start = index;
                while index < data.len() && data[index] != b'>' {
                    index += 1;
                }
                tokens.push(Token::Hex(hex_decode(&data[start..index])));
                index += 1;
            }
            b'<' => index += 1,
            b'>' => index += 1,
            b'[' => {
                tokens.push(Token::LBracket);
                index += 1;
            }
            b']' => {
                tokens.push(Token::RBracket);
                index += 1;
            }
            b'(' => {
                index += 1;
                while index < data.len() && data[index] != b')' {
                    index += 1;
                }
                index += 1;
            }
            b if b.is_ascii_whitespace() => index += 1,
            _ => {
                let start = index;
                while index < data.len()
                    && !data[index].is_ascii_whitespace()
                    && !b"[]<>%()".contains(&data[index])
                {
                    index += 1;
                }
                if start == index {
                    index += 1;
                    continue;
                }
                let word =
                    String::from_utf8_lossy(&data[start..index]).into_owned();
                if let Ok(number) = word.parse::<i64>() {
                    tokens.push(Token::Number(number));
                } else {
                    tokens.push(Token::Word(word));
                }
            }
        }
    }
    tokens
}

fn parse_cmap(data: &[u8]) -> HashMap<u16, char> {
    let tokens = tokenize(data);
    let mut map = HashMap::new();
    let mut index = 0;
    while index < tokens.len() {
        match &tokens[index] {
            Token::Word(word) if word == "beginbfchar" => {
                index += 1;
                while index < tokens.len()
                    && tokens[index] != Token::Word("endbfchar".to_string())
                {
                    if let (
                        Some(Token::Hex(source)),
                        Some(Token::Hex(target)),
                    ) = (tokens.get(index), tokens.get(index + 1))
                    {
                        insert_cmap_entry(&mut map, source, target);
                        index += 2;
                    } else {
                        index += 1;
                    }
                }
            }
            Token::Word(word) if word == "beginbfrange" => {
                index += 1;
                while index < tokens.len()
                    && tokens[index] != Token::Word("endbfrange".to_string())
                {
                    index = parse_bfrange(&tokens, index, &mut map);
                }
            }
            _ => index += 1,
        }
    }
    map
}

fn parse_bfrange(
    tokens: &[Token],
    index: usize,
    map: &mut HashMap<u16, char>,
) -> usize {
    let Some(Token::Hex(start)) = tokens.get(index) else {
        return index + 1;
    };
    let Some(Token::Hex(end)) = tokens.get(index + 1) else {
        return index + 1;
    };
    match tokens.get(index + 2) {
        Some(Token::Hex(target)) => {
            let start = hex_to_u16(start);
            let end = hex_to_u16(end);
            let base = utf16_units(target);
            for (offset, code) in (start..=end).enumerate() {
                if let Some(character) = base.last().and_then(|last| {
                    last.checked_add(offset as u16)
                        .and_then(|value| char::from_u32(value as u32))
                }) {
                    map.insert(code, character);
                }
            }
            index + 3
        }
        Some(Token::LBracket) => {
            let start = hex_to_u16(start);
            let mut offset = 0u16;
            let mut cursor = index + 3;
            while let Some(token) = tokens.get(cursor) {
                match token {
                    Token::Hex(target) => {
                        if let Some(character) = utf16_units(target)
                            .first()
                            .and_then(|value| char::from_u32(*value as u32))
                        {
                            map.insert(start.wrapping_add(offset), character);
                        }
                        offset = offset.wrapping_add(1);
                        cursor += 1;
                    }
                    Token::RBracket => return cursor + 1,
                    _ => cursor += 1,
                }
            }
            cursor
        }
        _ => index + 1,
    }
}

fn insert_cmap_entry(
    map: &mut HashMap<u16, char>,
    source: &[u8],
    target: &[u8],
) {
    let code = hex_to_u16(source);
    if let Some(character) = utf16_units(target)
        .first()
        .and_then(|value| char::from_u32(*value as u32))
    {
        map.insert(code, character);
    }
}

fn hex_to_u16(bytes: &[u8]) -> u16 {
    match bytes {
        [high, low, ..] => u16::from_be_bytes([*high, *low]),
        [single] => *single as u16,
        [] => 0,
    }
}

fn utf16_units(bytes: &[u8]) -> Vec<u16> {
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_be_bytes(*pair))
        .collect()
}

fn hex_decode(data: &[u8]) -> Vec<u8> {
    let mut digits = Vec::with_capacity(data.len() / 2);
    let mut high: Option<u8> = None;
    for byte in data {
        let value = match byte {
            b'0'..=b'9' => *byte - b'0',
            b'a'..=b'f' => *byte - b'a' + 10,
            b'A'..=b'F' => *byte - b'A' + 10,
            _ => continue,
        };
        match high {
            Some(first) => {
                digits.push(first << 4 | value);
                high = None;
            }
            None => high = Some(value),
        }
    }
    if let Some(first) = high {
        digits.push(first << 4);
    }
    digits
}

fn pdf_matrix(values: &[f64]) -> Matrix {
    Matrix::from_cols_arrays([
        [values[0], values[2], values[4]],
        [values[1], values[3], values[5]],
        [0.0, 0.0, 1.0],
    ])
}

fn name_of(
    document: &Document,
    dictionary: &Dictionary,
    key: &[u8],
) -> Option<Vec<u8>> {
    dictionary
        .get_deref(key, document)
        .ok()?
        .as_name()
        .ok()
        .map(|name| name.to_vec())
}

fn string_field(
    document: &Document,
    dictionary: &Dictionary,
    key: &[u8],
) -> Option<String> {
    let value = dictionary.get_deref(key, document).ok()?;
    let bytes = value.as_str().ok()?;
    let text = pdf_string(bytes);
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

fn clean_family(base_font: &str) -> String {
    let name = base_font.split(',').next().unwrap_or(base_font);
    let name = name.rsplit('+').next().unwrap_or(name);
    let lower = name.to_lowercase();
    if lower.contains("times") || lower.contains("serif") {
        return "serif".to_string();
    }
    if lower.contains("courier") || lower.contains("mono") {
        return "monospace".to_string();
    }
    if lower.contains("helvetica")
        || lower.contains("arial")
        || lower.contains("sans")
    {
        return "sans-serif".to_string();
    }
    for suffix in [
        "-Regular",
        "-Bold",
        "-Italic",
        "-BoldItalic",
        "-Oblique",
        "-BoldOblique",
    ] {
        if let Some(stripped) = name.strip_suffix(suffix) {
            return stripped.to_string();
        }
    }
    name.to_string()
}

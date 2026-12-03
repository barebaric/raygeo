//! PDF text extraction.
//!
//! Text in a PDF is a sequence of character codes painted with a font
//! resource. The reader maps each code to a glyph, takes the glyph get_outline
//! from the embedded font program (or the closest system font when the file
//! embeds none), and places it with the file's own text matrix, so the
//! result follows the producer's layout instead of being re-shaped.
//!
//! Simple fonts (TrueType, Type 1 and CFF) are resolved through their
//! encoding: the glyph name of a code selects the glyph of that name in the
//! font program, or failing that the glyph of the name's Unicode. Symbolic
//! TrueType fonts use the font's own character map instead. Type 0 fonts
//! with an Identity CMap and an embedded TrueType or CFF descendant use
//! their glyphs directly. ToUnicode CMaps are honoured where they are the
//! only way to identify a glyph.
//!
//! Type 3 fonts paint their glyphs by interpreting their `/CharProcs`
//! content streams. Type 1 font programs, vertical writing and non-Identity
//! CMaps are reported as unsupported.

use std::collections::HashMap;
use std::sync::Arc;

use lopdf::{Dictionary, Document, Object};
use skrifa::prelude::{FontRef, MetadataProvider};

use crate::geo::geometry::Geometry;
use crate::geo::matrix::Matrix;
use crate::geo::shape::text::{
    get_glyph_advance, get_glyph_for_char, get_glyph_for_code,
    get_glyph_outline, get_system_font_data,
};

use super::cff;
use super::content::{
    PdfIssue,
    PdfIssueCode::{FontNotEmbedded, FontUnsupported, TextUnsupported},
};
use super::encodings;
use super::encodings::glyph_names::GLYPH_UNICODE;
use super::encodings::EncodingTable;
use super::info::{decode_pdf_string, parse_matrix, parse_number};

/// Upper bound for a decoded font program or ToUnicode CMap.
const MAX_FONT_BYTES: usize = 64 * 1024 * 1024;

/// Upper bound for the entries read from a width array or a ToUnicode
/// CMap; character codes are 16-bit.
const MAX_ENTRIES: usize = 65_536;

/// Default width of a Type 0 font's glyphs when `/DW` is absent.
const DEFAULT_CID_WIDTH: f64 = 1000.0;

/// Font descriptor flag of fonts that use their own character map.
const SYMBOLIC_FLAG: i64 = 4;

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
        self.line_matrix = self.line_matrix * Matrix::from_translation(tx, ty);
        self.matrix = self.line_matrix;
    }

    /// Sets both matrices from a `Tm` operand.
    pub fn set_matrix(&mut self, values: &[f64]) {
        let matrix = Matrix::from_cols_arrays([
            [values[0], values[2], values[4]],
            [values[1], values[3], values[5]],
            [0.0, 0.0, 1.0],
        ]);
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

/// What painting one text operand used up.
#[derive(Debug, Default)]
pub(crate) struct TextCount {
    /// Commands added to the geometry.
    pub commands: usize,
    /// A code had no glyph in the embedded font, so a system font stood in
    /// or nothing was drawn.
    pub missing_glyphs: bool,
    /// The command limit cut the text short.
    pub truncated: bool,
}

/// Paints the outlines of one text-showing operand.
pub(crate) fn show_text(
    text: &mut TextObject,
    state: &TextState,
    ctm: &Matrix,
    bytes: &[u8],
    geometry: &mut Geometry,
    limit: usize,
) -> TextCount {
    let mut count = TextCount::default();
    let Some(font) = state.font.as_ref() else {
        return count;
    };
    if state.font_size <= 0.0 {
        return count;
    }
    let render = Matrix::from_cols_arrays([
        [state.horizontal_scale, 0.0, 0.0],
        [0.0, 1.0, state.rise],
        [0.0, 0.0, 1.0],
    ]);

    for code in font.get_codes(bytes) {
        if count.commands >= limit {
            count.truncated = true;
            break;
        }
        if !matches!(state.render_mode, 3 | 7) {
            let placement = (ctm * text.matrix * render).to_4x4();
            let get_outline = match font.glyph_for(code) {
                Glyph::Embedded(glyph) => {
                    font.get_outline(&font.source, glyph, state.font_size)
                }
                Glyph::System(glyph) => {
                    if font.source.is_some() {
                        count.missing_glyphs = true;
                    }
                    font.get_outline(&font.system, glyph, state.font_size)
                }
                Glyph::None => {
                    if font.source.is_some() {
                        count.missing_glyphs = true;
                    }
                    None
                }
            };
            if let Some(mut get_outline) = get_outline {
                get_outline.transform(&placement);
                count.commands += get_outline.len();
                geometry.extend(&get_outline);
            }
        }

        let mut advance = font.width_for(code) / 1000.0 * state.font_size
            + state.char_spacing;
        if font.word_spacing_applies(code) {
            advance += state.word_spacing;
        }
        advance *= state.horizontal_scale;
        text.matrix = text.matrix * Matrix::from_translation(advance, 0.0);
    }
    count
}

/// Where the glyph of a character code comes from.
enum Glyph {
    Embedded(u16),
    System(u16),
    None,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FontKind {
    Simple,
    Type0,
}

/// A font program the reader can take outlines from.
#[derive(Clone)]
struct FontSource {
    data: Arc<Vec<u8>>,
    index: u32,
    /// The program's glyph names with their identifiers.
    names: Option<Arc<HashMap<String, u16>>>,
}

impl FontSource {
    /// Wraps a font program, or returns `None` if it cannot be read.
    fn new(data: Vec<u8>, index: u32) -> Option<Self> {
        let font = FontRef::from_index(&data, index).ok()?;
        let mut names = HashMap::new();
        for (glyph_id, name) in font.glyph_names().iter() {
            if name.is_synthesized() {
                continue;
            }
            if let Ok(glyph_id) = u16::try_from(glyph_id.to_u32()) {
                names.insert(name.to_string(), glyph_id);
            }
        }
        let names = (!names.is_empty()).then(|| Arc::new(names));
        Some(FontSource {
            data: Arc::new(data),
            index,
            names,
        })
    }

    fn glyph(&self, character: char) -> Option<u16> {
        get_glyph_for_char(&self.data, self.index, character)
    }

    fn glyph_named(&self, name: &str) -> Option<u16> {
        self.names.as_ref()?.get(name).copied()
    }

    fn get_outline(&self, glyph: u16, size_pt: f64) -> Option<Geometry> {
        get_glyph_outline(&self.data, self.index, glyph, size_pt)
    }

    fn advance(&self, glyph: u16) -> Option<f64> {
        get_glyph_advance(&self.data, self.index, glyph)
    }
}

/// The glyph procedures and coordinate mapping of a Type 3 font.
pub(crate) struct Type3Font {
    /// Transforms glyph space into 1-unit text space (`/FontMatrix`).
    pub matrix: Matrix,
    /// Glyph procedures keyed by glyph name (`/CharProcs`).
    pub char_procs: HashMap<String, Object>,
    /// Optional font-level `/Resources` dictionary.
    pub resources: Option<Dictionary>,
}

/// One font resource, ready to turn character codes into outlines.
pub(crate) struct PdfFont {
    /// The font's `/BaseFont` name, for issue reports.
    pub name: String,
    kind: FontKind,
    /// The embedded program, if any.
    source: Option<FontSource>,
    /// The closest system font.
    system: Option<FontSource>,
    /// Type 3 glyph procedures and matrix, if this is a Type 3 font.
    pub type3: Option<Type3Font>,
    to_unicode: HashMap<u16, String>,
    widths: HashMap<u16, f64>,
    /// Width of Type 0 glyphs that `/W` does not list.
    default_width: f64,
    encoding: Option<Encoding>,
    /// Type 0 only: the CID-to-GID map of the descendant.
    cid_to_gid: Option<HashMap<u16, u16>>,
}

impl PdfFont {
    pub(crate) fn glyph_name_for(&self, code: u16) -> Option<&str> {
        self.encoding.as_ref()?.get_glyph_name(code)
    }

    pub(crate) fn raw_width_for(&self, code: u16) -> f64 {
        self.widths.get(&code).copied().unwrap_or(0.0)
    }

    fn get_codes(&self, bytes: &[u8]) -> Vec<u16> {
        match self.kind {
            FontKind::Simple => {
                bytes.iter().map(|byte| u16::from(*byte)).collect()
            }
            FontKind::Type0 => bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| u16::from_be_bytes(*pair))
                .collect(),
        }
    }

    fn word_spacing_applies(&self, code: u16) -> bool {
        self.kind == FontKind::Simple && code == 32
    }

    /// The Unicode of a simple font's character code.
    fn unicode_for(&self, code: u16) -> Option<char> {
        if let Some(text) = self.to_unicode.get(&code) {
            return text.chars().next();
        }
        self.encoding.as_ref()?.unicode_for(code)
    }

    fn glyph_for(&self, code: u16) -> Glyph {
        match self.kind {
            FontKind::Simple => self.resolve_simple_glyph(code),
            FontKind::Type0 => self.resolve_type0_glyph(code),
        }
    }

    fn resolve_simple_glyph(&self, code: u16) -> Glyph {
        let Some(source) = &self.source else {
            return self.resolve_system_glyph(code);
        };
        if self.encoding.is_none() {
            if let Some(glyph) =
                get_glyph_for_code(&source.data, source.index, code)
            {
                return Glyph::Embedded(glyph);
            }
        } else if let Some(glyph) = self
            .encoding
            .as_ref()
            .and_then(|encoding| encoding.get_glyph_name(code))
            .and_then(|name| source.glyph_named(name))
        {
            return Glyph::Embedded(glyph);
        }
        let embedded = self
            .unicode_for(code)
            .and_then(|character| source.glyph(character));
        embedded
            .map_or_else(|| self.resolve_system_glyph(code), Glyph::Embedded)
    }

    fn resolve_system_glyph(&self, code: u16) -> Glyph {
        let Some(character) = self.unicode_for(code) else {
            return Glyph::None;
        };
        match self
            .system
            .as_ref()
            .and_then(|source| source.glyph(character))
        {
            Some(glyph) => Glyph::System(glyph),
            None => Glyph::None,
        }
    }

    fn resolve_type0_glyph(&self, code: u16) -> Glyph {
        if self.source.is_none() {
            return self.resolve_system_glyph(code);
        }
        match &self.cid_to_gid {
            Some(map) => map.get(&code).copied(),
            None => Some(code),
        }
        .map_or_else(|| self.resolve_system_glyph(code), Glyph::Embedded)
    }

    fn get_outline(
        &self,
        source: &Option<FontSource>,
        glyph: u16,
        size_pt: f64,
    ) -> Option<Geometry> {
        source.as_ref()?.get_outline(glyph, size_pt)
    }

    fn width_for(&self, code: u16) -> f64 {
        if let Some(width) = self.widths.get(&code) {
            return *width;
        }
        if self.kind == FontKind::Type0 {
            return self.default_width;
        }
        let glyph = match self.glyph_for(code) {
            Glyph::Embedded(glyph) => {
                self.source.as_ref().and_then(|s| s.advance(glyph))
            }
            Glyph::System(glyph) => {
                self.system.as_ref().and_then(|s| s.advance(glyph))
            }
            Glyph::None => None,
        };
        glyph
            .filter(|advance| *advance > 0.0)
            .map_or(self.default_width, |advance| advance * 1000.0)
    }
}

/// The encoding of a simple font: glyph names per character code.
struct Encoding {
    base: &'static EncodingTable,
    differences: HashMap<u16, String>,
}

impl Encoding {
    fn get_glyph_name(&self, code: u16) -> Option<&str> {
        if let Some(name) = self.differences.get(&code) {
            return Some(name);
        }
        let code = u8::try_from(code).ok()?;
        self.base[usize::from(code)]
    }

    fn unicode_for(&self, code: u16) -> Option<char> {
        resolve_glyph_unicode(self.get_glyph_name(code)?)
    }
}

/// The Unicode of a glyph name.
///
/// Single-character names are that character, `uniXXXX` and `uXXXX` names
/// state their code point, and the rest are looked up in the Adobe Glyph
/// List.
fn resolve_glyph_unicode(name: &str) -> Option<char> {
    let mut characters = name.chars();
    if let (Some(single), None) = (characters.next(), characters.next()) {
        return Some(single);
    }
    if let Some(character) = name
        .strip_prefix("uni")
        .or_else(|| name.strip_prefix('u'))
        .filter(|digits| {
            (4..=6).contains(&digits.len())
                && digits.bytes().all(|byte| byte.is_ascii_hexdigit())
        })
        .and_then(|digits| u32::from_str_radix(digits, 16).ok())
        .and_then(char::from_u32)
    {
        return Some(character);
    }
    let found = GLYPH_UNICODE
        .binary_search_by(|(candidate, _)| {
            candidate.as_bytes().cmp(name.as_bytes())
        })
        .ok()?;
    char::from_u32(u32::from(GLYPH_UNICODE[found].1))
}

/// Resolves a font resource and loads what is needed to draw its glyphs.
///
/// A font that cannot be used is returned without programs, with the
/// reasons in `issues`, rather than as an error.
pub(crate) fn load_font(
    document: &Document,
    resources: Option<&Dictionary>,
    name: &[u8],
) -> (PdfFont, Vec<PdfIssue>) {
    let name_text = String::from_utf8_lossy(name).into_owned();
    let unsupported = |detail: String| {
        (
            PdfFont::empty(),
            vec![PdfIssue::with_detail(TextUnsupported, detail)],
        )
    };
    let Some(resources) = resources else {
        return unsupported("text has no resource dictionary".to_string());
    };
    let Ok(Object::Dictionary(fonts)) = resources.get_deref(b"Font", document)
    else {
        return unsupported("font resources are missing".to_string());
    };
    let Ok(object) = fonts.get_deref(name, document) else {
        return unsupported(format!(
            "font /{name_text} is not in the resource dictionary"
        ));
    };
    let Object::Dictionary(dictionary) = object else {
        return unsupported("font resource is not a dictionary".to_string());
    };
    let subtype =
        get_name(document, dictionary, b"Subtype").unwrap_or_default();
    match subtype.as_slice() {
        b"Type0" => load_type0(document, dictionary),
        b"TrueType" => load_simple(document, dictionary, true),
        b"Type1" | b"MMType1" => load_simple(document, dictionary, false),
        b"Type3" => load_type3(document, dictionary),
        other => {
            let other = String::from_utf8_lossy(other).into_owned();
            unsupported(format!("font subtype /{other} is not supported"))
        }
    }
}

fn load_simple(
    document: &Document,
    dictionary: &Dictionary,
    is_truetype: bool,
) -> (PdfFont, Vec<PdfIssue>) {
    let mut issues = Vec::new();
    let base_font = get_name(document, dictionary, b"BaseFont")
        .map(|name| String::from_utf8_lossy(&name).into_owned())
        .unwrap_or_default();
    let descriptor = read_descriptor(document, dictionary);
    let flags = descriptor
        .and_then(|descriptor| descriptor.get_deref(b"Flags", document).ok())
        .and_then(|object| object.as_i64().ok())
        .unwrap_or(0);
    let source =
        read_embedded_source(document, descriptor, &base_font, &mut issues);
    if source.is_none() {
        issues.push(PdfIssue::with_detail(FontNotEmbedded, base_font.clone()));
    }
    let system = resolve_system_source(document, descriptor, &base_font);
    let missing_width = descriptor
        .and_then(|descriptor| {
            read_dictionary_number(document, descriptor, b"MissingWidth")
        })
        .unwrap_or(0.0);

    let encoding_name = get_name(document, dictionary, b"Encoding");
    let built_in = base_font
        .rsplit('+')
        .next()
        .and_then(|font| font.split(',').next())
        .is_some_and(|font| font == "Symbol" || font == "ZapfDingbats");
    let symbolic = flags & SYMBOLIC_FLAG != 0
        && encoding_name
            .as_deref()
            .is_none_or(|name| name == b"MacRomanEncoding");
    let encoding = if symbolic {
        None
    } else {
        let default = if built_in && base_font.contains("Symbol") {
            get_base_encoding(b"SymbolEncoding")
        } else if built_in {
            get_base_encoding(b"ZapfDingbatsEncoding")
        } else if is_truetype {
            &encodings::win_ansi::WIN_ANSI_ENCODING
        } else {
            &encodings::standard::STANDARD_ENCODING
        };
        Some(build_simple_encoding(document, dictionary, default))
    };

    let font = PdfFont {
        name: base_font,
        kind: FontKind::Simple,
        source,
        system,
        type3: None,
        to_unicode: read_to_unicode_map(document, dictionary),
        widths: read_simple_widths(document, dictionary),
        default_width: missing_width,
        encoding,
        cid_to_gid: None,
    };
    (font, issues)
}

fn load_type3(
    document: &Document,
    dictionary: &Dictionary,
) -> (PdfFont, Vec<PdfIssue>) {
    let name = get_name(document, dictionary, b"Name")
        .map(|name| String::from_utf8_lossy(&name).into_owned())
        .unwrap_or_default();
    let matrix = dictionary
        .get_deref(b"FontMatrix", document)
        .ok()
        .and_then(|object| match object {
            Object::Array(items) if items.len() == 6 => {
                let values: Option<Vec<f64>> = items
                    .iter()
                    .map(|item| parse_finite_number(document, item))
                    .collect();
                values.map(|values| parse_matrix(&values))
            }
            _ => None,
        })
        .unwrap_or_else(|| parse_matrix(&[0.001, 0.0, 0.0, 0.001, 0.0, 0.0]));
    let mut char_procs = HashMap::new();
    if let Ok(Object::Dictionary(procs)) =
        dictionary.get_deref(b"CharProcs", document)
    {
        for (glyph_name, value) in procs.iter().take(MAX_ENTRIES) {
            char_procs.insert(
                String::from_utf8_lossy(glyph_name).into_owned(),
                value.clone(),
            );
        }
    }
    let resources = match dictionary.get_deref(b"Resources", document) {
        Ok(Object::Dictionary(resources)) => Some(resources.clone()),
        _ => None,
    };
    let encoding = Some(build_simple_encoding(
        document,
        dictionary,
        &encodings::standard::STANDARD_ENCODING,
    ));
    let font = PdfFont {
        name,
        kind: FontKind::Simple,
        source: None,
        system: None,
        type3: Some(Type3Font {
            matrix,
            char_procs,
            resources,
        }),
        to_unicode: read_to_unicode_map(document, dictionary),
        widths: read_simple_widths(document, dictionary),
        default_width: 0.0,
        encoding,
        cid_to_gid: None,
    };
    (font, Vec::new())
}

fn load_type0(
    document: &Document,
    dictionary: &Dictionary,
) -> (PdfFont, Vec<PdfIssue>) {
    let mut issues = Vec::new();
    let encoding =
        get_name(document, dictionary, b"Encoding").unwrap_or_default();
    let encoding_name = String::from_utf8_lossy(&encoding).into_owned();
    if !encoding_name.starts_with("Identity-") {
        return (
            PdfFont::empty(),
            vec![PdfIssue::with_detail(
                TextUnsupported,
                format!(
                    "Type0 font encoding /{encoding_name} is not supported"
                ),
            )],
        );
    }
    let unsupported = |detail: &str| {
        (
            PdfFont::empty(),
            vec![PdfIssue::with_detail(TextUnsupported, detail.to_string())],
        )
    };
    let Some(descendant) = dictionary
        .get_deref(b"DescendantFonts", document)
        .ok()
        .and_then(|object| match object {
            Object::Array(descendants) => descendants.first(),
            _ => None,
        })
        .and_then(|object| document.dereference(object).ok())
        .map(|(_, object)| object)
    else {
        return unsupported("Type0 font has no descendant font");
    };
    let Object::Dictionary(descendant) = descendant else {
        return unsupported("Type0 font has no descendant font");
    };
    if encoding_name.ends_with("-V") {
        issues.push(PdfIssue::with_detail(
            TextUnsupported,
            "vertical text is not supported",
        ));
    }

    let base_font = get_name(document, descendant, b"BaseFont")
        .or_else(|| get_name(document, dictionary, b"BaseFont"))
        .map(|name| String::from_utf8_lossy(&name).into_owned())
        .unwrap_or_default();
    let descriptor = read_descriptor(document, descendant);
    let source =
        read_embedded_source(document, descriptor, &base_font, &mut issues);
    if source.is_none() {
        issues.push(PdfIssue::with_detail(FontNotEmbedded, base_font.clone()));
    }
    let system = resolve_system_source(document, descriptor, &base_font);

    let font = PdfFont {
        name: base_font,
        kind: FontKind::Type0,
        source,
        system,
        type3: None,
        to_unicode: read_to_unicode_map(document, dictionary),
        widths: read_cid_widths(document, descendant),
        default_width: dictionary
            .get_deref(b"DW", document)
            .ok()
            .and_then(|object| parse_number(document, object))
            .unwrap_or(DEFAULT_CID_WIDTH),
        encoding: None,
        cid_to_gid: read_cid_to_gid_map(document, descendant),
    };
    (font, issues)
}

impl PdfFont {
    fn empty() -> Self {
        PdfFont {
            name: String::new(),
            kind: FontKind::Simple,
            source: None,
            system: None,
            type3: None,
            to_unicode: HashMap::new(),
            widths: HashMap::new(),
            default_width: 0.0,
            encoding: None,
            cid_to_gid: None,
        }
    }
}

fn get_name(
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

fn read_dictionary_number(
    document: &Document,
    dictionary: &Dictionary,
    key: &[u8],
) -> Option<f64> {
    parse_number(document, dictionary.get_deref(key, document).ok()?)
}

/// The object's number, if it is a finite one.
fn parse_finite_number(document: &Document, object: &Object) -> Option<f64> {
    parse_number(document, object).filter(|value| value.is_finite())
}

fn read_descriptor<'a>(
    document: &'a Document,
    dictionary: &'a Dictionary,
) -> Option<&'a Dictionary> {
    match dictionary.get_deref(b"FontDescriptor", document) {
        Ok(Object::Dictionary(descriptor)) => Some(descriptor),
        _ => None,
    }
}

/// The embedded font program of a font.
fn read_embedded_source(
    document: &Document,
    descriptor: Option<&Dictionary>,
    base_font: &str,
    issues: &mut Vec<PdfIssue>,
) -> Option<FontSource> {
    let descriptor = descriptor?;
    for key in [b"FontFile2".as_slice(), b"FontFile3", b"FontFile"] {
        let Ok(Object::Stream(stream)) = descriptor.get_deref(key, document)
        else {
            continue;
        };
        if key == b"FontFile" {
            issues.push(PdfIssue::with_detail(
                FontUnsupported,
                format!("{base_font} (Type 1 font program)"),
            ));
            continue;
        }
        let subtype =
            get_name(document, &stream.dict, b"Subtype").unwrap_or_default();
        let program =
            match stream.decompressed_content_with_limit(MAX_FONT_BYTES) {
                Ok(program) => program,
                Err(_) => {
                    issues.push(PdfIssue::with_detail(
                        FontUnsupported,
                        base_font.to_string(),
                    ));
                    continue;
                }
            };
        let bare_cff = key == b"FontFile3"
            && (matches!(subtype.as_slice(), b"Type1C" | b"CIDFontType0C")
                || cff::is_bare_cff(&program));
        let program = if bare_cff {
            match cff::wrap_cff(&program) {
                Some(wrapped) => wrapped,
                None => {
                    issues.push(PdfIssue::with_detail(
                        FontUnsupported,
                        base_font.to_string(),
                    ));
                    continue;
                }
            }
        } else {
            program
        };
        match FontSource::new(program, 0) {
            Some(source) => return Some(source),
            None => issues.push(PdfIssue::with_detail(
                FontUnsupported,
                base_font.to_string(),
            )),
        }
    }
    None
}

/// The system font that stands in for a font.
fn resolve_system_source(
    document: &Document,
    descriptor: Option<&Dictionary>,
    base_font: &str,
) -> Option<FontSource> {
    let family = descriptor
        .and_then(|descriptor| {
            read_string_field(document, descriptor, b"FontFamily")
        })
        .unwrap_or_else(|| clean_family(base_font));
    let lower = base_font.to_lowercase();
    let bold = lower.contains("bold");
    let italic = lower.contains("italic") || lower.contains("oblique");
    let (data, index) = get_system_font_data(&family, bold, italic)?;
    FontSource::new(data, index)
}

fn read_string_field(
    document: &Document,
    dictionary: &Dictionary,
    key: &[u8],
) -> Option<String> {
    let bytes = dictionary.get_deref(key, document).ok()?.as_str().ok()?;
    let text = decode_pdf_string(bytes);
    (!text.is_empty()).then_some(text)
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

fn get_base_encoding(name: &[u8]) -> &'static EncodingTable {
    match name {
        b"MacRomanEncoding" => &encodings::mac_roman::MAC_ROMAN_ENCODING,
        b"WinAnsiEncoding" => &encodings::win_ansi::WIN_ANSI_ENCODING,
        b"SymbolEncoding" => &encodings::symbol::SYMBOL_ENCODING,
        b"ZapfDingbatsEncoding" => {
            &encodings::zapf_dingbats::ZAPF_DINGBATS_ENCODING
        }
        b"MacExpertEncoding" => &encodings::mac_expert::MAC_EXPERT_ENCODING,
        _ => &encodings::standard::STANDARD_ENCODING,
    }
}

fn build_simple_encoding(
    document: &Document,
    dictionary: &Dictionary,
    default: &'static EncodingTable,
) -> Encoding {
    let empty = Encoding {
        base: default,
        differences: HashMap::new(),
    };
    let Some(object) = dictionary.get_deref(b"Encoding", document).ok() else {
        return empty;
    };
    match object {
        Object::Name(name) => Encoding {
            base: get_base_encoding(name),
            differences: HashMap::new(),
        },
        Object::Dictionary(encoding) => Encoding {
            base: get_name(document, encoding, b"BaseEncoding")
                .map(|name| get_base_encoding(&name))
                .unwrap_or(default),
            differences: read_differences(document, encoding),
        },
        _ => empty,
    }
}

/// The `/Differences` array of an encoding: glyph names by character code.
fn read_differences(
    document: &Document,
    encoding: &Dictionary,
) -> HashMap<u16, String> {
    let mut differences = HashMap::new();
    let Ok(Object::Array(items)) = encoding.get_deref(b"Differences", document)
    else {
        return differences;
    };
    let mut code = 0u16;
    for item in items {
        match parse_number(document, item) {
            Some(number) => code = number.rem_euclid(256.0) as u16,
            None => {
                if let Ok(name) = item.as_name() {
                    if differences.len() < MAX_ENTRIES {
                        differences.insert(
                            code,
                            String::from_utf8_lossy(name).into_owned(),
                        );
                    }
                }
                code = code.wrapping_add(1);
            }
        }
    }
    differences
}

fn read_simple_widths(
    document: &Document,
    dictionary: &Dictionary,
) -> HashMap<u16, f64> {
    let first = read_dictionary_number(document, dictionary, b"FirstChar")
        .map(|first| first.rem_euclid(256.0) as u16)
        .unwrap_or(0);
    let mut widths = HashMap::new();
    if let Ok(Object::Array(values)) = dictionary.get_deref(b"Widths", document)
    {
        for (index, value) in values.iter().enumerate().take(MAX_ENTRIES) {
            if let Some(width) = parse_finite_number(document, value) {
                widths.insert(first.wrapping_add(index as u16), width);
            }
        }
    }
    widths
}

/// The `/W` array of a CID font: glyph widths by CID.
fn read_cid_widths(
    document: &Document,
    dictionary: &Dictionary,
) -> HashMap<u16, f64> {
    let mut widths = HashMap::new();
    let Ok(Object::Array(items)) = dictionary.get_deref(b"W", document) else {
        return widths;
    };
    let mut index = 0;
    while index < items.len() {
        let Some(first) = parse_number(document, &items[index]) else {
            break;
        };
        let Some(item) = items.get(index + 1) else {
            break;
        };
        match item {
            Object::Array(values) => {
                for (offset, value) in
                    values.iter().enumerate().take(MAX_ENTRIES)
                {
                    if let Some(width) = parse_finite_number(document, value) {
                        widths.insert(clamp_cid(first + offset as f64), width);
                    }
                }
                index += 2;
            }
            _ => {
                let Some(last) =
                    parse_number(document, item).filter(|last| *last >= first)
                else {
                    break;
                };
                let Some(width) = items
                    .get(index + 2)
                    .and_then(|item| parse_number(document, item))
                else {
                    break;
                };
                if width.is_finite() {
                    for code in clamp_cid(first)..=clamp_cid(last) {
                        if widths.len() >= MAX_ENTRIES {
                            break;
                        }
                        widths.insert(code, width);
                    }
                }
                index += 3;
            }
        }
    }
    widths
}

/// A CID limited to the range of character codes.
fn clamp_cid(value: f64) -> u16 {
    value.clamp(0.0, f64::from(u16::MAX)) as u16
}

/// The `/CIDToGIDMap` stream of a CID font, if it has one.
fn read_cid_to_gid_map(
    document: &Document,
    dictionary: &Dictionary,
) -> Option<HashMap<u16, u16>> {
    let Object::Stream(stream) =
        dictionary.get_deref(b"CIDToGIDMap", document).ok()?
    else {
        return None;
    };
    let data = stream
        .decompressed_content_with_limit(MAX_FONT_BYTES)
        .ok()?;
    let mut map = HashMap::new();
    for (cid, pair) in
        data.as_chunks::<2>().0.iter().take(MAX_ENTRIES).enumerate()
    {
        map.insert(cid as u16, u16::from_be_bytes(*pair));
    }
    Some(map)
}

fn read_to_unicode_map(
    document: &Document,
    dictionary: &Dictionary,
) -> HashMap<u16, String> {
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
        match data[index] {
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
            b'<' | b'>' => index += 1,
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
            byte if byte.is_ascii_whitespace() => index += 1,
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
                tokens.push(match word.parse::<i64>() {
                    Ok(number) => Token::Number(number),
                    Err(_) => Token::Word(word),
                });
            }
        }
    }
    tokens
}

/// The code-to-Unicode entries of a ToUnicode CMap.
fn parse_cmap(data: &[u8]) -> HashMap<u16, String> {
    let tokens = tokenize(data);
    let mut map = HashMap::new();
    let mut index = 0;
    while index < tokens.len() && map.len() < MAX_ENTRIES {
        if is_word(&tokens, index, "beginbfchar") {
            index += 1;
            while index + 1 < tokens.len()
                && !is_word(&tokens, index, "endbfchar")
            {
                if let (Token::Hex(source), Token::Hex(target)) =
                    (&tokens[index], &tokens[index + 1])
                {
                    let code = hex_to_u16(source);
                    let text = String::from_utf16_lossy(&utf16_units(target));
                    map.insert(code, text);
                }
                index += 2;
            }
        } else if is_word(&tokens, index, "beginbfrange") {
            index += 1;
            while index < tokens.len() && !is_word(&tokens, index, "endbfrange")
            {
                let next = parse_bfrange(&tokens, index, &mut map);
                if next <= index {
                    break;
                }
                index = next;
            }
        } else {
            index += 1;
        }
    }
    map
}

fn is_word(tokens: &[Token], index: usize, word: &str) -> bool {
    matches!(&tokens[index], Token::Word(found) if found == word)
}

fn parse_bfrange(
    tokens: &[Token],
    index: usize,
    map: &mut HashMap<u16, String>,
) -> usize {
    let Some(end) = tokens.get(index + 1) else {
        return index + 1;
    };
    let (Token::Hex(start), Token::Hex(end)) = (&tokens[index], end) else {
        return index + 1;
    };
    let start = hex_to_u16(start);
    let end = hex_to_u16(end).max(start);
    let Some(target) = tokens.get(index + 2) else {
        return index + 2;
    };
    match target {
        Token::Hex(target) => {
            let mut units = utf16_units(target);
            for code in start..=end {
                if map.len() >= MAX_ENTRIES {
                    break;
                }
                map.insert(code, String::from_utf16_lossy(&units));
                if let Some(last) = units.last_mut() {
                    *last = last.wrapping_add(1);
                }
            }
            index + 3
        }
        Token::LBracket => {
            let mut code = start;
            let mut cursor = index + 3;
            while let Some(token) = tokens.get(cursor) {
                if token == &Token::RBracket {
                    break;
                }
                if let Token::Hex(target) = token {
                    if map.len() < MAX_ENTRIES {
                        let text =
                            String::from_utf16_lossy(&utf16_units(target));
                        map.insert(code, text);
                    }
                    code = code.wrapping_add(1);
                }
                cursor += 1;
            }
            cursor + 1
        }
        _ => index + 3,
    }
}

fn hex_to_u16(bytes: &[u8]) -> u16 {
    match bytes {
        [high, low, ..] => u16::from_be_bytes([*high, *low]),
        [single] => u16::from(*single),
        _ => 0,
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
            b'0'..=b'9' => byte - b'0',
            b'a'..=b'f' => byte - b'a' + 10,
            b'A'..=b'F' => byte - b'A' + 10,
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

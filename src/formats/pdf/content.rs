//! Page content-stream interpretation and path extraction.

use std::collections::HashMap;
use std::sync::Arc;

use lopdf::content::Content;
use lopdf::{Dictionary, Document, Object, ObjectId, Stream};

use crate::error::{RaygeoError, RaygeoResult};
use crate::geo::geometry::Geometry;
use crate::geo::matrix::Matrix;
use crate::geo::types::Rect;

use super::clip::clip_to_rect;
use super::dash::{self, Dash, PathCommand, SubPath};
use super::info::{
    check_encrypted, get_page_box, get_page_resources, load, parse_matrix,
    parse_number, resolve_layer_for_property,
};
use super::stream;
use super::text::{
    adjust_position, load_font, show_text, PdfFont, TextObject, TextState,
};

/// Upper bound for a decoded page or form content stream.
const MAX_CONTENT_BYTES: usize = 64 * 1024 * 1024;

/// Upper bound for the operators of one content stream, which decoding
/// holds in memory all at once.
const MAX_OPERATORS: usize = 4_000_000;

/// Upper bound for the commands one page may produce, including the pieces
/// that dash expansion creates.
const MAX_COMMANDS: usize = 4_000_000;

/// Maximum nesting depth of form XObjects.
const MAX_FORM_DEPTH: usize = 32;

/// Maximum number of graphics states saved with `q` at the same time.
const MAX_SAVED_STATES: usize = 256;

/// Reads the painted path geometry of one page.
pub fn read_page_geometry(
    data: &[u8],
    page_index: usize,
) -> RaygeoResult<PdfPage> {
    read_page(data, page_index, PageStructure::None).map(|read| read.output)
}

/// How much of a page's form placement a read reports alongside the
/// geometry.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PageStructure {
    /// None at all: every form is merged into the layers.
    None,
    /// One entry per form XObject the page paints, nested as in the
    /// content streams, each with the geometry the form draws itself.
    Forms,
}

/// What a read resolved a page to.
pub struct PageRead {
    /// The same result [`read_page_geometry`] returns, with every form
    /// merged into the layers.
    pub output: PdfPage,
    /// One entry per form XObject the page paints, in painting order,
    /// nested as in the content streams. Empty when the caller did not
    /// ask for the structure.
    pub forms: Vec<PdfFormNode>,
    /// The geometry the page draws outside every form, by layer, in
    /// painting order. What the forms draw is reported in `forms`
    /// instead, so the two together cover the page without overlap.
    pub own_layers: Vec<(Option<String>, Geometry)>,
}

/// One form XObject a page paints, with the structure it contains.
#[derive(Clone, Debug)]
pub struct PdfFormNode {
    /// The name the form is known by in its resource dictionary.
    pub name: String,
    /// The transform placing the form in page coordinates, composed
    /// with the forms that paint it.
    pub transform: Matrix,
    /// The geometry the form draws itself, by optional-content layer,
    /// in painting order. What the forms it paints draw is reported in
    /// `children` instead, so nothing is reported twice.
    ///
    /// A form that is painted recursively, nested too deeply or cannot
    /// be decoded has no layers and no children. The entry is still
    /// reported, with the reason in the page's issues.
    pub layers: Vec<(Option<String>, Geometry)>,
    /// The forms the form paints, in painting order.
    pub children: Vec<PdfFormNode>,
}

/// Reads the painted path geometry of one page, keeping the placement
/// of the forms it paints.
pub fn read_page_geometry_with_forms(
    data: &[u8],
    page_index: usize,
) -> RaygeoResult<PageRead> {
    read_page(data, page_index, PageStructure::Forms)
}

fn read_page(
    data: &[u8],
    page_index: usize,
    structure: PageStructure,
) -> RaygeoResult<PageRead> {
    let document = load(data)?;
    check_encrypted(&document)?;

    let pages: Vec<ObjectId> = document.get_pages().into_values().collect();
    let page_id = *pages.get(page_index).ok_or_else(|| {
        RaygeoError::PdfParseError(format!("page {page_index} does not exist"))
    })?;
    let page_box = get_page_box(&document, page_id);

    let content = document
        .get_page_content_with_limit(page_id, MAX_CONTENT_BYTES)
        .map_err(|error| RaygeoError::PdfParseError(error.to_string()))?;
    let resources = get_page_resources(&document, page_id);
    let state = GState {
        ctm: page_box.transform(),
        ..GState::default()
    };

    let mut sink = PageSink {
        keeps_structure: structure == PageStructure::Forms,
        ..PageSink::default()
    };
    if page_box.defaulted {
        sink.issue(PdfIssue::new(PdfIssueCode::PageBoxDefaulted));
    }
    let mut interpreter = Interpreter {
        document: &document,
        fonts: HashMap::new(),
        char_procs: HashMap::new(),
        forms: Vec::new(),
        type3_depth: 0,
        structure,
    };
    interpreter.run(&content, resources, &state, &mut Vec::new(), &mut sink);

    sink.finish();

    let (width, height) = page_box.size();
    let page_rect = Rect::new(0.0, 0.0, width, height);
    let clip = |(name, geometry): (Option<String>, Geometry)| {
        (name, clip_to_rect(&geometry, page_rect))
    };
    let layers = sink.layers.into_iter().map(clip).collect();
    let forms = sink
        .forms
        .into_iter()
        .map(|node| clip_node(node, &clip))
        .collect();
    let own_layers = sink.own_layers.into_iter().map(clip).collect();
    Ok(PageRead {
        output: PdfPage {
            width_pt: width,
            height_pt: height,
            layers,
            issues: sink.issues,
        },
        forms,
        own_layers,
    })
}

/// The same node, with every geometry clipped to the page.
fn clip_node(
    node: PdfFormNode,
    clip: &impl Fn((Option<String>, Geometry)) -> (Option<String>, Geometry),
) -> PdfFormNode {
    PdfFormNode {
        name: node.name,
        transform: node.transform,
        layers: node.layers.into_iter().map(clip).collect(),
        children: node
            .children
            .into_iter()
            .map(|child| clip_node(child, clip))
            .collect(),
    }
}

/// What `node` paints on `layer`, its own drawing and every form it
/// paints, clipped to the page. `layer` is `None` for the content
/// outside any optional-content group.
///
/// A form is placed as a unit, so a caller that turns each top-level
/// form into one unit takes this for every top-level form: the results
/// cover the page without overlap.
pub fn content_on_layer(
    node: &PdfFormNode,
    layer: Option<&str>,
    page_rect: Rect,
) -> Geometry {
    let mut own = Geometry::new();
    for (name, geometry) in &node.layers {
        if name.as_deref() == layer {
            own.extend(geometry);
        }
    }
    for child in &node.children {
        own.extend(&content_on_layer(child, layer, page_rect));
    }
    clip_to_rect(&own, page_rect)
}

/// The geometry one PDF page paints.
#[derive(Clone, Debug)]
pub struct PdfPage {
    /// Page width in PDF points, as displayed.
    pub width_pt: f64,
    /// Page height in PDF points, as displayed.
    pub height_pt: f64,
    /// One geometry per optional-content layer, in painting order.
    pub layers: Vec<(Option<String>, Geometry)>,
    /// Content the reader skipped or approximated.
    pub issues: Vec<PdfIssue>,
}

/// What a [`PdfIssue`] is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PdfIssueCode {
    /// The content stream contained unreadable tokens, which were skipped.
    ContentDamaged,
    /// The page exceeded the reader's limits; part of it was not read.
    PageTooComplex,
    /// A form XObject invokes itself and was skipped.
    FormRecursion,
    /// The graphics state is nested deeper than the reader follows.
    GraphicsStateDepth,
    /// Dotted lines, i.e. dashes of zero length, are not returned.
    DottedLines,
    /// Images are not returned.
    InlineImages,
    /// The page has no usable MediaBox; a default size was assumed.
    PageBoxDefaulted,
    /// A font is not embedded; a system font was used.
    FontNotEmbedded,
    /// A font program could not be read; a system font was used.
    FontUnsupported,
    /// Text could not be read at all.
    TextUnsupported,
    /// Glyphs of an embedded font could not be found; a system font was
    /// used for them.
    GlyphMissing,
}

impl PdfIssueCode {
    /// A stable, lower-case identifier for embedding applications that
    /// translate issues themselves.
    pub fn as_str(self) -> &'static str {
        match self {
            PdfIssueCode::ContentDamaged => "content_damaged",
            PdfIssueCode::PageTooComplex => "page_too_complex",
            PdfIssueCode::FormRecursion => "form_recursion",
            PdfIssueCode::GraphicsStateDepth => "graphics_state_depth",
            PdfIssueCode::DottedLines => "dotted_lines",
            PdfIssueCode::InlineImages => "inline_images",
            PdfIssueCode::PageBoxDefaulted => "page_box_defaulted",
            PdfIssueCode::FontNotEmbedded => "font_not_embedded",
            PdfIssueCode::FontUnsupported => "font_unsupported",
            PdfIssueCode::TextUnsupported => "text_unsupported",
            PdfIssueCode::GlyphMissing => "glyph_missing",
        }
    }
}

/// Content the reader skipped or approximated.
///
/// `code` and `detail` are meant for applications that translate the note
/// themselves; [`PdfIssue::message`] is the English sentence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PdfIssue {
    /// What the issue is about.
    pub code: PdfIssueCode,
    /// What the issue refers to, such as a font name or an operator.
    pub detail: Option<String>,
}

impl PdfIssue {
    pub(crate) fn new(code: PdfIssueCode) -> Self {
        PdfIssue { code, detail: None }
    }

    pub(crate) fn with_detail(
        code: PdfIssueCode,
        detail: impl Into<String>,
    ) -> Self {
        PdfIssue {
            code,
            detail: Some(detail.into()),
        }
    }

    /// The issue as an English sentence.
    pub fn message(&self) -> String {
        let detail = self.detail.as_deref().unwrap_or("");
        match self.code {
            PdfIssueCode::ContentDamaged => format!(
                "unreadable tokens were skipped in the page content ({detail})"
            ),
            PdfIssueCode::PageTooComplex if detail.is_empty() => {
                "the page is too complex; part of it was not read".to_string()
            }
            PdfIssueCode::PageTooComplex => {
                format!("the page is too complex ({detail}); part of it was not read")
            }
            PdfIssueCode::FormRecursion => {
                format!("form XObject {detail} invokes itself and was skipped")
            }
            PdfIssueCode::GraphicsStateDepth => {
                "the graphics state is nested too deeply".to_string()
            }
            PdfIssueCode::DottedLines => {
                "dotted lines (zero-length dashes) are not imported".to_string()
            }
            PdfIssueCode::InlineImages => "images are not imported".to_string(),
            PdfIssueCode::PageBoxDefaulted => {
                "the page has no usable MediaBox; a default size was assumed"
                    .to_string()
            }
            PdfIssueCode::FontNotEmbedded => {
                format!("font {detail} is not embedded; using a system font")
            }
            PdfIssueCode::FontUnsupported => {
                format!("font program {detail} could not be read; using a system font")
            }
            PdfIssueCode::TextUnsupported => {
                format!("text could not be imported: {detail}")
            }
            PdfIssueCode::GlyphMissing => format!(
                "some glyphs of font {detail} are not available; using a system font"
            ),
        }
    }
}

#[derive(Clone)]
struct GState {
    ctm: Matrix,
    dash: Vec<f64>,
    dash_phase: f64,
    text: TextState,
}

impl Default for GState {
    fn default() -> Self {
        GState {
            ctm: Matrix::identity(),
            dash: Vec::new(),
            dash_phase: 0.0,
            text: TextState::default(),
        }
    }
}

/// The geometry collected for a page, and what was left out of it.
#[derive(Default)]
struct PageSink {
    /// Every geometry of the page, forms included, by layer.
    layers: Vec<(Option<String>, Geometry)>,
    /// The geometry the page draws outside every form, by layer.
    own_layers: Vec<(Option<String>, Geometry)>,
    issues: Vec<PdfIssue>,
    /// One entry per form the page paints, nested, when the read keeps
    /// the form structure.
    forms: Vec<PdfFormNode>,
    /// The forms whose geometry is being collected, outermost first.
    /// Each holds its own per-layer geometry until the form it belongs
    /// to is done.
    nodes: Vec<PdfFormNode>,
    /// Commands collected so far, per frame: the page itself first, then
    /// one entry per form whose content is being read.
    commands: Vec<usize>,
    /// Whether to file the forms into `forms` and `own_layers`.
    keeps_structure: bool,
}

impl PageSink {
    /// The geometry of `layer` in the frame being read.
    ///
    /// Inside a form that is the form's own entry. Outside a form it is
    /// the page's own entry, which [`PageSink::finish`] adds to the
    /// page's layers once everything has been read.
    fn geometry(&mut self, layer: &Option<String>) -> &mut Geometry {
        match self.nodes.last_mut() {
            Some(frame) => geometry_in(&mut frame.layers, layer),
            None => geometry_in(&mut self.own_layers, layer),
        }
    }

    /// Completes the page: the content outside every form joins the
    /// page's layers, so they hold the whole page. `own_layers` keeps
    /// its share, for callers that report the two apart.
    fn finish(&mut self) {
        let own = self.own_layers.clone();
        for (layer, geometry) in own {
            geometry_in(&mut self.layers, &layer).extend(&geometry);
        }
    }

    fn issue(&mut self, issue: PdfIssue) {
        if !self.issues.contains(&issue) {
            self.issues.push(issue);
        }
    }

    /// The commands collected for the page so far, across every form
    /// whose content is being read.
    fn commands(&self) -> usize {
        self.commands.iter().sum()
    }

    /// Adds to the commands collected in the frame being read.
    fn add_commands(&mut self, count: usize) {
        if let Some(total) = self.commands.last_mut() {
            *total += count;
        }
    }

    /// How many more commands the page may receive.
    fn budget(&self) -> usize {
        MAX_COMMANDS.saturating_sub(self.commands())
    }

    /// Starts collecting into a new form, nested in the current frame.
    fn begin_form(&mut self, node: PdfFormNode) {
        self.nodes.push(node);
        self.commands.push(0);
    }

    /// Finishes the form being collected: its content joins the page's
    /// layers, and the node is filed under its parent when the read
    /// keeps the form structure.
    fn end_form(&mut self) {
        let count = self.commands.pop().unwrap_or_default();
        let node = self.nodes.pop().expect("a form was being collected");
        for (layer, geometry) in &node.layers {
            geometry_in(&mut self.layers, layer).extend(geometry);
        }
        if self.keeps_structure {
            match self.nodes.last_mut() {
                Some(parent) => parent.children.push(node),
                None => self.forms.push(node),
            }
        }
        if let Some(parent_total) = self.commands.last_mut() {
            *parent_total += count;
        }
    }

    /// Files a form that could not be expanded, so that it is still
    /// reported.
    fn push_bare_form(&mut self, node: PdfFormNode) {
        if !self.keeps_structure {
            return;
        }
        match self.nodes.last_mut() {
            Some(parent) => parent.children.push(node),
            None => self.forms.push(node),
        }
    }

    fn cut_off(&mut self, detail: &str) {
        self.issue(PdfIssue::with_detail(PdfIssueCode::PageTooComplex, detail));
    }
}

/// The geometry of `layer` in a layer list, added at the end when the
/// layer is new.
fn geometry_in<'a>(
    layers: &'a mut Vec<(Option<String>, Geometry)>,
    layer: &Option<String>,
) -> &'a mut Geometry {
    if let Some(index) = layers.iter().position(|(name, _)| name == layer) {
        return &mut layers[index].1;
    }
    layers.push((layer.clone(), Geometry::new()));
    let index = layers.len() - 1;
    &mut layers[index].1
}

/// A path under construction, in page coordinates.
#[derive(Default)]
struct PathBuilder {
    subpaths: Vec<SubPath>,
    current: Option<(f64, f64)>,
}

impl PathBuilder {
    fn is_empty(&self) -> bool {
        self.subpaths.is_empty()
    }

    fn clear(&mut self) {
        self.subpaths.clear();
        self.current = None;
    }

    fn move_to(&mut self, point: (f64, f64), ctm: &Matrix) {
        let point = ctm.transform_point(point.0, point.1);
        self.subpaths.push(SubPath {
            commands: vec![PathCommand::Move(point)],
        });
        self.current = Some(point);
    }

    fn line_to(&mut self, point: (f64, f64), ctm: &Matrix) {
        let point = ctm.transform_point(point.0, point.1);
        let Some(subpath) = self.subpaths.last_mut() else {
            return;
        };
        subpath.commands.push(PathCommand::Line(point));
        self.current = Some(point);
    }

    fn cubic_to(
        &mut self,
        control1: (f64, f64),
        control2: (f64, f64),
        point: (f64, f64),
        ctm: &Matrix,
    ) {
        let control1 = ctm.transform_point(control1.0, control1.1);
        let control2 = ctm.transform_point(control2.0, control2.1);
        let point = ctm.transform_point(point.0, point.1);
        let Some(subpath) = self.subpaths.last_mut() else {
            return;
        };
        subpath.commands.push(PathCommand::Cubic {
            control1,
            control2,
            to: point,
        });
        self.current = Some(point);
    }

    /// Closes the subpath, whose start becomes the current point.
    fn close(&mut self) {
        let Some(subpath) = self.subpaths.last_mut() else {
            return;
        };
        if !matches!(subpath.commands.last(), Some(PathCommand::Close)) {
            subpath.commands.push(PathCommand::Close);
        }
        self.current = subpath.start_point();
    }

    fn rectangle(
        &mut self,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        ctm: &Matrix,
    ) {
        let x0 = x.min(x + width);
        let x1 = x.max(x + width);
        let y0 = y.min(y + height);
        let y1 = y.max(y + height);
        let corners = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)];
        let first = ctm.transform_point(x0, y0);
        let mut commands = vec![PathCommand::Move(first)];
        for point in &corners[1..] {
            commands
                .push(PathCommand::Line(ctm.transform_point(point.0, point.1)));
        }
        commands.push(PathCommand::Close);
        self.current = Some(first);
        self.subpaths.push(SubPath { commands });
    }

    fn take(&mut self) -> Vec<SubPath> {
        self.current = None;
        std::mem::take(&mut self.subpaths)
    }
}

/// Runs the content streams of one document and collects what they paint.
struct Interpreter<'a> {
    document: &'a Document,
    /// Fonts by resource dictionary and name.
    fonts: HashMap<(usize, Vec<u8>), Arc<PdfFont>>,
    /// Decoded Type 3 glyph procedures by stream object id.
    char_procs: HashMap<ObjectId, Option<Arc<Vec<u8>>>>,
    /// The form XObjects being expanded, outermost first.
    forms: Vec<ObjectId>,
    /// Current nesting depth of Type 3 glyph procedures.
    type3_depth: usize,
    /// How much of the form structure to report.
    structure: PageStructure,
}

impl Interpreter<'_> {
    fn run(
        &mut self,
        content: &[u8],
        resources: Option<&Dictionary>,
        initial: &GState,
        layers: &mut Vec<Option<String>>,
        sink: &mut PageSink,
    ) {
        let tokenized = stream::tokenize(content);
        if tokenized.skipped > 0 {
            sink.issue(PdfIssue::with_detail(
                PdfIssueCode::ContentDamaged,
                format!("{} unreadable tokens", tokenized.skipped),
            ));
        }
        if tokenized.operators > MAX_OPERATORS {
            sink.cut_off("too many operators");
            return;
        }
        let operations = match Content::decode(&tokenized.data) {
            Ok(content) => content.operations,
            Err(error) => {
                sink.issue(PdfIssue::with_detail(
                    PdfIssueCode::ContentDamaged,
                    error.to_string(),
                ));
                return;
            }
        };

        let document = self.document;
        let mut state = initial.clone();
        let mut saved: Vec<GState> = Vec::new();
        let mut skipped_saves = 0usize;
        let mut path = PathBuilder::default();
        let mut text: Option<TextObject> = None;

        for operation in operations {
            if sink.commands() >= MAX_COMMANDS {
                sink.cut_off("too many path commands");
                return;
            }
            let operands = &operation.operands;
            match operation.operator.as_str() {
                "BT" => text = Some(TextObject::default()),
                "ET" => text = None,
                "Tf" => {
                    let name =
                        operands.first().and_then(|item| item.as_name().ok());
                    let size = operands
                        .get(1)
                        .and_then(|item| parse_number(document, item));
                    if let (Some(name), Some(size)) = (name, size) {
                        state.text.font_size = size;
                        state.text.font =
                            Some(self.get_font(resources, name, sink));
                    }
                }
                "Tc" => set(
                    &mut state.text.char_spacing,
                    parse_number_at(document, operands, 0),
                ),
                "Tw" => set(
                    &mut state.text.word_spacing,
                    parse_number_at(document, operands, 0),
                ),
                "Tz" => set(
                    &mut state.text.horizontal_scale,
                    parse_number_at(document, operands, 0)
                        .map(|value| value / 100.0),
                ),
                "TL" => set(
                    &mut state.text.leading,
                    parse_number_at(document, operands, 0),
                ),
                "Ts" => set(
                    &mut state.text.rise,
                    parse_number_at(document, operands, 0),
                ),
                "Tr" => {
                    if let Some(value) = parse_number_at(document, operands, 0)
                    {
                        state.text.render_mode = value as i64;
                    }
                }
                "Td" | "TD" => {
                    if let Some(values) = parse_numbers(document, operands, 2) {
                        if operation.operator == "TD" {
                            state.text.leading = -values[1];
                        }
                        if let Some(text) = text.as_mut() {
                            text.translate_line(values[0], values[1]);
                        }
                    }
                }
                "Tm" => {
                    if let Some(values) = parse_numbers(document, operands, 6) {
                        if let Some(text) = text.as_mut() {
                            text.set_matrix(&values);
                        }
                    }
                }
                "T*" => {
                    let leading = state.text.leading;
                    if let Some(text) = text.as_mut() {
                        text.translate_line(0.0, -leading);
                    }
                }
                "Tj" => {
                    if let Some(bytes) =
                        operands.first().and_then(get_string_operand)
                    {
                        self.paint_text(
                            &mut text, &state, resources, layers, sink, bytes,
                        );
                    }
                }
                "'" => {
                    let leading = state.text.leading;
                    if let Some(text) = text.as_mut() {
                        text.translate_line(0.0, -leading);
                    }
                    if let Some(bytes) =
                        operands.first().and_then(get_string_operand)
                    {
                        self.paint_text(
                            &mut text, &state, resources, layers, sink, bytes,
                        );
                    }
                }
                "\"" => {
                    set(
                        &mut state.text.word_spacing,
                        parse_number_at(document, operands, 0),
                    );
                    set(
                        &mut state.text.char_spacing,
                        parse_number_at(document, operands, 1),
                    );
                    let leading = state.text.leading;
                    if let Some(text) = text.as_mut() {
                        text.translate_line(0.0, -leading);
                    }
                    if let Some(bytes) =
                        operands.get(2).and_then(get_string_operand)
                    {
                        self.paint_text(
                            &mut text, &state, resources, layers, sink, bytes,
                        );
                    }
                }
                "TJ" => {
                    if let Some(Object::Array(items)) = operands.first() {
                        for item in items {
                            if let Some(bytes) = get_string_operand(item) {
                                self.paint_text(
                                    &mut text, &state, resources, layers, sink,
                                    bytes,
                                );
                            } else if let Some(text) = text.as_mut() {
                                if let Some(amount) =
                                    parse_number(document, item)
                                {
                                    adjust_position(text, amount, &state.text);
                                }
                            }
                        }
                    }
                }
                "q" => {
                    if saved.len() < MAX_SAVED_STATES {
                        saved.push(state.clone());
                    } else {
                        skipped_saves += 1;
                        sink.issue(PdfIssue::new(
                            PdfIssueCode::GraphicsStateDepth,
                        ));
                    }
                }
                "Q" => {
                    if skipped_saves > 0 {
                        skipped_saves -= 1;
                    } else if let Some(previous) = saved.pop() {
                        state = previous;
                    }
                }
                "cm" => {
                    if let Some(values) = parse_numbers(document, operands, 6) {
                        state.ctm = state.ctm * parse_matrix(&values);
                    }
                }
                "d" => apply_dash(document, operands, &mut state),
                "m" => {
                    if let Some(point) = parse_point(document, operands) {
                        path.move_to(point, &state.ctm);
                    }
                }
                "l" => {
                    if let Some(point) = parse_point(document, operands) {
                        path.line_to(point, &state.ctm);
                    }
                }
                "c" => {
                    if let Some(values) = parse_points(document, operands, 3) {
                        path.cubic_to(
                            values[0], values[1], values[2], &state.ctm,
                        );
                    }
                }
                "v" => {
                    if let Some(values) = parse_points(document, operands, 2) {
                        let current = path.current.unwrap_or(values[0]);
                        path.cubic_to(
                            current, values[0], values[1], &state.ctm,
                        );
                    }
                }
                "y" => {
                    if let Some(values) = parse_points(document, operands, 2) {
                        path.cubic_to(
                            values[0], values[1], values[1], &state.ctm,
                        );
                    }
                }
                "h" => path.close(),
                "re" => {
                    if let Some(values) = parse_numbers(document, operands, 4) {
                        path.rectangle(
                            values[0], values[1], values[2], values[3],
                            &state.ctm,
                        );
                    }
                }
                "s" | "b" | "b*" => {
                    path.close();
                    self.paint_path(&mut path, &state, sink, layers, true);
                }
                "S" | "B" | "B*" => {
                    self.paint_path(&mut path, &state, sink, layers, true);
                }
                "f" | "F" | "f*" => {
                    self.paint_path(&mut path, &state, sink, layers, false);
                }
                "n" => path.clear(),
                "Do" => {
                    if let Some(Object::Name(name)) = operands.first() {
                        self.paint_xobject(
                            name, resources, &state, layers, sink,
                        );
                    }
                }
                "gs" => {
                    if let Some(name) =
                        operands.first().and_then(|item| item.as_name().ok())
                    {
                        apply_extgstate(document, resources, name, &mut state);
                    }
                }
                "BDC" => layers.push(resolve_marked_content_layer(
                    document, resources, operands,
                )),
                "BMC" => layers.push(None),
                "EMC" => {
                    layers.pop();
                }
                "BI" => sink.issue(PdfIssue::new(PdfIssueCode::InlineImages)),
                _ => {}
            }
        }
    }

    /// The named font, loaded the first time it is used.
    fn get_font(
        &mut self,
        resources: Option<&Dictionary>,
        name: &[u8],
        sink: &mut PageSink,
    ) -> Arc<PdfFont> {
        let resources_id = resources
            .map(|dictionary| dictionary as *const Dictionary as usize);
        let key = (resources_id.unwrap_or(0), name.to_vec());
        if let Some(font) = self.fonts.get(&key) {
            return Arc::clone(font);
        }
        let (font, issues) = load_font(self.document, resources, name);
        for issue in issues {
            sink.issue(issue);
        }
        let font = Arc::new(font);
        self.fonts.insert(key, Arc::clone(&font));
        font
    }

    fn paint_text(
        &mut self,
        text: &mut Option<TextObject>,
        state: &GState,
        resources: Option<&Dictionary>,
        layers: &mut Vec<Option<String>>,
        sink: &mut PageSink,
        bytes: &[u8],
    ) {
        let Some(text) = text.as_mut() else {
            return;
        };
        let Some(font) = state.text.font.clone() else {
            return;
        };
        if font.type3.is_some() {
            self.paint_type3_text(text, state, resources, layers, sink, bytes);
            return;
        }
        let budget = sink.budget();
        let geometry = sink.geometry(&get_effective_layer(layers));
        let count =
            show_text(text, &state.text, &state.ctm, bytes, geometry, budget);
        sink.add_commands(count.commands);
        if count.missing_glyphs {
            sink.issue(PdfIssue::with_detail(
                PdfIssueCode::GlyphMissing,
                font.name.clone(),
            ));
        }
        if count.truncated {
            sink.cut_off("too many path commands");
        }
    }

    fn paint_type3_text(
        &mut self,
        text: &mut TextObject,
        state: &GState,
        resources: Option<&Dictionary>,
        layers: &mut Vec<Option<String>>,
        sink: &mut PageSink,
        bytes: &[u8],
    ) {
        let Some(font) = state.text.font.clone() else {
            return;
        };
        let Some(type3) = font.type3.as_ref() else {
            return;
        };
        if state.text.font_size <= 0.0 || !state.text.font_size.is_finite() {
            return;
        }
        if self.type3_depth >= MAX_FORM_DEPTH {
            sink.cut_off("Type 3 fonts nested too deeply");
            return;
        }
        let text_render = Matrix::from_cols_arrays([
            [state.text.font_size * state.text.horizontal_scale, 0.0, 0.0],
            [0.0, state.text.font_size, state.text.rise],
            [0.0, 0.0, 1.0],
        ]);
        let char_resources = type3.resources.as_ref().or(resources);

        self.type3_depth += 1;
        for &byte in bytes {
            if sink.commands() >= MAX_COMMANDS {
                sink.cut_off("too many path commands");
                break;
            }
            let code = u16::from(byte);
            if !matches!(state.text.render_mode, 3 | 7) {
                if let Some(name) = font.glyph_name_for(code) {
                    if let Some(object) = type3.char_procs.get(name) {
                        if let Some(content) =
                            self.read_char_proc(object, name, sink)
                        {
                            let char_state = GState {
                                ctm: state.ctm
                                    * text.matrix
                                    * text_render
                                    * type3.matrix,
                                dash: state.dash.clone(),
                                dash_phase: state.dash_phase,
                                text: TextState::default(),
                            };
                            self.run(
                                &content,
                                char_resources,
                                &char_state,
                                layers,
                                sink,
                            );
                        }
                    }
                }
            }
            let width = font.raw_width_for(code);
            let (dx, dy) = type3.matrix.transform_vector(width, 0.0);
            let mut advance_x =
                dx * state.text.font_size + state.text.char_spacing;
            if code == 32 {
                advance_x += state.text.word_spacing;
            }
            advance_x *= state.text.horizontal_scale;
            let advance_y = dy * state.text.font_size;
            text.matrix =
                text.matrix * Matrix::from_translation(advance_x, advance_y);
        }
        self.type3_depth -= 1;
    }

    fn read_char_proc(
        &mut self,
        object: &Object,
        name: &str,
        sink: &mut PageSink,
    ) -> Option<Arc<Vec<u8>>> {
        let id = match object {
            Object::Reference(id) => Some(*id),
            _ => None,
        };
        if let Some(id) = id {
            if let Some(cached) = self.char_procs.get(&id) {
                return cached.clone();
            }
        }
        let content = match self.document.dereference(object) {
            Ok((_, Object::Stream(stream))) => {
                match stream.decompressed_content_with_limit(MAX_CONTENT_BYTES)
                {
                    Ok(bytes) => Some(Arc::new(bytes)),
                    Err(_) => {
                        sink.issue(PdfIssue::with_detail(
                            PdfIssueCode::ContentDamaged,
                            format!(
                                "Type 3 glyph /{name} could not be decoded"
                            ),
                        ));
                        None
                    }
                }
            }
            _ => None,
        };
        if let Some(id) = id {
            self.char_procs.insert(id, content.clone());
        }
        content
    }

    /// Paints the current path. Only strokes are dashed; fills keep the
    /// complete outline.
    fn paint_path(
        &self,
        path: &mut PathBuilder,
        state: &GState,
        sink: &mut PageSink,
        layers: &[Option<String>],
        stroke: bool,
    ) {
        if path.is_empty() {
            path.clear();
            return;
        }
        let pattern = stroke.then(|| get_stroke_dash(state)).flatten();
        let budget = sink.budget();
        let layer = get_effective_layer(layers);
        let geometry = sink.geometry(&layer);
        let mut emitted = 0;
        let mut truncated = false;
        let mut remaining = budget;
        for subpath in path.take() {
            let (count, cut) = match &pattern {
                Some(pattern) => {
                    dash::emit_dashed(geometry, &subpath, pattern, remaining)
                }
                None => (dash::emit_solid(geometry, &subpath), false),
            };
            remaining = remaining.saturating_sub(count);
            emitted += count;
            truncated |= cut;
        }
        sink.add_commands(emitted);
        if pattern.as_ref().is_some_and(|pattern| pattern.dotted) {
            sink.issue(PdfIssue::new(PdfIssueCode::DottedLines));
        }
        if truncated {
            sink.cut_off("too many dash pieces");
        }
    }

    /// Expands a form XObject at the position of the current graphics state.
    ///
    /// When the read keeps the form structure, the form is collected
    /// into a node of its own, so its geometry does not reach the
    /// layers of the page. Otherwise it is merged into them.
    fn paint_xobject(
        &mut self,
        name: &[u8],
        resources: Option<&Dictionary>,
        state: &GState,
        layers: &mut Vec<Option<String>>,
        sink: &mut PageSink,
    ) {
        let Some(resources) = resources else {
            return;
        };
        let document = self.document;
        let Ok(Object::Dictionary(xobjects)) =
            resources.get_deref(b"XObject", document)
        else {
            return;
        };
        let Ok(object) = xobjects.get(name) else {
            return;
        };
        let id = match object {
            Object::Reference(id) => Some(*id),
            _ => None,
        };
        let Ok((_, Object::Stream(stream))) = document.dereference(object)
        else {
            return;
        };
        if get_stream_subtype(document, stream).as_deref()
            != Some(b"Form".as_slice())
        {
            return;
        }
        let name = String::from_utf8_lossy(name).into_owned();
        let keeps_structure = self.structure == PageStructure::Forms;
        let node = PdfFormNode {
            name: name.clone(),
            transform: state.ctm * parse_form_matrix(document, &stream.dict),
            layers: Vec::new(),
            children: Vec::new(),
        };
        if let Some(id) = id {
            if self.forms.contains(&id) {
                sink.issue(PdfIssue::with_detail(
                    PdfIssueCode::FormRecursion,
                    name.clone(),
                ));
                if keeps_structure {
                    sink.push_bare_form(node);
                }
                return;
            }
            if self.forms.len() >= MAX_FORM_DEPTH {
                sink.cut_off("form XObjects nested too deeply");
                if keeps_structure {
                    sink.push_bare_form(node);
                }
                return;
            }
            self.forms.push(id);
        }
        let Ok(content) =
            stream.decompressed_content_with_limit(MAX_CONTENT_BYTES)
        else {
            sink.issue(PdfIssue::with_detail(
                PdfIssueCode::ContentDamaged,
                format!("form XObject /{name} could not be decoded"),
            ));
            if id.is_some() {
                self.forms.pop();
            }
            if keeps_structure {
                sink.push_bare_form(node);
            }
            return;
        };
        let form_state = GState {
            ctm: node.transform,
            dash: state.dash.clone(),
            dash_phase: state.dash_phase,
            text: state.text.clone(),
        };
        let form_resources = match stream.dict.get_deref(b"Resources", document)
        {
            Ok(Object::Dictionary(dictionary)) => Some(dictionary),
            _ => Some(resources),
        };
        let layer = stream.dict.get(b"OC").ok().and_then(|oc| {
            resolve_layer_for_property(document, Some(resources), oc)
        });
        layers.push(layer);

        sink.begin_form(node);
        self.run(&content, form_resources, &form_state, layers, sink);
        sink.end_form();

        layers.pop();
        if id.is_some() {
            self.forms.pop();
        }
    }
}

fn set(target: &mut f64, value: Option<f64>) {
    if let Some(value) = value {
        *target = value;
    }
}

/// The innermost layer of the marked content being read.
fn get_effective_layer(layers: &[Option<String>]) -> Option<String> {
    layers.iter().rev().find_map(|layer| layer.clone())
}

fn resolve_marked_content_layer(
    document: &Document,
    resources: Option<&Dictionary>,
    operands: &[Object],
) -> Option<String> {
    let tag = operands.first().and_then(|item| item.as_name().ok())?;
    if tag != b"OC" {
        return None;
    }
    resolve_layer_for_property(document, resources, operands.get(1)?)
}

/// Stores a dash pattern and its phase in the graphics state.
fn set_dash(
    document: &Document,
    pattern: &Object,
    phase: Option<&Object>,
    state: &mut GState,
) {
    let Object::Array(elements) = pattern else {
        return;
    };
    state.dash = elements
        .iter()
        .filter_map(|item| parse_number(document, item))
        .filter(|value| value.is_finite())
        .collect();
    state.dash_phase = phase
        .and_then(|item| parse_number(document, item))
        .unwrap_or(0.0);
}

/// Reads the dash pattern of a `d` operand into the graphics state.
fn apply_dash(document: &Document, operands: &[Object], state: &mut GState) {
    let Some(pattern) = operands.first() else {
        return;
    };
    set_dash(document, pattern, operands.get(1), state);
}

/// Applies the line dash pattern of an ExtGState resource. Its other
/// entries do not affect the extracted geometry.
fn apply_extgstate(
    document: &Document,
    resources: Option<&Dictionary>,
    name: &[u8],
    state: &mut GState,
) {
    let Some(resources) = resources else {
        return;
    };
    let Ok(Object::Dictionary(states)) =
        resources.get_deref(b"ExtGState", document)
    else {
        return;
    };
    let Ok(object) = states.get(name) else {
        return;
    };
    let Ok((_, Object::Dictionary(entries))) = document.dereference(object)
    else {
        return;
    };
    let Ok(Object::Array(dash)) = entries.get(b"D") else {
        return;
    };
    let pattern = dash.first().unwrap_or(&Object::Null);
    set_dash(document, pattern, dash.get(1), state);
}

/// The dash pattern of a stroke in page units; `None` for a solid line.
fn get_stroke_dash(state: &GState) -> Option<Dash> {
    let (scale_x, scale_y) = state.ctm.abs_scale();
    let scale = (scale_x * scale_y).sqrt();
    if !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    let elements = state.dash.iter().map(|element| element * scale).collect();
    Dash::new(elements, state.dash_phase * scale)
}

fn get_stream_subtype(document: &Document, stream: &Stream) -> Option<Vec<u8>> {
    let value = stream.dict.get_deref(b"Subtype", document).ok()?;
    value.as_name().ok().map(|name| name.to_vec())
}

fn parse_form_matrix(document: &Document, dictionary: &Dictionary) -> Matrix {
    let Ok(object) = dictionary.get_deref(b"Matrix", document) else {
        return Matrix::identity();
    };
    let Ok(items) = object.as_array() else {
        return Matrix::identity();
    };
    let values: Vec<f64> = items
        .iter()
        .filter_map(|item| parse_number(document, item))
        .collect();
    if values.len() == 6 {
        parse_matrix(&values)
    } else {
        Matrix::identity()
    }
}

fn parse_number_at(
    document: &Document,
    operands: &[Object],
    index: usize,
) -> Option<f64> {
    operands
        .get(index)
        .and_then(|item| parse_number(document, item))
}

fn get_string_operand(object: &Object) -> Option<&[u8]> {
    object.as_str().ok()
}

fn parse_numbers(
    document: &Document,
    operands: &[Object],
    count: usize,
) -> Option<Vec<f64>> {
    if operands.len() < count {
        return None;
    }
    operands[..count]
        .iter()
        .map(|item| parse_number(document, item))
        .collect()
}

fn parse_point(document: &Document, operands: &[Object]) -> Option<(f64, f64)> {
    let values = parse_numbers(document, operands, 2)?;
    Some((values[0], values[1]))
}

fn parse_points(
    document: &Document,
    operands: &[Object],
    count: usize,
) -> Option<Vec<(f64, f64)>> {
    let values = parse_numbers(document, operands, count * 2)?;
    let (pairs, _) = values.as_chunks::<2>();
    Some(pairs.iter().map(|pair| (pair[0], pair[1])).collect())
}

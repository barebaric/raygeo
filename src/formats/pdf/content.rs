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
    check_encrypted, layer_for_property, load, number_of, page_box,
    page_resources, pdf_matrix,
};
use super::stream;
use super::text::{
    adjust_position, load_font, show_text, PdfFont, TextObject, TextState,
};
use super::{PdfIssue, PdfIssueCode, PdfPage};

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
pub(crate) fn read_page(
    data: &[u8],
    page_index: usize,
) -> RaygeoResult<PdfPage> {
    let document = load(data)?;
    check_encrypted(&document)?;

    let pages: Vec<ObjectId> = document.get_pages().into_values().collect();
    let page_id = *pages.get(page_index).ok_or_else(|| {
        RaygeoError::PdfParseError(format!("page {page_index} does not exist"))
    })?;
    let page_box = page_box(&document, page_id);

    let content = document
        .get_page_content_with_limit(page_id, MAX_CONTENT_BYTES)
        .map_err(|error| RaygeoError::PdfParseError(error.to_string()))?;
    let resources = page_resources(&document, page_id);
    let state = GState {
        ctm: page_box.transform(),
        ..GState::default()
    };

    let mut sink = PageSink::default();
    if page_box.defaulted {
        sink.issue(PdfIssue::new(PdfIssueCode::PageBoxDefaulted));
    }
    let mut interpreter = Interpreter {
        document: &document,
        fonts: HashMap::new(),
        forms: Vec::new(),
    };
    interpreter.run(&content, resources, &state, &mut Vec::new(), &mut sink);

    let (width, height) = page_box.size();
    let page_rect = Rect::new(0.0, 0.0, width, height);
    let layers = sink
        .layers
        .into_iter()
        .map(|(name, geometry)| (name, clip_to_rect(&geometry, page_rect)))
        .collect();
    Ok(PdfPage {
        width_pt: width,
        height_pt: height,
        layers,
        issues: sink.issues,
    })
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
    layers: Vec<(Option<String>, Geometry)>,
    issues: Vec<PdfIssue>,
    /// Commands collected so far.
    commands: usize,
}

impl PageSink {
    fn geometry(&mut self, layer: &Option<String>) -> &mut Geometry {
        if let Some(index) =
            self.layers.iter().position(|(name, _)| name == layer)
        {
            return &mut self.layers[index].1;
        }
        self.layers.push((layer.clone(), Geometry::new()));
        let index = self.layers.len() - 1;
        &mut self.layers[index].1
    }

    fn issue(&mut self, issue: PdfIssue) {
        if !self.issues.contains(&issue) {
            self.issues.push(issue);
        }
    }

    /// How many more commands the page may receive.
    fn budget(&self) -> usize {
        MAX_COMMANDS.saturating_sub(self.commands)
    }

    fn cut_off(&mut self, detail: &str) {
        self.issue(PdfIssue::with_detail(PdfIssueCode::PageTooComplex, detail));
    }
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
    /// The form XObjects being expanded, outermost first.
    forms: Vec<ObjectId>,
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
            if sink.commands >= MAX_COMMANDS {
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
                        .and_then(|item| number_of(document, item));
                    if let (Some(name), Some(size)) = (name, size) {
                        state.text.font_size = size;
                        state.text.font =
                            Some(self.font(resources, name, sink));
                    }
                }
                "Tc" => set(
                    &mut state.text.char_spacing,
                    operand_number(document, operands, 0),
                ),
                "Tw" => set(
                    &mut state.text.word_spacing,
                    operand_number(document, operands, 0),
                ),
                "Tz" => set(
                    &mut state.text.horizontal_scale,
                    operand_number(document, operands, 0)
                        .map(|value| value / 100.0),
                ),
                "TL" => set(
                    &mut state.text.leading,
                    operand_number(document, operands, 0),
                ),
                "Ts" => set(
                    &mut state.text.rise,
                    operand_number(document, operands, 0),
                ),
                "Tr" => {
                    if let Some(value) = operand_number(document, operands, 0) {
                        state.text.render_mode = value as i64;
                    }
                }
                "Td" | "TD" => {
                    if let Some(values) =
                        numbers_operands(document, operands, 2)
                    {
                        if operation.operator == "TD" {
                            state.text.leading = -values[1];
                        }
                        if let Some(text) = text.as_mut() {
                            text.translate_line(values[0], values[1]);
                        }
                    }
                }
                "Tm" => {
                    if let Some(values) =
                        numbers_operands(document, operands, 6)
                    {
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
                        operands.first().and_then(string_operand)
                    {
                        self.paint_text(&mut text, &state, layers, sink, bytes);
                    }
                }
                "'" => {
                    let leading = state.text.leading;
                    if let Some(text) = text.as_mut() {
                        text.translate_line(0.0, -leading);
                    }
                    if let Some(bytes) =
                        operands.first().and_then(string_operand)
                    {
                        self.paint_text(&mut text, &state, layers, sink, bytes);
                    }
                }
                "\"" => {
                    set(
                        &mut state.text.word_spacing,
                        operand_number(document, operands, 0),
                    );
                    set(
                        &mut state.text.char_spacing,
                        operand_number(document, operands, 1),
                    );
                    let leading = state.text.leading;
                    if let Some(text) = text.as_mut() {
                        text.translate_line(0.0, -leading);
                    }
                    if let Some(bytes) =
                        operands.get(2).and_then(string_operand)
                    {
                        self.paint_text(&mut text, &state, layers, sink, bytes);
                    }
                }
                "TJ" => {
                    if let Some(Object::Array(items)) = operands.first() {
                        for item in items {
                            if let Some(bytes) = string_operand(item) {
                                self.paint_text(
                                    &mut text, &state, layers, sink, bytes,
                                );
                            } else if let Some(text) = text.as_mut() {
                                if let Some(amount) = number_of(document, item)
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
                    if let Some(values) =
                        numbers_operands(document, operands, 6)
                    {
                        state.ctm = state.ctm * pdf_matrix(&values);
                    }
                }
                "d" => apply_dash(document, operands, &mut state),
                "m" => {
                    if let Some(point) = point_operands(document, operands) {
                        path.move_to(point, &state.ctm);
                    }
                }
                "l" => {
                    if let Some(point) = point_operands(document, operands) {
                        path.line_to(point, &state.ctm);
                    }
                }
                "c" => {
                    if let Some(values) = points_operands(document, operands, 3)
                    {
                        path.cubic_to(
                            values[0], values[1], values[2], &state.ctm,
                        );
                    }
                }
                "v" => {
                    if let Some(values) = points_operands(document, operands, 2)
                    {
                        let current = path.current.unwrap_or(values[0]);
                        path.cubic_to(
                            current, values[0], values[1], &state.ctm,
                        );
                    }
                }
                "y" => {
                    if let Some(values) = points_operands(document, operands, 2)
                    {
                        path.cubic_to(
                            values[0], values[1], values[1], &state.ctm,
                        );
                    }
                }
                "h" => path.close(),
                "re" => {
                    if let Some(values) =
                        numbers_operands(document, operands, 4)
                    {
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
                "BDC" => layers
                    .push(marked_content_layer(document, resources, operands)),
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
    fn font(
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
        &self,
        text: &mut Option<TextObject>,
        state: &GState,
        layers: &[Option<String>],
        sink: &mut PageSink,
        bytes: &[u8],
    ) {
        let Some(text) = text.as_mut() else {
            return;
        };
        let Some(font) = state.text.font.clone() else {
            return;
        };
        let budget = sink.budget();
        let geometry = sink.geometry(&effective_layer(layers));
        let count =
            show_text(text, &state.text, &state.ctm, bytes, geometry, budget);
        sink.commands += count.commands;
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
        let pattern = stroke.then(|| stroke_dash(state)).flatten();
        let mut remaining = sink.budget();
        let geometry = sink.geometry(&effective_layer(layers));
        let mut emitted = 0;
        let mut truncated = false;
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
        sink.commands += emitted;
        if pattern.as_ref().is_some_and(|pattern| pattern.dotted) {
            sink.issue(PdfIssue::new(PdfIssueCode::DottedLines));
        }
        if truncated {
            sink.cut_off("too many dash pieces");
        }
    }

    /// Expands a form XObject at the position of the current graphics state.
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
        if subtype(document, stream).as_deref() != Some(b"Form".as_slice()) {
            return;
        }
        if let Some(id) = id {
            if self.forms.contains(&id) {
                sink.issue(PdfIssue::with_detail(
                    PdfIssueCode::FormRecursion,
                    String::from_utf8_lossy(name),
                ));
                return;
            }
            if self.forms.len() >= MAX_FORM_DEPTH {
                sink.cut_off("form XObjects nested too deeply");
                return;
            }
            self.forms.push(id);
        }
        let name = String::from_utf8_lossy(name).into_owned();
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
            return;
        };
        let form_state = GState {
            ctm: state.ctm * form_matrix(document, &stream.dict),
            dash: state.dash.clone(),
            dash_phase: state.dash_phase,
            text: state.text.clone(),
        };
        let form_resources = match stream.dict.get_deref(b"Resources", document)
        {
            Ok(Object::Dictionary(dictionary)) => Some(dictionary),
            _ => Some(resources),
        };
        let layer =
            stream.dict.get(b"OC").ok().and_then(|oc| {
                layer_for_property(document, Some(resources), oc)
            });
        layers.push(layer);

        self.run(&content, form_resources, &form_state, layers, sink);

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
fn effective_layer(layers: &[Option<String>]) -> Option<String> {
    layers.iter().rev().find_map(|layer| layer.clone())
}

fn marked_content_layer(
    document: &Document,
    resources: Option<&Dictionary>,
    operands: &[Object],
) -> Option<String> {
    let tag = operands.first().and_then(|item| item.as_name().ok())?;
    if tag != b"OC" {
        return None;
    }
    layer_for_property(document, resources, operands.get(1)?)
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
        .filter_map(|item| number_of(document, item))
        .filter(|value| value.is_finite())
        .collect();
    state.dash_phase = phase
        .and_then(|item| number_of(document, item))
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
fn stroke_dash(state: &GState) -> Option<Dash> {
    let (scale_x, scale_y) = state.ctm.abs_scale();
    let scale = (scale_x * scale_y).sqrt();
    if !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    let elements = state.dash.iter().map(|element| element * scale).collect();
    Dash::new(elements, state.dash_phase * scale)
}

fn subtype(document: &Document, stream: &Stream) -> Option<Vec<u8>> {
    let value = stream.dict.get_deref(b"Subtype", document).ok()?;
    value.as_name().ok().map(|name| name.to_vec())
}

fn form_matrix(document: &Document, dictionary: &Dictionary) -> Matrix {
    let Ok(object) = dictionary.get_deref(b"Matrix", document) else {
        return Matrix::identity();
    };
    let Ok(items) = object.as_array() else {
        return Matrix::identity();
    };
    let values: Vec<f64> = items
        .iter()
        .filter_map(|item| number_of(document, item))
        .collect();
    if values.len() == 6 {
        pdf_matrix(&values)
    } else {
        Matrix::identity()
    }
}

fn operand_number(
    document: &Document,
    operands: &[Object],
    index: usize,
) -> Option<f64> {
    operands
        .get(index)
        .and_then(|item| number_of(document, item))
}

fn string_operand(object: &Object) -> Option<&[u8]> {
    object.as_str().ok()
}

fn numbers_operands(
    document: &Document,
    operands: &[Object],
    count: usize,
) -> Option<Vec<f64>> {
    if operands.len() < count {
        return None;
    }
    operands[..count]
        .iter()
        .map(|item| number_of(document, item))
        .collect()
}

fn point_operands(
    document: &Document,
    operands: &[Object],
) -> Option<(f64, f64)> {
    let values = numbers_operands(document, operands, 2)?;
    Some((values[0], values[1]))
}

fn points_operands(
    document: &Document,
    operands: &[Object],
    count: usize,
) -> Option<Vec<(f64, f64)>> {
    let values = numbers_operands(document, operands, count * 2)?;
    let (pairs, _) = values.as_chunks::<2>();
    Some(pairs.iter().map(|pair| (pair[0], pair[1])).collect())
}

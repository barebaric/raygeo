//! Page content-stream interpretation and path extraction.

use lopdf::content::Content;
use lopdf::{Dictionary, Document, Object, ObjectId, Stream};

use crate::error::{RaygeoError, RaygeoResult};
use crate::geo::geometry::Geometry;
use crate::geo::matrix::Matrix;

use super::dash::{self, PathCommand, SubPath};
use super::info::{
    check_encrypted, layer_for_property, load, media_box, number_of,
    page_resources, reject_encrypted,
};
use super::text::{
    adjust_position, load_font, show_text, TextObject, TextState,
};

/// Upper bound for a decoded page or form content stream.
const MAX_CONTENT_BYTES: usize = 256 * 1024 * 1024;

/// Maximum nesting depth of form XObjects.
const MAX_FORM_DEPTH: usize = 32;

/// Reads the painted path geometry of one page.
pub(crate) fn read_page(
    data: &[u8],
    page_index: usize,
) -> RaygeoResult<super::PdfPage> {
    reject_encrypted(data)?;
    let document = load(data)?;
    check_encrypted(&document)?;

    let pages: Vec<ObjectId> = document.get_pages().into_values().collect();
    let page_id = *pages.get(page_index).ok_or_else(|| {
        RaygeoError::PdfParseError(format!("page {page_index} does not exist"))
    })?;

    let bounds = media_box(&document, page_id).ok_or_else(|| {
        RaygeoError::PdfParseError("page has no MediaBox".to_string())
    })?;
    let (x0, y0, x1, y1) = bounds;

    let content_bytes = document
        .get_page_content_with_limit(page_id, MAX_CONTENT_BYTES)
        .map_err(|error| RaygeoError::PdfParseError(error.to_string()))?;

    let mut sink = PageSink::default();
    if page_rotation(&document, page_id) != 0 {
        sink.issue("page rotation is ignored");
    }

    let resources = page_resources(&document, page_id);
    let state = GState {
        ctm: Matrix::from_translation(-x0, -y0),
        ..GState::default()
    };
    let mut layers: Vec<Option<String>> = Vec::new();
    interpret(
        &document,
        &content_bytes,
        resources,
        &state,
        &mut layers,
        &mut sink,
        0,
    );

    Ok(super::PdfPage {
        width_pt: x1 - x0,
        height_pt: y1 - y0,
        layers: sink.layers,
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

#[derive(Default)]
struct PageSink {
    layers: Vec<(Option<String>, Geometry)>,
    issues: Vec<String>,
}

impl PageSink {
    fn geometry(&mut self, layer: &Option<String>) -> &mut Geometry {
        if let Some(index) =
            self.layers.iter().position(|(name, _)| name == layer)
        {
            return &mut self.layers[index].1;
        }
        self.layers.push((layer.clone(), Geometry::new()));
        &mut self.layers.last_mut().unwrap().1
    }

    fn issue(&mut self, message: &str) {
        if !self.issues.iter().any(|item| item == message) {
            self.issues.push(message.to_string());
        }
    }
}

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
        let Some(subpath) = self.subpaths.last_mut() else {
            return;
        };
        let point = ctm.transform_point(point.0, point.1);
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
        let Some(subpath) = self.subpaths.last_mut() else {
            return;
        };
        let control1 = ctm.transform_point(control1.0, control1.1);
        let control2 = ctm.transform_point(control2.0, control2.1);
        let point = ctm.transform_point(point.0, point.1);
        subpath.commands.push(PathCommand::Cubic {
            control1,
            control2,
            to: point,
        });
        self.current = Some(point);
    }

    fn close(&mut self) {
        if let Some(subpath) = self.subpaths.last_mut() {
            subpath.commands.push(PathCommand::Close);
        }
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
        let points = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)];
        let first = ctm.transform_point(points[0].0, points[0].1);
        let mut commands = vec![PathCommand::Move(first)];
        for point in &points[1..] {
            commands
                .push(PathCommand::Line(ctm.transform_point(point.0, point.1)));
        }
        commands.push(PathCommand::Close);
        self.subpaths.push(SubPath { commands });
        self.current = Some(first);
    }

    fn take(&mut self) -> Vec<SubPath> {
        self.current = None;
        std::mem::take(&mut self.subpaths)
    }
}

#[allow(clippy::too_many_arguments)]
fn interpret(
    document: &Document,
    content_bytes: &[u8],
    resources: Option<&Dictionary>,
    initial: &GState,
    layers: &mut Vec<Option<String>>,
    sink: &mut PageSink,
    depth: usize,
) {
    let content = match Content::decode(content_bytes) {
        Ok(content) => content,
        Err(error) => {
            sink.issue(&format!(
                "content stream could not be decoded: {error}"
            ));
            return;
        }
    };

    let mut state = initial.clone();
    let mut saved: Vec<GState> = Vec::new();
    let mut path = PathBuilder::default();
    let mut text: Option<TextObject> = None;

    for operation in content.operations {
        let operands = &operation.operands;
        match operation.operator.as_str() {
            "BT" => text = Some(TextObject::default()),
            "ET" => text = None,
            "Tf" => {
                let name =
                    operands.first().and_then(|item| item.as_name().ok());
                let size =
                    operands.get(1).and_then(|item| number_of(document, item));
                if let (Some(name), Some(size)) = (name, size) {
                    state.text.font_size = size;
                    match load_font(document, resources, name) {
                        Ok(font) => {
                            for issue in &font.issues {
                                sink.issue(issue);
                            }
                            state.text.font = Some(std::sync::Arc::new(font));
                        }
                        Err(message) => {
                            sink.issue(&message);
                            state.text.font = None;
                        }
                    }
                }
            }
            "Tc" => {
                if let Some(value) = operand_number(document, operands, 0) {
                    state.text.char_spacing = value;
                }
            }
            "Tw" => {
                if let Some(value) = operand_number(document, operands, 0) {
                    state.text.word_spacing = value;
                }
            }
            "Tz" => {
                if let Some(value) = operand_number(document, operands, 0) {
                    state.text.horizontal_scale = value / 100.0;
                }
            }
            "TL" => {
                if let Some(value) = operand_number(document, operands, 0) {
                    state.text.leading = value;
                }
            }
            "Ts" => {
                if let Some(value) = operand_number(document, operands, 0) {
                    state.text.rise = value;
                }
            }
            "Tr" => {
                if let Some(value) = operand_number(document, operands, 0) {
                    state.text.render_mode = value as i64;
                }
            }
            "Td" | "TD" => {
                if let Some(values) = numbers_operands(document, operands, 2) {
                    if operation.operator == "TD" {
                        state.text.leading = -values[1];
                    }
                    if let Some(text) = text.as_mut() {
                        text.translate_line(values[0], values[1]);
                    }
                }
            }
            "Tm" => {
                if let Some(values) = numbers_operands(document, operands, 6) {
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
                if let Some(bytes) = operands.first().and_then(string_operand) {
                    paint_text(&mut text, &state, layers, sink, bytes);
                }
            }
            "'" => {
                let leading = state.text.leading;
                if let Some(text_object) = text.as_mut() {
                    text_object.translate_line(0.0, -leading);
                }
                if let Some(bytes) = operands.first().and_then(string_operand) {
                    paint_text(&mut text, &state, layers, sink, bytes);
                }
            }
            "\"" => {
                if let Some(value) = operand_number(document, operands, 0) {
                    state.text.word_spacing = value;
                }
                if let Some(value) = operand_number(document, operands, 1) {
                    state.text.char_spacing = value;
                }
                let leading = state.text.leading;
                if let Some(text_object) = text.as_mut() {
                    text_object.translate_line(0.0, -leading);
                }
                if let Some(bytes) = operands.get(2).and_then(string_operand) {
                    paint_text(&mut text, &state, layers, sink, bytes);
                }
            }
            "TJ" => {
                if let Some(Object::Array(items)) = operands.first() {
                    for item in items {
                        if let Some(bytes) = string_operand(item) {
                            paint_text(&mut text, &state, layers, sink, bytes);
                        } else if let Some(amount) = number_of(document, item) {
                            if let Some(text_object) = text.as_mut() {
                                adjust_position(
                                    text_object,
                                    amount,
                                    &state.text,
                                );
                            }
                        }
                    }
                }
            }
            "q" => saved.push(state.clone()),
            "Q" => {
                if let Some(previous) = saved.pop() {
                    state = previous;
                }
            }
            "cm" => {
                if let Some(values) = matrix_operands(document, operands) {
                    state.ctm = state.ctm * pdf_matrix(&values);
                }
            }
            "d" => {
                if let Some(pattern) = operands.first() {
                    if let Ok(items) = pattern.as_array() {
                        state.dash = items
                            .iter()
                            .filter_map(|item| number_of(document, item))
                            .collect();
                        state.dash_phase = operands
                            .get(1)
                            .and_then(|item| number_of(document, item))
                            .unwrap_or(0.0);
                    }
                }
            }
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
                if let Some(values) = points_operands(document, operands, 3) {
                    path.cubic_to(values[0], values[1], values[2], &state.ctm);
                }
            }
            "v" => {
                if let Some(values) = points_operands(document, operands, 2) {
                    let current = path.current.unwrap_or(values[0]);
                    path.cubic_to(current, values[0], values[1], &state.ctm);
                }
            }
            "y" => {
                if let Some(values) = points_operands(document, operands, 2) {
                    path.cubic_to(values[0], values[1], values[1], &state.ctm);
                }
            }
            "h" => path.close(),
            "re" => {
                if let Some(values) = numbers_operands(document, operands, 4) {
                    path.rectangle(
                        values[0], values[1], values[2], values[3], &state.ctm,
                    );
                }
            }
            "s" => {
                path.close();
                paint(&mut path, &state, sink, layers);
            }
            "b" | "b*" => {
                path.close();
                paint(&mut path, &state, sink, layers);
            }
            "S" | "f" | "F" | "f*" | "B" | "B*" => {
                paint(&mut path, &state, sink, layers);
            }
            "n" => path.clear(),
            "Do" => {
                if let Some(Object::Name(name)) = operands.first() {
                    paint_xobject(
                        document, name, resources, &state, layers, sink, depth,
                    );
                }
            }
            "BDC" => {
                let layer = marked_content_layer(document, resources, operands);
                layers.push(layer);
            }
            "BMC" => layers.push(None),
            "EMC" => {
                layers.pop();
            }
            "BI" => sink.issue("inline images are skipped"),
            _ => {}
        }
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

fn paint_text(
    text: &mut Option<TextObject>,
    state: &GState,
    layers: &[Option<String>],
    sink: &mut PageSink,
    bytes: &[u8],
) {
    let Some(text_object) = text.as_mut() else {
        return;
    };
    let layer = effective_layer(layers);
    let geometry = sink.geometry(&layer);
    show_text(text_object, &state.text, &state.ctm, bytes, geometry);
}

fn paint(
    path: &mut PathBuilder,
    state: &GState,
    sink: &mut PageSink,
    layers: &[Option<String>],
) {
    if path.is_empty() {
        path.clear();
        return;
    }
    let layer = effective_layer(layers);
    let geometry = sink.geometry(&layer);
    let scale = ctm_scale(&state.ctm);
    let pattern: Vec<f64> =
        if scale > 0.0 && state.dash.iter().all(|value| *value > 0.0) {
            state.dash.iter().map(|value| value * scale).collect()
        } else {
            Vec::new()
        };
    let phase = state.dash_phase * scale;
    for subpath in path.take() {
        dash::emit(geometry, &subpath, &pattern, phase);
    }
}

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
    let property = operands.get(1)?;
    layer_for_property(document, resources, property)
}

fn paint_xobject(
    document: &Document,
    name: &[u8],
    resources: Option<&Dictionary>,
    state: &GState,
    layers: &mut Vec<Option<String>>,
    sink: &mut PageSink,
    depth: usize,
) {
    if depth >= MAX_FORM_DEPTH {
        sink.issue("form XObjects are nested too deeply");
        return;
    }
    let Some(resources) = resources else {
        return;
    };
    let Ok(xobjects) = resources.get_deref(b"XObject", document) else {
        return;
    };
    let Object::Dictionary(xobjects) = xobjects else {
        return;
    };
    let Ok(object) = xobjects.get_deref(name, document) else {
        return;
    };
    let stream = match object {
        Object::Stream(stream) => stream,
        _ => return,
    };
    if subtype(document, stream) == Some(b"Image".to_vec()) {
        return;
    }
    if subtype(document, stream) != Some(b"Form".to_vec()) {
        return;
    }

    let form_state = GState {
        ctm: state.ctm * form_matrix(document, &stream.dict),
        dash: state.dash.clone(),
        dash_phase: state.dash_phase,
        text: state.text.clone(),
    };
    let form_resources = match stream.dict.get_deref(b"Resources", document) {
        Ok(Object::Dictionary(dictionary)) => Some(dictionary),
        _ => Some(resources),
    };
    let content = match stream
        .decompressed_content_with_limit(MAX_CONTENT_BYTES)
    {
        Ok(content) => content,
        Err(error) => {
            sink.issue(&format!("form XObject could not be decoded: {error}"));
            return;
        }
    };
    interpret(
        document,
        &content,
        form_resources,
        &form_state,
        layers,
        sink,
        depth + 1,
    );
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

/// The average scale factor of a transform, used for dash lengths.
fn ctm_scale(matrix: &Matrix) -> f64 {
    let (scale_x, scale_y) = matrix.abs_scale();
    (scale_x * scale_y).sqrt()
}

fn pdf_matrix(values: &[f64]) -> Matrix {
    Matrix::from_cols_arrays([
        [values[0], values[2], values[4]],
        [values[1], values[3], values[5]],
        [0.0, 0.0, 1.0],
    ])
}

fn page_rotation(document: &Document, page_id: ObjectId) -> i64 {
    let mut current = page_id;
    for _ in 0..32 {
        let Ok(dictionary) = document.get_dictionary(current) else {
            break;
        };
        if let Ok(rotation) = dictionary.get_deref(b"Rotate", document) {
            if let Ok(value) = rotation.as_i64() {
                return value.rem_euclid(360);
            }
        }
        match dictionary.get(b"Parent") {
            Ok(Object::Reference(parent)) => current = *parent,
            _ => break,
        }
    }
    0
}

fn matrix_operands(
    document: &Document,
    operands: &[Object],
) -> Option<Vec<f64>> {
    numbers_operands(document, operands, 6)
}

fn point_operands(
    document: &Document,
    operands: &[Object],
) -> Option<(f64, f64)> {
    let x = number_of(document, operands.first()?)?;
    let y = number_of(document, operands.get(1)?)?;
    Some((x, y))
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

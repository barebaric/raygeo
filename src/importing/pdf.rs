//! The PDF import through the generic pipeline.

use crate::error::RaygeoError;
use crate::formats::pdf::content::{PdfIssue, PdfIssueCode};
use crate::formats::pdf::{self, POINTS_TO_MM};
use crate::geo::geometry::Geometry;
use crate::geo::types::Rect;

use super::layout;
use super::{
    ImportGroup, ImportManifest, ImportMode, ImportNode, ImportNotice,
    ImportNoticeCode, ImportResult, ImportShape, ImportSpec, LayerGeometry,
    LayerImportMode, LayerInfo, LayoutItem, ParsedDocument, VectorizedDocument,
};

/// The virtual layer id used for content that has no source layer.
const DEFAULT_LAYER: &str = "__default__";

pub(crate) fn import(data: &[u8], spec: &ImportSpec) -> ImportResult {
    let info = match pdf::info::read_info(data) {
        Ok(info) => info,
        Err(error) => {
            return ImportResult::failure(code_of(&error), error.to_string());
        }
    };
    let layers = match pdf::info::read_layers(data) {
        Ok(layers) => layers,
        Err(error) => {
            return ImportResult::failure(code_of(&error), error.to_string());
        }
    };

    let manifest = ImportManifest {
        layers: layers
            .iter()
            .map(|layer| LayerInfo {
                id: layer.name.clone(),
                name: layer.name.clone(),
                color: None,
                default_active: layer.default_active,
                feature_count: None,
            })
            .collect(),
        natural_size_mm: Some((
            info.width_pt * POINTS_TO_MM,
            info.height_pt * POINTS_TO_MM,
        )),
        title: info.title,
        ..ImportManifest::default()
    };
    let stopped = |errors| ImportResult {
        manifest: manifest.clone(),
        parsed: None,
        vectorized: None,
        layout: Vec::new(),
        warnings: Vec::new(),
        errors,
    };

    if spec.mode == ImportMode::Trace {
        return stopped(vec![ImportNotice::new(
            ImportNoticeCode::ModeUnsupported,
            "PDF trace vectorization is not part of the format reader",
        )]);
    }
    if info.page_count == 0 {
        return stopped(vec![ImportNotice::new(
            ImportNoticeCode::NoPages,
            "PDF file contains no pages",
        )]);
    }

    let read = match pdf::content::read_page_geometry_with_forms(data, 0) {
        Ok(read) => read,
        Err(error) => {
            return stopped(vec![ImportNotice::new(
                code_of(&error),
                error.to_string(),
            )]);
        }
    };
    let page = &read.output;

    let mut warnings: Vec<ImportNotice> =
        page.issues.iter().map(notice_of).collect();
    let document_bounds = Rect::new(0.0, 0.0, page.width_pt, page.height_pt);
    let world_frame = Rect::new(
        0.0,
        0.0,
        page.width_pt * POINTS_TO_MM,
        page.height_pt * POINTS_TO_MM,
    );

    let mut parsed = ParsedDocument {
        document_bounds,
        native_unit_to_mm: POINTS_TO_MM,
        is_y_down: false,
        layers: Vec::new(),
        world_frame_of_reference: world_frame,
        background_world_transform: crate::geo::matrix::Matrix::identity(),
        untrimmed_document_bounds: None,
        geometry_is_relative_to_bounds: false,
        is_cropped_to_content: false,
    };
    parsed.background_world_transform = layout::calculate_layout_item(
        document_bounds,
        &parsed,
        Vec::new(),
        None,
        None,
        None,
        None,
    )
    .world_matrix;

    let mut layer_geometries: Vec<LayerGeometry> = Vec::new();
    for (name, geometry) in &page.layers {
        if geometry.is_empty() {
            continue;
        }
        let id = name.clone().unwrap_or_else(|| DEFAULT_LAYER.to_string());
        layer_geometries.push(LayerGeometry {
            layer_id: id.clone(),
            name: id,
            content_bounds: document_bounds,
            color: None,
        });
    }
    if layer_geometries.is_empty() {
        layer_geometries.push(LayerGeometry {
            layer_id: DEFAULT_LAYER.to_string(),
            name: DEFAULT_LAYER.to_string(),
            content_bounds: document_bounds,
            color: None,
        });
    }
    parsed.layers = layer_geometries;

    let page_layers = if page.layers.is_empty() {
        vec![(None, Geometry::new())]
    } else {
        page.layers.clone()
    };
    let vectorized = vectorize(&page_layers, &read, spec);
    let layout_items = layout_for(&read, &parsed, spec);

    if vectorized
        .geometries_by_layer
        .iter()
        .all(|(_, geometry)| geometry.is_empty())
    {
        warnings.push(ImportNotice::new(
            ImportNoticeCode::NoVectorGeometry,
            "PDF contains no vector geometry",
        ));
    }

    ImportResult {
        manifest,
        parsed: Some(parsed),
        vectorized: Some(vectorized),
        layout: layout_items,
        warnings,
        errors: Vec::new(),
    }
}

/// The notice code of an error from the format reader.
fn code_of(error: &RaygeoError) -> ImportNoticeCode {
    match error {
        RaygeoError::PdfEncrypted => ImportNoticeCode::Encrypted,
        _ => ImportNoticeCode::ImportFailed,
    }
}

/// The layout of a page, as a tree of the forms it paints.
///
/// A page without forms is laid out as it always was: one item per
/// layer. When it paints forms, each form becomes one item that holds
/// the forms painted inside it, and each layer's item for the content
/// outside the forms covers the rest, so the items together cover the
/// page without overlap.
///
/// A form is one unit whatever layers it draws on, so it is one item
/// with every covering layer, not one item per layer.
fn layout_for(
    read: &pdf::content::PageRead,
    parsed: &ParsedDocument,
    spec: &ImportSpec,
) -> Vec<LayoutItem> {
    if read.forms.is_empty() {
        return layout::calculate_layout(parsed, spec);
    }
    let active = spec.active_layer_ids.as_ref();
    let page_rect = parsed.document_bounds;
    let selected: Vec<&LayerGeometry> = parsed
        .layers
        .iter()
        .filter(|layer| active.is_none_or(|ids| ids.contains(&layer.layer_id)))
        .collect();
    if spec.layer_import_mode == LayerImportMode::Flatten {
        return layout::calculate_layout(parsed, spec);
    }

    let mut items = Vec::new();
    for layer in &selected {
        let own = layer_geometry(read, layer_key(&layer.layer_id));
        if !own.is_empty() {
            items.push(layout::calculate_layout_item(
                parsed.document_bounds,
                parsed,
                vec![layer.layer_id.clone()],
                layer.color.clone(),
                None,
                None,
                Some(own),
            ));
        }
    }
    for (index, form) in read.forms.iter().enumerate() {
        items.push(form_item(parsed, form, index, &selected, page_rect));
    }
    items
}

/// One form of a page, with the forms it paints inside it.
///
/// The form's own geometry is the part of it that the selected layers
/// reach. A layer that covers the whole form is named on the form; a
/// layer that reaches only part of it is named by the shape instead,
/// which is what keeps a layer's work to its own content.
fn form_item(
    parsed: &ParsedDocument,
    form: &pdf::content::PdfFormNode,
    index: usize,
    selected: &[&LayerGeometry],
    page_rect: Rect,
) -> LayoutItem {
    let children: Vec<LayoutItem> = form
        .children
        .iter()
        .enumerate()
        .map(|(child_index, child)| {
            let id = format!("pdf-form-{index}-{child_index}");
            form_item_at(parsed, child, &id, selected, page_rect)
        })
        .collect();
    let id = format!("pdf-form-{index}");
    let mut item = form_item_at(parsed, form, &id, selected, page_rect);
    item.children = children;
    item
}

/// The item for one form, without the forms inside it.
fn form_item_at(
    parsed: &ParsedDocument,
    form: &pdf::content::PdfFormNode,
    id: &str,
    selected: &[&LayerGeometry],
    page_rect: Rect,
) -> LayoutItem {
    let mut geometry = Geometry::new();
    let mut covering: Vec<String> = Vec::new();
    for layer in selected {
        let part = pdf::content::content_on_layer(
            form,
            layer_key(&layer.layer_id),
            page_rect,
        );
        if part.is_empty() {
            continue;
        }
        geometry.extend(&part);
        covering.push(layer.layer_id.clone());
    }
    let color = selected
        .iter()
        .find(|layer| covering.contains(&layer.layer_id))
        .and_then(|layer| layer.color.clone());
    let mut item = layout::calculate_layout_item(
        parsed.document_bounds,
        parsed,
        covering,
        color,
        Some(id.to_string()),
        Some(form.name.clone()),
        Some(geometry),
    );
    item.as_group = true;
    item
}

/// The optional-content layer a layer id stands for, if any.
///
/// A page's content outside every optional-content group is reported
/// under the default layer's id, so it is looked up with no layer name.
fn layer_key(layer_id: &str) -> Option<&str> {
    if layer_id == DEFAULT_LAYER {
        None
    } else {
        Some(layer_id)
    }
}

/// The geometry a page draws outside its forms, on one layer.
fn layer_geometry(
    read: &pdf::content::PageRead,
    layer: Option<&str>,
) -> Geometry {
    let mut geometry = Geometry::new();
    for (name, part) in &read.own_layers {
        if name.as_deref() == layer {
            geometry.extend(part);
        }
    }
    geometry
}

fn notice_of(issue: &PdfIssue) -> ImportNotice {
    ImportNotice {
        code: notice_code_of(issue.code),
        detail: issue.detail.clone(),
        message: issue.message(),
    }
}

/// The import-level code that stands for one reader issue.
fn notice_code_of(code: PdfIssueCode) -> ImportNoticeCode {
    match code {
        PdfIssueCode::ContentDamaged => ImportNoticeCode::ContentDamaged,
        PdfIssueCode::PageTooComplex => ImportNoticeCode::PageTooComplex,
        PdfIssueCode::FormRecursion => ImportNoticeCode::FormRecursion,
        PdfIssueCode::GraphicsStateDepth => {
            ImportNoticeCode::GraphicsStateDepth
        }
        PdfIssueCode::DottedLines => ImportNoticeCode::DottedLines,
        PdfIssueCode::InlineImages => ImportNoticeCode::InlineImages,
        PdfIssueCode::PageBoxDefaulted => ImportNoticeCode::PageBoxDefaulted,
        PdfIssueCode::FontNotEmbedded => ImportNoticeCode::FontNotEmbedded,
        PdfIssueCode::FontUnsupported => ImportNoticeCode::FontUnsupported,
        PdfIssueCode::TextUnsupported => ImportNoticeCode::TextUnsupported,
        PdfIssueCode::GlyphMissing => ImportNoticeCode::GlyphMissing,
    }
}

fn vectorize(
    layers: &[(Option<String>, Geometry)],
    read: &pdf::content::PageRead,
    spec: &ImportSpec,
) -> VectorizedDocument {
    let active = spec.active_layer_ids.as_ref();
    let split = spec.layer_import_mode != LayerImportMode::Flatten;
    let (nodes, layer_node_ids) = if split {
        form_tree(read, spec)
    } else {
        (Vec::new(), Vec::new())
    };

    if split {
        let mut geometries = Vec::new();
        for (name, geometry) in layers {
            let id = name.clone().unwrap_or_else(|| DEFAULT_LAYER.to_string());
            if !is_selected(&id, active) {
                continue;
            }
            geometries.push((id, geometry.clone()));
        }
        VectorizedDocument {
            geometries_by_layer: geometries,
            nodes,
            layer_node_ids,
        }
    } else {
        let mut merged = Geometry::new();
        for (name, geometry) in layers {
            let id = name.clone().unwrap_or_else(|| DEFAULT_LAYER.to_string());
            if !is_selected(&id, active) {
                continue;
            }
            merged.extend(geometry);
        }
        VectorizedDocument {
            geometries_by_layer: vec![(DEFAULT_LAYER.to_string(), merged)],
            nodes,
            layer_node_ids,
        }
    }
}

fn is_selected(id: &str, active: Option<&Vec<String>>) -> bool {
    active.is_none_or(|ids| ids.iter().any(|selected| selected == id))
}

/// The forms a page paints, as a tree, and the layers covering each node.
///
/// Each form becomes one node whatever layers it draws on: its own
/// content becomes one shape per layer, and the forms inside it become
/// nested nodes. A layer's entry lists every node it reaches, so a layer
/// can cover a form together with some of its children.
fn form_tree(
    read: &pdf::content::PageRead,
    spec: &ImportSpec,
) -> (Vec<ImportNode>, Vec<(String, Vec<String>)>) {
    let active = spec.active_layer_ids.as_ref();
    let mut covered: Vec<(String, Vec<String>)> = Vec::new();
    let nodes: Vec<ImportNode> = read
        .forms
        .iter()
        .enumerate()
        .map(|(index, form)| {
            let id = format!("pdf-form-{index}");
            form_node(form, &id, active, &mut covered)
        })
        .collect();
    (nodes, covered)
}

/// One form as a node, with the forms it paints inside it.
fn form_node(
    form: &pdf::content::PdfFormNode,
    id: &str,
    active: Option<&Vec<String>>,
    covered: &mut Vec<(String, Vec<String>)>,
) -> ImportNode {
    let mut children: Vec<ImportNode> = Vec::new();
    let mut covering: Vec<String> = Vec::new();
    for (layer, geometry) in &form.layers {
        let layer_id =
            layer.clone().unwrap_or_else(|| DEFAULT_LAYER.to_string());
        if !is_selected(&layer_id, active) || geometry.is_empty() {
            continue;
        }
        let shape_id = format!("{id}-{layer_id}");
        children.push(ImportNode::Shape(ImportShape {
            id: shape_id.clone(),
            geometry: geometry.clone(),
        }));
        record_covered(covered, &layer_id, &shape_id);
        covering.push(layer_id);
    }
    for (child_index, child) in form.children.iter().enumerate() {
        let child_id = format!("{id}-{child_index}");
        children.push(form_node(child, &child_id, active, covered));
    }
    for layer_id in &covering {
        record_covered(covered, layer_id, id);
    }
    ImportNode::Group(ImportGroup {
        id: id.to_string(),
        name: form.name.clone(),
        children,
    })
}

/// Record that a layer covers a node, once.
fn record_covered(
    covered: &mut Vec<(String, Vec<String>)>,
    layer_id: &str,
    node_id: &str,
) {
    let entry = match covered.iter_mut().find(|(id, _)| id == layer_id) {
        Some((_, node_ids)) => node_ids,
        None => {
            covered.push((layer_id.to_string(), Vec::new()));
            &mut covered.last_mut().expect("just pushed").1
        }
    };
    if !entry.iter().any(|existing| existing == node_id) {
        entry.push(node_id.to_string());
    }
}

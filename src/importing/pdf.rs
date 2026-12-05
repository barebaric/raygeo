//! The PDF import through the generic pipeline.

use crate::error::RaygeoError;
use crate::formats::pdf::content::PdfIssue;
use crate::formats::pdf::{self, POINTS_TO_MM};
use crate::geo::geometry::Geometry;
use crate::geo::types::Rect;

use super::layout;
use super::{
    ImportManifest, ImportMode, ImportNotice, ImportResult, ImportSpec,
    LayerGeometry, LayerImportMode, LayerInfo, LayoutItem, ParsedDocument,
    VectorizedDocument,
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
            "trace_unsupported",
            "PDF trace vectorization is not part of the format reader",
        )]);
    }
    if info.page_count == 0 {
        return stopped(vec![ImportNotice::new(
            "no_pages",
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
        None,
        None,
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
    let vectorized = vectorize(&page_layers, spec);
    let layout_items = layout_for(&read, &parsed, spec);

    if vectorized
        .geometries_by_layer
        .iter()
        .all(|(_, geometry)| geometry.is_empty())
    {
        warnings.push(ImportNotice::new(
            "no_vector_geometry",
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
fn code_of(error: &RaygeoError) -> &'static str {
    match error {
        RaygeoError::PdfEncrypted => "encrypted",
        _ => "import_failed",
    }
}

/// The layout of a page, one item per form and layer.
///
/// A page without forms is laid out as it always was: one item per
/// layer. When it paints forms, each form contributes one item per layer
/// its content reaches, and each layer's item for the content outside
/// the forms covers the rest, so the items together cover the page
/// without overlap. A form that paints other forms is placed as one
/// unit, with the content of those forms.
fn layout_for(
    read: &pdf::content::PageRead,
    parsed: &ParsedDocument,
    spec: &ImportSpec,
) -> Vec<LayoutItem> {
    if read.forms.is_empty() {
        return layout::calculate_layout(parsed, spec);
    }
    let active = spec.active_layer_ids.as_ref();
    let flatten = spec.layer_import_mode == LayerImportMode::Flatten;
    let page_rect = parsed.document_bounds;
    let selected: Vec<&LayerGeometry> = parsed
        .layers
        .iter()
        .filter(|layer| active.is_none_or(|ids| ids.contains(&layer.layer_id)))
        .collect();
    if flatten {
        return layout::calculate_layout(parsed, spec);
    }

    let mut items = Vec::new();
    for layer in &selected {
        let key = layer_key(&layer.layer_id);
        let own = layer_geometry(read, key);
        if !own.is_empty() {
            items.push(layout::calculate_layout_item(
                parsed.document_bounds,
                parsed,
                Some(layer.layer_id.clone()),
                Some(layer.name.clone()),
                layer.color.clone(),
                None,
                None,
                Some(own),
            ));
        }
        for (index, form) in read.forms.iter().enumerate() {
            let geometry = pdf::content::content_on_layer(form, key, page_rect);
            if geometry.is_empty() {
                continue;
            }
            items.push(layout::calculate_layout_item(
                parsed.document_bounds,
                parsed,
                Some(layer.layer_id.clone()),
                Some(layer.name.clone()),
                layer.color.clone(),
                Some(format!("pdf-form-{index}")),
                Some(form.name.clone()),
                Some(geometry),
            ));
        }
    }
    items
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
        code: issue.code.as_str().to_string(),
        detail: issue.detail.clone(),
        message: issue.message(),
    }
}

fn vectorize(
    layers: &[(Option<String>, Geometry)],
    spec: &ImportSpec,
) -> VectorizedDocument {
    let active = spec.active_layer_ids.as_ref();
    let split = spec.layer_import_mode != LayerImportMode::Flatten;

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
        }
    }
}

fn is_selected(id: &str, active: Option<&Vec<String>>) -> bool {
    active.is_none_or(|ids| ids.iter().any(|selected| selected == id))
}

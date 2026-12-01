//! The PDF import through the generic pipeline.

use crate::formats::pdf::{self, POINTS_TO_MM};
use crate::geo::geometry::Geometry;
use crate::geo::types::Rect;

use super::layout;
use super::{
    ImportManifest, ImportMode, ImportResult, ImportSpec, LayerGeometry,
    LayerImportMode, LayerInfo, ParsedDocument, VectorizedDocument,
};

/// The virtual layer id used for content that has no source layer.
const DEFAULT_LAYER: &str = "__default__";

pub(crate) fn import(data: &[u8], spec: &ImportSpec) -> ImportResult {
    let info = match pdf::read_info(data) {
        Ok(info) => info,
        Err(error) => {
            return ImportResult::failure(error.to_string());
        }
    };
    let layers = match pdf::read_layers(data) {
        Ok(layers) => layers,
        Err(error) => {
            return ImportResult::failure(error.to_string());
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

    if spec.mode == ImportMode::Trace {
        return ImportResult {
            manifest,
            parsed: None,
            vectorized: None,
            layout: Vec::new(),
            warnings: Vec::new(),
            errors: vec![
                "PDF trace vectorization is not part of the format reader"
                    .to_string(),
            ],
        };
    }

    let page = match pdf::read_page_geometry(data, 0) {
        Ok(page) => page,
        Err(error) => {
            return ImportResult {
                manifest,
                parsed: None,
                vectorized: None,
                layout: Vec::new(),
                warnings: Vec::new(),
                errors: vec![error.to_string()],
            };
        }
    };

    let mut warnings = page.issues.clone();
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
    let layout_items = layout::calculate_layout(&parsed, &vectorized, spec);

    if vectorized
        .geometries_by_layer
        .iter()
        .all(|(_, geometry)| geometry.is_empty())
    {
        warnings.push("PDF contains no vector geometry".to_string());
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
            if let Some(active) = active {
                if !active.contains(&id) {
                    continue;
                }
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
            if let Some(active) = active {
                if !active.contains(&id) {
                    continue;
                }
            }
            merged.extend(geometry);
        }
        VectorizedDocument {
            geometries_by_layer: vec![(DEFAULT_LAYER.to_string(), merged)],
        }
    }
}

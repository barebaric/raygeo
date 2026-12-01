//! Layout calculation: native coordinates to world millimetres.
//!
//! The mapping goes through a normalized unit square so the embedding
//! application can keep a workpiece's shape independent of its size and
//! position. The intermediate square is always Y-up, from (0, 0) to
//! (1, 1); Y-down sources are flipped here.

use crate::geo::matrix::Matrix;
use crate::geo::types::Rect;

use super::{
    ImportSpec, LayerGeometry, LayerImportMode, LayoutItem, ParsedDocument,
    VectorizedDocument,
};

/// Computes the layout items for a parsed document.
///
/// An empty layer still produces an item, matching the way the
/// embedding application has always imported empty layers. When a layer
/// filter matches nothing, the document bounds are laid out as a single
/// item instead.
pub fn calculate_layout(
    parsed: &ParsedDocument,
    _vectorized: &VectorizedDocument,
    spec: &ImportSpec,
) -> Vec<LayoutItem> {
    let split = spec.layer_import_mode != LayerImportMode::Flatten;
    if split {
        let active = spec.active_layer_ids.as_ref();
        let mut items = Vec::new();
        for layer in &parsed.layers {
            if let Some(active) = active {
                if !active.contains(&layer.layer_id) {
                    continue;
                }
            }
            items.push(calculate_layout_item(
                layer.content_bounds,
                parsed,
                Some(layer.layer_id.clone()),
                Some(layer.name.clone()),
                layer.color.clone(),
                None,
                None,
                None,
            ));
        }
        if items.is_empty() {
            items.push(calculate_layout_item(
                parsed.document_bounds,
                parsed,
                None,
                None,
                None,
                None,
                None,
                None,
            ));
        }
        items
    } else {
        let bounds =
            union_bounds(&parsed.layers).unwrap_or(parsed.document_bounds);
        vec![calculate_layout_item(
            bounds, parsed, None, None, None, None, None, None,
        )]
    }
}

/// Computes one layout item for a native-coordinate bounding box.
#[allow(clippy::too_many_arguments)]
pub fn calculate_layout_item(
    bounds: Rect,
    parsed: &ParsedDocument,
    layer_id: Option<String>,
    layer_name: Option<String>,
    color: Option<String>,
    group_id: Option<String>,
    group_name: Option<String>,
    geometry: Option<crate::geo::geometry::Geometry>,
) -> LayoutItem {
    let mut bx = bounds.min.x;
    let mut by = bounds.min.y;
    let mut width = bounds.max.x - bounds.min.x;
    let mut height = bounds.max.y - bounds.min.y;

    if width <= 0.0 {
        width = 1.0;
        bx -= 0.5;
    }
    if height <= 0.0 {
        height = 1.0;
        by -= 0.5;
    }

    let mut normalization = Matrix::from_scale(1.0 / width, 1.0 / height);
    if !parsed.geometry_is_relative_to_bounds {
        normalization = normalization * Matrix::from_translation(-bx, -by);
    }
    if parsed.is_y_down {
        let flip =
            Matrix::from_translation(0.0, 1.0) * Matrix::from_scale(1.0, -1.0);
        normalization = flip * normalization;
    }

    let width_mm = width * parsed.native_unit_to_mm;
    let height_mm = height * parsed.native_unit_to_mm;
    let position_x_mm = bx * parsed.native_unit_to_mm;

    let reference = parsed
        .untrimmed_document_bounds
        .unwrap_or(parsed.document_bounds);
    let reference_height = reference.max.y - reference.min.y;
    let position_y_mm = if parsed.is_y_down {
        let distance_from_bottom =
            reference_height - ((by - reference.min.y) + height);
        distance_from_bottom * parsed.native_unit_to_mm
    } else {
        by * parsed.native_unit_to_mm
    };

    let world = Matrix::from_translation(position_x_mm, position_y_mm)
        * Matrix::from_scale(width_mm, height_mm);

    LayoutItem {
        layer_id,
        layer_name,
        color,
        world_matrix: world,
        normalization_matrix: normalization,
        crop_window: Rect::new(bx, by, bx + width, by + height),
        group_id,
        group_name,
        geometry,
    }
}

fn union_bounds(layers: &[LayerGeometry]) -> Option<Rect> {
    let mut layers = layers.iter();
    let first = layers.next()?;
    let mut rect = first.content_bounds;
    for layer in layers {
        let bounds = layer.content_bounds;
        rect.min.x = rect.min.x.min(bounds.min.x);
        rect.min.y = rect.min.y.min(bounds.min.y);
        rect.max.x = rect.max.x.max(bounds.max.x);
        rect.max.y = rect.max.y.max(bounds.max.y);
    }
    Some(rect)
}

//! Contour assembler: trace vector outlines into Ops.
//!
//! Pure-Rust core. The Python `contour` pyfunction in
//! `crate::python::ops::assembly::contour` is a thin wrapper that
//! calls [`assemble_contour`] and packs the result into a
//! [`PyAssemblyResult`](crate::python::ops::assembly::result::PyAssemblyResult).
//!
//! The [`ContourSpec`] struct implements the [`Assembler`] trait so
//! callers can dispatch to it without knowing the concrete parameter
//! set.

use bitflags::bitflags;

use crate::error::RaygeoResult;
use crate::geo::algo::fitting::{fit_curves, linearize_geometry};
use crate::geo::algo::offset::grow_geometry;
use crate::geo::algo::overcut::apply_overcut;
use crate::geo::algo::topology::{
    normalize_winding_orders, remove_inner_edges,
    split_inner_and_outer_contours, split_into_contours,
};
use crate::geo::geometry::Geometry;
use crate::geo::types::{Point3D, Polygon};
use crate::ops::assembly::result::AssemblyMeta;
use crate::ops::assembly::{wrap_vector_outline, AssembleCtx, Assembler};
use crate::ops::container::Ops;
use crate::ops::part::FaceState;
use crate::ops::types::ToolPose;

bitflags! {
    /// Which source contour classes the contour assembler emits.
    ///
    /// Values combine with bitwise operators: for example
    /// `OUTERMOST | NESTED` keeps outer solids and holes, while
    /// `ALL` keeps every class. [`ContourSelection::ALL`] is the
    /// default.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub struct ContourSelection: u8 {
        /// Outer closed contours (even nesting depth).
        const OUTERMOST = 0b001;
        /// Nested closed contours (odd nesting depth, i.e. holes).
        const NESTED = 0b010;
        /// Open contours.
        const OPEN = 0b100;
        /// Every contour class.
        const ALL = 0b111;
    }
}

impl Default for ContourSelection {
    fn default() -> Self {
        Self::ALL
    }
}

/// Spec for the contour assembler.
///
/// Mirrors the parameter list of [`assemble_contour`]. Held as
/// `Box<dyn Assembler>` by callers that drive the trait.
#[derive(Clone, Debug)]
pub struct ContourSpec {
    pub offset_mm: f64,
    pub cut_side: String,
    pub overcut: f64,
    pub cut_order: String,
    /// Deprecated: prefer [`ContourSpec::operates_on`].
    pub remove_inner: bool,
    /// Selected contour classes.
    pub operates_on: ContourSelection,
    pub arc_tolerance: f64,
    pub allow_arcs: bool,
    pub supports_curves: bool,
}

impl Assembler for ContourSpec {
    fn assemble(&self, ctx: &mut AssembleCtx) -> Result<AssemblyMeta, String> {
        ctx.callbacks.report_progress(0.0, "contour: assemble");
        if ctx.callbacks.is_cancelled() {
            return Err("cancelled".to_string());
        }
        let (ops, meta, cut_polygons) = assemble_contour(
            ctx.face,
            self.offset_mm,
            &self.cut_side,
            self.overcut,
            &self.cut_order,
            self.remove_inner,
            self.operates_on,
            self.arc_tolerance,
            self.allow_arcs,
            self.supports_curves,
        )
        .map_err(|e| e.to_string())?;
        if ctx.callbacks.is_cancelled() {
            return Err("cancelled".to_string());
        }
        ctx.trace.append_ops(&ops);
        ctx.emit_vector_effect(cut_polygons.clone(), None, None);
        ctx.emit_outline_burn(&cut_polygons);
        ctx.callbacks.report_progress(1.0, "contour: done");
        Ok(meta)
    }

    fn name(&self) -> &str {
        "contour"
    }

    fn boxed_clone(&self) -> Box<dyn Assembler> {
        Box::new(self.clone())
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// Compute the total signed offset for the given cut side.
///
/// ```text
/// centerline  -> 0
/// outside     -> +offset_mm
/// inside      -> -offset_mm
/// ```
pub fn compute_total_offset(offset_mm: f64, cut_side: &str) -> f64 {
    match cut_side.to_ascii_lowercase().as_str() {
        "outside" => offset_mm,
        "inside" => -offset_mm,
        _ => 0.0,
    }
}

/// Trace contours from `part.geometry` into an [`Ops`] sequence.
///
/// Extracts the vector geometry from `part`, computes the total offset
/// from offset / cut-side, applies it with winding-order
/// normalisation and offset fallback, selects the requested contour
/// classes, orders inner/outer contours, applies overcut, optionally
/// fits arcs and curves, and returns the result as an
/// `(Ops, AssemblyMeta, Vec<Polygon>)` triple — the third element is
/// the cut footprint polygons (empty when the part has no geometry).
///
/// `operates_on` selects which contour classes survive, as a
/// bitwise combination of [`ContourSelection::OUTERMOST`],
/// [`ContourSelection::NESTED`], and [`ContourSelection::OPEN`].
/// [`ContourSelection::ALL`] is the default and keeps everything.
/// The legacy `remove_inner` flag removes holes from the selected
/// result and is kept for compatibility; new callers should use
/// `operates_on`.
///
/// Returns empty `Ops` if the part has no geometry.
#[allow(clippy::too_many_arguments)]
pub fn assemble_contour(
    face: &FaceState,
    offset_mm: f64,
    cut_side: &str,
    overcut: f64,
    cut_order: &str,
    remove_inner: bool,
    operates_on: ContourSelection,
    arc_tolerance: f64,
    allow_arcs: bool,
    supports_curves: bool,
) -> RaygeoResult<(Ops, AssemblyMeta, Vec<Polygon>)> {
    let total_offset = compute_total_offset(offset_mm, cut_side);

    let source_geo = match face.geometry.clone() {
        Some(g) => g,
        None => {
            return Ok((
                Ops::new(),
                AssemblyMeta {
                    start: ToolPose {
                        pos: Point3D::ZERO,
                        heading: 0.0,
                    },
                    end: ToolPose {
                        pos: Point3D::ZERO,
                        heading: 0.0,
                    },
                },
                Vec::new(),
            ))
        }
    };

    // 1. Split into contours, separate closed from open.
    let all_contours = split_into_contours(&source_geo);
    let mut closed: Vec<Geometry> = Vec::new();
    let mut open: Vec<Geometry> = Vec::new();
    for c in &all_contours {
        if c.is_closed(1e-6) {
            closed.push(c.copy());
        } else {
            open.push(c.copy());
        }
    }

    // 2. Normalise winding orders so solids are CCW, holes are CW.
    //    This must happen before offset so that grow() shrinks holes
    //    and expands solids in the correct direction.
    let closed_refs: Vec<&Geometry> = closed.iter().collect();
    closed = normalize_winding_orders(&closed_refs);

    // 3. Build composite closed geometry
    let mut composite = Geometry::new();
    for c in &closed {
        composite.extend(c);
    }

    // 4. Apply offset to closed contours (open contours skip offset).
    let offset_applied = if total_offset.abs() > 1e-6 {
        let original_geo = composite.copy();
        let grown_geo = grow_geometry(&composite, total_offset);
        // Fallback: if offset produces empty geometry, keep original.
        if grown_geo.is_empty() && !original_geo.is_empty() {
            original_geo
        } else {
            grown_geo
        }
    } else {
        composite
    };

    // 5. Re-append open contours (they were never offset).
    let mut geo = offset_applied;
    for c in &open {
        geo.extend(c);
    }

    // 6. Keep only the requested contour classes. This is done after
    //    offsetting so that holes retain their material orientation.
    if operates_on != ContourSelection::ALL {
        geo = filter_by_operates_on(&geo, operates_on);
    }

    let zero_meta = || AssemblyMeta {
        start: ToolPose {
            pos: Point3D::ZERO,
            heading: 0.0,
        },
        end: ToolPose {
            pos: Point3D::ZERO,
            heading: 0.0,
        },
    };

    // 7. Handle remove_inner shortcut
    if remove_inner {
        geo = remove_inner_edges(&geo);
        if overcut > 0.0 {
            let contours = split_into_contours(&geo);
            let mut result = Geometry::new();
            for c in &contours {
                result.extend(&apply_overcut(c, overcut));
            }
            geo = result;
        }
        let cut_polygons = cut_polygons_of(&geo, arc_tolerance);
        let ops = wrap_vector_outline(
            ops_from_geo(&geo, arc_tolerance, allow_arcs, supports_curves)?,
            "contour",
        );
        return Ok((ops, zero_meta(), cut_polygons));
    }

    if geo.is_empty() {
        return Ok((Ops::new(), zero_meta(), Vec::new()));
    }

    // 8. Re-split after offset, then order inner/outer
    let after = split_into_contours(&geo);
    let mut closed_after: Vec<&Geometry> = Vec::new();
    let mut open_after: Vec<&Geometry> = Vec::new();
    for c in &after {
        if c.is_closed(1e-6) {
            closed_after.push(c);
        } else {
            open_after.push(c);
        }
    }

    let mut ordered = Geometry::new();
    if !closed_after.is_empty() {
        let (inner, outer) = split_inner_and_outer_contours(&closed_after);
        let inner_first = cut_order.eq_ignore_ascii_case("inside_outside");
        let groups: &[&[usize]] = if inner_first {
            &[&inner, &outer]
        } else {
            &[&outer, &inner]
        };

        for group in groups {
            for &idx in *group {
                let mut contour = closed_after[idx].copy();
                if overcut > 0.0 {
                    contour = apply_overcut(&contour, overcut);
                }
                ordered.extend(&contour);
            }
        }
    }
    for c in &open_after {
        ordered.extend(c);
    }

    let cut_polygons = cut_polygons_of(&ordered, arc_tolerance);
    let ops = wrap_vector_outline(
        ops_from_geo(&ordered, arc_tolerance, allow_arcs, supports_curves)?,
        "contour",
    );
    Ok((ops, zero_meta(), cut_polygons))
}

/// Keep only the contour classes selected by `operates_on`.
///
/// Closed contours are classified with the same even-odd containment
/// rule as the cut-order grouping: even nesting depth is an outer
/// (solid) contour, odd depth is a nested (hole) contour. Open
/// contours form their own class. Any combination of the three
/// classes can be selected.
fn filter_by_operates_on(
    geometry: &Geometry,
    operates_on: ContourSelection,
) -> Geometry {
    if operates_on == ContourSelection::ALL {
        return geometry.copy();
    }

    let contours = split_into_contours(geometry);
    let mut filtered = Geometry::new();
    let closed: Vec<&Geometry> =
        contours.iter().filter(|c| c.is_closed(1e-6)).collect();

    if operates_on
        .intersects(ContourSelection::OUTERMOST | ContourSelection::NESTED)
        && !closed.is_empty()
    {
        let (inner, outer) = split_inner_and_outer_contours(&closed);
        let mut keep_closed = vec![false; closed.len()];
        if operates_on.contains(ContourSelection::OUTERMOST) {
            for idx in outer {
                keep_closed[idx] = true;
            }
        }
        if operates_on.contains(ContourSelection::NESTED) {
            for idx in inner {
                keep_closed[idx] = true;
            }
        }
        for (idx, contour) in closed.iter().enumerate() {
            if keep_closed[idx] {
                filtered.extend(contour);
            }
        }
    }

    if operates_on.contains(ContourSelection::OPEN) {
        for contour in &contours {
            if !contour.is_closed(1e-6) {
                filtered.extend(contour);
            }
        }
    }

    filtered.last_move_to = geometry.last_move_to;
    filtered
}

/// The cut footprint of the (offset) contour geometry as polygons.
///
/// MVP: the offset contour itself is the void boundary; kerf-aware
/// widening can refine this later.
fn cut_polygons_of(geo: &Geometry, arc_tolerance: f64) -> Vec<Polygon> {
    let tolerance = if arc_tolerance > 0.0 {
        arc_tolerance
    } else {
        0.01
    };
    geo.to_polygons(tolerance)
}

/// Convert geometry to Ops, optionally applying curve fitting.
fn ops_from_geo(
    geo: &Geometry,
    arc_tolerance: f64,
    allow_arcs: bool,
    supports_curves: bool,
) -> RaygeoResult<Ops> {
    if arc_tolerance <= 0.0 {
        return Ops::from_geometry(geo);
    }
    let apply_curves = allow_arcs || supports_curves;
    let new_data = if apply_curves {
        fit_curves(&geo.data, arc_tolerance, supports_curves, allow_arcs, None)
    } else {
        linearize_geometry(&geo.data, arc_tolerance)
    };
    let mut fitted = geo.copy();
    fitted.data = new_data;
    Ops::from_geometry(&fitted)
}

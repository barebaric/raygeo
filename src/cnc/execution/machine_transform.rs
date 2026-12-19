use std::any::Any;
use std::sync::Arc;

use glam::{DMat4, DVec4};

use crate::cnc::execution::callbacks::OpsCallbacksAdapter;
use crate::cnc::execution::specs::{
    AggregateOutput, MachineTransformSpec, RotaryMappingSpec,
};
use crate::constants::EPSILON_COLLINEAR;
use crate::geo::shape::arc::linearize_arc;
use crate::geo::types::Point3D;
use crate::ops::assembly::AssemblyOutput;
use crate::ops::axis::Axis;
use crate::ops::callbacks::Callbacks as _;
use crate::ops::container::time::move_distance;
use crate::ops::container::Ops;
use crate::ops::transform::{TransformCtx, Transformer};
use crate::ops::types::{MarkerCmd, MoveCmd, OpCategory, OpNode, StateCmd};
use crate::pipeline::cache::CacheKey;
use crate::pipeline::completed::PipelineError;
use crate::pipeline::compute::{Compute, ComputeCtx};

/// Maximum deviation (mm) of a chord from the arc it stands in for
/// when a replacement-layer arc is split into straight segments.
/// Matches the tolerance used by the affine transform's arc
/// linearization.
const ARC_SPLIT_SAG: f64 = 0.1;

pub struct MachineTransformCompute {
    pub spec: MachineTransformSpec,
}

impl MachineTransformCompute {
    /// Apply the spec's post-transformers, in machine space, as the
    /// last machine-transform step.
    ///
    /// Commands inside a `LayerStart`/`LayerEnd` span (markers
    /// included) get that layer's transformer list; a layer without
    /// an entry — and commands outside any layer span — get the
    /// default list. Runs with an empty effective list are skipped
    /// without extracting the segment, so jobs that configure no
    /// post-transformers pay nothing.
    fn apply_post_transformers(&self, ctx: &ComputeCtx, ops: &mut Ops) {
        let n = ops.commands.len();
        let default_empty = self.spec.default_transformers.is_empty();
        let layer_map: std::collections::HashMap<&str, usize> = self
            .spec
            .layer_transformers
            .iter()
            .enumerate()
            .map(|(k, (uid, _))| (uid.as_str(), k))
            .collect();
        if default_empty && layer_map.is_empty() {
            return;
        }

        // Effective transformer-list key per command: 0 = default
        // list, k+1 = layer_transformers[k]. A layer's own
        // LayerStart/LayerEnd markers belong to the layer span.
        let mut keys: Vec<usize> = Vec::with_capacity(n);
        let mut current_layer: Option<&str> = None;
        for i in 0..n {
            if let OpCategory::Marker(cmd) = &ops.commands[i].category {
                match cmd {
                    MarkerCmd::LayerEnd(_) => {
                        keys.push(
                            current_layer
                                .and_then(|l| layer_map.get(l).copied())
                                .map_or(0, |k| k + 1),
                        );
                        current_layer = None;
                        continue;
                    }
                    MarkerCmd::LayerStart(uid) => current_layer = Some(uid),
                    _ => {}
                }
            }
            keys.push(
                current_layer
                    .and_then(|l| layer_map.get(l).copied())
                    .map_or(0, |k| k + 1),
            );
        }

        // Partition into maximal runs sharing one key, then apply
        // back-to-front so earlier indices stay valid when a
        // transformer changes the command count.
        let mut spans: Vec<(usize, usize, usize)> = Vec::new();
        let mut span_start = 0usize;
        for i in 1..=n {
            if i == n || keys[i] != keys[span_start] {
                spans.push((span_start, i, keys[span_start]));
                span_start = i;
            }
        }

        for &(start, end, key) in spans.iter().rev() {
            let list: &[Box<dyn Transformer>] = if key == 0 {
                &self.spec.default_transformers
            } else {
                &self.spec.layer_transformers[key - 1].1
            };
            if list.is_empty() || ctx.callbacks.is_cancelled() {
                continue;
            }
            let mut segment = ops.extract_range(start, end);
            apply_transformers_in_phase_order(&mut segment, list, ctx);
            ops.cmds_mut()
                .splice(start..end, segment.commands.iter().cloned());
        }
        ops.invalidate_time_cache();
    }

    /// Map every rotary layer's moves onto the rotary axis: the
    /// surface Y distance becomes degrees on the rotary extra axis
    /// and the endpoint Y becomes the cylinder-axis position, with
    /// the replaced axis zeroed for axis-replacement layers.
    ///
    /// Returns the surface length of every command, index-aligned
    /// with the resulting command list: the XY distance the move
    /// covers on the cylinder before mapping, or 0.0 for everything
    /// that does not carry a compensable surface distance.
    /// [`Self::apply_axis_replacement`] consumes these lengths to
    /// scale feeds; the two passes are separated by the
    /// world→machine and WCS transforms, so the alignment is only
    /// valid while no step in between has changed the command count.
    fn apply_rotary_mapping(&self, ops: &mut Ops) -> Vec<f64> {
        let layer_map = self.rotary_specs();
        if layer_map.is_empty() {
            return Vec::new();
        }

        let old = std::mem::take(ops.cmds_mut());
        let mut out: Vec<OpNode> = Vec::with_capacity(old.len());
        let mut lengths: Vec<f64> = Vec::with_capacity(old.len());
        let mut current_layer: Option<Arc<str>> = None;
        // The stream is assumed to start at the origin — the same
        // model the time estimator uses — so a layer that opens with
        // a cut move is still measured.
        let mut previous = Point3D::new(0.0, 0.0, 0.0);
        for node in old {
            if advance_layer(&node.category, &mut current_layer) {
                lengths.push(0.0);
                out.push(node);
                continue;
            }
            if !node.is_moving() {
                lengths.push(0.0);
                out.push(node);
                continue;
            }
            let rm =
                current_layer.as_deref().and_then(|uid| layer_map.get(uid));
            let Some(rm) = rm else {
                previous = node.end_point();
                lengths.push(0.0);
                out.push(node);
                continue;
            };
            if let Some(ends) = arc_split_ends(&node, previous, rm) {
                for end in ends {
                    previous = emit_mapped_move(
                        split_line_node(&node, end),
                        rm,
                        previous,
                        &mut out,
                        &mut lengths,
                    );
                }
                continue;
            }
            previous =
                emit_mapped_move(node, rm, previous, &mut out, &mut lengths);
        }
        *ops.cmds_mut() = out;
        ops.invalidate_time_cache();
        lengths
    }

    /// Apply the degrees→mm substitution of every axis-replacement
    /// layer and compensate feed rates for it.
    ///
    /// The substitution shrinks (or grows) a move's Y command
    /// distance by the factor
    /// `gear_ratio * mm_per_rotation / (pi * diameter)` relative to
    /// the surface distance recorded by
    /// [`Self::apply_rotary_mapping`]. Without compensation the
    /// controller would walk the shortened command distance at the
    /// unchanged feed, so the surface speed of rotary moves would
    /// exceed the programmed feed. Each cut move therefore gets a
    /// feed of `feed * command_length / surface_length` (rounded,
    /// at least 1 mm/min) emitted before the move, and the layer's
    /// modal feed is restored at `LayerEnd`. Rapids and true
    /// 4th-axis layers are left alone; when the surface lengths are
    /// no longer index-aligned (a transform in between split arcs
    /// into lines), compensation is skipped entirely rather than
    /// fed from wrong entries.
    fn apply_axis_replacement(&self, ops: &mut Ops, surface_lengths: &[f64]) {
        let layer_map = self.replacement_specs();
        if layer_map.is_empty() {
            return;
        }
        let lengths = if surface_lengths.len() == ops.commands.len() {
            Some(surface_lengths)
        } else {
            None
        };

        let old = std::mem::take(ops.cmds_mut());
        let mut out: Vec<OpNode> = Vec::with_capacity(old.len());
        let mut current_layer: Option<Arc<str>> = None;
        let mut current_feed: Option<i32> = None;
        // The feed rate the next cut would run at: the modal feed, or
        // whatever this pass itself has emitted most recently.
        let mut active_feed: Option<i32> = None;
        let mut last_final = Point3D::new(0.0, 0.0, 0.0);
        for (i, mut node) in old.into_iter().enumerate() {
            if let OpCategory::State(StateCmd::SetFeedRate(feed)) =
                &node.category
            {
                current_feed = Some(*feed);
                active_feed = Some(*feed);
            } else if let OpCategory::Marker(cmd) = &mut node.category {
                match cmd {
                    MarkerCmd::LayerStart(uid) => {
                        current_layer = Some(uid.clone());
                    }
                    MarkerCmd::LayerEnd(_) => {
                        // Restore the layer's modal feed while still
                        // inside the span, so the restore belongs to the
                        // layer for downstream span-based processing.
                        if active_feed != current_feed {
                            if let Some(feed) = current_feed {
                                out.push(OpNode::set_feed_rate(feed));
                                active_feed = current_feed;
                            }
                        }
                        current_layer = None;
                    }
                    _ => {}
                }
            } else if node.is_moving() {
                let is_rapid = matches!(
                    &node.category,
                    OpCategory::Moving {
                        cmd: MoveCmd::MoveTo,
                        ..
                    }
                );

                let rm =
                    current_layer.as_deref().and_then(|uid| layer_map.get(uid));
                let mut target: Option<i32> = None;
                if let Some(rm) = rm {
                    let rotary_axis = rotary_axis(rm);
                    let degrees = node.extra_axes().and_then(|ea| {
                        ea.iter()
                            .find(|(a, _)| *a == rotary_axis)
                            .map(|(_, v)| *v)
                    });
                    if let Some(degrees) = degrees {
                        replace_move_axes(&mut node, rm, rotary_axis, degrees);
                        let command_length = move_length(&node, last_final);
                        last_final = node.end_point();
                        if !is_rapid && rm.mm_per_rotation > 0.0 {
                            let surface_length = lengths
                                .and_then(|l| l.get(i).copied())
                                .unwrap_or(0.0);
                            target = compensated_feed(
                                current_feed,
                                surface_length,
                                command_length,
                            );
                        }
                    } else {
                        last_final = node.end_point();
                    }
                } else {
                    last_final = node.end_point();
                }

                // A cut runs at its compensated feed when there is
                // one, and at the modal feed otherwise. Emit exactly
                // the one transition node it needs (also restores the
                // modal feed for cuts that follow a compensated span
                // without a LayerEnd in between).
                if !is_rapid {
                    let effective = target.or(current_feed);
                    if effective != active_feed {
                        if let Some(feed) = effective {
                            out.push(OpNode::set_feed_rate(feed));
                            active_feed = Some(feed);
                        }
                    }
                }
            }
            out.push(node);
        }
        *ops.cmds_mut() = out;
        ops.invalidate_time_cache();
    }

    /// All rotary mappings by layer uid.
    fn rotary_specs(
        &self,
    ) -> std::collections::HashMap<&str, &RotaryMappingSpec> {
        self.spec
            .rotary_mappings
            .iter()
            .map(|rm| (rm.layer_uid.as_str(), rm))
            .collect()
    }

    /// The axis-replacement subset of [`Self::rotary_specs`].
    fn replacement_specs(
        &self,
    ) -> std::collections::HashMap<&str, &RotaryMappingSpec> {
        self.spec
            .rotary_mappings
            .iter()
            .filter(|rm| rm.replaced_axis.is_some())
            .map(|rm| (rm.layer_uid.as_str(), rm))
            .collect()
    }
}

impl Compute for MachineTransformCompute {
    fn run(
        &mut self,
        ctx: &mut ComputeCtx,
    ) -> Result<Box<dyn Any + Send + Sync>, PipelineError> {
        let upstream =
            ctx.deps.get(&self.spec.source_key).ok_or_else(|| {
                format!("missing dependency: {}", self.spec.source_key)
            })?;

        let agg_ops = upstream
            .downcast_ref::<AssemblyOutput>()
            .map(|a| &a.ops)
            .or_else(|| {
                upstream.downcast_ref::<AggregateOutput>().map(|a| &a.ops)
            })
            .ok_or_else(|| {
                format!("cannot get Ops from dep: {}", self.spec.source_key)
            })?;

        let time_estimate = upstream
            .downcast_ref::<AggregateOutput>()
            .and_then(|a| a.time_estimate);

        if ctx.callbacks.is_cancelled() {
            return Err(PipelineError::Cancelled);
        }

        let mut ops = agg_ops.clone();

        // 1. Linearize curves.
        if self.spec.linearize_curves {
            ops.linearize_curves();
        }

        // 2. Per-layer rotary mapping (Y→degrees, world-space).
        let surface_lengths = self.apply_rotary_mapping(&mut ops);

        // 3. World→machine + WCS + Z-flip.
        let w2m = array_to_dmat4(&self.spec.world_to_machine);

        // Apply the world→machine transform first, so that WCS
        // offsets (which are in machine coordinates) are subtracted
        // in the correct space.
        let mut pre_transform = w2m;

        // Z-flip composes on top of w2m.
        if self.spec.reverse_z {
            let z_flip = DMat4::from_cols(
                DVec4::new(1.0, 0.0, 0.0, 0.0),
                DVec4::new(0.0, 1.0, 0.0, 0.0),
                DVec4::new(0.0, 0.0, -1.0, 0.0),
                DVec4::new(0.0, 0.0, 0.0, 1.0),
            );
            pre_transform = z_flip * w2m;
        }

        if !is_identity(&pre_transform) {
            ops.transform(pre_transform);
        }

        // WCS offset subtraction — now in machine space, after w2m.
        if !self.spec.layer_wcs_offsets.is_empty() {
            let default = self.spec.default_wcs_offset;
            let offsets: Vec<(String, (f64, f64, f64))> = self
                .spec
                .layer_wcs_offsets
                .iter()
                .map(|(uid, off)| (uid.clone(), (off[0], off[1], off[2])))
                .collect();
            ops.translate_layers(
                (default[0], default[1], default[2]),
                Some(&offsets),
            );
        } else {
            let (ox, oy, oz) = (
                self.spec.default_wcs_offset[0],
                self.spec.default_wcs_offset[1],
                self.spec.default_wcs_offset[2],
            );
            if ox != 0.0 || oy != 0.0 || oz != 0.0 {
                let offset_matrix = DMat4::from_cols(
                    DVec4::new(1.0, 0.0, 0.0, 0.0),
                    DVec4::new(0.0, 1.0, 0.0, 0.0),
                    DVec4::new(0.0, 0.0, 1.0, 0.0),
                    DVec4::new(-ox, -oy, -oz, 1.0),
                );
                ops.transform(offset_matrix);
            }
        }

        // 4. AXIS_REPLACEMENT degrees→mm (per-layer, machine-space).
        self.apply_axis_replacement(&mut ops, &surface_lengths);

        // 5. Post-transformers (per-layer/default, machine-space).
        self.apply_post_transformers(ctx, &mut ops);
        Ok(Box::new(AggregateOutput { ops, time_estimate }))
    }

    fn source_keys(&self) -> Vec<String> {
        vec![self.spec.source_key.clone()]
    }

    fn cache_key(&self, tag: &str) -> Option<CacheKey> {
        Some(CacheKey::new(tag))
    }

    fn restore_from_cache(
        &mut self,
        cached: &(dyn Any + Send + Sync),
    ) -> Result<Box<dyn Any + Send + Sync>, PipelineError> {
        let output =
            cached.downcast_ref::<AggregateOutput>().ok_or_else(|| {
                PipelineError::Other(
                    "cache type mismatch: expected AggregateOutput".into(),
                )
            })?;
        Ok(Box::new(output.clone()))
    }

    fn prepare_cache_entry(
        &self,
        output: &(dyn Any + Send + Sync),
    ) -> Option<(Box<dyn Any + Send + Sync>, usize)> {
        let output = output.downcast_ref::<AggregateOutput>()?;
        let total =
            std::mem::size_of::<AggregateOutput>() + output.ops.heap_size();
        Some((Box::new(output.clone()), total))
    }

    fn name(&self) -> &str {
        "machine_transform"
    }
}

// ── Rotary mapping helpers ────────────────────────────────────────────

/// Consume *category* if it is a layer marker, updating the current
/// layer cursor. Returns whether the node was a layer marker.
fn advance_layer(
    category: &OpCategory,
    current_layer: &mut Option<Arc<str>>,
) -> bool {
    if let OpCategory::Marker(cmd) = category {
        match cmd {
            MarkerCmd::LayerStart(uid) => *current_layer = Some(uid.clone()),
            MarkerCmd::LayerEnd(_) => *current_layer = None,
            _ => {}
        }
        true
    } else {
        false
    }
}

/// The rotary extra axis of a mapping, defaulting to A for unknown
/// axis names.
fn rotary_axis(rm: &RotaryMappingSpec) -> Axis {
    Axis::from_str_name(&rm.rotary_axis).unwrap_or(Axis::A)
}

/// Whether moves on this layer carry a surface distance that feed
/// compensation must know about: axis replacement with a usable
/// travel per rotation.
fn measures_surface(rm: &RotaryMappingSpec) -> bool {
    rm.replaced_axis.is_some() && rm.mm_per_rotation > 0.0
}

/// Command-space mm per surface mm of a layer's Y substitution.
fn replacement_scale(rm: &RotaryMappingSpec) -> f64 {
    rm.gear_ratio * rm.mm_per_rotation / (rm.diameter * std::f64::consts::PI)
}

/// Ends of the chords that replace an arc move, when the layer's
/// substitution scales Y by a factor other than one: a scaled arc is
/// no longer circular, so the controller could not cut it as G2/G3.
/// Splitting keeps the path on the cylinder and the lengths
/// measurable. Returns `None` when the move is not an arc that needs
/// splitting.
fn arc_split_ends(
    node: &OpNode,
    start: Point3D,
    rm: &RotaryMappingSpec,
) -> Option<Vec<Point3D>> {
    if !measures_surface(rm) || (replacement_scale(rm) - 1.0).abs() <= 1e-9 {
        return None;
    }
    let OpCategory::Moving {
        end,
        cmd: MoveCmd::ArcTo(data),
    } = &node.category
    else {
        return None;
    };
    let normal = if data.cw {
        Point3D::new(0.0, 0.0, -1.0)
    } else {
        Point3D::new(0.0, 0.0, 1.0)
    };
    let center = Point3D::new(data.center.x, data.center.y, 0.0);
    let mut buf: Vec<(Point3D, Point3D)> = Vec::new();
    linearize_arc(*end, center, normal, start, ARC_SPLIT_SAG, &mut buf);
    let ends: Vec<Point3D> = buf.into_iter().map(|(_, p)| p).collect();
    if ends.is_empty() {
        Some(vec![*end])
    } else {
        Some(ends)
    }
}

/// A straight stand-in for one chord of a split arc, carrying the
/// arc's state and extra axes so the per-move mapping sees them.
fn split_line_node(arc: &OpNode, end: Point3D) -> OpNode {
    let extra = arc.extra_axes().map(|ea| ea.to_vec());
    let mut line = OpNode::line_to(end.x, end.y, end.z, extra);
    if let Some(state) = arc.state() {
        line.set_state(state.clone());
    }
    line
}

/// Measure, map and emit one move, returning its original endpoint.
/// The caller tracks surface positions, so the pre-mapping endpoint
/// is what must feed the next move's measurement.
fn emit_mapped_move(
    mut node: OpNode,
    rm: &RotaryMappingSpec,
    start: Point3D,
    out: &mut Vec<OpNode>,
    lengths: &mut Vec<f64>,
) -> Point3D {
    let surface = if measures_surface(rm) {
        move_length(&node, start)
    } else {
        0.0
    };
    let original_end = node.end_point();
    map_move_to_rotary(&mut node, rm, rotary_axis(rm));
    lengths.push(surface);
    out.push(node);
    original_end
}

/// Length (mm) of a move in the XY plane from *start*, using the
/// same measure as the time estimator.
fn move_length(node: &OpNode, start: Point3D) -> f64 {
    node.as_moving()
        .map(|(end, cmd)| move_distance(cmd, start, *end))
        .unwrap_or(0.0)
}

/// Surface-Y rotary mapping for one move: the endpoint's Y distance
/// becomes degrees on the rotary extra axis, the endpoint Y becomes
/// the cylinder-axis position (replaced axes zeroed) and auxiliary
/// points follow.
fn map_move_to_rotary(
    node: &mut OpNode,
    rm: &RotaryMappingSpec,
    rotary_axis: Axis,
) {
    let mut ea_vec: Vec<(Axis, f64)> =
        node.extra_axes().map(|ea| ea.to_vec()).unwrap_or_default();
    {
        let OpCategory::Moving { end, cmd } = &mut node.category else {
            return;
        };
        let degrees =
            mu_to_degrees(end.y, rm.diameter, rm.gear_ratio, rm.reverse);
        ea_vec.retain(|(a, _)| *a != rotary_axis);
        ea_vec.push((rotary_axis, degrees));

        end.y = rm.axis_position_3d[1] + end.x * rm.cylinder_dir[1];

        if let Some(ref replaced) = rm.replaced_axis {
            zero_axis(end, replaced);
        }

        match cmd {
            MoveCmd::BezierTo(data) => {
                data.control1.y = mu_to_degrees(
                    data.control1.y,
                    rm.diameter,
                    rm.gear_ratio,
                    rm.reverse,
                );
                data.control2.y = mu_to_degrees(
                    data.control2.y,
                    rm.diameter,
                    rm.gear_ratio,
                    rm.reverse,
                );
            }
            MoveCmd::QuadraticBezierTo { control } => {
                control.y = mu_to_degrees(
                    control.y,
                    rm.diameter,
                    rm.gear_ratio,
                    rm.reverse,
                );
            }
            MoveCmd::ArcTo(data) => {
                data.center.y = mu_to_degrees(
                    data.center.y,
                    rm.diameter,
                    rm.gear_ratio,
                    rm.reverse,
                );
            }
            _ => {}
        }
    }
    if ea_vec.is_empty() {
        node.clear_extra_axes();
    } else {
        node.set_extra_axes(Arc::from(ea_vec));
    }
}

// ── Axis replacement helpers ──────────────────────────────────────────

/// Degrees→mm substitution for one move: the replaced axis carries
/// the scaled travel, the rotary extra axis is dropped and auxiliary
/// points follow.
fn replace_move_axes(
    node: &mut OpNode,
    rm: &RotaryMappingSpec,
    rotary_axis: Axis,
    degrees: f64,
) {
    let mut ea_vec: Vec<(Axis, f64)> =
        node.extra_axes().map(|ea| ea.to_vec()).unwrap_or_default();
    {
        let OpCategory::Moving { end, cmd } = &mut node.category else {
            return;
        };
        let scaled = degrees_to_mm(degrees, rm.mm_per_rotation, rm.reverse);
        if let Some(ref replaced) = rm.replaced_axis {
            set_axis_value(end, replaced, scaled);
        }

        ea_vec.retain(|(a, _)| *a != rotary_axis);

        match cmd {
            MoveCmd::BezierTo(data) => {
                if let Some(ref replaced) = rm.replaced_axis {
                    let v1 = degrees_to_mm(
                        data.control1.y,
                        rm.mm_per_rotation,
                        rm.reverse,
                    );
                    let v2 = degrees_to_mm(
                        data.control2.y,
                        rm.mm_per_rotation,
                        rm.reverse,
                    );
                    if replaced == "Y" {
                        data.control1.y = v1;
                        data.control2.y = v2;
                    } else {
                        set_axis_value(&mut data.control1, replaced, v1);
                        set_axis_value(&mut data.control2, replaced, v2);
                        data.control1.y = 0.0;
                        data.control2.y = 0.0;
                    }
                }
            }
            MoveCmd::QuadraticBezierTo { control } => {
                if let Some(ref replaced) = rm.replaced_axis {
                    let v = degrees_to_mm(
                        control.y,
                        rm.mm_per_rotation,
                        rm.reverse,
                    );
                    if replaced == "Y" {
                        control.y = v;
                    } else {
                        set_axis_value(control, replaced, v);
                        control.y = 0.0;
                    }
                }
            }
            MoveCmd::ArcTo(data) => {
                if let Some(ref _replaced) = rm.replaced_axis {
                    data.center.y = degrees_to_mm(
                        data.center.y,
                        rm.mm_per_rotation,
                        rm.reverse,
                    );
                }
            }
            _ => {}
        }
    }
    if ea_vec.is_empty() {
        node.clear_extra_axes();
    } else {
        node.set_extra_axes(Arc::from(ea_vec));
    }
}

/// Feed rate (mm/min) that makes a command-space move of
/// `command_length` mm take as long as its `surface_length` mm
/// cylinder counterpart would at `feed`: the modal feed scaled by
/// the ratio of the two lengths, rounded and clamped to at least
/// 1 mm/min. Returns `None` when no feed is active or either length
/// is unusable (non-finite or degenerate).
fn compensated_feed(
    feed: Option<i32>,
    surface_length: f64,
    command_length: f64,
) -> Option<i32> {
    let feed = feed?;
    if !surface_length.is_finite()
        || !command_length.is_finite()
        || surface_length <= EPSILON_COLLINEAR
        || command_length <= EPSILON_COLLINEAR
    {
        return None;
    }
    let factor = command_length / surface_length;
    if !factor.is_finite() || factor <= 0.0 {
        return None;
    }
    Some(((feed as f64 * factor).round() as i32).max(1))
}

// ── Shared helpers ────────────────────────────────────────────────────

/// Apply *specs* to *ops* in [`Transformer::phase`] order.
///
/// Mirrors [`crate::ops::transform::apply_transformers`] but works
/// from shared spec references (the spec lists live in
/// [`MachineTransformSpec`]), polling cancellation and reporting
/// progress between transformers like the aggregate path does.
fn apply_transformers_in_phase_order(
    ops: &mut Ops,
    specs: &[Box<dyn Transformer>],
    ctx: &ComputeCtx,
) {
    let adapter = OpsCallbacksAdapter {
        inner: ctx.callbacks,
    };
    let mut ordered: Vec<&dyn Transformer> =
        specs.iter().map(|t| t.as_ref()).collect();
    ordered.sort_by_key(|t| t.phase());
    let total = ordered.len();
    for (i, transformer) in ordered.iter().enumerate() {
        if adapter.is_cancelled() {
            return;
        }
        let progress = if total == 0 {
            0.0
        } else {
            i as f64 / total as f64
        };
        adapter.report_progress(progress, transformer.name());
        let mut tctx = TransformCtx {
            ops,
            callbacks: &adapter,
        };
        transformer.apply(&mut tctx);
    }
}

fn mu_to_degrees(
    mu: f64,
    diameter: f64,
    gear_ratio: f64,
    reverse: bool,
) -> f64 {
    if diameter <= 0.0 {
        return 0.0;
    }
    let circumference = diameter * std::f64::consts::PI;
    let mut degrees = (mu / circumference) * 360.0 * gear_ratio;
    if reverse {
        degrees = -degrees;
    }
    degrees
}

fn degrees_to_mm(degrees: f64, mm_per_rotation: f64, reverse: bool) -> f64 {
    if mm_per_rotation <= 0.0 {
        return degrees;
    }
    let mut mm = degrees * mm_per_rotation / 360.0;
    if reverse {
        mm = -mm;
    }
    mm
}

fn array_to_dmat4(arr: &[[f64; 4]; 4]) -> DMat4 {
    DMat4::from_cols_array_2d(&[
        [arr[0][0], arr[1][0], arr[2][0], arr[3][0]],
        [arr[0][1], arr[1][1], arr[2][1], arr[3][1]],
        [arr[0][2], arr[1][2], arr[2][2], arr[3][2]],
        [arr[0][3], arr[1][3], arr[2][3], arr[3][3]],
    ])
}

fn is_identity(m: &DMat4) -> bool {
    let id = DMat4::IDENTITY;
    m.abs_diff_eq(id, 1e-12)
}

fn zero_axis(end: &mut Point3D, axis: &str) {
    match axis {
        "X" => end.x = 0.0,
        "Y" => end.y = 0.0,
        "Z" => end.z = 0.0,
        _ => {}
    }
}

fn set_axis_value(end: &mut Point3D, axis: &str, value: f64) {
    match axis {
        "X" => end.x = value,
        "Y" => end.y = value,
        "Z" => end.z = value,
        // Non-XYZ axes (A/B/C/U) are replaced axes that map to the Y
        // position in the 3-axis coordinate system, matching the
        // Python KinematicMapping.degrees_to_mm_pass behaviour
        // where _AXIS_TO_INDEX.get(non_xyz, 1) defaults to index 1 (Y).
        _ => end.y = value,
    }
}

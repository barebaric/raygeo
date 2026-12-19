use std::any::Any;
use std::sync::Arc;

use glam::{DMat4, DVec4};

use crate::cnc::execution::callbacks::OpsCallbacksAdapter;
use crate::cnc::execution::specs::{
    AggregateOutput, MachineTransformSpec, RotaryMappingSpec,
};
use crate::constants::EPSILON_COLLINEAR;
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

    fn apply_rotary_mapping(&self, ops: &mut Ops) -> Vec<f64> {
        let mut surface_lengths = vec![0.0; ops.commands.len()];
        let layer_map: std::collections::HashMap<&str, &RotaryMappingSpec> =
            self.spec
                .rotary_mappings
                .iter()
                .map(|rm| (rm.layer_uid.as_str(), rm))
                .collect();
        if layer_map.is_empty() {
            return surface_lengths;
        }

        let mut current_layer: Option<Arc<str>> = None;
        let mut last_original: Option<Point3D> = None;
        let mut i = 0;
        while i < ops.commands.len() {
            // Track layer markers.
            if let OpCategory::Marker(cmd) = &ops.commands[i].category {
                match cmd {
                    MarkerCmd::LayerStart(uid) => {
                        current_layer = Some(uid.clone())
                    }
                    MarkerCmd::LayerEnd(_) => current_layer = None,
                    _ => {}
                }
                i += 1;
                continue;
            }

            if !ops.commands[i].is_moving() {
                i += 1;
                continue;
            }

            let original_end = ops.commands[i].end_point();
            let previous_end = last_original;
            last_original = Some(original_end);

            let layer_uid = match &current_layer {
                Some(uid) => uid.as_ref(),
                None => {
                    i += 1;
                    continue;
                }
            };
            let rm = match layer_map.get(layer_uid) {
                Some(rm) => rm,
                None => {
                    i += 1;
                    continue;
                }
            };

            if rm.replaced_axis.is_some() && rm.mm_per_rotation > 0.0 {
                surface_lengths[i] = previous_end
                    .and_then(|p| {
                        ops.commands[i]
                            .as_moving()
                            .map(|(_, cmd)| move_distance(cmd, p, original_end))
                    })
                    .unwrap_or(0.0);
            }

            // Snapshot extra_axes before the mutable borrow.
            let mut ea_vec: Vec<(Axis, f64)> = ops.commands[i]
                .extra_axes()
                .map(|ea| ea.to_vec())
                .unwrap_or_default();
            let rotary_axis =
                Axis::from_str_name(&rm.rotary_axis).unwrap_or(Axis::A);

            // Mutate endpoint and control points.
            {
                let node = &mut ops.cmds_mut()[i];
                if let OpCategory::Moving { end, cmd } = &mut node.category {
                    let degrees = mu_to_degrees(
                        end.y,
                        rm.diameter,
                        rm.gear_ratio,
                        rm.reverse,
                    );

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
            }

            // Set extra_axes (mutable borrow released).
            if ea_vec.is_empty() {
                ops.cmds_mut()[i].clear_extra_axes();
            } else {
                ops.cmds_mut()[i].set_extra_axes(Arc::from(ea_vec));
            }

            i += 1;
        }

        ops.invalidate_time_cache();
        surface_lengths
    }

    fn apply_axis_replacement(&self, ops: &mut Ops, surface_lengths: &[f64]) {
        let layer_map: std::collections::HashMap<&str, &RotaryMappingSpec> =
            self.spec
                .rotary_mappings
                .iter()
                .filter(|rm| rm.replaced_axis.is_some())
                .map(|rm| (rm.layer_uid.as_str(), rm))
                .collect();
        if layer_map.is_empty() {
            return;
        }

        let mut current_layer: Option<Arc<str>> = None;
        let mut current_feed: Option<i32> = None;
        let mut last_final: Option<Point3D> = None;
        let mut compensated_feed_active = false;
        let mut insertions: Vec<(usize, i32)> = Vec::new();
        let mut i = 0;
        while i < ops.commands.len() {
            if let OpCategory::State(StateCmd::SetFeedRate(feed)) =
                &ops.commands[i].category
            {
                current_feed = Some(*feed);
                compensated_feed_active = false;
            }

            if let OpCategory::Marker(cmd) = &ops.commands[i].category {
                match cmd {
                    MarkerCmd::LayerStart(uid) => {
                        current_layer = Some(uid.clone());
                        compensated_feed_active = false;
                    }
                    MarkerCmd::LayerEnd(_) => {
                        if compensated_feed_active {
                            if let Some(feed) = current_feed {
                                insertions.push((i + 1, feed));
                            }
                        }
                        current_layer = None;
                        compensated_feed_active = false;
                    }
                    _ => {}
                }
                i += 1;
                continue;
            }

            if !ops.commands[i].is_moving() {
                i += 1;
                continue;
            }

            let command_end = ops.commands[i].end_point();
            let layer_uid = match &current_layer {
                Some(uid) => uid.as_ref(),
                None => {
                    last_final = Some(command_end);
                    i += 1;
                    continue;
                }
            };
            let rm = match layer_map.get(layer_uid) {
                Some(rm) => rm,
                None => {
                    last_final = Some(command_end);
                    i += 1;
                    continue;
                }
            };

            let rotary_axis =
                Axis::from_str_name(&rm.rotary_axis).unwrap_or(Axis::A);

            // Read degrees from extra_axes before mutable borrow.
            let degrees: Option<f64> =
                ops.commands[i].extra_axes().and_then(|ea| {
                    ea.iter().find(|(a, _)| *a == rotary_axis).map(|(_, v)| *v)
                });

            let Some(degrees) = degrees else {
                last_final = Some(command_end);
                i += 1;
                continue;
            };

            let scaled = degrees_to_mm(degrees, rm.mm_per_rotation, rm.reverse);
            let mut ea_vec: Vec<(Axis, f64)> = ops.commands[i]
                .extra_axes()
                .map(|ea| ea.to_vec())
                .unwrap_or_default();

            // Mutate endpoint and control points.
            {
                let node = &mut ops.cmds_mut()[i];
                if let OpCategory::Moving { end, cmd } = &mut node.category {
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
                                    set_axis_value(
                                        &mut data.control1,
                                        replaced,
                                        v1,
                                    );
                                    set_axis_value(
                                        &mut data.control2,
                                        replaced,
                                        v2,
                                    );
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
            }

            // Set extra_axes (mutable borrow released).
            if ea_vec.is_empty() {
                ops.cmds_mut()[i].clear_extra_axes();
            } else {
                ops.cmds_mut()[i].set_extra_axes(Arc::from(ea_vec));
            }

            let final_end = ops.commands[i].end_point();
            let previous_final = last_final.unwrap_or(final_end);
            let final_length = ops.commands[i]
                .as_moving()
                .map(|(_, cmd)| move_distance(cmd, previous_final, final_end))
                .unwrap_or(0.0);
            let surface_length = surface_lengths.get(i).copied().unwrap_or(0.0);
            let is_rapid = matches!(
                ops.commands[i].category,
                OpCategory::Moving {
                    cmd: MoveCmd::MoveTo,
                    ..
                }
            );

            if !is_rapid
                && rm.mm_per_rotation > 0.0
                && surface_length > EPSILON_COLLINEAR
                && final_length > EPSILON_COLLINEAR
                && final_length.is_finite()
                && surface_length.is_finite()
            {
                if let Some(feed) = current_feed {
                    let factor = final_length / surface_length;
                    if factor.is_finite() && factor > 0.0 {
                        let compensated_feed =
                            (feed as f64 * factor).round() as i32;
                        if compensated_feed != feed {
                            insertions.push((i, compensated_feed));
                            compensated_feed_active = true;
                        }
                    }
                }
            }

            last_final = Some(final_end);
            i += 1;
        }

        insertions.sort_by_key(|(position, _)| std::cmp::Reverse(*position));
        let cmds = ops.cmds_mut();
        for (position, feed) in insertions {
            let position = position.min(cmds.len());
            cmds.insert(position, OpNode::set_feed_rate(feed));
        }

        ops.invalidate_time_cache();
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

// ── Helpers ───────────────────────────────────────────────────────────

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

#[cfg(test)]
mod rotary_feed_tests {
    use super::MachineTransformCompute;
    use crate::cnc::execution::specs::{
        MachineTransformSpec, RotaryMappingSpec,
    };
    use crate::ops::container::Ops;
    use crate::ops::types::{MarkerCmd, MoveCmd, OpCategory, OpNode, StateCmd};

    fn test_spec() -> MachineTransformSpec {
        MachineTransformSpec {
            source_key: "test".to_string(),
            linearize_curves: false,
            world_to_machine: [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ],
            default_wcs_offset: [0.0, 0.0, 0.0],
            layer_wcs_offsets: vec![],
            reverse_z: false,
            rotary_mappings: vec![RotaryMappingSpec {
                layer_uid: "layer".to_string(),
                diameter: 40.0,
                gear_ratio: 1.0,
                reverse: false,
                axis_position_3d: [0.0, 0.0, 0.0],
                cylinder_dir: [1.0, 0.0, 0.0],
                rotary_axis: "Y".to_string(),
                replaced_axis: Some("Y".to_string()),
                mm_per_rotation: 40.0,
            }],
            default_transformers: vec![],
            layer_transformers: vec![],
        }
    }

    #[test]
    fn replacement_feed_scales_with_rotary_surface_distance() {
        let mut ops = Ops::new();
        {
            let cmds = ops.cmds_mut();
            cmds.push(OpNode {
                category: OpCategory::Marker(MarkerCmd::LayerStart(
                    "layer".into(),
                )),
                state: None,
                extra_axes: None,
            });
            cmds.push(OpNode::set_feed_rate(1000));
            cmds.push(OpNode::move_to(0.0, 0.0, 0.0, None));
            cmds.push(OpNode::line_to(0.0, 10.0, 0.0, None));
            cmds.push(OpNode {
                category: OpCategory::Marker(MarkerCmd::LayerEnd(
                    "layer".into(),
                )),
                state: None,
                extra_axes: None,
            });
        }

        let compute = MachineTransformCompute { spec: test_spec() };
        let surface_lengths = compute.apply_rotary_mapping(&mut ops);
        compute.apply_axis_replacement(&mut ops, &surface_lengths);

        let feeds: Vec<i32> = ops
            .commands
            .iter()
            .filter_map(|node| match &node.category {
                OpCategory::State(StateCmd::SetFeedRate(feed)) => Some(*feed),
                _ => None,
            })
            .collect();
        assert_eq!(feeds, vec![1000, 318, 1000]);

        let line_y = ops
            .commands
            .iter()
            .find_map(|node| match &node.category {
                OpCategory::Moving {
                    end,
                    cmd: MoveCmd::LineTo,
                } => Some(end.y),
                _ => None,
            })
            .expect("line move");
        let expected_y = 10.0 * 40.0 / (std::f64::consts::PI * 40.0);
        assert!((line_y - expected_y).abs() < 1e-6);
    }
}

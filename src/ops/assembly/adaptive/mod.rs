//! Adaptive Clearing orchestrator (forward-stepping walking path).
//!
//! Drives a [`Tool`] forward in a single continuous spiral from the seed
//! clearing to the pocket wall.  The cleared area is expanded **per step**
//! so the tool naturally spirals outward: each step's capsule blocks the
//! backward direction, and the angular engagement solver — aided by the
//! tool's heading momentum — steers into fresh material.
//!
//! The caller is responsible for pre-populating the `ClearedArea`
//! with entry polygons before invoking this module.

mod chain;
pub mod resume;
mod resume_core;
mod resume_envelope;
mod resume_frontier;
mod resume_island;
mod resume_mat;
mod resume_rest;
mod resume_segment;
mod resume_wall_hug;
pub mod routing;
mod routing_direct;
mod routing_frontier;
mod routing_mat;
mod routing_zhop;
mod stuck;
pub mod tool;
mod trace_helpers;
mod wallhug;

use crate::dbg_log;
use crate::error::{RaygeoError, RaygeoResult};
use crate::geo::algo::medial_axis::MedialAxis;
use crate::geo::algo::offset::compute_inset_region;
use crate::geo::shape::arc::normalize_angle_signed;
use crate::geo::shape::polygon::{
    get_polygon_area, get_polygon_centroid, get_polygon_signed_area,
    get_polygons_group_intersection, offset_polygon, JoinStyle,
};
use crate::geo::types::{Point3D, Polygon};
use crate::ops::assembly::result::AssemblyMeta;
use crate::ops::assembly::Tracelet;
use crate::ops::cut::stepper::step;
use crate::ops::cut::stepper::MAX_IT;
use crate::ops::cut::StepStatus;
use crate::ops::cut::StepperOptions;
use crate::ops::feature::region::find_regions;
use crate::ops::part::FaceState;
use crate::ops::state::State;
use crate::ops::types::CutDirection;
use crate::ops::types::ToolPose;
use prof_macros::prof;

use std::path::PathBuf;

use resume::{try_resume, ResumeCtx, MAX_RESUMES};
use tool::Tool;
use trace_helpers as th;
// ── Named constants ────────────────────────────────────────────────────

/// Maximum total steps before giving up (safety valve).
const MAX_TOTAL_STEPS: usize = 100_000;

// ── Spec ────────────────────────────────────────────────────────────

/// How travels between passes are routed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TravelMode {
    /// The router may travel through already-cleared area at cut
    /// height (direct, frontier and medial-axis strategies) and only
    /// retracts to `safe_z` when no cleared route exists. Fastest —
    /// but the emitted path alone does not show why a below-retract
    /// travel is safe.
    #[default]
    ClearedArea,
    /// Every travel retracts to `safe_z`, crosses at that height and
    /// re-enters at the plunge feed: the shape a consumer that cannot
    /// judge cleared area (a path-only verifier, a G-code readback)
    /// can check from the path alone.
    SafeZ,
}

/// Spec for the adaptive-clearing assembler.
///
/// Carries every parameter the adaptive-clearing orchestrator needs
/// (tool geometry, step sizes, engagement thresholds, optional
/// callback for cancellation). Implements
/// [`Assembler`](crate::ops::assembly::Assembler) by delegating to
/// [`adaptive_clearing`].
#[derive(Clone, Debug)]
pub struct AdaptiveClearingSpec {
    pub tool_radius: f64,
    pub step_over: f64,
    pub step_length: f64,
    pub target_z: f64,
    pub safe_z: f64,
    pub max_deflection_deg: f64,
    pub wall_margin: f64,
    pub area_tolerance: f64,
    /// Rotational direction of all cutting moves for the run.
    /// Constrains the stepper's deflection range and tells resume
    /// strategies which way the frontier winds.
    pub cut_direction: CutDirection,
    /// How travels between passes are routed (see [`TravelMode`]).
    pub travel_mode: TravelMode,
    /// Initial tool position.  When `None`, the starting position is
    /// auto-detected from the cleared-area frontier.
    pub start_pos: Option<Point3D>,
    /// Initial tool heading in radians.  When `None`, the heading is
    /// auto-detected as the frontier tangent that walks the cut direction
    /// at the starting position.
    pub start_heading: Option<f64>,
    /// How many steps to accumulate before committing cleared-area
    /// expansions.  Larger values reduce per‑step overhead at the cost
    /// of slightly stale engagement queries.  Default 20 is a good
    /// balance; reduce to 1 for best path quality.
    pub expansion_batch_size: usize,
    /// When set, write per-step trace records to this file for the
    /// Python inspector.
    pub trace_path: Option<PathBuf>,
    /// Tolerance for vertex simplification and clean-up (mm).
    /// Default 0.1.
    pub tolerance: f64,
    /// Optional callback checked periodically in the main loop.
    /// When it returns `true`, the operation is cancelled and a
    /// `RaygeoError::Cancelled` error is returned.
    pub cancel_check: Option<fn() -> bool>,
}

impl Default for AdaptiveClearingSpec {
    fn default() -> Self {
        Self {
            tool_radius: 3.0,
            step_over: 1.5,
            step_length: 0.6,
            target_z: -5.0,
            safe_z: 2.0,
            max_deflection_deg: 30.0,
            wall_margin: 0.0,
            area_tolerance: 1.0,
            cut_direction: CutDirection::Ccw,
            travel_mode: TravelMode::ClearedArea,
            start_pos: None,
            start_heading: None,
            expansion_batch_size: 20,
            trace_path: None,
            tolerance: 0.1,
            cancel_check: None,
        }
    }
}

impl crate::ops::assembly::Assembler for AdaptiveClearingSpec {
    fn assemble(
        &self,
        ctx: &mut crate::ops::assembly::AssembleCtx,
    ) -> Result<crate::ops::assembly::AssemblyMeta, String> {
        ctx.callbacks
            .report_progress(0.0, "adaptive_clearing: assemble");
        if ctx.callbacks.is_cancelled() {
            return Err("cancelled".to_string());
        }

        // Plan-time path: the intent calls this assembler once per
        // region, and the Compute stage has already swapped the face's
        // stock region for the region boundary.  Clear exactly that
        // region — no internal splitting.
        if ctx.region_boundary.is_some() {
            // An entry step normally seeds the cleared area with the
            // floor footprint it machined. When none did (e.g. a
            // degenerate entry path), seed from the region's largest
            // inscribed circle instead of silently skipping the whole
            // pass.
            if ctx.face.cleared.is_empty() {
                ctx.face.seed_from_largest_circle(self.tool_radius);
            }
            let meta = adaptive_clearing(ctx.face, ctx.trace, self, ctx.state)
                .map_err(|e| e.to_string())?;
            let fragments = ctx.face.cleared.fragments().to_vec();
            ctx.emit_vector_effect(fragments, None, Some(self.target_z));
            ctx.callbacks
                .report_progress(1.0, "adaptive_clearing: done");
            return Ok(meta);
        }

        // Runtime fallback: the whole face is the unit of work.  Try to
        // clear it in one pass first.  If that stalls (e.g. because a
        // narrow passage splits the face into wide sub-pockets the tool
        // cannot cross), fall back to processing each region separately
        // so each wide area is seeded and cleared independently.
        ctx.face.seed_from_largest_circle(self.tool_radius);
        let whole_meta =
            adaptive_clearing(ctx.face, ctx.trace, self, ctx.state);
        if let Ok(meta) = whole_meta {
            let fragments = ctx.face.cleared.fragments().to_vec();
            ctx.emit_vector_effect(fragments, None, Some(self.target_z));
            ctx.callbacks
                .report_progress(1.0, "adaptive_clearing: done");
            return Ok(meta);
        }
        let result = clear_by_regions(ctx, self, whole_meta.unwrap_err());
        if result.is_ok() {
            let fragments = ctx.face.cleared.fragments().to_vec();
            ctx.emit_vector_effect(fragments, None, Some(self.target_z));
        }
        result
    }

    fn name(&self) -> &str {
        "adaptive_clearing"
    }

    fn restore_cache(
        &self,
        cached: &crate::ops::assembly::AssemblyOutput,
    ) -> Option<crate::ops::assembly::AssemblyOutput> {
        Some(cached.clone())
    }

    fn store_cache(
        &self,
        output: &crate::ops::assembly::AssemblyOutput,
    ) -> Option<crate::ops::assembly::AssemblyOutput> {
        Some(crate::ops::assembly::AssemblyOutput {
            ops: output.ops.copy(),
            is_scalable: output.is_scalable,
            source_dimensions: output.source_dimensions,
            cleared_fragments: output.cleared_fragments.clone(),
            meta: output.meta.clone(),
            warnings: output.warnings.clone(),
            material_effects: output.material_effects.clone(),
        })
    }

    fn boxed_clone(&self) -> Box<dyn crate::ops::assembly::Assembler> {
        Box::new(self.clone())
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

// ── Region-splitting fallback ─────────────────────────────────────────

/// Split the face into disconnected wide sub-regions and clear each one
/// independently, preserving the partial fragments already cleared by
/// the whole-face attempt.
///
/// Called when a whole-face pass stalls (e.g. because a narrow passage
/// splits the face into wide sub-pockets the tool cannot cross).  Each
/// region is seeded and cleared on its own sub-face, then every region's
/// fragments are merged back into the face's cleared area so downstream
/// stages see the union.
fn clear_by_regions(
    ctx: &mut crate::ops::assembly::AssembleCtx,
    opts: &AdaptiveClearingSpec,
    whole_err: crate::error::RaygeoError,
) -> Result<crate::ops::assembly::AssemblyMeta, String> {
    let regions = find_regions(
        &ctx.face.stock_region.boundary,
        &ctx.face.stock_region.islands,
        opts.tool_radius,
        opts.area_tolerance,
        0.0,
    );
    if regions.is_empty() {
        // Cannot split — propagate the whole-face failure.
        return Err(whole_err.to_string());
    }

    let crate::ops::assembly::AssembleCtx {
        face,
        trace,
        state,
        callbacks,
        face_id,
        warnings,
        ..
    } = ctx;

    let mut all_fragments: Vec<Polygon> = Vec::new();
    let mut combined_start: Option<ToolPose> = None;
    let mut combined_end: Option<ToolPose> = None;

    for (i, region) in regions.iter().enumerate() {
        let mut region_face = build_region_face(region, face, opts);

        match adaptive_clearing(&mut region_face, trace, opts, state) {
            Ok(meta) => {
                if combined_start.is_none() {
                    combined_start = Some(meta.start);
                }
                combined_end = Some(meta.end);
            }
            Err(e) => {
                warnings.push(crate::ops::assembly::AssemblyWarning {
                    kind:
                        crate::ops::assembly::AssemblyWarningKind::RegionFailed,
                    face_id: face_id.clone(),
                    region: Some(i),
                    detail: e.to_string(),
                });
            }
        }
        all_fragments.extend(region_face.cleared.fragments().iter().cloned());

        if callbacks.is_cancelled() {
            face.cleared.set_fragments(all_fragments);
            return Err("cancelled".to_string());
        }
    }

    // Merge every region's fragments back into the face's cleared
    // area so downstream stages see the union.
    face.cleared.set_fragments(all_fragments);

    callbacks.report_progress(1.0, "adaptive_clearing: done");

    Ok(crate::ops::assembly::AssemblyMeta {
        start: combined_start.unwrap_or(ToolPose {
            pos: Point3D::ZERO,
            heading: 0.0,
        }),
        end: combined_end.unwrap_or(ToolPose {
            pos: Point3D::ZERO,
            heading: 0.0,
        }),
    })
}

/// Build a sub-face scoped to one region: the region's polygon as the
/// boundary, only the islands inside it, and only the already-cleared
/// fragments inside it (so a failed whole-face attempt's progress is
/// preserved).  Auto-seeds an empty region from its largest inscribed
/// circle (already computed by `find_regions`).
fn build_region_face(
    region: &crate::ops::feature::region::Region,
    face: &FaceState,
    opts: &AdaptiveClearingSpec,
) -> FaceState {
    let mut region_face = face.scoped_to(region.polygon.clone());
    region_face.seed_circle(region.entry_pt, region.r_max, opts.tool_radius);
    region_face
}

// ── Helpers ──────────────────────────────────────────────────────────

/// Fraction of the reachable tool-centre area that may be left uncut
/// when deciding the pocket is converged.
///
/// `area_tolerance` is an absolute mm² budget, which cannot tell a
/// harmless sliver from a machineable notch: on a 36 100 mm² pocket a
/// caller-supplied 50 mm² lets a 13 × 10 mm island of floor through
/// untouched.  Capping the budget at a fraction of the area actually
/// being cleared makes the stopping point scale with the work instead
/// of with an arbitrary constant.
///
/// 0.005 % clears such notches (measured: the demo pocket needs
/// ≲ 3.6 mm², i.e. ≲ 0.01 % of its reachable area) while still
/// forgiving the thin wall slivers the tolerance exists for.
pub const AREA_TOLERANCE_FRACTION: f64 = 0.00005;

/// Effective uncut-area budget for a run over `valid_total` reachable
/// square millimetres.
///
/// The caller's [`AdaptiveClearingSpec::area_tolerance`] is honoured
/// when it is already stricter than the fraction cap, so explicit
/// tight values keep working; the cap only prevents a loose absolute
/// budget from swallowing real material.
pub fn effective_area_tolerance(requested: f64, valid_total: f64) -> f64 {
    let cap = valid_total * AREA_TOLERANCE_FRACTION;
    if valid_total > 0.0 {
        requested.min(cap).max(0.0)
    } else {
        requested.max(0.0)
    }
}

/// Target cut-area per unit distance for the engagement solver.
///
/// Computes the exact crescent area (`disk(c2) − disk(c1)`) that falls
/// beyond a straight wall at `wall_x = radius − advance`, then divides
/// by `step_length`.
///
/// The crescent height perpendicular to the step direction is:
/// * `step_length` for `|x| ≤ x_trans` (the overlapping cap)
/// * `2·sqrt(r²−x²)` for `|x| > x_trans` (the circular edges)
///
/// where `x_trans = sqrt(r² − step_length²/4)`.
///
/// Three cases arise depending on where `wall_x` sits relative to
/// `±x_trans`; each is evaluated via [`get_disk_segment_area`].
#[prof]
pub fn target_area_per_distance(
    radius: f64,
    advance: f64,
    step_length: f64,
) -> f64 {
    if step_length <= 0.0 || radius <= 0.0 {
        return advance.max(0.0);
    }
    let r = radius;
    let s = step_length;
    let wall_x = (r - advance).clamp(-r, r);
    let x_trans = (r * r - s * s * 0.25).max(0.0).sqrt();

    let area = if wall_x >= x_trans {
        // Wall is past the overlap cap: only the right circular edge
        // contributes.
        crate::geo::algo::engagement::get_disk_segment_area(wall_x, r)
    } else if wall_x >= -x_trans {
        // Wall cuts through the overlap cap: constant-height middle
        // plus right circular edge.
        s * (x_trans - wall_x)
            + crate::geo::algo::engagement::get_disk_segment_area(x_trans, r)
    } else {
        // Wall is in the left circular edge: left edge + middle + right.
        let left =
            crate::geo::algo::engagement::get_disk_segment_area(wall_x, r)
                - crate::geo::algo::engagement::get_disk_segment_area(
                    -x_trans, r,
                );
        let middle = 2.0 * s * x_trans;
        let right =
            crate::geo::algo::engagement::get_disk_segment_area(x_trans, r);
        left + middle + right
    };

    area / s
}

// ── Main entry point ─────────────────────────────────────────────────

enum StallResult {
    Applied,
    Exit,
    Failed { all_blacklisted: bool },
}

struct StallState<'a> {
    face: &'a mut FaceState,
    trace: &'a mut Tracelet,
    tool: &'a mut Tool,
    hug_tracker: &'a mut wallhug::WallHugTracker,
    stuck_detector: &'a mut stuck::StuckDetector,
    prev_pos: &'a mut Point3D,
    steps_since_batch: &'a mut usize,
    segment_start: &'a mut ToolPose,
    last_resume_area: &'a mut f64,
    last_resume_pos: &'a mut Point3D,
    resume_blacklist: &'a mut Vec<Point3D>,
    resume_count: &'a mut usize,
    resume_reasons: &'a mut resume::ResumeReasons,
    resume_details: &'a mut resume::ResumeReasons,
    route_details: &'a mut [u8; 4],
    last_resume_point: &'a mut Point3D,
    resume_candidate_pts: &'a mut resume::ResumeCandidatePoints,
}

#[allow(clippy::too_many_arguments)]
fn handle_stall(
    s: &mut StallState,
    stalled: bool,
    stuck_triggered: bool,
    _status: StepStatus,
    growth: f64,
    expected: f64,
    iter: usize,
    opts: &AdaptiveClearingSpec,
    step_opts: &StepperOptions,
    advance: f64,
    step_length: f64,
    mat: Option<&MedialAxis>,
    cut_state: &State,
    valid_total: f64,
) -> RaygeoResult<StallResult> {
    // Stall path: commit batch + clear blacklist (stuck already did).
    //
    // A wiped blacklist must mean real progress: at least one healthy
    // step's worth of new material since the last resume.  A `> 0`
    // check here lets float-noise slivers from a failed resume re-eligibilise
    // the very candidate that just stalled, and the same point is then
    // re-picked — and re-fails — for the rest of the run.
    if stalled {
        if *s.steps_since_batch > 0 {
            s.face.cleared.commit_batch_local();
            *s.steps_since_batch = 0;
        }
        let progress_target =
            target_area_per_distance(opts.tool_radius, advance, step_length)
                * step_length;
        if s.face.cleared.total_area() - *s.last_resume_area >= progress_target
        {
            s.resume_blacklist.clear();
        }
    }

    *s.resume_count += 1;
    if *s.resume_count > MAX_RESUMES {
        if stuck_triggered {
            dbg_log!(
                "EXIT  reason=max_resumes(stuck)  step_count={}  \
                 resume_count={}  growth={:.3}  expected={:.3}  \
                 frag_total={:.3}  valid_total={:.3}",
                s.stuck_detector.step_count(),
                *s.resume_count,
                growth,
                expected,
                s.face.cleared.total_area(),
                valid_total,
            );
        } else {
            dbg_log!(
                "EXIT  reason=max_resumes(stall)  step_count={}  \
                 resume_count={}  frag_total={:.3}  valid_total={:.3}",
                s.stuck_detector.step_count(),
                *s.resume_count,
                s.face.cleared.total_area(),
                valid_total,
            );
        }
        th::emit_exit(
            s.trace,
            s.tool,
            *s.prev_pos,
            &s.face.cleared,
            &s.face.stock_region,
            s.resume_reasons,
            s.resume_details,
            s.route_details,
            *s.last_resume_point,
            s.resume_candidate_pts,
            s.hug_tracker,
        );
        return Ok(StallResult::Exit);
    }

    *s.resume_reasons = resume::ResumeReasons::default();
    let mut resume_done = false;
    'resume: loop {
        let wall_hug_flat = s.hug_tracker.ordered_points();
        let result = {
            let ctx = ResumeCtx {
                opts,
                step_opts,
                part: &*s.face,
                advance,
                step_length,
                mat,
                segment_start: *s.segment_start,
                last_resume_area: *s.last_resume_area,
                last_resume_pos: *s.last_resume_pos,
                wall_hug_points: &wall_hug_flat,
                blacklist: s.resume_blacklist,
            };
            try_resume(
                &ctx,
                s.tool,
                s.resume_reasons,
                s.resume_details,
                s.resume_candidate_pts,
            )
        };
        let (source, rp) = match result {
            Some(r) => r,
            None => break 'resume,
        };
        *s.last_resume_point = rp.pos;
        s.resume_blacklist.push(rp.pos);
        match resume::emit_resume_travel(
            s.trace,
            &s.face.cleared,
            mat,
            s.tool.pos,
            rp.pos,
            &*s.face,
            opts,
            cut_state,
            Some(s.route_details),
        ) {
            Ok(route_source) => {
                let resume_source_u8 = source as u8;
                let route_source_u8 = route_source as u8;
                s.tool.pos = rp.pos;
                s.tool.heading = rp.heading;
                s.tool.reset_gyro();

                let whp = s.hug_tracker.wall_hug_ref();
                let wsc = s.hug_tracker.segment_counts_ref();
                *s.prev_pos = s.tool.pos;
                s.stuck_detector.reset(s.face.cleared.total_area());
                *s.last_resume_area = s.face.cleared.total_area();
                *s.last_resume_pos = s.tool.pos;
                *s.segment_start = ToolPose {
                    pos: s.tool.pos,
                    heading: s.tool.heading,
                };
                s.hug_tracker.reset();
                s.trace.resume(
                    th::make_tool_snapshot(s.tool, *s.prev_pos),
                    Some(th::resume_exit_meta(
                        &s.face.cleared,
                        &s.face.stock_region,
                        s.resume_reasons,
                        s.resume_details,
                        s.route_details,
                        *s.last_resume_point,
                        s.resume_candidate_pts,
                        &whp,
                        &wsc,
                        Some(resume_source_u8),
                        Some(route_source_u8),
                    )),
                );
                resume_done = true;
                break 'resume;
            }
            Err(RaygeoError::RoutingError(_)) => {
                // Candidate blacklisted — inner retry loop will
                // try the next resume candidate.
            }
            Err(other) => return Err(other),
        }
    }
    if resume_done {
        return Ok(StallResult::Applied);
    }

    // Commit any remaining batch so convergence check is accurate.
    if *s.steps_since_batch > 0 {
        s.face.cleared.commit_batch_local();
    }

    // If the pocket is effectively converged, exit normally.
    // `actionable_remaining` is the residual inside the actionable
    // zone (boundary inset by step_length), excluding slivers the
    // stepper cannot productively engage with.
    let clipped_remaining: f64 = s
        .face
        .cleared
        .actionable_remaining(&s.face.stock_region, step_length * 1.5);
    if clipped_remaining
        < effective_area_tolerance(opts.area_tolerance, valid_total)
    {
        dbg_log!(
            "EXIT  reason=converged(close-enough)  step_count={}  \
             resume_count={}  iter={}  frag_total={:.3}  \
             valid_total={:.3}",
            s.stuck_detector.step_count(),
            *s.resume_count,
            iter,
            s.face.cleared.total_area(),
            valid_total,
        );
        th::emit_exit(
            s.trace,
            s.tool,
            *s.prev_pos,
            &s.face.cleared,
            &s.face.stock_region,
            s.resume_reasons,
            s.resume_details,
            s.route_details,
            *s.last_resume_point,
            s.resume_candidate_pts,
            s.hug_tracker,
        );
        return Ok(StallResult::Exit);
    }

    if stuck_triggered {
        dbg_log!(
            "EXIT  reason=resume_failed(stuck)  step_count={}  \
             resume_count={}  growth={:.3}  expected={:.3}  \
             frag_total={:.3}  valid_total={:.3}",
            s.stuck_detector.step_count(),
            *s.resume_count,
            growth,
            expected,
            s.face.cleared.total_area(),
            valid_total,
        );
    } else {
        dbg_log!(
            "EXIT  reason=resume_failed(stall)  step_count={}  \
             resume_count={}  frag_total={:.3}  valid_total={:.3}",
            s.stuck_detector.step_count(),
            *s.resume_count,
            s.face.cleared.total_area(),
            valid_total,
        );
    }
    th::emit_exit(
        s.trace,
        s.tool,
        *s.prev_pos,
        &s.face.cleared,
        &s.face.stock_region,
        s.resume_reasons,
        s.resume_details,
        s.route_details,
        *s.last_resume_point,
        s.resume_candidate_pts,
        s.hug_tracker,
    );
    let all_blacklisted =
        s.resume_reasons.contains(&resume::REASON_BLACKLISTED);
    Ok(StallResult::Failed { all_blacklisted })
}

#[prof]
#[allow(unused_assignments, unused_variables)]
pub fn adaptive_clearing(
    face: &mut FaceState,
    trace: &mut Tracelet,
    opts: &AdaptiveClearingSpec,
    cut_state: &State,
) -> RaygeoResult<AssemblyMeta> {
    let mut pocket_boundary = face.stock_region.boundary.clone();
    let islands = face.stock_region.islands.clone();

    // The rest of the algorithm (envelope computation, cleared-area
    // frontier, bites) assumes a CCW (positive-signed-area) boundary.
    // A CW boundary (as produced by e.g. `Part::from_geometry_multi_face`
    // for the default face) would make the envelope/frontier degenerate
    // and the tool would never expand past the seed.  Normalise here so
    // `adaptive_clearing` is winding-agnostic.
    if get_polygon_signed_area(&pocket_boundary) < 0.0 {
        pocket_boundary.reverse();
    }

    // ── 1. Pre-process ────────────────────────────────────────────
    let (valid_tool_area, valid_total) =
        compute_inset_region(&pocket_boundary, opts.tool_radius, &islands);
    // Uncut-area budget for every convergence decision in this run: the
    // caller's request, capped by a fraction of the reachable area so a
    // loose absolute value cannot let a machineable notch stand.
    let area_tolerance =
        effective_area_tolerance(opts.area_tolerance, valid_total);
    if valid_tool_area.is_empty() || valid_total <= area_tolerance {
        return Ok(AssemblyMeta {
            start: ToolPose {
                pos: Point3D::ZERO,
                heading: 0.0,
            },
            end: ToolPose {
                pos: Point3D::ZERO,
                heading: 0.0,
            },
        });
    }
    if face.cleared.is_empty() {
        return Ok(AssemblyMeta {
            start: ToolPose {
                pos: Point3D::ZERO,
                heading: 0.0,
            },
            end: ToolPose {
                pos: Point3D::ZERO,
                heading: 0.0,
            },
        });
    }

    let advance = opts.step_over;
    let step_length = opts.step_length;

    let max_def = opts.max_deflection_deg.to_radians();
    let dir_sign = opts.cut_direction.sign();
    let target_area_pd =
        target_area_per_distance(opts.tool_radius, advance, step_length);

    // Medial Axis Transform of the pocket, used by the resume fallback
    // to route through cleared territory to the nearest uncleared region
    // (e.g. around an island).  Computed once; failures fall back to the
    // legacy centroid jump.
    let mat = MedialAxis::compute(
        &pocket_boundary,
        &islands,
        opts.tool_radius,
        opts.tool_radius.max(2.0),
    )
    .ok();

    // ── 2. Initialise the tool ───────────────────────────────────
    let centre = face
        .cleared
        .fragments()
        .iter()
        .max_by(|a, b| {
            let aa = get_polygon_area(a);
            let ab = get_polygon_area(b);
            crate::utils::sort_f64(ab, aa)
        })
        .map(get_polygon_centroid)
        .unwrap_or(crate::geo::types::Point::ZERO);

    // Use caller-provided position/heading when available (e.g. the
    // tool is already in motion after an entry strategy).  Otherwise
    // auto-detect from the cleared-area frontier: the position is the
    // largest frontier ring's first point and the heading its tangent —
    // mirrored for CW cutting, so the walk starts around the frontier in
    // the cut direction (a CW seed on the CCW tangent cuts on the wrong
    // side of every early step and trips the wrong-side safehold).
    let frontier = face.cleared.frontier(&face.stock_region, 0.5);
    let (default_pos, default_heading) =
        initial_pose(&frontier, centre, opts.target_z);
    let start_pos = opts.start_pos.unwrap_or(default_pos);
    let start_heading =
        opts.start_heading
            .unwrap_or_else(|| match opts.cut_direction {
                CutDirection::Ccw => default_heading,
                CutDirection::Cw => normalize_angle_signed(
                    default_heading + std::f64::consts::PI,
                ),
            });

    let mut tool = Tool::new(start_pos, start_heading, opts.tool_radius);

    dbg_log!(
        "INIT  frag_count={}  frag_total={:.3}  valid_total={:.3}  \
         start=({:.3},{:.3})  heading={:.4}  target_apd={:.4}",
        face.cleared.len(),
        face.cleared.total_area(),
        valid_total,
        start_pos.x,
        start_pos.y,
        start_heading,
        target_area_pd,
    );

    // ── 3. Tracelet — span attrs + init event ─────────────────────

    trace.set_attrs(th::build_attrs(
        opts,
        &pocket_boundary,
        &islands,
        face.cleared.fragments(),
        mat.as_ref(),
    ));
    trace.init(
        th::make_tool_snapshot(&tool, tool.pos),
        Some(th::init_meta(&face.cleared, &face.stock_region)),
    );

    // ── 4. Continuous spiral: step → expand → repeat ─────────────

    trace.apply_state(cut_state);
    // The entry descent cuts down to the floor at the plunge feed when
    // the plan carries one; without feeds it stays a travel move, for
    // embedders that map feeds themselves.
    let plunge_feed = cut_state.plunge_feed.or(cut_state.feed_rate);
    if plunge_feed.is_some() && opts.target_z < tool.pos.z - 1e-12 {
        trace.set_feed_rate(plunge_feed.unwrap_or(0));
        trace.line_to(tool.pos.x, tool.pos.y, opts.target_z, None);
        if let Some(fr) = cut_state.feed_rate {
            trace.set_feed_rate(fr);
        }
    } else {
        trace.move_to(tool.pos.x, tool.pos.y, opts.target_z, None);
    }

    let mut prev_pos = tool.pos;
    let mut steps_since_batch: usize = 0;

    // Position and heading where the current cutting segment began.
    // Set on init and after each resume.  NOT updated on successful
    // steps — SegmentResume jumps here and probes using the original
    // heading, not the drifted per-step heading.
    let mut segment_start = ToolPose {
        pos: tool.pos,
        heading: tool.heading,
    };

    // Wall-hug tracking: enter when the tool cutting edge reaches
    // the pocket boundary (centre < radius from the envelope).
    // Track the minimum-distance pose per envelope visit, and
    // accumulate across all visits in the current cut segment so
    // the resume strategy can try earlier wall-hug points first.
    // Points from previous segments are preserved for fallback
    // resume attempts and pruned when the tool sweeps near them.
    let mut hug_tracker = wallhug::WallHugTracker::new();

    // Stuck detection: every STUCK_CHECK_INTERVAL steps, verify the
    // cleared area has grown by at least the expected amount.  If not,
    // the solver is oscillating in a corner and we trigger resume /
    // re-engagement.  Using area growth (rather than displacement)
    // allows the initial inner contraction spiral to keep cutting.
    let mut stuck_detector = stuck::StuckDetector::new(
        target_area_pd,
        step_length,
        face.cleared.total_area(),
    );
    let mut resume_count: usize = 0;
    // Cleared area recorded at the last resume; used to detect a
    // stall-bounce where the frontier search returns a new (but
    // immediately-stalling) position without any actual cutting.
    let mut last_resume_area: f64 = -1.0;
    let mut last_resume_pos = tool.pos;
    let mut resume_blacklist: Vec<Point3D> = Vec::new();

    // Options constructed once and reused for all step calls in the loop.
    let step_opts = StepperOptions {
        target_area_pd,
        step_length,
        radius: opts.tool_radius,
        max_deflection: max_def,
        valid_area: &valid_tool_area,
        dir_sign,
        ..Default::default()
    };

    let mut wrong_side_guard = stuck::WrongSideGuard::new();
    let mut resume_reasons = resume::ResumeReasons::default();
    let mut resume_details = resume::ResumeReasons::default();
    let mut route_details = [0u8; 4];
    let mut last_resume_point = Point3D::ZERO;
    let mut resume_candidate_pts = resume::ResumeCandidatePoints::default();

    let mut iter: usize = 0;
    for _ in 0..MAX_TOTAL_STEPS {
        iter += 1;

        // Cancellation check — called every iteration so Ctrl+C is
        // responsive even in release builds.
        if let Some(check) = opts.cancel_check {
            if check() {
                th::emit_exit(
                    trace,
                    &tool,
                    prev_pos,
                    &face.cleared,
                    &face.stock_region,
                    &resume_reasons,
                    &resume_details,
                    &route_details,
                    last_resume_point,
                    &resume_candidate_pts,
                    &hug_tracker,
                );
                return Err(RaygeoError::Cancelled);
            }
        }

        // Convergence: check that actionable uncut area (inside the
        // tool-centre envelope) is below tolerance.  An inexpensive
        // fragment-sum check gates the more expensive
        // envelope-vs-fragments intersection.
        //
        // `actionable_remaining` excludes the wall band (the strip
        // between the stock outline and the tool-centre envelope):
        // the tool cannot reach that material with its centre, so it
        // should never block convergence even if `remaining_area`
        // is non-zero.  Wall-band slivers are the residual the
        // stepper chases without making progress.
        //
        // The pre-check compares cleared area against `valid_total` for
        // THIS run's boundary, so it must count only material inside
        // that boundary.  A region-scoped pass inherits the whole face's
        // fragments (see `clear_by_regions`), and summing them
        // unfiltered lets a sibling region's progress pay for this one:
        // the pass then exits on its first iteration believing the work
        // is already done.  That is how the dumbbell example's second
        // lobe was skipped outright.
        // The pre-check compares cleared area against `valid_total` for
        // THIS run's boundary, so it must count only material inside it.
        // A region-scoped pass inherits the whole face's fragments (see
        // `clear_by_regions`); summing them unfiltered lets a sibling
        // region's progress pay for this one, and the pass exits on its
        // first iteration believing the work is already done — which is
        // how the dumbbell example's second lobe was skipped outright.
        let frag_total = face
            .cleared
            .fragments()
            .iter()
            .flat_map(|f| {
                get_polygons_group_intersection(
                    std::slice::from_ref(f),
                    &valid_tool_area,
                )
            })
            .filter(|p| p.len() >= 3)
            .map(|p| get_polygon_area(&p))
            .sum::<f64>()
            .min(valid_total);
        if frag_total >= valid_total - area_tolerance && {
            // Material counts as actionable when the tool centre can reach
            // it at full depth: inside the valid tool-centre region and
            // deeper than the leave-behind width. Slivers in the wall band
            // (between the tool-centre region and the walls) are covered
            // by the disk sweep or unreachable, and thin ridges are left
            // for the finishing pass — counting them keeps the wavefront
            // hunting sweep-approximation phantoms until it errors.
            let remaining_polys = face.cleared.remaining(&face.stock_region);
            let deep: Vec<Polygon> = remaining_polys
                .iter()
                .flat_map(|p| {
                    offset_polygon(p, -step_length * 1.5, JoinStyle::Round)
                })
                .filter(|p| p.len() >= 3)
                .collect();
            let actionable: f64 =
                get_polygons_group_intersection(&deep, &valid_tool_area)
                    .iter()
                    .filter(|p| p.len() >= 3)
                    .map(get_polygon_area)
                    .sum();
            actionable < area_tolerance
        } {
            dbg_log!(
                "EXIT  reason=converged  step_count={}  resume_count={}  \
                  iter={}  frag_total={:.3}  valid_total={:.3}",
                stuck_detector.step_count(),
                resume_count,
                iter,
                frag_total,
                valid_total,
            );
            break;
        }

        let heading = tool.smoothed_heading();
        let predicted = tool.predicted_angle(max_def);
        let result = step(
            &face.cleared,
            crate::geo::types::Point::new(tool.pos.x, tool.pos.y),
            heading,
            predicted,
            &step_opts,
        );
        let status = result.status;
        if result.status == StepStatus::Ok {
            let dir = crate::geo::types::Point::new(
                result.heading.cos(),
                result.heading.sin(),
            );
            tool.pos =
                Point3D::new(result.next.x, result.next.y, opts.target_z);
            tool.heading = result.heading;
            tool.push_gyro(dir);
            // Only feed the deflection back into the predictor when the
            // solver converged quickly (iters < MAX_IT).  A step that
            // exhausted all 20 iterations almost certainly picked an
            // overshoot `best_angle` to escape a stall — propagating
            // that as the next step's seed is what causes the
            // over-correct / snap-back oscillation (e.g. +39° then
            // +74°) that leaves scalloped leftover material.
            if result.iters < MAX_IT {
                tool.update_predictor(result.iteration_angle);
            }
        }

        // ── Wrong-side safehold ──────────────────────────────────
        if result.status == StepStatus::Ok {
            wrong_side_guard.check_step(
                &face.cleared,
                dir_sign,
                crate::geo::types::Point::new(prev_pos.x, prev_pos.y),
                crate::geo::types::Point::new(tool.pos.x, tool.pos.y),
                opts.tool_radius,
                target_area_pd,
                step_length,
            )?;
        }
        // Wall-hug tracking: enter when the tool cutting edge
        // reaches the pocket boundary (centre < radius from
        // envelope).  Track the minimum distance while the
        // distance is decreasing, then record it the first time the
        // distance starts increasing (departure).
        if status == StepStatus::Ok {
            hug_tracker.on_step(
                tool.pos,
                tool.heading,
                opts.tool_radius,
                &valid_tool_area,
            );
        }
        hug_tracker.prune(tool.pos, opts.tool_radius);
        let stalled = status != StepStatus::Ok;

        // Stuck detection: check every STUCK_CHECK_INTERVAL steps
        // whether the tool is expanding the cleared pocket.  Area
        // growth is more robust than displacement: a contracting
        // inner spiral still removes material and should not be
        // confused with wall oscillation.
        let mut stuck_triggered = false;
        let mut growth = 0.0;
        let mut expected = 0.0;
        match stuck_detector.tick(face.cleared.total_area(), stalled) {
            stuck::StuckOutcome::Ok => {}
            stuck::StuckOutcome::Oscillating {
                growth: g,
                expected: e,
            } => {
                growth = g;
                expected = e;
                if steps_since_batch > 0 {
                    face.cleared.commit_batch_local();
                    steps_since_batch = 0;
                }
                // Same bar as the stall path: only real progress (one
                // healthy step's worth of new material) may re-eligibilise
                // blacklisted resume candidates.
                if face.cleared.total_area() - last_resume_area
                    >= target_area_pd * step_length
                {
                    resume_blacklist.clear();
                }
                stuck_triggered = true;
            }
        }

        if stalled || stuck_triggered {
            let mut stall = StallState {
                face,
                trace,
                tool: &mut tool,
                hug_tracker: &mut hug_tracker,
                stuck_detector: &mut stuck_detector,
                prev_pos: &mut prev_pos,
                steps_since_batch: &mut steps_since_batch,
                segment_start: &mut segment_start,
                last_resume_area: &mut last_resume_area,
                last_resume_pos: &mut last_resume_pos,
                resume_blacklist: &mut resume_blacklist,
                resume_count: &mut resume_count,
                resume_reasons: &mut resume_reasons,
                resume_details: &mut resume_details,
                route_details: &mut route_details,
                last_resume_point: &mut last_resume_point,
                resume_candidate_pts: &mut resume_candidate_pts,
            };

            if let Some(check) = opts.cancel_check {
                if check() {
                    return Err(RaygeoError::Cancelled);
                }
            }

            match handle_stall(
                &mut stall,
                stalled,
                stuck_triggered,
                status,
                growth,
                expected,
                iter,
                opts,
                &step_opts,
                advance,
                step_length,
                mat.as_ref(),
                cut_state,
                valid_total,
            )? {
                StallResult::Applied => continue,
                StallResult::Exit => break,
                StallResult::Failed { all_blacklisted } => {
                    if all_blacklisted {
                        return Err(RaygeoError::RoutingError(
                            "all resume candidates failed routing".into(),
                        ));
                    }
                    return Err(RaygeoError::ResumePointNotFound(
                        "all resume strategies failed".into(),
                    ));
                }
            }
        }

        // Emit cutting move.
        trace.line_to(tool.pos.x, tool.pos.y, opts.target_z, None);

        // Expand cleared area.
        if steps_since_batch == 0 {
            face.cleared.begin_batch();
        }
        face.cleared.expand_batched(
            crate::geo::types::Point::new(prev_pos.x, prev_pos.y),
            crate::geo::types::Point::new(tool.pos.x, tool.pos.y),
            opts.tool_radius,
        );
        steps_since_batch += 1;

        if steps_since_batch >= opts.expansion_batch_size {
            face.cleared.commit_batch_local();
            steps_since_batch = 0;
            face.cleared
                .compact_if_needed(&face.stock_region, opts.tolerance);
        }

        let eng = face.cleared.get_point_engagement(
            crate::geo::types::Point::new(tool.pos.x, tool.pos.y),
            opts.tool_radius,
        );
        let ca = face.cleared.cut_area(
            crate::geo::types::Point::new(prev_pos.x, prev_pos.y),
            crate::geo::types::Point::new(tool.pos.x, tool.pos.y),
            opts.tool_radius,
        );
        trace.cut(
            th::make_tool_snapshot(&tool, prev_pos),
            Some(th::cut_meta(
                &tool,
                &face.cleared,
                &face.stock_region,
                result.iters as u32,
                eng.angle,
                eng.area,
                eng.chord_depth,
                ca,
                result.iteration_angle,
            )),
        );
        prev_pos = tool.pos;
        // Clear blacklist only when area growth since the last resume
        // reaches one healthy step's worth of new material.  The old
        // yardstick — the engagement at the current tool position —
        // reads zero at exactly the stalls the blacklist exists for,
        // so float-noise slivers kept re-eligibilising the candidate
        // that just failed, and the same point was re-picked forever.
        let area_growth = face.cleared.total_area() - last_resume_area;
        if area_growth >= target_area_pd * step_length {
            resume_blacklist.clear();
        }
    }

    // Flush any remaining batch.
    if steps_since_batch > 0 {
        face.cleared.commit_batch_local();
    }

    th::emit_exit(
        trace,
        &tool,
        prev_pos,
        &face.cleared,
        &face.stock_region,
        &resume_reasons,
        &resume_details,
        &route_details,
        last_resume_point,
        &resume_candidate_pts,
        &hug_tracker,
    );

    Ok(AssemblyMeta {
        start: ToolPose {
            pos: start_pos,
            heading: start_heading,
        },
        end: ToolPose {
            pos: tool.pos,
            heading: tool.heading,
        },
    })
}

// ── Initial pose ─────────────────────────────────────────────────────

#[prof]
fn initial_pose(
    frontier: &[Polygon],
    centre: crate::geo::types::Point,
    z: f64,
) -> (Point3D, f64) {
    let mut best_poly: Option<&Polygon> = None;
    let mut best_area = 0.0f64;
    for poly in frontier {
        if poly.len() < 3 {
            continue;
        }
        let area = get_polygon_area(poly);
        if area > best_area {
            best_area = area;
            best_poly = Some(poly);
        }
    }

    let poly = match best_poly {
        Some(p) => p,
        None => return (Point3D::new(centre.x, centre.y, z), 0.0),
    };

    let pos = poly[0];
    // The radial+90° tangent is only correct on circular rings: at a
    // convex corner of a square/rectangular ring it bisects the corner
    // and points straight into the interior, so the very first step
    // lands deeply over-engaged and trips the resume machinery.  Use
    // the ring's own edge direction instead — the first non-degenerate
    // segment leaving `pos` is the local CCW frontier tangent, which
    // the caller mirrors for CW cutting.
    let tangent_angle = poly[1..]
        .iter()
        .find_map(|p| {
            let d = p.distance(pos);
            (d > 1e-9).then(|| (p.y - pos.y).atan2(p.x - pos.x))
        })
        .unwrap_or_else(|| {
            let radial = pos - centre;
            normalize_angle_signed(
                radial.y.atan2(radial.x) + std::f64::consts::FRAC_PI_2,
            )
        });

    (Point3D::new(pos.x, pos.y, z), tangent_angle)
}

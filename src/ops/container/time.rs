use super::{Ops, TimeCache};
use crate::constants::EPSILON_COLLINEAR;
use crate::geo::shape::arc::get_arc_length;
use crate::geo::shape::bezier::get_bezier_length;
use crate::geo::shape::line::get_line_segment_length;
use crate::geo::types::{Point, Point3D};
use crate::ops::types::{MoveCmd, OpCategory, OpNode, StateCmd};
use std::sync::MutexGuard;

impl Ops {
    pub fn invalidate_time_cache(&self) {
        self.lock_time_cache().dirty = true;
    }

    /// Locks and, if stale, rebuilds the cumulative-time index.
    ///
    /// Takes `&self` with interior mutability so the query methods can
    /// be called concurrently from several Python threads (free-threaded
    /// builds) without tripping PyO3's borrow checker.
    fn ensure_time_index(
        &self,
        default_feed_rate: f64,
        default_rapid_rate: f64,
        acceleration: f64,
    ) -> MutexGuard<'_, TimeCache> {
        let params = (default_feed_rate, default_rapid_rate, acceleration);
        let mut guard = self.lock_time_cache();
        if guard.dirty
            || guard.params != Some(params)
            || guard.index.len() != self.commands.len()
        {
            guard.index = compute_cumulative_time_index(
                self,
                default_feed_rate,
                default_rapid_rate,
                acceleration,
            );
            guard.total = guard.index.last().copied().unwrap_or(0.0);
            guard.dirty = false;
            guard.params = Some(params);
        }
        guard
    }

    /// Total simulated execution time (seconds).
    ///
    /// Computed in a single streaming pass over the commands without
    /// building or caching a cumulative index, so it is suitable for
    /// one-off estimates where the index would only be discarded.
    /// Identical to the last entry of
    /// :meth:`build_cumulative_time_index`.
    pub fn estimate_time(
        &self,
        default_feed_rate: f64,
        default_rapid_rate: f64,
        acceleration: f64,
    ) -> f64 {
        if self.commands.is_empty() {
            return 0.0;
        }
        let mut total = 0.0;
        let mut last_point = Point3D::new(0.0, 0.0, 0.0);
        let mut feed_rate = default_feed_rate;
        let mut rapid_rate = default_rapid_rate;
        let mut sync = SyncState::default();
        for node in self.commands.iter() {
            total += command_duration(
                node,
                &mut last_point,
                &mut feed_rate,
                &mut rapid_rate,
                &mut sync,
                acceleration,
            );
        }
        total
    }

    /// Estimated execution time (seconds) of each individual command.
    ///
    /// Returns one entry per command. Moving commands (MoveTo, LineTo,
    /// ArcTo, etc.) yield their estimated execution time in seconds.
    /// Dwell commands yield their dwell duration in seconds. Other
    /// non-moving commands (state changes, markers) yield 0.0.
    pub fn estimate_command_times(
        &self,
        default_feed_rate: f64,
        default_rapid_rate: f64,
        acceleration: f64,
    ) -> Vec<f64> {
        let mut times = Vec::with_capacity(self.commands.len());
        let mut last_point = Point3D::new(0.0, 0.0, 0.0);
        let mut feed_rate = default_feed_rate;
        let mut rapid_rate = default_rapid_rate;
        let mut sync = SyncState::default();

        for node in self.commands.iter() {
            let cmd_time = command_duration(
                node,
                &mut last_point,
                &mut feed_rate,
                &mut rapid_rate,
                &mut sync,
                acceleration,
            );
            times.push(cmd_time);
        }
        times
    }

    /// Cumulative execution time (seconds) of every command.
    ///
    /// Returns a vector with one entry per command, where entry *i* is
    /// the total simulated time elapsed once command *i* has executed.
    /// State changes (except dwells) and markers contribute zero time.
    /// The result is cached per parameter set and invalidated when the
    /// ops are mutated.
    pub fn build_cumulative_time_index(
        &self,
        default_feed_rate: f64,
        default_rapid_rate: f64,
        acceleration: f64,
    ) -> Vec<f64> {
        self.ensure_time_index(
            default_feed_rate,
            default_rapid_rate,
            acceleration,
        )
        .index
        .clone()
    }

    /// Find the command index in effect at simulated time *t* (seconds).
    ///
    /// Returns the largest index whose cumulative execution time is
    /// <= *t*, clamped to ``[0, len-1]``. Returns 0 for an empty ops
    /// or for times before the first command's completion.
    pub fn find_index_at_time(
        &self,
        t: f64,
        default_feed_rate: f64,
        default_rapid_rate: f64,
        acceleration: f64,
    ) -> usize {
        let guard = self.ensure_time_index(
            default_feed_rate,
            default_rapid_rate,
            acceleration,
        );
        if guard.index.is_empty() {
            return 0;
        }
        let pos = guard.index.partition_point(|&c| c <= t);
        pos.saturating_sub(1).min(guard.index.len() - 1)
    }

    /// Cumulative simulated time (seconds) up to and including command *idx*.
    ///
    /// Out-of-range indices clamp to the nearest valid command; empty
    /// ops yield 0.0.
    pub fn get_cumulative_time_at(
        &self,
        idx: usize,
        default_feed_rate: f64,
        default_rapid_rate: f64,
        acceleration: f64,
    ) -> f64 {
        let guard = self.ensure_time_index(
            default_feed_rate,
            default_rapid_rate,
            acceleration,
        );
        match guard.index.get(idx) {
            Some(&v) => v,
            None => guard.index.last().copied().unwrap_or(0.0),
        }
    }
}

/// Duration (seconds) of a single move of `distance` millimetres at
/// `speed` mm/min with trapezoidal acceleration `acceleration`
/// mm/s², starting and ending at rest.
///
/// This is the canonical motion model shared by the time estimator
/// and the transformers that compare motion costs (e.g.
/// `merge_scanlines`); use it everywhere so their predictions can
/// never diverge.
pub(crate) fn move_duration(
    distance: f64,
    speed: f64,
    acceleration: f64,
) -> f64 {
    let speed_mm_per_sec = speed / 60.0;
    if acceleration > 0.0 {
        let accel_time = speed_mm_per_sec / acceleration;
        let accel_distance = 0.5 * acceleration * accel_time * accel_time;
        if distance < 2.0 * accel_distance {
            2.0 * (distance / acceleration).sqrt()
        } else {
            let cruise_distance = distance - 2.0 * accel_distance;
            2.0 * accel_time + cruise_distance / speed_mm_per_sec
        }
    } else {
        distance / speed_mm_per_sec
    }
}

/// Spindle-sync state tracked alongside the feed rates while walking
/// the command stream. When `sync_pitch` is active, feed moves travel
/// `sync_pitch` mm per spindle revolution, i.e. at
/// `sync_pitch × spindle_rpm` mm/min (rigid tapping).
#[derive(Default)]
struct SyncState {
    spindle_rpm: u32,
    sync_pitch: f64,
}

impl SyncState {
    /// Effective speed (mm/min) of a feed move under the current sync
    /// state: the synchronized speed when both pitch and rpm are set,
    /// otherwise `None` (the caller falls back to the feed rate).
    fn synchronized_speed(&self) -> Option<f64> {
        if self.sync_pitch > 0.0 && self.spindle_rpm > 0 {
            Some(self.sync_pitch * self.spindle_rpm as f64)
        } else {
            None
        }
    }
}

fn command_duration(
    node: &OpNode,
    last_point: &mut Point3D,
    feed_rate: &mut f64,
    rapid_rate: &mut f64,
    sync: &mut SyncState,
    acceleration: f64,
) -> f64 {
    match &node.category {
        OpCategory::State(StateCmd::SetFeedRate(s)) => {
            *feed_rate = *s as f64;
            0.0
        }
        OpCategory::State(StateCmd::SetRapidRate(s)) => {
            *rapid_rate = *s as f64;
            0.0
        }
        OpCategory::State(StateCmd::SetSpindleRpm(rpm)) => {
            sync.spindle_rpm = *rpm;
            0.0
        }
        OpCategory::State(StateCmd::SetSyncPitch(pitch)) => {
            sync.sync_pitch = *pitch;
            0.0
        }
        OpCategory::State(StateCmd::Dwell(ms)) => *ms / 1000.0,
        OpCategory::Moving { end, cmd } => {
            let distance = move_distance(cmd, *last_point, *end);

            if distance < EPSILON_COLLINEAR {
                *last_point = *end;
                0.0
            } else {
                let speed = if matches!(cmd, MoveCmd::MoveTo) {
                    *rapid_rate
                } else {
                    sync.synchronized_speed().unwrap_or(*feed_rate)
                };

                let move_time = move_duration(distance, speed, acceleration);

                *last_point = *end;
                move_time
            }
        }
        _ => 0.0,
    }
}

pub(crate) fn move_distance(
    cmd: &MoveCmd,
    last_point: Point3D,
    end: Point3D,
) -> f64 {
    match cmd {
        MoveCmd::ArcTo(data) => get_arc_length(
            Point::new(last_point.x, last_point.y),
            Point::new(end.x, end.y),
            data.center,
            data.cw,
        ),
        MoveCmd::BezierTo(data) => get_bezier_length(
            Point::new(last_point.x, last_point.y),
            Point::new(data.control1.x, data.control1.y),
            Point::new(data.control2.x, data.control2.y),
            Point::new(end.x, end.y),
        ),
        MoveCmd::QuadraticBezierTo { control } => {
            let c = *control;
            get_bezier_length(
                Point::new(last_point.x, last_point.y),
                Point::new(
                    (last_point.x + 2.0 * c.x) / 3.0,
                    (last_point.y + 2.0 * c.y) / 3.0,
                ),
                Point::new(
                    (end.x + 2.0 * c.x) / 3.0,
                    (end.y + 2.0 * c.y) / 3.0,
                ),
                Point::new(end.x, end.y),
            )
        }
        _ => get_line_segment_length(
            Point::new(last_point.x, last_point.y),
            Point::new(end.x, end.y),
        ),
    }
}

fn compute_cumulative_time_index(
    ops: &Ops,
    default_feed_rate: f64,
    default_rapid_rate: f64,
    acceleration: f64,
) -> Vec<f64> {
    let mut cumulative = Vec::with_capacity(ops.commands.len());
    let mut acc = 0.0;
    let mut last_point = Point3D::new(0.0, 0.0, 0.0);
    let mut feed_rate = default_feed_rate;
    let mut rapid_rate = default_rapid_rate;
    let mut sync = SyncState::default();

    for node in ops.commands.iter() {
        acc += command_duration(
            node,
            &mut last_point,
            &mut feed_rate,
            &mut rapid_rate,
            &mut sync,
            acceleration,
        );
        cumulative.push(acc);
    }
    cumulative
}

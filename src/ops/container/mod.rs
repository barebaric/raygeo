pub(crate) mod structure;
pub(crate) mod time;

use crate::constants::EPSILON_COLLINEAR;
use crate::error::RaygeoError;

use super::axis::Axis;
use super::enums::{CommandCategory, CommandType, RasterMode, SectionType};
use super::state::{
    AirAssistMode, CoolantMode, HeadCoolantMode, PowerMode, SpindleDirection,
    State,
};
use super::types::{MarkerCmd, MoveCmd, OpCategory, OpNode, StateCmd};
use crate::geo::types::{Point, Point3D, Rect};
use std::sync::{Arc, Mutex};

/// Cached cumulative-time index for the ops sequence.
///
/// Guarded by a `Mutex` inside [`Ops`] so the read-only query methods
/// can take `&self`: on free-threaded Python builds several threads may
/// call into the same `Ops` wrapper concurrently.
#[derive(Clone, Debug)]
pub(crate) struct TimeCache {
    dirty: bool,
    total: f64,
    params: Option<(f64, f64, f64)>,
    index: Vec<f64>,
}

#[derive(Debug)]
pub struct Ops {
    pub commands: Arc<Vec<OpNode>>,
    pub last_move_to: Point3D,
    pub(crate) time_cache: Mutex<TimeCache>,
}

impl Clone for Ops {
    fn clone(&self) -> Self {
        Ops {
            commands: Arc::clone(&self.commands),
            last_move_to: self.last_move_to,
            // The cache is an optimisation; start clones from a clean,
            // dirty state instead of cloning the whole index.
            time_cache: Mutex::new(TimeCache {
                dirty: true,
                total: 0.0,
                params: None,
                index: Vec::new(),
            }),
        }
    }
}

impl Ops {
    pub fn new() -> Self {
        Ops {
            commands: Arc::new(Vec::new()),
            last_move_to: Point3D::new(0.0, 0.0, 0.0),
            time_cache: Mutex::new(TimeCache {
                dirty: true,
                total: 0.0,
                params: None,
                index: Vec::new(),
            }),
        }
    }

    /// Locks the time cache, recovering from poisoning so a panic
    /// during one rebuild cannot permanently break the queries.
    pub(crate) fn lock_time_cache(
        &self,
    ) -> std::sync::MutexGuard<'_, TimeCache> {
        self.time_cache.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Whether the cached cumulative-time index is stale.
    pub fn time_dirty(&self) -> bool {
        self.lock_time_cache().dirty
    }

    /// Total simulated time of the cached index (seconds).
    pub fn cached_time(&self) -> f64 {
        self.lock_time_cache().total
    }

    /// The parameter set the cached index was built with.
    pub fn time_params(&self) -> Option<(f64, f64, f64)> {
        self.lock_time_cache().params
    }

    pub(crate) fn cmds_mut(&mut self) -> &mut Vec<OpNode> {
        Arc::make_mut(&mut self.commands)
    }

    pub fn len(&self) -> usize {
        self.commands.len()
    }

    pub fn is_empty(&self) -> bool {
        self.commands.is_empty()
    }

    pub fn command_type(&self, idx: usize) -> CommandType {
        self.commands[idx].command_type()
    }

    pub fn category(&self, idx: usize) -> CommandCategory {
        self.commands[idx].command_type().category()
    }

    pub fn is_travel(&self, idx: usize) -> bool {
        self.commands[idx].command_type() == CommandType::MoveTo
    }

    pub fn is_cutting(&self, idx: usize) -> bool {
        let ct = self.commands[idx].command_type();
        ct.category() == CommandCategory::Moving && ct != CommandType::MoveTo
    }

    pub fn is_state(&self, idx: usize) -> bool {
        self.commands[idx].is_state_cmd()
    }

    pub fn is_marker(&self, idx: usize) -> bool {
        self.commands[idx].is_marker()
    }

    pub fn is_scanline(&self, idx: usize) -> bool {
        self.commands[idx].command_type() == CommandType::ScanLine
    }

    pub fn endpoint(&self, idx: usize) -> Point3D {
        self.commands[idx].end_point()
    }

    pub fn scanline_data(&self, idx: usize) -> Vec<u8> {
        if let OpCategory::Moving {
            cmd: MoveCmd::ScanLine { power_values },
            ..
        } = &self.commands[idx].category
        {
            power_values.to_vec()
        } else {
            Vec::new()
        }
    }

    pub fn workpiece_uid(&self, idx: usize) -> &str {
        if let OpCategory::Marker(MarkerCmd::WorkpieceStart(uid)) =
            &self.commands[idx].category
        {
            uid.as_ref()
        } else if let OpCategory::Marker(MarkerCmd::WorkpieceEnd(uid)) =
            &self.commands[idx].category
        {
            uid.as_ref()
        } else {
            ""
        }
    }

    pub fn set_endpoint(
        &mut self,
        idx: usize,
        end: Point3D,
    ) -> Option<Point3D> {
        self.cmds_mut()[idx].set_endpoint(end)
    }

    pub fn extra_axes(&self, idx: usize) -> Option<&[(Axis, f64)]> {
        self.commands[idx].extra_axes()
    }

    pub fn set_extra_axes(&mut self, idx: usize, ea: Vec<(Axis, f64)>) {
        self.cmds_mut()[idx].set_extra_axes(std::sync::Arc::from(ea));
    }

    pub fn state(&self, idx: usize) -> Option<&State> {
        self.commands[idx].state()
    }

    pub fn set_state_on_moving(&mut self, state: &State) {
        for node in self.cmds_mut().iter_mut() {
            if node.is_moving() {
                node.set_state(state.clone());
            }
        }
    }

    pub fn set_state_at(&mut self, idx: usize, state: &State) {
        self.cmds_mut()[idx].set_state(state.clone());
    }

    pub fn distance_at(&self, idx: usize, last_point: Option<Point3D>) -> f64 {
        if let OpCategory::Moving { end, .. } = &self.commands[idx].category {
            match last_point {
                None => 0.0,
                Some(lp) => {
                    let dx = end.x - lp.x;
                    let dy = end.y - lp.y;
                    (dx * dx + dy * dy).sqrt()
                }
            }
        } else {
            0.0
        }
    }

    pub fn distance(&self) -> f64 {
        let mut total = 0.0;
        let mut last: Option<Point3D> = None;
        for node in self.commands.iter() {
            if let OpCategory::Moving { end, .. } = &node.category {
                if let Some(lp) = last {
                    let dx = end.x - lp.x;
                    let dy = end.y - lp.y;
                    total += (dx * dx + dy * dy).sqrt();
                }
                last = Some(*end);
            }
        }
        total
    }

    /// Estimated heap-allocated bytes for this Ops instance
    /// (commands Vec buffer + scanline power data).
    pub fn heap_size(&self) -> usize {
        let commands_buf = self.commands.len() * std::mem::size_of::<OpNode>();
        let scanline_data: usize = self
            .commands
            .iter()
            .filter_map(|node| {
                if let OpCategory::Moving {
                    cmd: MoveCmd::ScanLine { power_values },
                    ..
                } = &node.category
                {
                    Some(power_values.len())
                } else {
                    None
                }
            })
            .sum();
        commands_buf + scanline_data
    }

    pub fn cut_distance(&self) -> f64 {
        let mut total = 0.0;
        let mut last: Option<Point3D> = None;
        for node in self.commands.iter() {
            if let OpCategory::Moving { end, cmd } = &node.category {
                if let Some(lp) = last {
                    if !matches!(cmd, MoveCmd::MoveTo) {
                        let dx = end.x - lp.x;
                        let dy = end.y - lp.y;
                        total += (dx * dx + dy * dy).sqrt();
                    }
                }
                last = Some(*end);
            }
        }
        total
    }

    // --- Builder methods ---

    pub fn move_to(
        &mut self,
        x: f64,
        y: f64,
        z: f64,
        extra: Option<Vec<(Axis, f64)>>,
    ) {
        self.last_move_to = Point3D::new(x, y, z);
        self.cmds_mut().push(OpNode::move_to(x, y, z, extra));
        self.invalidate_time_cache();
    }

    pub fn line_to(
        &mut self,
        x: f64,
        y: f64,
        z: f64,
        extra: Option<Vec<(Axis, f64)>>,
    ) {
        self.cmds_mut().push(OpNode::line_to(x, y, z, extra));
        self.invalidate_time_cache();
    }

    pub fn close_path(&mut self) {
        self.line_to(
            self.last_move_to.x,
            self.last_move_to.y,
            self.last_move_to.z,
            None,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn arc_to(
        &mut self,
        x: f64,
        y: f64,
        i: f64,
        j: f64,
        clockwise: bool,
        z: f64,
        extra: Option<Vec<(Axis, f64)>>,
    ) {
        self.cmds_mut()
            .push(OpNode::arc_to(x, y, i, j, clockwise, z, extra));
        self.invalidate_time_cache();
    }

    pub fn bezier_to(
        &mut self,
        control1: Point3D,
        control2: Point3D,
        end: Point3D,
        extra: Option<Vec<(Axis, f64)>>,
    ) {
        self.cmds_mut()
            .push(OpNode::bezier_to(control1, control2, end, extra));
        self.invalidate_time_cache();
    }

    pub fn quadratic_bezier_to(
        &mut self,
        control: Point3D,
        end: Point3D,
        extra: Option<Vec<(Axis, f64)>>,
    ) {
        self.cmds_mut()
            .push(OpNode::quadratic_bezier_to(control, end, extra));
        self.invalidate_time_cache();
    }

    pub fn scan_to(
        &mut self,
        x: f64,
        y: f64,
        z: f64,
        power_values: Vec<u8>,
        extra: Option<Vec<(Axis, f64)>>,
    ) {
        self.cmds_mut()
            .push(OpNode::scan_to(x, y, z, power_values, extra));
        self.invalidate_time_cache();
    }

    pub fn set_power(&mut self, power: f64) {
        self.cmds_mut().push(OpNode::set_power(power));
    }

    pub fn set_feed_rate(&mut self, feed_rate: i32) {
        self.cmds_mut().push(OpNode::set_feed_rate(feed_rate));
        self.invalidate_time_cache();
    }

    pub fn set_rapid_rate(&mut self, rapid_rate: i32) {
        self.cmds_mut().push(OpNode::set_rapid_rate(rapid_rate));
        self.invalidate_time_cache();
    }

    pub fn dwell(&mut self, duration_ms: f64) {
        self.cmds_mut().push(OpNode::dwell(duration_ms));
        self.invalidate_time_cache();
    }

    pub fn set_head(&mut self, head_uid: &str) {
        self.cmds_mut().push(OpNode::set_head(head_uid));
        self.invalidate_time_cache();
    }

    pub fn set_frequency(&mut self, frequency: i32) {
        self.cmds_mut().push(OpNode::set_frequency(frequency));
        self.invalidate_time_cache();
    }

    pub fn set_pulse_width(&mut self, pulse_width: f64) {
        self.cmds_mut().push(OpNode::set_pulse_width(pulse_width));
        self.invalidate_time_cache();
    }

    pub fn set_spindle_rpm(&mut self, rpm: u32) {
        self.cmds_mut().push(OpNode::set_spindle_rpm(rpm));
        self.invalidate_time_cache();
    }

    pub fn set_spindle_direction(&mut self, direction: SpindleDirection) {
        self.cmds_mut()
            .push(OpNode::set_spindle_direction(direction));
        self.invalidate_time_cache();
    }

    /// Set the spindle-synchronized feed pitch (mm per revolution) for
    /// subsequent feed moves; `0.0` switches back to ordinary
    /// feed-per-minute motion.
    pub fn set_sync_pitch(&mut self, pitch: f64) {
        self.cmds_mut().push(OpNode::set_sync_pitch(pitch));
        self.invalidate_time_cache();
    }

    pub fn set_coolant(&mut self, mode: CoolantMode) {
        self.cmds_mut().push(OpNode::set_coolant(mode));
        self.invalidate_time_cache();
    }

    pub fn set_air_assist(&mut self, mode: AirAssistMode) {
        self.cmds_mut().push(OpNode::set_air_assist(mode));
        self.invalidate_time_cache();
    }

    pub fn set_head_coolant(&mut self, mode: HeadCoolantMode) {
        self.cmds_mut().push(OpNode::set_head_coolant(mode));
        self.invalidate_time_cache();
    }

    pub fn set_power_mode(&mut self, mode: PowerMode) {
        self.cmds_mut().push(OpNode::set_power_mode(mode));
        self.invalidate_time_cache();
    }

    /// Emit a raw machine-code line (one command per line; the caller
    /// splits multi-line input). The text reaches the encoder verbatim,
    /// aside from path-variable expansion in the G-code encoder.
    pub fn custom(&mut self, text: &str) {
        self.cmds_mut().push(OpNode::custom(text));
        self.invalidate_time_cache();
    }

    /// Emit the state commands needed to reach *state*.
    ///
    /// Power is always emitted (default 0.0). All other fields are
    /// emitted only when ``Some``. Domain-neutral: does not decide
    /// what values to use, just emits them. The caller (cnc layer)
    /// computes the ``State``.
    pub fn apply_state(&mut self, state: &State) {
        self.set_power(state.power);
        if let Some(fr) = state.feed_rate {
            self.set_feed_rate(fr);
        }
        if let Some(rr) = state.rapid_rate {
            self.set_rapid_rate(rr);
        }
        if let Some(rpm) = state.spindle_rpm {
            self.set_spindle_rpm(rpm);
        }
        if let Some(dir) = state.spindle_direction {
            self.set_spindle_direction(dir);
        }
        if let Some(p) = state.sync_pitch {
            self.set_sync_pitch(p);
        }
        if let Some(c) = state.coolant {
            self.set_coolant(c);
        }
        if let Some(a) = state.air_assist {
            self.set_air_assist(a);
        }
        if let Some(h) = state.head_coolant {
            self.set_head_coolant(h);
        }
        if let Some(pm) = state.power_mode {
            self.set_power_mode(pm);
        }
        if let Some(f) = state.frequency {
            self.set_frequency(f);
        }
        if let Some(pw) = state.pulse_width {
            self.set_pulse_width(pw);
        }
        if let Some(ref h) = state.active_head_uid {
            self.set_head(h);
        }
    }

    pub fn job_start(&mut self) {
        self.cmds_mut().push(OpNode::job_start());
        self.invalidate_time_cache();
    }

    pub fn job_end(&mut self) {
        self.cmds_mut().push(OpNode::job_end());
        self.invalidate_time_cache();
    }

    pub fn layer_start(&mut self, layer_uid: &str) {
        self.cmds_mut().push(OpNode::layer_start(layer_uid));
        self.invalidate_time_cache();
    }

    pub fn layer_end(&mut self, layer_uid: &str) {
        self.cmds_mut().push(OpNode::layer_end(layer_uid));
        self.invalidate_time_cache();
    }

    pub fn workpiece_start(&mut self, workpiece_uid: &str) {
        self.cmds_mut().push(OpNode::workpiece_start(workpiece_uid));
        self.invalidate_time_cache();
    }

    pub fn workpiece_end(&mut self, workpiece_uid: &str) {
        self.cmds_mut().push(OpNode::workpiece_end(workpiece_uid));
        self.invalidate_time_cache();
    }

    pub fn ops_section_start(
        &mut self,
        section_type: SectionType,
        workpiece_uid: &str,
        raster_mode: Option<RasterMode>,
    ) -> Result<(), RaygeoError> {
        self.cmds_mut().push(OpNode::ops_section_start(
            section_type,
            workpiece_uid,
            raster_mode,
        )?);
        self.invalidate_time_cache();
        Ok(())
    }

    pub fn ops_section_end(
        &mut self,
        section_type: SectionType,
        raster_mode: Option<RasterMode>,
    ) -> Result<(), RaygeoError> {
        self.cmds_mut()
            .push(OpNode::ops_section_end(section_type, raster_mode)?);
        self.invalidate_time_cache();
        Ok(())
    }

    pub fn state_block_start(&mut self, name: Option<&str>) {
        self.cmds_mut().push(OpNode::state_block_start(name));
        self.invalidate_time_cache();
    }

    pub fn state_block_end(&mut self) {
        self.cmds_mut().push(OpNode::state_block_end());
        self.invalidate_time_cache();
    }

    // --- Copy / Transfer ---

    pub fn copy(&self) -> Self {
        let cache = self.lock_time_cache().clone();
        Ops {
            commands: Arc::clone(&self.commands),
            last_move_to: self.last_move_to,
            time_cache: Mutex::new(cache),
        }
    }

    pub fn copy_command_from(&mut self, source: &Ops, idx: usize) {
        let cmd = source.commands[idx].clone();
        self.cmds_mut().push(cmd);
        self.invalidate_time_cache();
    }

    pub fn transfer_command_from(&mut self, source: &Ops, idx: usize) {
        let cmd = source.commands[idx].clone();
        self.cmds_mut().push(cmd);
        self.invalidate_time_cache();
    }

    pub fn extend(&mut self, other: &Ops) {
        if !other.is_empty() {
            let dst = self.cmds_mut();
            dst.reserve(other.commands.len());
            for cmd in other.commands.iter() {
                dst.push(cmd.clone());
            }
            self.invalidate_time_cache();
        }
    }

    /// Extract commands `[start, end)` into a new `Ops`.
    pub fn extract_range(&self, start: usize, end: usize) -> Ops {
        let mut result = Ops::new();
        if start < end && end <= self.commands.len() {
            result.commands = Arc::new(self.commands[start..end].to_vec());
            result.invalidate_time_cache();
        }
        result
    }

    pub fn replace_all(&mut self, source: &Ops) {
        let dst = self.cmds_mut();
        dst.clear();
        dst.reserve(source.commands.len());
        for cmd in source.commands.iter() {
            dst.push(cmd.clone());
        }
        self.invalidate_time_cache();
    }

    pub fn replace_with(&mut self, source: &Ops) {
        let dst = self.cmds_mut();
        dst.clear();
        dst.reserve(source.commands.len());
        for cmd in source.commands.iter() {
            dst.push(cmd.clone());
        }
        self.last_move_to = source.last_move_to;
        self.invalidate_time_cache();
    }

    pub fn clear(&mut self) {
        self.cmds_mut().clear();
        self.invalidate_time_cache();
    }

    pub fn flip_ops(&self) -> Self {
        super::transform::flip::flip_ops(self)
    }

    pub fn state_at(&self, idx: usize) -> State {
        let mut state = State::default();
        for node in &self.commands[..=idx] {
            if let OpCategory::State(_) = node.category {
                Self::apply_state_at(&mut state, node);
            }
        }
        state
    }

    // --- State ---

    pub fn preload_state(&mut self) {
        let mut state = State::default();
        for node in self.cmds_mut().iter_mut() {
            if let OpCategory::State(_) = node.category {
                Self::apply_state_at(&mut state, node);
            } else if node.is_moving() {
                node.set_state(state.clone());
            }
        }
    }

    fn apply_state_at(state: &mut State, node: &OpNode) {
        if let OpCategory::State(cmd) = &node.category {
            match cmd {
                StateCmd::SetPower(p) => state.power = *p,
                StateCmd::SetFeedRate(s) => state.feed_rate = Some(*s),
                StateCmd::SetRapidRate(s) => state.rapid_rate = Some(*s),
                StateCmd::SetHead(uid) => {
                    state.active_head_uid = Some(uid.to_string())
                }
                StateCmd::SetFrequency(f) => state.frequency = Some(*f),
                StateCmd::SetPulseWidth(pw) => state.pulse_width = Some(*pw),
                StateCmd::SetSpindleRpm(s) => state.spindle_rpm = Some(*s),
                StateCmd::SetSpindleDirection(dir) => {
                    state.spindle_direction = Some(*dir)
                }
                StateCmd::SetSyncPitch(p) => {
                    state.sync_pitch = if *p > 0.0 { Some(*p) } else { None }
                }
                StateCmd::SetCoolant(mode) => state.coolant = Some(*mode),
                StateCmd::SetAirAssist(mode) => state.air_assist = Some(*mode),
                StateCmd::SetHeadCoolant(mode) => {
                    state.head_coolant = Some(*mode)
                }
                StateCmd::SetPowerMode(mode) => state.power_mode = Some(*mode),
                StateCmd::Dwell(d) => state.dwell_ms = Some(*d),
                StateCmd::Custom(_) => {}
            }
        }
    }

    /// Count cutting commands (LineTo, ArcTo, BezierTo, QuadraticBezierTo, ScanLine).
    pub fn count_cutting(&self) -> usize {
        self.commands
            .iter()
            .filter(|c| {
                matches!(
                    c.category,
                    OpCategory::Moving {
                        cmd: MoveCmd::LineTo
                            | MoveCmd::ArcTo(_)
                            | MoveCmd::BezierTo(_)
                            | MoveCmd::QuadraticBezierTo { .. }
                            | MoveCmd::ScanLine { .. },
                        ..
                    }
                )
            })
            .count()
    }

    /// Count travel (MoveTo) commands.
    pub fn count_travel(&self) -> usize {
        self.commands
            .iter()
            .filter(|c| {
                matches!(
                    c.category,
                    OpCategory::Moving {
                        cmd: MoveCmd::MoveTo,
                        ..
                    }
                )
            })
            .count()
    }

    /// Count ScanLine (raster power) commands.
    pub fn count_scanline(&self) -> usize {
        self.commands
            .iter()
            .filter(|c| {
                matches!(
                    c.category,
                    OpCategory::Moving {
                        cmd: MoveCmd::ScanLine { .. },
                        ..
                    }
                )
            })
            .count()
    }

    // --- Arithmetic ---
}

impl std::ops::Add<&Ops> for &Ops {
    type Output = Ops;

    fn add(self, other: &Ops) -> Ops {
        let mut result = Ops::new();
        result.commands = Arc::new(Vec::with_capacity(
            self.commands.len() + other.commands.len(),
        ));
        for cmd in self.commands.iter() {
            result.cmds_mut().push(cmd.clone());
        }
        for cmd in other.commands.iter() {
            result.cmds_mut().push(cmd.clone());
        }
        result
    }
}

impl std::ops::Mul<usize> for &Ops {
    type Output = Ops;

    fn mul(self, other: usize) -> Ops {
        let mut result = Ops::new();
        result.commands =
            Arc::new(Vec::with_capacity(self.commands.len() * other));
        for _ in 0..other {
            for cmd in self.commands.iter() {
                result.cmds_mut().push(cmd.clone());
            }
        }
        result
    }
}

impl Ops {
    // --- Utility ---

    pub fn rect(&self, include_travel: bool) -> Option<Rect> {
        let mut min_x = f64::INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        let mut has_content = false;

        let mut curr_x = 0.0;
        let mut curr_y = 0.0;
        if include_travel {
            curr_x = self.last_move_to.x;
            curr_y = self.last_move_to.y;
        }

        for node in self.commands.iter() {
            if let OpCategory::Moving { end, cmd } = &node.category {
                let (end_x, end_y) = (end.x, end.y);

                if matches!(cmd, MoveCmd::MoveTo) {
                    if include_travel {
                        Self::update_bounds(
                            &mut min_x, &mut min_y, &mut max_x, &mut max_y,
                            curr_x, curr_y,
                        );
                        Self::update_bounds(
                            &mut min_x, &mut min_y, &mut max_x, &mut max_y,
                            end_x, end_y,
                        );
                        has_content = true;
                    }
                    curr_x = end_x;
                    curr_y = end_y;
                    continue;
                }

                Self::update_cut_extremes(
                    &mut min_x, &mut min_y, &mut max_x, &mut max_y, curr_x,
                    curr_y, end_x, end_y, cmd,
                );
                has_content = true;

                curr_x = end_x;
                curr_y = end_y;
            }
        }

        if has_content {
            Some(Rect::new(min_x, min_y, max_x, max_y))
        } else {
            None
        }
    }

    /// Compute the bounding rectangle of the powered geometry.
    ///
    /// Travel moves never contribute. Moves issued at zero power
    /// (e.g. the lead-in/lead-out moves the overscan transformer
    /// adds) are ignored, and scanlines are trimmed to their
    /// non-zero power values, so the result is the envelope of the
    /// geometry that actually affects the material — independent of
    /// acceleration margins added by transforms.
    pub fn powered_rect(&self) -> Option<Rect> {
        let mut min_x = f64::INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        let mut has_content = false;

        let mut curr_x = 0.0;
        let mut curr_y = 0.0;
        let mut power = 0.0;

        for node in self.commands.iter() {
            match &node.category {
                OpCategory::State(StateCmd::SetPower(p)) => {
                    power = *p;
                }
                OpCategory::State(_) | OpCategory::Marker(_) => {}
                OpCategory::Moving { end, cmd } => {
                    let (end_x, end_y) = (end.x, end.y);

                    if matches!(cmd, MoveCmd::MoveTo) {
                        curr_x = end_x;
                        curr_y = end_y;
                        continue;
                    }

                    if let MoveCmd::ScanLine { power_values } = cmd {
                        if let Some((t_start, t_end)) =
                            Self::scanline_powered_span(power_values)
                        {
                            Self::update_bounds(
                                &mut min_x,
                                &mut min_y,
                                &mut max_x,
                                &mut max_y,
                                curr_x + (end_x - curr_x) * t_start,
                                curr_y + (end_y - curr_y) * t_start,
                            );
                            Self::update_bounds(
                                &mut min_x,
                                &mut min_y,
                                &mut max_x,
                                &mut max_y,
                                curr_x + (end_x - curr_x) * t_end,
                                curr_y + (end_y - curr_y) * t_end,
                            );
                            has_content = true;
                        }
                    } else if power > 0.0 {
                        Self::update_cut_extremes(
                            &mut min_x, &mut min_y, &mut max_x, &mut max_y,
                            curr_x, curr_y, end_x, end_y, cmd,
                        );
                        has_content = true;
                    }

                    curr_x = end_x;
                    curr_y = end_y;
                }
            }
        }

        if has_content {
            Some(Rect::new(min_x, min_y, max_x, max_y))
        } else {
            None
        }
    }

    /// Fractional span of a scanline that carries non-zero power
    /// values, as ``(t_start, t_end)`` fractions of the line length.
    /// ``None`` when every value is zero.
    pub(crate) fn scanline_powered_span(
        power_values: &[u8],
    ) -> Option<(f64, f64)> {
        let len = power_values.len();
        if len == 0 {
            return None;
        }
        let first = power_values.iter().position(|&p| p != 0)?;
        let last = power_values.iter().rposition(|&p| p != 0)?;
        let len_f = len as f64;
        Some((first as f64 / len_f, (last + 1) as f64 / len_f))
    }

    /// Add the endpoints of a cutting move, plus its geometric
    /// extremes (arc bulge, bezier control points), to the running
    /// bounds.
    #[allow(clippy::too_many_arguments)]
    fn update_cut_extremes(
        min_x: &mut f64,
        min_y: &mut f64,
        max_x: &mut f64,
        max_y: &mut f64,
        curr_x: f64,
        curr_y: f64,
        end_x: f64,
        end_y: f64,
        cmd: &MoveCmd,
    ) {
        Self::update_bounds(min_x, min_y, max_x, max_y, curr_x, curr_y);
        Self::update_bounds(min_x, min_y, max_x, max_y, end_x, end_y);

        if let MoveCmd::ArcTo(data) = cmd {
            let radius = (data.center.x * data.center.x
                + data.center.y * data.center.y)
                .sqrt();
            if (curr_x - end_x).abs() < EPSILON_COLLINEAR
                && (curr_y - end_y).abs() < EPSILON_COLLINEAR
                && radius > EPSILON_COLLINEAR
            {
                let cx = curr_x + data.center.x;
                let cy = curr_y + data.center.y;
                Self::update_bounds(
                    min_x,
                    min_y,
                    max_x,
                    max_y,
                    cx - radius,
                    cy - radius,
                );
                Self::update_bounds(
                    min_x,
                    min_y,
                    max_x,
                    max_y,
                    cx + radius,
                    cy + radius,
                );
            } else {
                let abox = crate::geo::shape::arc::get_arc_bounds(
                    Point::new(curr_x, curr_y),
                    Point::new(end_x, end_y),
                    Point::new(data.center.x, data.center.y),
                    data.cw,
                );
                Self::update_bounds(
                    min_x, min_y, max_x, max_y, abox.min.x, abox.min.y,
                );
                Self::update_bounds(
                    min_x, min_y, max_x, max_y, abox.max.x, abox.max.y,
                );
            }
        }

        if let MoveCmd::BezierTo(data) = cmd {
            Self::update_bounds(
                min_x,
                min_y,
                max_x,
                max_y,
                data.control1.x,
                data.control1.y,
            );
            Self::update_bounds(
                min_x,
                min_y,
                max_x,
                max_y,
                data.control2.x,
                data.control2.y,
            );
        }
        if let MoveCmd::QuadraticBezierTo { control } = cmd {
            Self::update_bounds(
                min_x, min_y, max_x, max_y, control.x, control.y,
            );
        }
    }

    fn update_bounds(
        min_x: &mut f64,
        min_y: &mut f64,
        max_x: &mut f64,
        max_y: &mut f64,
        x: f64,
        y: f64,
    ) {
        if x < *min_x {
            *min_x = x;
        }
        if x > *max_x {
            *max_x = x;
        }
        if y < *min_y {
            *min_y = y;
        }
        if y > *max_y {
            *max_y = y;
        }
    }

    pub fn without_state(&self) -> Self {
        super::transform::group::without_state(self)
    }

    pub fn group_by_auxiliary_state(&self) -> Vec<Ops> {
        super::transform::group::group_by_auxiliary_state(self)
    }

    /// Compute the 2D bounding box of all ScanLine commands.
    ///
    /// Returns `(min_x, min_y, width, height)` or `None` if there
    /// are no scanlines. Uses visual endpoints (degrees in Y for
    /// rotary axes).
    pub fn scanline_bbox(&self) -> Option<(f64, f64, f64, f64)> {
        let mut pos = Point3D::new(0.0, 0.0, 0.0);
        let mut has = false;
        let mut min_x = f64::INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut max_y = f64::NEG_INFINITY;

        for node in self.commands.iter() {
            let ct = node.command_type();
            if ct == CommandType::MoveTo || ct == CommandType::ScanLine {
                let end = node.end_point();
                let deg =
                    crate::ops::convert::scene::find_degrees_from_extra_pub(
                        node.extra_axes(),
                    );
                let vis_y = deg.unwrap_or(end.y);
                if ct == CommandType::ScanLine {
                    min_x = min_x.min(pos.x).min(end.x);
                    min_y = min_y.min(pos.y).min(vis_y);
                    max_x = max_x.max(pos.x).max(end.x);
                    max_y = max_y.max(pos.y).max(vis_y);
                    has = true;
                }
                pos = Point3D::new(end.x, vis_y, end.z);
            }
        }

        if has {
            Some((min_x, min_y, max_x - min_x, max_y - min_y))
        } else {
            None
        }
    }

    /// Bake visual positions: for every moving command, replace the
    /// Y coordinate with the rotary degrees value from extra_axes
    /// (if present). Non-moving commands are copied as-is.
    pub fn bake_visual_positions(&self) -> Ops {
        let mut baked = Ops::new();
        baked.cmds_mut().reserve(self.commands.len());

        for node in self.commands.iter() {
            if !node.is_moving() {
                baked.cmds_mut().push(node.clone());
                continue;
            }
            let end = node.end_point();
            let deg = crate::ops::convert::scene::find_degrees_from_extra_pub(
                node.extra_axes(),
            );
            if let Some(degrees) = deg {
                let new_end = Point3D::new(end.x, degrees, end.z);
                let mut new_node = node.clone();
                new_node.set_endpoint(new_end);
                baked.cmds_mut().push(new_node);
            } else {
                baked.cmds_mut().push(node.clone());
            }
        }
        baked
    }

    /// Cap all laser power at *max_power*, in place.
    ///
    /// ``SetPower`` state commands are clamped to *max_power* (a
    /// 0–1 fraction of maximum power). ScanLine commands carry
    /// per-dot 8-bit power values, so each byte is clamped to the
    /// equivalent byte cap of ``round(max_power * 255)``. All other
    /// commands are left unchanged.
    ///
    /// Operates in place: the command buffer is only re-allocated
    /// (CoW) when it is still shared with another ``Ops`` clone.
    pub fn cap_power(&mut self, max_power: f64) {
        let max_power = max_power.clamp(0.0, 1.0);
        let cap_byte = (max_power * 255.0).round() as u8;
        let commands = Arc::make_mut(&mut self.commands);
        for node in commands.iter_mut() {
            match &mut node.category {
                OpCategory::State(StateCmd::SetPower(power)) => {
                    *power = power.min(max_power);
                }
                OpCategory::Moving {
                    cmd: MoveCmd::ScanLine { power_values },
                    ..
                } => {
                    let values = Arc::make_mut(power_values);
                    for value in values.iter_mut() {
                        *value = (*value).min(cap_byte);
                    }
                }
                _ => {}
            }
        }
        self.invalidate_time_cache();
    }
}

impl Default for Ops {
    fn default() -> Self {
        Self::new()
    }
}

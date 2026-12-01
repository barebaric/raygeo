//! Dash-pattern expansion for PDF paths.
//!
//! PDF stores a path undashed and applies the dash pattern when it is
//! stroked. The importer expands the pattern into separate line and
//! cubic segments so the result contains the geometry the document
//! actually draws.

use crate::geo::geometry::Geometry;

/// One command of one PDF subpath, in page coordinates.
#[derive(Clone, Debug)]
pub(crate) enum PathCommand {
    Move((f64, f64)),
    Line((f64, f64)),
    Cubic {
        control1: (f64, f64),
        control2: (f64, f64),
        to: (f64, f64),
    },
    Close,
}

/// One visible piece of a dashed cubic curve: start, two controls, end.
type DashedCubic = ((f64, f64), (f64, f64), (f64, f64), (f64, f64));

/// One subpath of a PDF path.
#[derive(Clone, Debug, Default)]
pub(crate) struct SubPath {
    pub commands: Vec<PathCommand>,
}

impl SubPath {
    pub fn start_point(&self) -> Option<(f64, f64)> {
        match self.commands.first() {
            Some(PathCommand::Move(point)) => Some(*point),
            _ => None,
        }
    }
}

/// Emits a subpath into `geometry`, expanding dashes when needed.
pub(crate) fn emit(
    geometry: &mut Geometry,
    subpath: &SubPath,
    pattern: &[f64],
    phase: f64,
) {
    if pattern.is_empty() {
        emit_solid(geometry, subpath);
    } else {
        emit_dashed(geometry, subpath, pattern, phase);
    }
}

fn emit_solid(geometry: &mut Geometry, subpath: &SubPath) {
    for command in &subpath.commands {
        match command {
            PathCommand::Move((x, y)) => {
                geometry.move_to(*x, *y, 0.0);
            }
            PathCommand::Line((x, y)) => {
                geometry.line_to(*x, *y, 0.0);
            }
            PathCommand::Cubic {
                control1,
                control2,
                to,
            } => {
                geometry.bezier_to(
                    crate::geo::types::Point3D::new(
                        control1.0, control1.1, 0.0,
                    ),
                    crate::geo::types::Point3D::new(
                        control2.0, control2.1, 0.0,
                    ),
                    crate::geo::types::Point3D::new(to.0, to.1, 0.0),
                );
            }
            PathCommand::Close => {
                geometry.close_path();
            }
        }
    }
}

fn emit_dashed(
    geometry: &mut Geometry,
    subpath: &SubPath,
    pattern: &[f64],
    phase: f64,
) {
    let mut dash_pos = phase;
    let mut pattern_index = 0usize;
    let mut current = subpath.start_point();
    let mut last_end: Option<(f64, f64)> = None;

    for command in &subpath.commands {
        match command {
            PathCommand::Move(point) => {
                geometry.move_to(point.0, point.1, 0.0);
                dash_pos = phase;
                pattern_index = 0;
                current = Some(*point);
                last_end = Some(*point);
            }
            PathCommand::Line(to) => {
                let start = match current {
                    Some(start) => start,
                    None => continue,
                };
                for (from, end) in
                    dash_line(start, *to, pattern, dash_pos, pattern_index)
                {
                    append_segment(geometry, &mut last_end, from, end);
                }
                let length = distance(start, *to);
                let (next_pos, next_index) =
                    advance_dash(length, pattern, dash_pos, pattern_index);
                dash_pos = next_pos;
                pattern_index = next_index;
                current = Some(*to);
            }
            PathCommand::Cubic {
                control1,
                control2,
                to,
            } => {
                let start = match current {
                    Some(start) => start,
                    None => continue,
                };
                for (from, c1, c2, end) in dash_cubic(
                    start,
                    *control1,
                    *control2,
                    *to,
                    pattern,
                    dash_pos,
                    pattern_index,
                ) {
                    append_cubic(geometry, &mut last_end, from, c1, c2, end);
                }
                let length =
                    cubic_arc_length(start, *control1, *control2, *to, 20);
                let (next_pos, next_index) =
                    advance_dash(length, pattern, dash_pos, pattern_index);
                dash_pos = next_pos;
                pattern_index = next_index;
                current = Some(*to);
            }
            PathCommand::Close => {
                if let Some(_end) = last_end {
                    geometry.close_path();
                }
                current = subpath.start_point();
                last_end = current;
            }
        }
    }
}

fn append_segment(
    geometry: &mut Geometry,
    last_end: &mut Option<(f64, f64)>,
    from: (f64, f64),
    to: (f64, f64),
) {
    let needs_move = match *last_end {
        Some(end) => distance(end, from) > 0.01,
        None => true,
    };
    if needs_move {
        geometry.move_to(from.0, from.1, 0.0);
    }
    geometry.line_to(to.0, to.1, 0.0);
    *last_end = Some(to);
}

fn append_cubic(
    geometry: &mut Geometry,
    last_end: &mut Option<(f64, f64)>,
    from: (f64, f64),
    control1: (f64, f64),
    control2: (f64, f64),
    to: (f64, f64),
) {
    let needs_move = match *last_end {
        Some(end) => distance(end, from) > 0.01,
        None => true,
    };
    if needs_move {
        geometry.move_to(from.0, from.1, 0.0);
    }
    geometry.bezier_to(
        crate::geo::types::Point3D::new(control1.0, control1.1, 0.0),
        crate::geo::types::Point3D::new(control2.0, control2.1, 0.0),
        crate::geo::types::Point3D::new(to.0, to.1, 0.0),
    );
    *last_end = Some(to);
}

/// Returns the visible line pieces of one dashed line.
fn dash_line(
    from: (f64, f64),
    to: (f64, f64),
    pattern: &[f64],
    dash_pos: f64,
    pattern_index: usize,
) -> Vec<((f64, f64), (f64, f64))> {
    let length = distance(from, to);
    if length < 0.001 {
        return Vec::new();
    }
    let dx = (to.0 - from.0) / length;
    let dy = (to.1 - from.1) / length;
    let mut segments = Vec::new();
    let mut position = 0.0;
    let mut remaining = pattern[pattern_index] - dash_pos;
    let mut index = pattern_index;
    let mut is_on = index.is_multiple_of(2);

    while position < length {
        if remaining <= 1e-6 {
            index = (index + 1) % pattern.len();
            is_on = !is_on;
            remaining = pattern[index];
        }
        let segment_length = remaining.min(length - position);
        if is_on {
            let start = (from.0 + dx * position, from.1 + dy * position);
            let end = (
                from.0 + dx * (position + segment_length),
                from.1 + dy * (position + segment_length),
            );
            segments.push((start, end));
        }
        position += segment_length;
        remaining -= segment_length;
    }
    segments
}

/// Advances a dash cursor by `length` along the pattern.
fn advance_dash(
    length: f64,
    pattern: &[f64],
    dash_pos: f64,
    pattern_index: usize,
) -> (f64, usize) {
    if pattern.is_empty() {
        return (0.0, 0);
    }
    let mut position = dash_pos + length;
    let mut index = pattern_index;
    while position >= pattern[index] {
        position -= pattern[index];
        index = (index + 1) % pattern.len();
    }
    (position, index)
}

/// Returns the visible pieces of one dashed cubic curve.
fn dash_cubic(
    start: (f64, f64),
    control1: (f64, f64),
    control2: (f64, f64),
    end: (f64, f64),
    pattern: &[f64],
    dash_pos: f64,
    pattern_index: usize,
) -> Vec<DashedCubic> {
    let total_length = cubic_arc_length(start, control1, control2, end, 20);
    if total_length < 0.001 {
        return Vec::new();
    }
    let steps = 20.max((total_length / 5.0) as usize);
    let mut arc_lengths = vec![0.0];
    let mut previous = start;
    for step in 1..=steps {
        let t = step as f64 / steps as f64;
        let point = cubic_point(t, start, control1, control2, end);
        let last = *arc_lengths.last().unwrap_or(&0.0);
        arc_lengths.push(last + distance(previous, point));
        previous = point;
    }

    let t_for_arc_length = |target: f64| -> f64 {
        for index in 1..arc_lengths.len() {
            if arc_lengths[index] >= target {
                let span = arc_lengths[index] - arc_lengths[index - 1];
                let fraction = if span > 0.0 {
                    (target - arc_lengths[index - 1]) / span
                } else {
                    0.0
                };
                return (index as f64 - 1.0 + fraction) / steps as f64;
            }
        }
        1.0
    };

    let mut pieces = Vec::new();
    let mut position = 0.0;
    let mut remaining = pattern[pattern_index] - dash_pos;
    let mut index = pattern_index;
    let mut is_on = index.is_multiple_of(2);

    while position < total_length {
        if remaining <= 1e-6 {
            index = (index + 1) % pattern.len();
            is_on = !is_on;
            remaining = pattern[index];
        }
        let segment_length = remaining.min(total_length - position);
        if is_on {
            let t_start = t_for_arc_length(position);
            let t_end = t_for_arc_length(position + segment_length);
            if t_end - t_start >= 0.001 {
                let from = cubic_point(t_start, start, control1, control2, end);
                let to = cubic_point(t_end, start, control1, control2, end);
                let third = (t_end - t_start) / 3.0;
                let c1 = cubic_point(
                    t_start + third,
                    start,
                    control1,
                    control2,
                    end,
                );
                let c2 = cubic_point(
                    t_start + 2.0 * third,
                    start,
                    control1,
                    control2,
                    end,
                );
                pieces.push((from, c1, c2, to));
            }
        }
        position += segment_length;
        remaining -= segment_length;
    }
    pieces
}

/// The length of a cubic Bezier curve sampled at `steps` intervals.
fn cubic_arc_length(
    start: (f64, f64),
    control1: (f64, f64),
    control2: (f64, f64),
    end: (f64, f64),
    steps: usize,
) -> f64 {
    let mut length = 0.0;
    let mut previous = start;
    for step in 1..=steps {
        let t = step as f64 / steps as f64;
        let point = cubic_point(t, start, control1, control2, end);
        length += distance(previous, point);
        previous = point;
    }
    length
}

/// One point on a cubic Bezier curve.
fn cubic_point(
    t: f64,
    start: (f64, f64),
    control1: (f64, f64),
    control2: (f64, f64),
    end: (f64, f64),
) -> (f64, f64) {
    let t2 = t * t;
    let t3 = t2 * t;
    let mt = 1.0 - t;
    let mt2 = mt * mt;
    let mt3 = mt2 * mt;
    (
        mt3 * start.0
            + 3.0 * mt2 * t * control1.0
            + 3.0 * mt * t2 * control2.0
            + t3 * end.0,
        mt3 * start.1
            + 3.0 * mt2 * t * control1.1
            + 3.0 * mt * t2 * control2.1
            + t3 * end.1,
    )
}

fn distance(a: (f64, f64), b: (f64, f64)) -> f64 {
    (b.0 - a.0).hypot(b.1 - a.1)
}

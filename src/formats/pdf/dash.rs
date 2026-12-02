//! Dash-pattern expansion for PDF paths.
//!
//! PDF stores a path undashed and applies the dash pattern when it is
//! stroked. The reader expands the pattern into separate line and cubic
//! segments so the result contains the geometry the document actually
//! draws.

use crate::geo::geometry::Geometry;
use crate::geo::types::Point3D;

/// One command of one PDF subpath, in page coordinates.
#[derive(Clone, Debug)]
pub(crate) enum PathCommand {
    Move(Point),
    Line(Point),
    Cubic {
        control1: Point,
        control2: Point,
        to: Point,
    },
    Close,
}

/// One subpath of a PDF path.
#[derive(Clone, Debug, Default)]
pub(crate) struct SubPath {
    pub commands: Vec<PathCommand>,
}

impl SubPath {
    pub fn start_point(&self) -> Option<Point> {
        match self.commands.first() {
            Some(PathCommand::Move(point)) => Some(*point),
            _ => None,
        }
    }
}

/// Where a path continues within the dash pattern.
#[derive(Clone, Copy, Debug)]
struct Cursor {
    position: f64,
}

/// A dash pattern in page units, ready to be applied to strokes.
#[derive(Debug)]
pub(crate) struct Dash {
    elements: Vec<f64>,
    /// Start get_distance of each element, followed by the pattern's length.
    offsets: Vec<f64>,
    total: f64,
    /// Offset into the pattern where each subpath begins.
    phase: f64,
    /// The pattern contains dashes of zero length, which draw dots.
    pub dotted: bool,
}

type Point = (f64, f64);

/// Start, first control point, second control point and end of a cubic.
type Curve = (Point, Point, Point, Point);

/// Pieces shorter than this are not drawn.
const MINIMUM_PIECE: f64 = 1e-6;

/// Upper bound on the pattern steps taken for one path segment.
const MAX_STEPS: usize = 1_000_000;

/// Points closer than this are joined without a new move.
const JOIN_TOLERANCE: f64 = 0.01;

impl Dash {
    /// Prepares a pattern with its phase.
    ///
    /// A pattern with an odd number of elements is doubled first, so that
    /// dash and gap keep alternating when the pattern repeats; this is how
    /// the on/off sequence of the spec continues across cycles.
    ///
    /// Returns `None` when the line is solid: the pattern is empty or none
    /// of its elements is positive.
    pub(crate) fn new(mut elements: Vec<f64>, phase: f64) -> Option<Self> {
        elements.retain(|element| element.is_finite());
        if elements.iter().all(|element| *element <= 0.0) {
            return None;
        }
        if elements.len() % 2 == 1 {
            let doubled = elements.clone();
            elements.extend(doubled);
        }
        let dotted = elements
            .iter()
            .enumerate()
            .any(|(index, element)| index.is_multiple_of(2) && *element <= 0.0);
        let mut offsets = vec![0.0];
        for element in &elements {
            let end = offsets.last().copied().unwrap_or(0.0) + element.max(0.0);
            offsets.push(end);
        }
        let total = offsets[elements.len()];
        let phase = if total > 0.0 {
            phase.rem_euclid(total)
        } else {
            0.0
        };
        Some(Dash {
            elements,
            offsets,
            total,
            phase,
            dotted,
        })
    }

    /// The dash or gap that contains a position within the pattern.
    ///
    /// Elements of zero length are stepped over.
    fn element_at(&self, position: f64) -> usize {
        let mut index = 0;
        while index + 1 < self.elements.len()
            && position >= self.offsets[index + 1]
        {
            index += 1;
        }
        index
    }

    /// The visible pieces of a path segment of the given length, as
    /// distances from the segment's start. The cursor advances with the
    /// segment. At most `limit` pieces are returned.
    fn get_intervals(
        &self,
        cursor: &mut Cursor,
        length: f64,
        limit: usize,
    ) -> (Vec<(f64, f64)>, bool) {
        let mut pieces = Vec::new();
        let mut start = 0.0;
        let mut position = cursor.position.min(self.total);
        for _ in 0..MAX_STEPS {
            if start >= length || pieces.len() >= limit {
                break;
            }
            let index = self.element_at(position);
            let step = (self.offsets[index + 1] - position).min(length - start);
            if !step.is_finite() || step <= 0.0 {
                break;
            }
            if index.is_multiple_of(2) && step > MINIMUM_PIECE {
                pieces.push((start, start + step));
            }
            start += step;
            position += step;
            if position >= self.total {
                position = 0.0;
            }
        }
        cursor.position = position;
        (pieces, start < length)
    }
}

/// Emits a subpath into `geometry` without dashes.
///
/// Returns the number of commands emitted.
pub(crate) fn emit_solid(geometry: &mut Geometry, subpath: &SubPath) -> usize {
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
                    Point3D::new(control1.0, control1.1, 0.0),
                    Point3D::new(control2.0, control2.1, 0.0),
                    Point3D::new(to.0, to.1, 0.0),
                );
            }
            PathCommand::Close => {
                geometry.close_path();
            }
        }
    }
    subpath.commands.len()
}

/// Emits a subpath into `geometry`, expanding dashes.
///
/// Every subpath starts the pattern at its phase, and the closing segment
/// of a closed subpath is dashed like any other. At most `limit` commands
/// are emitted.
///
/// Returns the number of commands emitted and whether that limit cut the
/// expansion short.
pub(crate) fn emit_dashed(
    geometry: &mut Geometry,
    subpath: &SubPath,
    dash: &Dash,
    limit: usize,
) -> (usize, bool) {
    let mut emitted = 0;
    let mut cursor = Cursor {
        position: dash.phase,
    };
    let mut current = subpath.start_point();
    let mut last_end: Option<Point> = None;
    for command in &subpath.commands {
        if emitted >= limit {
            return (emitted, true);
        }
        let budget = (limit - emitted) / 2;
        let truncated = match command {
            PathCommand::Move(point) => {
                current = Some(*point);
                last_end = None;
                false
            }
            PathCommand::Line(to) => {
                let Some(from) = current else {
                    continue;
                };
                let (pieces, truncated) =
                    get_line_pieces(dash, &mut cursor, from, *to, budget);
                for piece in pieces {
                    emitted += append_line(geometry, &mut last_end, piece);
                }
                current = Some(*to);
                truncated
            }
            PathCommand::Cubic {
                control1,
                control2,
                to,
            } => {
                let Some(from) = current else {
                    continue;
                };
                let curve = (from, *control1, *control2, *to);
                let (pieces, truncated) =
                    get_curve_pieces(dash, &mut cursor, curve, budget);
                for piece in pieces {
                    emitted += append_curve(geometry, &mut last_end, piece);
                }
                current = Some(*to);
                truncated
            }
            PathCommand::Close => {
                let start = subpath.start_point();
                let mut truncated = false;
                if let (Some(from), Some(start)) = (current, start) {
                    let (pieces, cut) =
                        get_line_pieces(dash, &mut cursor, from, start, budget);
                    for piece in pieces {
                        emitted += append_line(geometry, &mut last_end, piece);
                    }
                    truncated = cut;
                }
                current = start;
                truncated
            }
        };
        if truncated {
            return (emitted, true);
        }
    }
    (emitted, false)
}

/// The visible pieces of a straight segment, and whether the piece limit
/// cut them short.
fn get_line_pieces(
    dash: &Dash,
    cursor: &mut Cursor,
    from: Point,
    to: Point,
    limit: usize,
) -> (Vec<(Point, Point)>, bool) {
    let length = get_distance(from, to);
    if length <= 0.0 {
        return (Vec::new(), false);
    }
    let (pieces, truncated) = dash.get_intervals(cursor, length, limit);
    let pieces = pieces
        .into_iter()
        .map(|(start, end)| {
            (
                interpolate(from, to, start / length),
                interpolate(from, to, end / length),
            )
        })
        .collect();
    (pieces, truncated)
}

/// The visible pieces of a cubic segment, and whether the piece limit cut
/// them short.
fn get_curve_pieces(
    dash: &Dash,
    cursor: &mut Cursor,
    curve: Curve,
    limit: usize,
) -> (Vec<Curve>, bool) {
    let lengths = get_arc_lengths(curve);
    let length = lengths.last().copied().unwrap_or(0.0);
    if length <= 0.0 {
        return (Vec::new(), false);
    }
    let (pieces, truncated) = dash.get_intervals(cursor, length, limit);
    let pieces = pieces
        .into_iter()
        .filter_map(|(start, end)| {
            let from = get_parameter_for_length(&lengths, start);
            let to = get_parameter_for_length(&lengths, end);
            (to - from > 1e-9).then(|| get_curve_segment(curve, from, to))
        })
        .collect();
    (pieces, truncated)
}

fn append_line(
    geometry: &mut Geometry,
    last_end: &mut Option<Point>,
    piece: (Point, Point),
) -> usize {
    let mut emitted = 0;
    if starts_new_contour(last_end, piece.0) {
        geometry.move_to(piece.0 .0, piece.0 .1, 0.0);
        emitted += 1;
    }
    geometry.line_to(piece.1 .0, piece.1 .1, 0.0);
    *last_end = Some(piece.1);
    emitted + 1
}

fn append_curve(
    geometry: &mut Geometry,
    last_end: &mut Option<Point>,
    piece: Curve,
) -> usize {
    let mut emitted = 0;
    if starts_new_contour(last_end, piece.0) {
        geometry.move_to(piece.0 .0, piece.0 .1, 0.0);
        emitted += 1;
    }
    geometry.bezier_to(
        Point3D::new(piece.1 .0, piece.1 .1, 0.0),
        Point3D::new(piece.2 .0, piece.2 .1, 0.0),
        Point3D::new(piece.3 .0, piece.3 .1, 0.0),
    );
    *last_end = Some(piece.3);
    emitted + 1
}

/// Whether a piece needs a move before it, because the previous piece
/// ended elsewhere.
fn starts_new_contour(last_end: &Option<Point>, start: Point) -> bool {
    last_end
        .map(|end| get_distance(end, start) > JOIN_TOLERANCE)
        .unwrap_or(true)
}

/// Sampled cumulative lengths of a cubic curve, one sample per point.
fn get_arc_lengths(curve: Curve) -> Vec<f64> {
    let rough = get_distance(curve.0, curve.1)
        + get_distance(curve.1, curve.2)
        + get_distance(curve.2, curve.3);
    let steps = 20.max((rough / 5.0) as usize).min(MAX_STEPS);
    let mut lengths = vec![0.0];
    let mut previous = curve.0;
    for step in 1..=steps {
        let point = get_cubic_point(step as f64 / steps as f64, curve);
        lengths.push(lengths[step - 1] + get_distance(previous, point));
        previous = point;
    }
    lengths
}

/// The curve parameter at a get_distance from the curve's start.
fn get_parameter_for_length(lengths: &[f64], target: f64) -> f64 {
    for (index, &length) in lengths.iter().enumerate().skip(1) {
        if length >= target {
            let previous = lengths[index - 1];
            let span = length - previous;
            let fraction = if span > 0.0 {
                (target - previous) / span
            } else {
                0.0
            };
            return (index as f64 - 1.0 + fraction)
                / (lengths.len() - 1) as f64;
        }
    }
    1.0
}

/// The part of a cubic curve between two parameters.
fn get_curve_segment(curve: Curve, from: f64, to: f64) -> Curve {
    let right = split(curve, from).1;
    let span = if from < 1.0 {
        ((to - from) / (1.0 - from)).clamp(0.0, 1.0)
    } else {
        1.0
    };
    split(right, span).0
}

/// Divides a cubic curve at a parameter into its left and right halves.
fn split(curve: Curve, t: f64) -> (Curve, Curve) {
    let (p0, p1, p2, p3) = curve;
    let p01 = interpolate(p0, p1, t);
    let p12 = interpolate(p1, p2, t);
    let p23 = interpolate(p2, p3, t);
    let p012 = interpolate(p01, p12, t);
    let p123 = interpolate(p12, p23, t);
    let middle = interpolate(p012, p123, t);
    ((p0, p01, p012, middle), (middle, p123, p23, p3))
}

fn get_cubic_point(t: f64, curve: Curve) -> Point {
    let (p0, p1, p2, p3) = curve;
    let mt = 1.0 - t;
    (
        mt * mt * mt * p0.0
            + 3.0 * mt * mt * t * p1.0
            + 3.0 * mt * t * t * p2.0
            + t * t * t * p3.0,
        mt * mt * mt * p0.1
            + 3.0 * mt * mt * t * p1.1
            + 3.0 * mt * t * t * p2.1
            + t * t * t * p3.1,
    )
}

fn interpolate(from: Point, to: Point, t: f64) -> Point {
    (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t)
}

fn get_distance(a: Point, b: Point) -> f64 {
    (b.0 - a.0).hypot(b.1 - a.1)
}

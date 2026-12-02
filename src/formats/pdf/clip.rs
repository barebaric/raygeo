//! Cropping extracted geometry to the page box.

use crate::geo::algo::clipping::clip_line_segment_with_rect_2d;
use crate::geo::geometry::Geometry;
use crate::geo::shape::bezier::clip_bezier_with_rect;
use crate::geo::types::{Command, CubicBezier, Point, Point3D, Rect};

/// Returns the parts of `geometry` that lie inside `rect`.
///
/// Lines and curves are split where they cross the rectangle's edges, so a
/// path that leaves the page continues as a separate contour where it
/// re-enters it.
pub(crate) fn clip_to_rect(geometry: &Geometry, rect: Rect) -> Geometry {
    let mut out = Geometry::new();
    let mut current: Option<Point> = None;
    let mut pen: Option<Point> = None;
    for command in &geometry.data {
        let end = command.end_point();
        let end = Point::new(end.x, end.y);
        match command {
            Command::Move { .. } => pen = None,
            Command::Line { .. } => {
                if let Some((start, stop)) = current.and_then(|from| {
                    clip_line_segment_with_rect_2d(from, end, rect)
                }) {
                    start_contour(&mut out, &mut pen, start);
                    out.line_to(stop.x, stop.y, 0.0);
                    pen = Some(stop);
                }
            }
            Command::Bezier {
                control1, control2, ..
            } => {
                if let Some(from) = current {
                    for piece in clip_bezier_with_rect(
                        from,
                        Point::new(control1.x, control1.y),
                        Point::new(control2.x, control2.y),
                        end,
                        rect,
                    ) {
                        let CubicBezier(start, a, b, stop) = piece;
                        start_contour(&mut out, &mut pen, start);
                        out.bezier_to(
                            Point3D::new(a.x, a.y, 0.0),
                            Point3D::new(b.x, b.y, 0.0),
                            Point3D::new(stop.x, stop.y, 0.0),
                        );
                        pen = Some(stop);
                    }
                }
            }
            Command::Arc { .. } => {}
        }
        current = Some(end);
    }
    out
}

/// Moves the pen to `start` unless the previous piece already ended there.
fn start_contour(out: &mut Geometry, pen: &mut Option<Point>, start: Point) {
    let continues = pen
        .map(|end| (end - start).length() < 1e-9)
        .unwrap_or(false);
    if !continues {
        out.move_to(start.x, start.y, 0.0);
    }
}

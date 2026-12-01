use crate::geo::algo::offset::grow_geometry;
use crate::geo::algo::simplify::simplify_data;
use crate::geo::shape::polygon::{
    get_polygon_convex_hull, get_polygon_signed_area,
};
use crate::geo::types::{Point, Point3D};
use crate::geo::Geometry;
use crate::ops::types::{MoveCmd, OpCategory, StateCmd};
use crate::ops::Ops;

/// Simplification tolerance (mm) of a frame outline. The hull is
/// grown by the same amount after simplification, so the outline
/// stays a handful of corners without cutting into the design.
const FRAME_OUTLINE_TOLERANCE: f64 = 0.25;

impl Ops {
    pub fn get_frame(
        &self,
        power: Option<f64>,
        feed_rate: Option<f64>,
    ) -> Self {
        let Some(rect) = self.rect(false) else {
            return Ops::new();
        };
        let (min_x, min_y, max_x, max_y) =
            (rect.min.x, rect.min.y, rect.max.x, rect.max.y);
        let mut frame_ops = Ops::new();
        if let Some(p) = power {
            frame_ops.set_power(p);
        }
        if let Some(f) = feed_rate {
            frame_ops.set_feed_rate(f as i32);
        }
        frame_ops.move_to(min_x, min_y, 0.0, None);
        frame_ops.line_to(min_x, max_y, 0.0, None);
        frame_ops.line_to(max_x, max_y, 0.0, None);
        frame_ops.line_to(max_x, min_y, 0.0, None);
        frame_ops.line_to(min_x, min_y, 0.0, None);
        frame_ops
    }

    /// The convex outline of the cutting moves, as a closed polygon.
    ///
    /// Curves are linearised. Travel moves are left out, and cutting
    /// moves at zero power (e.g. overscan lead-ins and lead-outs) are
    /// ignored unless `include_zero_power` is set. Scanlines
    /// contribute only the span that carries power. The hull is
    /// simplified and then grown by the simplification tolerance, so
    /// the outline stays a handful of corners without cutting into
    /// the design.
    ///
    /// Returns an empty vector when the cuts have no area (a single
    /// line, say).
    pub fn get_frame_outline(&self, include_zero_power: bool) -> Vec<Point> {
        let points = self.powered_outline_points(include_zero_power);
        if points.len() < 3 {
            return Vec::new();
        }

        let hull = get_polygon_convex_hull(&points);
        if hull.len() < 3 || get_polygon_signed_area(&hull).abs() < 1e-9 {
            return Vec::new();
        }

        let hull_3d: Vec<Point3D> =
            hull.iter().map(|p| Point3D::new(p.x, p.y, 0.0)).collect();
        let mut geometry = Geometry::from_points(&hull_3d, true);
        geometry.data = simplify_data(&geometry.data, FRAME_OUTLINE_TOLERANCE);

        let grown = grow_geometry(&geometry, FRAME_OUTLINE_TOLERANCE);
        let mut polygon = grown
            .to_polygons(FRAME_OUTLINE_TOLERANCE)
            .into_iter()
            .filter(|polygon| polygon.len() >= 3)
            .max_by(|a, b| {
                get_polygon_signed_area(a)
                    .abs()
                    .partial_cmp(&get_polygon_signed_area(b).abs())
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .unwrap_or_default();
        if polygon.len() < 3 {
            return Vec::new();
        }

        polygon.push(polygon[0]);
        polygon
    }

    /// The endpoints of the moves that affect the material.
    ///
    /// Curves are linearised but scanlines keep their per-pixel power
    /// data, so their fully powered stretch is added directly instead
    /// of exploding into one line per power change. Zero-power moves
    /// are left out unless `include_zero_power` is set.
    fn powered_outline_points(&self, include_zero_power: bool) -> Vec<Point> {
        let mut linear = self.clone();
        linear.linearize_curves();
        linear.linearize_arcs();

        let mut points = Vec::new();
        let mut position = Point::new(0.0, 0.0);
        let mut power = 0.0;
        for node in linear.commands.iter() {
            let OpCategory::Moving { end, cmd } = &node.category else {
                if let OpCategory::State(StateCmd::SetPower(p)) = &node.category
                {
                    power = *p;
                }
                continue;
            };

            let start = position;
            position = Point::new(end.x, end.y);
            match cmd {
                MoveCmd::MoveTo => {}
                MoveCmd::ScanLine { power_values } => {
                    if include_zero_power {
                        points.push(start);
                        points.push(position);
                    } else if let Some((t0, t1)) =
                        Ops::scanline_powered_span(power_values)
                    {
                        points.push(interpolate(start, position, t0));
                        points.push(interpolate(start, position, t1));
                    }
                }
                _ => {
                    if include_zero_power || power > 0.0 {
                        points.push(start);
                        points.push(position);
                    }
                }
            }
        }
        points
    }
}

/// The point `t` along the segment from `start` to `end`.
fn interpolate(start: Point, end: Point, t: f64) -> Point {
    start + (end - start) * t
}

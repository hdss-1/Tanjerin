//! Shared, rotation-invariant geometry for the Tanjerin radial menu.
//!
//! A petal is authored exactly once in a canonical orientation. Every visible
//! segment is produced by rotating that same contour around the same center.
//! This keeps the SVG path, hit testing, labels, gaps, and corner radii in sync.

pub const OVERLAY_SIZE: f64 = 420.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

impl Point {
    fn polar(center: Point, radius: f64, degrees: f64) -> Self {
        let angle = degrees.to_radians();
        Self {
            x: center.x + radius * angle.cos(),
            y: center.y + radius * angle.sin(),
        }
    }

    fn rotate(self, center: Point, degrees: f64) -> Self {
        let angle = degrees.to_radians();
        let dx = self.x - center.x;
        let dy = self.y - center.y;
        Self {
            x: center.x + dx * angle.cos() - dy * angle.sin(),
            y: center.y + dx * angle.sin() + dy * angle.cos(),
        }
    }

    fn add(self, other: Self) -> Self {
        Self {
            x: self.x + other.x,
            y: self.y + other.y,
        }
    }

    fn scale(self, amount: f64) -> Self {
        Self {
            x: self.x * amount,
            y: self.y * amount,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct RadialConfig {
    pub diameter: f64,
    pub center_radius: f64,
    pub inner_radius: f64,
    pub outer_radius: f64,
    pub corner_radius: f64,
    pub gap_degrees: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct PetalContour {
    pub outer_start: Point,
    pub outer_end: Point,
    pub outer_end_c1: Point,
    pub outer_end_c2: Point,
    pub outer_side_end: Point,
    pub inner_side_end: Point,
    pub inner_end_c1: Point,
    pub inner_end_c2: Point,
    pub inner_end: Point,
    pub inner_start: Point,
    pub inner_start_c1: Point,
    pub inner_start_c2: Point,
    pub inner_side_start: Point,
    pub outer_side_start: Point,
    pub outer_start_c1: Point,
    pub outer_start_c2: Point,
}

impl PetalContour {
    fn rotate(self, center: Point, degrees: f64) -> Self {
        Self {
            outer_start: self.outer_start.rotate(center, degrees),
            outer_end: self.outer_end.rotate(center, degrees),
            outer_end_c1: self.outer_end_c1.rotate(center, degrees),
            outer_end_c2: self.outer_end_c2.rotate(center, degrees),
            outer_side_end: self.outer_side_end.rotate(center, degrees),
            inner_side_end: self.inner_side_end.rotate(center, degrees),
            inner_end_c1: self.inner_end_c1.rotate(center, degrees),
            inner_end_c2: self.inner_end_c2.rotate(center, degrees),
            inner_end: self.inner_end.rotate(center, degrees),
            inner_start: self.inner_start.rotate(center, degrees),
            inner_start_c1: self.inner_start_c1.rotate(center, degrees),
            inner_start_c2: self.inner_start_c2.rotate(center, degrees),
            inner_side_start: self.inner_side_start.rotate(center, degrees),
            outer_side_start: self.outer_side_start.rotate(center, degrees),
            outer_start_c1: self.outer_start_c1.rotate(center, degrees),
            outer_start_c2: self.outer_start_c2.rotate(center, degrees),
        }
    }

    #[cfg(test)]
    fn points(self) -> [Point; 16] {
        [
            self.outer_start,
            self.outer_end,
            self.outer_end_c1,
            self.outer_end_c2,
            self.outer_side_end,
            self.inner_side_end,
            self.inner_end_c1,
            self.inner_end_c2,
            self.inner_end,
            self.inner_start,
            self.inner_start_c1,
            self.inner_start_c2,
            self.inner_side_start,
            self.outer_side_start,
            self.outer_start_c1,
            self.outer_start_c2,
        ]
    }
}

#[derive(Clone, Debug)]
pub struct RadialSegment {
    pub path: String,
    pub label_x: f32,
    pub label_y: f32,
    pub label_center: Point,
    pub contour: PetalContour,
    pub rotation_degrees: f64,
}

pub fn default_radial_config() -> RadialConfig {
    RadialConfig {
        diameter: 210.0,
        center_radius: 30.0,
        inner_radius: 43.0,
        outer_radius: 100.0,
        corner_radius: 8.0,
        gap_degrees: 6.0,
    }
}

fn effective_radii(config: RadialConfig) -> (f64, f64, f64, f64) {
    let outer = config
        .outer_radius
        .min(config.diameter / 2.0 - config.corner_radius);
    let inner = config
        .inner_radius
        .max(config.center_radius)
        .min(outer - config.corner_radius * 2.0);
    let outer_corner = config.corner_radius.min((outer - inner) / 3.0);
    let inner_corner = (outer_corner * 0.84).min((outer - inner) / 3.0);
    (inner, outer, inner_corner, outer_corner)
}

fn unit(degrees: f64) -> Point {
    let angle = degrees.to_radians();
    Point {
        x: angle.cos(),
        y: angle.sin(),
    }
}

fn tangent(degrees: f64) -> Point {
    let angle = degrees.to_radians();
    Point {
        x: -angle.sin(),
        y: angle.cos(),
    }
}

/// Builds one petal whose side edges are parallel to the sector boundary lines
/// (constant-width gap), not radial. `start`/`end` are the sector *boundary*
/// angles and `half_gap` is half the gap width in pixels.
fn make_canonical_petal(
    center: Point,
    start: f64,
    end: f64,
    half_gap: f64,
    inner: f64,
    outer: f64,
    inner_corner: f64,
    outer_corner: f64,
) -> PetalContour {
    // Angle at which the offset side line crosses a circle of radius `r`.
    let start_at = |r: f64| start + (half_gap / r).asin().to_degrees();
    let end_at = |r: f64| end - (half_gap / r).asin().to_degrees();

    let round_outer = (outer_corner / outer).to_degrees();
    let round_inner = (inner_corner / inner).to_degrees();
    let outer_control = outer_corner * 0.552;
    let inner_control = inner_corner * 0.552;

    let a_out_start = start_at(outer) + round_outer;
    let a_out_end = end_at(outer) - round_outer;
    let a_in_start = start_at(inner) + round_inner;
    let a_in_end = end_at(inner) - round_inner;

    let outer_start = Point::polar(center, outer, a_out_start);
    let outer_end = Point::polar(center, outer, a_out_end);
    let outer_side_end = Point::polar(center, outer - outer_corner, end_at(outer - outer_corner));
    let inner_side_end = Point::polar(center, inner + inner_corner, end_at(inner + inner_corner));
    let inner_end = Point::polar(center, inner, a_in_end);
    let inner_start = Point::polar(center, inner, a_in_start);
    let inner_side_start =
        Point::polar(center, inner + inner_corner, start_at(inner + inner_corner));
    let outer_side_start =
        Point::polar(center, outer - outer_corner, start_at(outer - outer_corner));

    let outer_end_c1 = outer_end.add(tangent(a_out_end).scale(outer_control));
    let outer_end_c2 = outer_side_end.add(unit(end).scale(outer_control));
    let inner_end_c1 = inner_side_end.add(unit(end).scale(-inner_control));
    let inner_end_c2 = inner_end.add(tangent(a_in_end).scale(inner_control));
    let inner_start_c1 = inner_start.add(tangent(a_in_start).scale(-inner_control));
    let inner_start_c2 = inner_side_start.add(unit(start).scale(-inner_control));
    let outer_start_c1 = outer_side_start.add(unit(start).scale(outer_control));
    let outer_start_c2 = outer_start.add(tangent(a_out_start).scale(-outer_control));

    PetalContour {
        outer_start,
        outer_end,
        outer_end_c1,
        outer_end_c2,
        outer_side_end,
        inner_side_end,
        inner_end_c1,
        inner_end_c2,
        inner_end,
        inner_start,
        inner_start_c1,
        inner_start_c2,
        inner_side_start,
        outer_side_start,
        outer_start_c1,
        outer_start_c2,
    }
}

/// A single option is a clean full ring (no slit). Two opposite-direction
/// circles make the hole under the default non-zero fill rule.
fn ring_path(center: Point, inner: f64, outer: f64) -> String {
    let circle = |radius: f64, sweep: u8| {
        format!(
            "M {:.6} {:.6} A {r:.6} {r:.6} 0 1 {sweep} {:.6} {:.6} A {r:.6} {r:.6} 0 1 {sweep} {:.6} {:.6} Z",
            center.x - radius,
            center.y,
            center.x + radius,
            center.y,
            center.x - radius,
            center.y,
            r = radius,
            sweep = sweep,
        )
    };
    format!("{} {}", circle(outer, 1), circle(inner, 0))
}

fn point_text(point: Point) -> String {
    format!("{:.6} {:.6}", point.x, point.y)
}

fn format_path(contour: PetalContour, inner: f64, outer: f64, large_arc: u8) -> String {
    format!(
        "M {} A {:.6} {:.6} 0 {} 1 {} C {} {} {} L {} C {} {} {} A {:.6} {:.6} 0 {} 0 {} C {} {} {} L {} C {} {} {} Z",
        point_text(contour.outer_start),
        outer,
        outer,
        large_arc,
        point_text(contour.outer_end),
        point_text(contour.outer_end_c1),
        point_text(contour.outer_end_c2),
        point_text(contour.outer_side_end),
        point_text(contour.inner_side_end),
        point_text(contour.inner_end_c1),
        point_text(contour.inner_end_c2),
        point_text(contour.inner_end),
        inner,
        inner,
        large_arc,
        point_text(contour.inner_start),
        point_text(contour.inner_start_c1),
        point_text(contour.inner_start_c2),
        point_text(contour.inner_side_start),
        point_text(contour.outer_side_start),
        point_text(contour.outer_start_c1),
        point_text(contour.outer_start_c2),
        point_text(contour.outer_start),
    )
}

pub fn build_radial_segments(count: usize, config: RadialConfig) -> Vec<RadialSegment> {
    if count == 0 {
        return Vec::new();
    }
    let count = count.clamp(1, 6);
    let center = Point {
        x: OVERLAY_SIZE / 2.0,
        y: OVERLAY_SIZE / 2.0,
    };
    let (inner, outer, inner_corner, outer_corner) = effective_radii(config);
    let gap = config.gap_degrees.clamp(0.0, 24.0);
    // Gap is authored in degrees at mid-radius, then used as a constant pixel width.
    let half_gap = gap.to_radians() * (inner + outer) / 2.0 / 2.0;
    let pitch = 360.0 / count as f64;
    let canonical_center_angle = -90.0;
    let canonical_start = canonical_center_angle - pitch / 2.0;
    let canonical_end = canonical_center_angle + pitch / 2.0;
    let canonical_contour = make_canonical_petal(
        center,
        canonical_start,
        canonical_end,
        half_gap,
        inner,
        outer,
        inner_corner,
        outer_corner,
    );
    let label_radius = (inner + outer) / 2.0;
    let canonical_label = Point::polar(center, label_radius, canonical_center_angle);

    (0..count)
        .map(|index| {
            let rotation_degrees = index as f64 * 360.0 / count as f64;
            let contour = canonical_contour.rotate(center, rotation_degrees);
            let label_center = canonical_label.rotate(center, rotation_degrees);
            RadialSegment {
                path: if count == 1 {
                    ring_path(center, inner, outer)
                } else {
                    format_path(contour, inner, outer, 0)
                },
                label_x: (label_center.x - 38.0) as f32,
                label_y: (label_center.y - 11.0) as f32,
                label_center,
                contour,
                rotation_degrees,
            }
        })
        .collect()
}

pub fn radial_segment_index(angle: f64, radius: f64, count: usize, config: RadialConfig) -> i32 {
    if count == 0 {
        return -1;
    }
    let count = count.clamp(1, 6);
    let (inner, outer, _, _) = effective_radii(config);
    if radius < inner || radius > outer {
        return -1;
    }

    if count == 1 {
        return 0;
    }
    let gap = config.gap_degrees.clamp(0.0, 24.0);
    let half_gap = gap.to_radians() * (inner + outer) / 2.0 / 2.0;
    let pitch = 360.0 / count as f64;
    let first_start = -90.0 - pitch / 2.0;
    let normalized = (angle - first_start).rem_euclid(360.0);
    let index = ((normalized / pitch).floor() as usize).min(count - 1);
    let within = normalized - index as f64 * pitch;

    // Perpendicular distance from the point to the nearest boundary line.
    let nearest = within.min(pitch - within);
    let distance = if nearest >= 90.0 {
        radius
    } else {
        radius * nearest.to_radians().sin()
    };

    if distance >= half_gap {
        index as i32
    } else {
        -1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_point_close(actual: Point, expected: Point) {
        assert!(
            (actual.x - expected.x).abs() < 1e-8,
            "x: {actual:?} != {expected:?}"
        );
        assert!(
            (actual.y - expected.y).abs() < 1e-8,
            "y: {actual:?} != {expected:?}"
        );
    }

    #[test]
    fn single_petal_uses_the_large_arc_flag() {
        let one = build_radial_segments(1, default_radial_config());
        assert!(one[0].path.contains(" 0 1 1 "), "a lone petal is a full ring");
        assert_eq!(radial_segment_index(-90.0, 70.0, 1, default_radial_config()), 0);
        assert_eq!(radial_segment_index(90.0, 70.0, 1, default_radial_config()), 0);
        assert_eq!(radial_segment_index(0.0, 5.0, 1, default_radial_config()), -1);
        let two = build_radial_segments(2, default_radial_config());
        assert!(two[0].path.contains(" 0 0 1 "), "half rings use the short arc");
    }

    #[test]
    fn three_petals_use_exact_120_degree_rotations() {
        let segments = build_radial_segments(3, default_radial_config());
        assert_eq!(segments.len(), 3);
        assert_eq!(segments[0].rotation_degrees, 0.0);
        assert_eq!(segments[1].rotation_degrees, 120.0);
        assert_eq!(segments[2].rotation_degrees, 240.0);
    }

    #[test]
    fn every_petal_is_the_same_contour_after_inverse_rotation() {
        for count in 3..=6 {
            let segments = build_radial_segments(count, default_radial_config());
            let center = Point {
                x: OVERLAY_SIZE / 2.0,
                y: OVERLAY_SIZE / 2.0,
            };
            let reference = segments[0].contour;
            let reference_label = segments[0].label_center;
            for segment in segments {
                let normalized = segment.contour.rotate(center, -segment.rotation_degrees);
                for (actual, expected) in normalized.points().into_iter().zip(reference.points()) {
                    assert_point_close(actual, expected);
                }
                assert_point_close(
                    segment
                        .label_center
                        .rotate(center, -segment.rotation_degrees),
                    reference_label,
                );
            }
        }
    }

    #[test]
    fn all_counts_have_equal_rotation_steps() {
        for count in 3..=6 {
            let segments = build_radial_segments(count, default_radial_config());
            let step = 360.0 / count as f64;
            for (index, segment) in segments.iter().enumerate() {
                assert!((segment.rotation_degrees - index as f64 * step).abs() < 1e-10);
            }
        }
    }
}

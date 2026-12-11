//! Sketch input and exact profile primitives shared by the desktop hosts.
pub(crate) mod constraints;
pub(crate) mod geometry;
pub(crate) mod inference;
pub(crate) mod projection;
pub(crate) mod snap;
use crate::session::sketch_constraints::ProfileLoop;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum SketchInputValue {
    Single(f64),
    Pair(f64, f64),
}

pub(crate) fn parse_sketch_input(raw: &str) -> Result<SketchInputValue, String> {
    let parts: Vec<&str> = raw
        .trim()
        .split(|c: char| c == ',' || c == 'x' || c == 'X' || c.is_ascii_whitespace())
        .filter(|s| !s.is_empty())
        .collect();
    match parts.as_slice() {
        [one] => {
            let v = one.parse::<f64>().map_err(|_| {
                format!("`{one}` is not a finite number; write `12`, `12, 8` or `8x4`")
            })?;
            if !v.is_finite() {
                return Err(format!("`{one}` must be a finite number"));
            }
            Ok(SketchInputValue::Single(v))
        }
        [a, b] => {
            let x = a.parse::<f64>().map_err(|_| {
                format!("`{a}` is not a finite number; write `12`, `12, 8` or `8x4`")
            })?;
            let y = b.parse::<f64>().map_err(|_| {
                format!("`{b}` is not a finite number; write `12`, `12, 8` or `8x4`")
            })?;
            if !x.is_finite() || !y.is_finite() {
                return Err("sketch numeric values must be finite".to_owned());
            }
            Ok(SketchInputValue::Pair(x, y))
        }
        _ => Err("expected a number like `12` or pair like `12, 8` or `8x4`".to_owned()),
    }
}

/// Expand two opposite corners on the sketch plane into a CCW 4-corner rectangle.
pub(crate) fn rectangle_points(
    a: cadio_model::Point2,
    b: cadio_model::Point2,
) -> Result<Vec<cadio_model::Point2>, String> {
    let w = (a.x - b.x).abs();
    let h = (a.y - b.y).abs();
    if w < 0.05 || h < 0.05 || !w.is_finite() || !h.is_finite() {
        return Err("rectangle needs width and height of at least 0.05".to_owned());
    }
    let (min_x, max_x) = (a.x.min(b.x), a.x.max(b.x));
    let (min_y, max_y) = (a.y.min(b.y), a.y.max(b.y));
    Ok(vec![
        cadio_model::Point2::new(min_x, min_y),
        cadio_model::Point2::new(max_x, min_y),
        cadio_model::Point2::new(max_x, max_y),
        cadio_model::Point2::new(min_x, max_y),
    ])
}

/// Expand center and radius into 2 CCW antipodal vertices (at 45° and 225°) plus 2
/// semicircle arc through points (135° and 315°), keeping `Session::span_of` symmetric
/// and bypassing `check_loop` non-adjacent same-circle checks (`count == 2`).
pub(crate) fn circle_profile(
    center: cadio_model::Point2,
    radius: f64,
) -> Result<ProfileLoop, String> {
    if !radius.is_finite() || radius < 0.05 {
        return Err("circle radius must be at least 0.05".to_owned());
    }
    let d = radius * std::f64::consts::FRAC_1_SQRT_2;
    let pts = vec![
        cadio_model::Point2::new(center.x + d, center.y + d),
        cadio_model::Point2::new(center.x - d, center.y - d),
    ];
    let arcs = vec![
        (0, cadio_model::Point2::new(center.x - d, center.y + d)),
        (1, cadio_model::Point2::new(center.x + d, center.y - d)),
    ];
    Ok((pts, arcs))
}

pub(crate) fn canonical_plane(plane_name: &str, offset: f64) -> Option<cadio_model::Plane> {
    let canon = cadio_model::commands::plane(Some(plane_name)).ok()?;
    Some(cadio_model::Plane {
        origin: canon.origin + canon.normal * offset,
        ..canon
    })
}

/// Active snap category while drawing on a sketch plane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SketchSnapKind {
    CloseLoop,
    Endpoint,
    Midpoint,
    Origin,
    Horizontal,
    Vertical,
    Parallel,
    Perpendicular,
    Tangent,
    Coincident,
    Grid,
}

pub(crate) fn clean_sketch_zero(value: f64) -> f64 {
    if value == 0.0 { 0.0 } else { value }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn resolve_sketch_snap_with_refs(
    raw: cadio_model::Point2,
    screen: (f32, f32),
    first_screen: Option<(f32, f32)>,
    points: &[cadio_model::Point2],
    arc_armed: bool,
    shift: bool,
    grid_snap: bool,
    ref_endpoints: &[(cadio_model::Point2, Option<(f32, f32)>)],
    ref_midpoints: &[(cadio_model::Point2, Option<(f32, f32)>)],
    plane_snap_tol: f64,
) -> (cadio_model::Point2, Option<SketchSnapKind>) {
    let quantize = |value: f64| {
        let rounded = if grid_snap {
            value.round()
        } else {
            (value * 10.0).round() / 10.0
        };
        clean_sketch_zero(rounded)
    };

    if !arc_armed
        && points.len() >= 3
        && let Some((fx, fy)) = first_screen
        && (fx - screen.0).hypot(fy - screen.1) <= 12.0
    {
        return (points[0], Some(SketchSnapKind::CloseLoop));
    }

    let find_best_ref = |refs: &[(cadio_model::Point2, Option<(f32, f32)>)]| {
        let mut best: Option<(f64, cadio_model::Point2)> = None;
        for &(pt, pt_screen) in refs {
            let screen_hit =
                pt_screen.is_some_and(|(sx, sy)| (sx - screen.0).hypot(sy - screen.1) <= 10.0);
            let plane_dist = pt.distance(raw);
            if screen_hit || plane_dist <= plane_snap_tol {
                let score = pt_screen
                    .map(|(sx, sy)| f64::from((sx - screen.0).hypot(sy - screen.1)))
                    .unwrap_or(plane_dist * 50.0);
                if best.is_none_or(|(best_score, _)| score < best_score) {
                    best = Some((score, pt));
                }
            }
        }
        best.map(|(_, pt)| {
            cadio_model::Point2::new(clean_sketch_zero(pt.x), clean_sketch_zero(pt.y))
        })
    };

    if let Some(hit) = find_best_ref(ref_endpoints) {
        return (hit, Some(SketchSnapKind::Endpoint));
    }

    if let Some(hit) = find_best_ref(ref_midpoints) {
        return (hit, Some(SketchSnapKind::Midpoint));
    }

    if raw.x.hypot(raw.y) <= 0.15 {
        return (
            cadio_model::Point2::new(0.0, 0.0),
            Some(SketchSnapKind::Origin),
        );
    }

    if !arc_armed
        && let Some(prev) = points.last().copied()
        && (raw.x - prev.x).hypot(raw.y - prev.y) >= 0.2
    {
        let dx = raw.x - prev.x;
        let dy = raw.y - prev.y;
        if shift {
            if dy.abs() <= dx.abs() {
                return (
                    cadio_model::Point2::new(quantize(raw.x), clean_sketch_zero(prev.y)),
                    Some(SketchSnapKind::Horizontal),
                );
            }
            return (
                cadio_model::Point2::new(clean_sketch_zero(prev.x), quantize(raw.y)),
                Some(SketchSnapKind::Vertical),
            );
        }
        if dy.abs() <= 0.08 && dx.abs() > 0.08 {
            return (
                cadio_model::Point2::new(quantize(raw.x), clean_sketch_zero(prev.y)),
                Some(SketchSnapKind::Horizontal),
            );
        }
        if dx.abs() <= 0.08 && dy.abs() > 0.08 {
            return (
                cadio_model::Point2::new(clean_sketch_zero(prev.x), quantize(raw.y)),
                Some(SketchSnapKind::Vertical),
            );
        }
    }

    if grid_snap {
        return (
            cadio_model::Point2::new(
                clean_sketch_zero(raw.x.round()),
                clean_sketch_zero(raw.y.round()),
            ),
            Some(SketchSnapKind::Grid),
        );
    }

    (
        cadio_model::Point2::new(
            clean_sketch_zero((raw.x * 10.0).round() / 10.0),
            clean_sketch_zero((raw.y * 10.0).round() / 10.0),
        ),
        None,
    )
}

pub(crate) fn points_span(points: &[cadio_model::Point2]) -> (f64, f64) {
    let mut low = [f64::INFINITY; 2];
    let mut high = [f64::NEG_INFINITY; 2];
    for point in points {
        low[0] = low[0].min(point.x);
        low[1] = low[1].min(point.y);
        high[0] = high[0].max(point.x);
        high[1] = high[1].max(point.y);
    }
    if low[0].is_finite() && high[0].is_finite() {
        ((high[0] - low[0]).max(0.1), (high[1] - low[1]).max(0.1))
    } else {
        (1.0, 1.0)
    }
}

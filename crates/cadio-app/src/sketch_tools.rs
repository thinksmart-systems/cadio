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
        .split(crate::session::sketch_constraints::input_separator)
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
    Concentric,
    Coincident,
    Grid,
}

impl SketchSnapKind {
    /// Short human-readable label for the Focus telemetry pill.
    pub(crate) fn telemetry_label(self) -> &'static str {
        match self {
            Self::CloseLoop => "Close loop ●",
            Self::Endpoint => "Coincident ●",
            Self::Midpoint => "Midpoint △",
            Self::Origin => "Origin ●",
            Self::Horizontal => "Horizontal H",
            Self::Vertical => "Vertical V",
            Self::Parallel => "Parallel ∥",
            Self::Perpendicular => "Perpendicular ⊥",
            Self::Tangent => "Tangent T",
            Self::Concentric => "Concentric ◎",
            Self::Coincident => "Coincident ●",
            Self::Grid => "Grid",
        }
    }
}

pub(crate) fn clean_sketch_zero(value: f64) -> f64 {
    if value == 0.0 { 0.0 } else { value }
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
